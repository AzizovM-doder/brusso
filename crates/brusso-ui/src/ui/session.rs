//! What every view shares: the user's settings, the HTTP client, the open
//! collection and the chosen environment.

use std::path::PathBuf;

use brusso_bru::Environment;
use brusso_http::Client;
use brusso_run::config::{Secrets, Settings, Store};

pub struct Session {
    pub store: Store,
    pub settings: Settings,
    pub secrets: Secrets,
    pub client: Option<Client>,
    /// Why there is no client.
    pub client_error: Option<String>,
    pub state: brusso_run::State,
    pub root: Option<PathBuf>,
    pub collection_name: String,
    pub env_name: Option<String>,
    pub environment: Option<Environment>,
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
            root: None,
            collection_name: String::new(),
            env_name: None,
            environment: None,
        };
        session.rebuild_client();
        session
    }

    /// Applies the network settings. Cookies and tokens start over.
    pub fn rebuild_client(&mut self) {
        let settings = &self.settings;
        let mut builder = Client::builder()
            .verify_tls(settings.verify_tls)
            .cookies(settings.cookies);
        if !settings.proxy.trim().is_empty() {
            builder = builder.proxy(settings.proxy.trim());
        }
        match builder.build() {
            Ok(client) => {
                self.client = Some(client);
                self.client_error = None;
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
        if let Some(name) = &self.env_name {
            let secrets = self.environment.iter().flat_map(|e| &e.secrets);
            context.secrets = self
                .secret_values(name)
                .into_iter()
                .filter(|(n, _)| secrets.clone().any(|s| s.enabled && s.name == *n))
                .collect();
        }
        context.state = self.state.clone();
        context.scripts = self.settings.scripts;
        context.timeout_ms = self.settings.timeout_ms;
        Ok(context)
    }
}
