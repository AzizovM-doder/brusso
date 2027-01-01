//! A Bruno collection folder as the sidebar shows it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use brusso_bru::Environment;

use crate::format::Format;
use crate::yml;

/// Folders nested deeper than this are not read.
const MAX_DEPTH: usize = 32;
/// Larger files are listed with an error instead of being parsed.
const MAX_FILE_SIZE: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Collection {
    pub root: PathBuf,
    /// `name` in `bruno.json` or `opencollection.yml`, otherwise the folder
    /// name.
    pub name: String,
    pub format: Format,
    pub items: Vec<Item>,
    /// `environments/*.bru` or `*.yml`, by name.
    pub environments: Vec<EnvironmentFile>,
}

/// What `bruno.json` or `opencollection.yml` says about how requests run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manifest {
    pub name: Option<String>,
    /// `scripts.flow` is `sequential` instead of the default `sandwich`.
    pub sequential_scripts: bool,
    /// The environment to select when the collection is first opened.
    pub default_environment: Option<String>,
}

/// Reads `bruno.json` or `opencollection.yml`; a missing or broken file gives
/// the defaults.
pub fn manifest(root: &Path) -> Manifest {
    if Format::of_collection(root) == Format::Yml {
        let text = std::fs::read_to_string(root.join("opencollection.yml")).unwrap_or_default();
        let mut manifest = yml::manifest(&text);
        manifest.name = manifest
            .name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty());
        return manifest;
    }
    let Ok(text) = std::fs::read_to_string(root.join("bruno.json")) else {
        return Manifest::default();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Manifest::default();
    };
    Manifest {
        name: json
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string),
        sequential_scripts: json.pointer("/scripts/flow").and_then(|v| v.as_str())
            == Some("sequential"),
        default_environment: json
            .pointer("/presets/defaultEnvironment")
            .and_then(|v| v.as_str())
            .map(str::to_string),
    }
}

/// The `KEY=value` lines of the collection's `.env`, which requests read as
/// `{{process.env.KEY}}`.
pub fn dotenv(root: &Path) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(root.join(".env")).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.starts_with('#') {
                return None;
            }
            let (key, value) = line
                .strip_prefix("export ")
                .unwrap_or(line)
                .split_once('=')?;
            let value = value.trim();
            let unquoted = ['"', '\'']
                .iter()
                .find_map(|q| value.strip_prefix(*q)?.strip_suffix(*q));
            Some((
                key.trim().to_string(),
                unquoted.unwrap_or(value).to_string(),
            ))
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct EnvironmentFile {
    pub name: String,
    pub environment: Environment,
    /// Its secrets that a secret manager holds.
    pub external: Option<crate::secrets::External>,
    /// The environment this one inherits from.
    pub extends: Option<String>,
}

/// An environment with what it inherits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resolved {
    pub environment: Environment,
    /// The environment itself, then those it extends.
    pub chain: Vec<String>,
}

/// `name` over the environments it extends: its own variables win. A loop or
/// a missing parent ends the chain.
pub fn resolve_environment(environments: &[EnvironmentFile], name: &str) -> Option<Resolved> {
    let mut chain: Vec<&EnvironmentFile> = Vec::new();
    let mut next = Some(name);
    while let Some(name) = next {
        if chain.iter().any(|e| e.name == name) {
            break;
        }
        let Some(found) = environments.iter().find(|e| e.name == name) else {
            break;
        };
        chain.push(found);
        next = found.extends.as_deref();
    }
    if chain.is_empty() {
        return None;
    }
    let mut resolved = Environment::default();
    // Furthest parent first, so that a child replaces it.
    for file in chain.iter().rev() {
        let own = &file.environment;
        for variable in own
            .variables
            .iter()
            .chain(&own.secrets)
            .filter(|v| v.enabled)
        {
            resolved.variables.retain(|v| v.name != variable.name);
            resolved.secrets.retain(|v| v.name != variable.name);
        }
        resolved
            .variables
            .extend(own.variables.iter().filter(|v| v.enabled).cloned());
        resolved
            .secrets
            .extend(own.secrets.iter().filter(|v| v.enabled).cloned());
    }
    Some(Resolved {
        environment: resolved,
        chain: chain.iter().map(|e| e.name.clone()).collect(),
    })
}

#[derive(Debug, Clone)]
pub enum Item {
    Folder(Folder),
    Request(RequestEntry),
}

#[derive(Debug, Clone)]
pub struct Folder {
    pub name: String,
    pub path: PathBuf,
    /// `meta.seq` of `folder.bru` or `folder.yml`.
    pub seq: Option<u32>,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone)]
pub struct RequestEntry {
    /// `meta.name`, otherwise the file name.
    pub name: String,
    pub path: PathBuf,
    /// Upper-cased; `None` if the file is not an HTTP request.
    pub method: Option<String>,
    /// `WS` for a request that is not HTTP.
    pub protocol: Option<String>,
    pub seq: Option<u32>,
    /// Why the file could not be read.
    pub error: Option<String>,
}

/// One visible line of the sidebar tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub depth: usize,
    pub name: String,
    pub path: PathBuf,
    pub kind: RowKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowKind {
    Folder {
        open: bool,
    },
    Request {
        method: Option<String>,
        broken: bool,
    },
}

impl Collection {
    pub fn open(root: &Path) -> std::io::Result<Self> {
        let root = root.canonicalize()?;
        let format = Format::of_collection(&root);
        let items = read_folder(&root, 0, format)?;
        let name = manifest(&root).name.unwrap_or_else(|| file_name(&root));
        let environments = read_environments(&root.join("environments"), format);
        Ok(Collection {
            root,
            name,
            format,
            items,
            environments,
        })
    }

