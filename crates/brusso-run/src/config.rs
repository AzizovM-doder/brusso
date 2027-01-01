//! The user's settings and the values of secret variables, kept outside the
//! collections.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const MAX_RECENT: usize = 8;
const MAX_HISTORY: usize = 200;

/// One request that was sent. Only what the file says is kept, not the values
/// its variables had, so that no secret ends up here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryEntry {
    /// Seconds since 1970.
    pub time: u64,
    pub method: String,
    /// As written, with its `{{variables}}`.
    pub url: String,
    /// `None` if there was no response.
    pub status: Option<u16>,
    pub millis: Option<u64>,
    pub collection: PathBuf,
    pub request: PathBuf,
}

/// Light, dark, or whatever the computer is set to, which is Bruno's start.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    /// Whether to draw dark, given what the computer asks for.
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            ThemeChoice::System => system_dark,
            ThemeChoice::Light => false,
            ThemeChoice::Dark => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: ThemeChoice,
    pub verify_tls: bool,
    /// 0 means no limit.
    pub timeout_ms: u64,
    /// Empty uses the system's proxy.
    pub proxy: String,
    pub cookies: bool,
    /// Run scripts, assertions and tests.
    pub scripts: bool,
    pub runner_delay_ms: u64,
    /// Response below the request instead of beside it.
    pub vertical: bool,
    pub sidebar_hidden: bool,
    /// The size of the interface in percent.
    pub zoom: u32,
    /// A PEM file of certificate authorities to trust besides the system's.
    pub ca_file: String,
    /// Collections opened before, newest first.
    pub recent: Vec<PathBuf>,
    /// The collections in the sidebar, in its order.
    pub open: Vec<PathBuf>,
    /// Workspaces whose global environments are used.
    pub workspaces: Vec<PathBuf>,
    /// Folders and collections that are unfolded in the sidebar.
    pub expanded: BTreeSet<PathBuf>,
    /// Whether what Bruno has open was already taken over.
    pub bruno_imported: bool,
    /// The environment last chosen in each collection.
    pub environments: BTreeMap<PathBuf, String>,
    /// The chosen global environment.
    pub global_environment: Option<String>,
    /// The file with the keys to the secret manager, per collection.
    pub secret_files: BTreeMap<PathBuf, PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemeChoice::System,
            verify_tls: true,
            timeout_ms: 0,
            proxy: String::new(),
            cookies: true,
            scripts: true,
            runner_delay_ms: 0,
            vertical: false,
            sidebar_hidden: false,
            zoom: 100,
            ca_file: String::new(),
            recent: Vec::new(),
            open: Vec::new(),
            workspaces: Vec::new(),
            expanded: BTreeSet::new(),
            bruno_imported: false,
            environments: BTreeMap::new(),
            global_environment: None,
            secret_files: BTreeMap::new(),
        }
    }
}

/// The smallest and largest zoom in percent.
pub const ZOOM: (u32, u32) = (80, 160);

impl Settings {
    /// `zoom` moved by `steps` of 10 percent; 0 steps goes back to 100.
    pub fn zoomed(&self, steps: i32) -> u32 {
        if steps == 0 {
            return 100;
        }
        self.zoom
            .saturating_add_signed(steps * 10)
            .clamp(ZOOM.0, ZOOM.1)
    }

    pub fn remember(&mut self, collection: &Path) {
        self.recent.retain(|p| p != collection);
        self.recent.insert(0, collection.to_path_buf());
        self.recent.truncate(MAX_RECENT);
    }
}

/// Variables that every collection sees. They are kept in Brusso's settings
/// folder, which only the user can read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlobalEnvironment {
    pub name: String,
    pub variables: Vec<GlobalVariable>,
    /// Set for one read from a workspace: the workspace and the name of the
    /// file, which is where changes go instead of Brusso's own settings.
    #[serde(skip)]
    pub file: Option<(PathBuf, String)>,
    /// Secret values of a workspace environment.
    #[serde(skip)]
    pub secrets: Vec<GlobalVariable>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlobalVariable {
    pub name: String,
    pub value: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

impl GlobalEnvironment {
    /// The enabled variables.
    pub fn values(&self) -> Vec<(String, String)> {
        self.variables
            .iter()
            .filter(|v| v.enabled && !v.name.is_empty())
            .map(|v| (v.name.clone(), v.value.clone()))
            .collect()
    }
}

/// Secret values by collection folder, then environment, then name.
pub type Secrets = BTreeMap<PathBuf, BTreeMap<String, BTreeMap<String, String>>>;

/// The folder Brusso keeps its files in.
#[derive(Debug, Clone)]
pub struct Store(pub Option<PathBuf>);

impl Store {
    /// `$BRUSSO_CONFIG`, else the platform's configuration folder.
    pub fn user() -> Self {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        Store(var("BRUSSO_CONFIG").or_else(|| {
            var("XDG_CONFIG_HOME")
                .or_else(|| var("APPDATA"))
                .or_else(|| var("HOME").map(|h| h.join(".config")))
                .map(|base| base.join("brusso"))
        }))
    }

    fn read<T: serde::de::DeserializeOwned + Default>(&self, name: &str) -> T {
        self.0
            .as_ref()
            .and_then(|folder| std::fs::read_to_string(folder.join(name)).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes through a temporary file that only the user can read.
    fn write(&self, name: &str, value: &impl Serialize) -> std::io::Result<()> {
        let Some(folder) = &self.0 else {
            return Ok(());
        };
        std::fs::create_dir_all(folder)?;
        let text = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
        let temporary = folder.join(format!(".{name}.{}.tmp", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&temporary)?;
        file.write_all(&text)?;
        std::fs::rename(temporary, folder.join(name))
    }

    pub fn settings(&self) -> Settings {
        self.read("config.json")
    }

    pub fn save_settings(&self, settings: &Settings) -> std::io::Result<()> {
        self.write("config.json", settings)
    }

    pub fn globals(&self) -> Vec<GlobalEnvironment> {
        self.read("globals.json")
    }

    pub fn save_globals(&self, globals: &[GlobalEnvironment]) -> std::io::Result<()> {
        self.write("globals.json", &globals)
    }

    pub fn secrets(&self) -> Secrets {
        self.read("secrets.json")
    }

    pub fn save_secrets(&self, secrets: &Secrets) -> std::io::Result<()> {
        self.write("secrets.json", secrets)
    }

    pub fn ai(&self) -> crate::ai::Settings {
        self.read("ai.json")
    }

    /// May hold an API key; like every file here, only the user can read it.
    pub fn save_ai(&self, settings: &crate::ai::Settings) -> std::io::Result<()> {
        self.write("ai.json", settings)
    }

    /// The requests sent before, newest first.
    pub fn history(&self) -> Vec<HistoryEntry> {
        self.read("history.json")
    }

    pub fn save_history(&self, history: &[HistoryEntry]) -> std::io::Result<()> {
        self.write("history.json", &history)
    }

    /// The cookies that have not expired, as the jar wrote them.
    pub fn cookies(&self) -> String {
        self.read::<serde_json::Value>("cookies.json").to_string()
    }

    pub fn save_cookies(&self, json: &str) -> std::io::Result<()> {
        let value: serde_json::Value = serde_json::from_str(json).map_err(std::io::Error::other)?;
        self.write("cookies.json", &value)
    }
}

/// Puts `entry` first and drops what no longer fits.
pub fn remember_sent(history: &mut Vec<HistoryEntry>, entry: HistoryEntry) {
    history.insert(0, entry);
    history.truncate(MAX_HISTORY);
}
