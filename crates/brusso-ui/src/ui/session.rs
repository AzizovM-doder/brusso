//! What every view shares: the user's settings, the HTTP client, the open
//! collection and the chosen environment.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use brusso_bru::Environment;

use super::trace::Trace;
use brusso_http::{Client, Cookies};
use brusso_run::{
    collection::{self, Collection, EnvironmentFile},
    config::{self, GlobalEnvironment, GlobalVariable, HistoryEntry, Secrets, Settings, Store},
    discover,
    secrets::Source,
};

pub struct Session {
    pub store: Store,
    pub settings: Settings,
    pub secrets: Secrets,
    pub client: Option<Client>,
    /// Why there is no client.
    pub client_error: Option<String>,
    pub state: brusso_run::State,
    /// What scripts set in the collections that are not the current one.
    states: HashMap<PathBuf, brusso_run::State>,
    /// The workspace of the current collection.
    pub workspace: Option<PathBuf>,
    /// The environments of that workspace, for what they inherit.
    workspace_environments: Vec<EnvironmentFile>,
    /// The workspace Bruno itself opens first.
    pub bruno_default: Option<PathBuf>,
    pub root: Option<PathBuf>,
    pub collection_name: String,
    pub env_name: Option<String>,
    /// The chosen environment with what it inherits.
    pub environment: Option<Environment>,
    /// The chosen environment and those it extends.
    pub env_chain: Vec<String>,
    /// The chosen environment's secrets that a secret manager holds, once a
    /// file with its keys has been chosen.
    pub external: Option<Arc<Source>>,
    pub globals: Vec<GlobalEnvironment>,
    pub cookies: Arc<Cookies>,
    /// Requests sent, newest first.
    pub history: Vec<HistoryEntry>,
    /// What the Dev Tools show since the program started.
    pub trace: Trace,
}

impl Session {
    pub fn new() -> Self {
        let store = Store::user();
        let mut session = Session {
            settings: store.settings(),
            secrets: store.secrets(),
            store,
            client: None,
            client_error: None,
            state: brusso_run::State::default(),
            states: HashMap::new(),
            workspace: None,
            workspace_environments: Vec::new(),
            bruno_default: None,
            root: None,
            collection_name: String::new(),
            env_name: None,
            environment: None,
            env_chain: Vec::new(),
            external: None,
            globals: Vec::new(),
            cookies: Arc::default(),
            history: Vec::new(),
            trace: Trace::default(),
        };
        session.cookies = Arc::new(Cookies::from_json(&session.store.cookies()));
        session.history = session.store.history();
        session.load_globals();
        session.rebuild_client();
        session
    }

    /// Makes `collection` the one requests run in, with the environment
    /// last chosen there, or its default one.
    pub fn activate(&mut self, collection: &Collection) {
        if let Some(old) = self.root.take() {
            self.states.insert(old, self.state.clone());
        }
        let root = collection.root.clone();
        self.state = self.states.remove(&root).unwrap_or_default();
        self.root = Some(root.clone());
        self.collection_name = collection.name.clone();
        self.external = None;
        self.workspace = discover::workspace_of(
            &root,
            &self.settings.workspaces,
            self.bruno_default.as_deref(),
        );
        self.load_globals();
        let chosen = self
            .settings
            .environments
            .get(&root)
            .cloned()
            .or_else(|| collection::manifest(&root).default_environment);
        self.choose_environment(&collection.environments, chosen.as_deref(), false);
    }

    /// No collection is open any more.
    pub fn deactivate(&mut self) {
        self.root = None;
        self.workspace = None;
        self.collection_name.clear();
        self.external = None;
        self.load_globals();
        self.choose_environment(&[], None, false);
    }

    /// Brusso's own global environments, then the workspace's.
    pub fn load_globals(&mut self) {
        self.globals = self.store.globals();
        self.workspace_environments = self
            .workspace
            .as_deref()
            .map(collection::workspace_environments)
            .unwrap_or_default();
        let Some(workspace) = self.workspace.clone() else {
            return;
        };
        let values = self.secrets.get(&workspace);
        let variable = |v: &brusso_bru::KeyValue, value: String| GlobalVariable {
            name: v.name.clone(),
            value,
            enabled: v.enabled,
        };
        for file in &self.workspace_environments {
            let mut name = file.name.clone();
            if self.globals.iter().any(|g| g.name == name) {
                name.push_str(" (workspace)");
            }
            let stored = values.and_then(|v| v.get(&file.name));
            self.globals.push(GlobalEnvironment {
                name,
                variables: file
                    .environment
                    .variables
                    .iter()
                    .map(|v| variable(v, v.value.clone()))
                    .collect(),
                secrets: file
                    .environment
                    .secrets
                    .iter()
                    .map(|v| {
                        let value = stored.and_then(|s| s.get(&v.name));
                        variable(v, value.cloned().unwrap_or_default())
                    })
                    .collect(),
                file: Some((workspace.clone(), file.name.clone())),
            });
        }
    }

    /// The values of the chosen global environment with what it inherits,
    /// and the names of those that are secrets.
    fn global_values(&self) -> (Vec<(String, String)>, Vec<String>) {
        let Some(global) = self.global() else {
            return Default::default();
        };
        let Some((root, file)) = &global.file else {
            return (global.values(), Vec::new());
        };
        let Some(resolved) = collection::resolve_environment(&self.workspace_environments, file)
        else {
            return Default::default();
        };
        let environment = resolved.environment;
        let mut values: Vec<(String, String)> = environment
            .variables
            .iter()
            .map(|v| (v.name.clone(), v.value.clone()))
            .collect();
        let mut secrets = Vec::new();
        for secret in &environment.secrets {
            let value = resolved
                .chain
                .iter()
                .find_map(|env| self.secrets.get(root)?.get(env)?.get(&secret.name));
            if let Some(value) = value {
                values.push((secret.name.clone(), value.clone()));
                secrets.push(secret.name.clone());
            }
        }
        (values, secrets)
    }