    /// The tree flattened in display order, skipping `collapsed` folders.
    pub fn rows(&self, collapsed: &HashSet<PathBuf>) -> Vec<Row> {
        let mut rows = Vec::new();
        push_rows(&self.items, 0, collapsed, &mut rows);
        rows
    }
}

fn push_rows(items: &[Item], depth: usize, collapsed: &HashSet<PathBuf>, rows: &mut Vec<Row>) {
    for item in items {
        match item {
            Item::Folder(folder) => {
                let open = !collapsed.contains(&folder.path);
                rows.push(Row {
                    depth,
                    name: folder.name.clone(),
                    path: folder.path.clone(),
                    kind: RowKind::Folder { open },
                });
                if open {
                    push_rows(&folder.items, depth + 1, collapsed, rows);
                }
            }
            Item::Request(request) => rows.push(Row {
                depth,
                name: request.name.clone(),
                path: request.path.clone(),
                kind: RowKind::Request {
                    method: request.method.clone().or_else(|| request.protocol.clone()),
                    broken: request.error.is_some(),
                },
            }),
        }
    }
}

/// Folders first, then requests; each by `seq`, then by name.
fn read_folder(path: &Path, depth: usize, format: Format) -> std::io::Result<Vec<Item>> {
    let mut folders = Vec::new();
    let mut requests = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let Ok(entry) = entry else { continue };
        // `file_type` does not follow symlinks, so links cannot form a loop.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        let name = file_name(&path);
        if kind.is_dir() {
            let skipped = name.starts_with('.')
                || name == "node_modules"
                || (depth == 0 && name == "environments");
            if !skipped && depth < MAX_DEPTH {
                folders.push(read_subfolder(path, name, depth + 1, format));
            }
        } else if kind.is_file()
            && path.extension().is_some_and(|e| e == format.extension())
            && name != format.folder_file()
            && !(name == format.collection_file() && depth == 0)
        {
            if format == Format::Yml && !is_request_file(&path) {
                continue;
            }
            requests.push(read_request(path));
        }
    }
    folders.sort_by_cached_key(|f| (f.seq.unwrap_or(u32::MAX), f.name.to_lowercase()));
    requests.sort_by_cached_key(|r| (r.seq.unwrap_or(u32::MAX), r.name.to_lowercase()));
    Ok(folders
        .into_iter()
        .map(Item::Folder)
        .chain(requests.into_iter().map(Item::Request))
        .collect())
}

/// A collection may hold YAML that is not a request, such as a CI file. A
/// file that cannot be read is listed, so that its error shows.
fn is_request_file(path: &Path) -> bool {
    match read_document(path) {
        Ok(doc) => doc.block("meta").is_some(),
        Err(_) => true,
    }
}

fn read_subfolder(path: PathBuf, file_name: String, depth: usize, format: Format) -> Folder {
    let settings = read_document(&path.join(format.folder_file())).ok();
    let meta = |key: &str| settings.as_ref().and_then(|d| d.get("meta", key));
    Folder {
        name: meta("name").map(str::to_string).unwrap_or(file_name),
        seq: meta("seq").and_then(|s| s.parse().ok()),
        // An unreadable folder stays visible, but empty.
        items: read_folder(&path, depth, format).unwrap_or_default(),
        path,
    }
}

fn read_request(path: PathBuf) -> RequestEntry {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    match read_document(&path) {
        Ok(doc) => RequestEntry {
            name: doc.name().map(str::to_string).unwrap_or(stem),
            method: doc.method(),
            protocol: if doc.get("meta", "type") == Some("app") {
                Some("APP".to_string())
            } else {
                crate::protocols::block(&doc)
                    .map(|block| if block == "ws" { "WS" } else { "gRPC" }.to_string())
            },
            seq: doc.get("meta", "seq").and_then(|s| s.parse().ok()),
            error: None,
            path,
        },
        Err(error) => RequestEntry {
            name: stem,
            method: None,
            protocol: None,
            seq: None,
            error: Some(error),
            path,
        },
    }
}

/// Reads and parses one `.bru` or `.yml` file; the error is ready to show.
pub fn read_document(path: &Path) -> Result<brusso_bru::Document, String> {
    read_source(path).map(|(_, document)| document)
}

/// [`read_document`], also returning the text of the file, which saving needs.
pub fn read_source(path: &Path) -> Result<(String, brusso_bru::Document), String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a regular file".to_string());
    }
    if meta.len() > MAX_FILE_SIZE {
        return Err("the file is larger than 5 MB".to_string());
    }
    let source = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let document = parse(path, &source)?;
    Ok((source, document))
}

/// Parses the text of `path` by its format.
pub(crate) fn parse(path: &Path, source: &str) -> Result<brusso_bru::Document, String> {
    match Format::of_file(path) {
        Format::Bru => brusso_bru::parse(source).map_err(|e| e.to_string()),
        Format::Yml => yml::read(source),
    }
}

fn read_environments(path: &Path, format: Format) -> Vec<EnvironmentFile> {
    let Ok(entries) = std::fs::read_dir(path) else {
        return Vec::new();
    };
    let mut environments: Vec<EnvironmentFile> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == format.extension()))
        .filter_map(|path| {
            let document = read_document(&path).ok()?;
            let extends = document.nodes.iter().find_map(|node| match &node.item {
                brusso_bru::Item::Directive { key, value } if key == "extends" => {
                    Some(value.trim().to_string()).filter(|v| !v.is_empty())
                }
                _ => None,
            });
            Some(EnvironmentFile {
                name: path.file_stem()?.to_string_lossy().into_owned(),
                environment: Environment::from(&document),
                external: crate::secrets::External::of(&document),
                extends,
            })
        })
        .collect();
    environments.sort_by_cached_key(|e| e.name.to_lowercase());
    environments
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}