    /// Writes the cookies that are meant to last.
    pub fn save_cookies(&self) {
        if let Some(json) = self.cookies.to_json() {
            let _ = self.store.save_cookies(&json);
        }
    }

    pub fn record(&mut self, entry: HistoryEntry) {
        config::remember_sent(&mut self.history, entry);
        let _ = self.store.save_history(&self.history);
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        let _ = self.store.save_history(&self.history);
    }

    /// Applies the network settings. OAuth tokens start over.
    pub fn rebuild_client(&mut self) {
        let settings = &self.settings;
        let mut builder = Client::builder()
            .verify_tls(settings.verify_tls)
            .cookies(settings.cookies)
            .jar(self.cookies.clone());
        if !settings.proxy.trim().is_empty() {
            builder = builder.proxy(settings.proxy.trim());
        }
        let ca_file = settings.ca_file.trim();
        let mut ca_error = None;
        if !ca_file.is_empty() {
            match std::fs::read(ca_file) {
                Ok(pem) => builder = builder.authorities(pem),
                Err(error) => ca_error = Some(format!("cannot read {ca_file}: {error}")),
            }
        }
        match builder.build() {
            Ok(client) => {
                self.client = Some(client);
                self.client_error = ca_error;
            }
            Err(error) => {
                self.client = None;
                self.client_error = Some(error.to_string());
            }
        }
    }

    /// The values of the secret variables of `environment`.
    pub fn secret_values(&self, environment: &str) -> Vec<(String, String)> {
        self.root
            .as_ref()
            .and_then(|root| self.secrets.get(root)?.get(environment))
            .map(|values| values.iter().map(|(n, v)| (n.clone(), v.clone())).collect())
            .unwrap_or_default()
    }

    /// Makes `name` the environment requests run in.
    pub fn choose_environment(
        &mut self,
        environments: &[EnvironmentFile],
        name: Option<&str>,
        remember: bool,
    ) {
        let resolved = name.and_then(|n| collection::resolve_environment(environments, n));
        self.env_name = resolved.as_ref().and_then(|r| r.chain.first().cloned());
        self.env_chain = resolved
            .as_ref()
            .map(|r| r.chain.clone())
            .unwrap_or_default();
        self.environment = resolved.map(|r| r.environment);
        self.use_secrets(environments);
        if let (true, Some(root)) = (remember, &self.root) {
            match &self.env_name {
                Some(name) => {
                    self.settings
                        .environments
                        .insert(root.clone(), name.clone());
                }
                None => {
                    self.settings.environments.remove(root);
                }
            }
            let _ = self.store.save_settings(&self.settings);
        }
    }

    /// Keeps the fetched secrets while the environment names the same ones and
    /// the keys come from the same file; fetches them otherwise.
    pub fn use_secrets(&mut self, environments: &[EnvironmentFile]) {
        let external = self
            .env_name
            .as_ref()
            .and_then(|name| environments.iter().find(|e| &e.name == name))
            .and_then(|e| e.external.clone());
        let file = self
            .root
            .as_ref()
            .and_then(|root| self.settings.secret_files.get(root).cloned());
        let (Some(external), Some(file)) = (external, file) else {
            self.external = None;
            return;
        };
        let same = self
            .external
            .as_ref()
            .is_some_and(|s| s.external == external && s.file == file);
        if !same {
            self.external = Some(Arc::new(Source::new(external, file)));
        }
        // Fetched now, for what does not wait for a send. Errors show when a
        // request is sent.
        if let Ok(context) = self.context() {
            let _ = crate::runner::spawn(async move { context.fetch_secrets().await })
                .map(std::mem::forget);
        }
    }

    /// The chosen global environment, if it still exists.
    pub fn global(&self) -> Option<&GlobalEnvironment> {
        let name = self.settings.global_environment.as_ref()?;
        self.globals.iter().find(|g| &g.name == name)
    }

    pub fn choose_global(&mut self, name: Option<String>) {
        self.settings.global_environment = name;
        let _ = self.store.save_settings(&self.settings);
    }

    /// Everything a request needs to run.
    pub fn context(&self) -> Result<brusso_run::Context, String> {
        let client = self.client.clone().ok_or_else(|| {
            let reason = self.client_error.clone().unwrap_or_default();
            format!("the HTTP client could not be created: {reason}")
        })?;
        let mut context = brusso_run::Context::new(client);
        context.root = self.root.clone();
        context.collection_name = self.collection_name.clone();
        context.env_name = self.env_name.clone();
        context.environment = self.environment.clone();
        let secrets: Vec<&str> = self
            .environment
            .iter()
            .flat_map(|e| &e.secrets)
            .filter(|s| s.enabled)
            .map(|s| s.name.as_str())
            .collect();
        // Inherited environments first, so that the chosen one wins.
        for environment in self.env_chain.iter().rev() {
            for (name, value) in self.secret_values(environment) {
                if secrets.contains(&name.as_str()) {
                    context.secrets.retain(|(n, _)| *n != name);
                    context.secrets.push((name, value));
                }
            }
        }
        (context.global, context.global_secrets) = self.global_values();
        context.external = self.external.clone();
        context.state = self.state.clone();
        context.scripts = self.settings.scripts;
        context.timeout_ms = self.settings.timeout_ms;
        Ok(context)
    }
}
