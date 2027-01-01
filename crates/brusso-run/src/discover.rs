//! Finds collections and workspaces the way Bruno does: a collection is a
//! folder with `bruno.json` or `opencollection.yml`, a workspace one with
//! `workspace.yml`, and Bruno's own `preferences.json` says what it has open.

use std::path::{Path, PathBuf};

use serde_yaml_ng::Value;

/// How far below a chosen folder collections are looked for.
const SCAN_DEPTH: usize = 6;
/// Stops a search through a very large folder, such as a home folder.
const MAX_SCANNED: usize = 5000;

pub fn is_collection(folder: &Path) -> bool {
    folder.join("bruno.json").is_file() || folder.join("opencollection.yml").is_file()
}

pub fn is_workspace(folder: &Path) -> bool {
    folder.join("workspace.yml").is_file()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub root: PathBuf,
    pub name: String,
    /// The members that are on disk, in the order `workspace.yml` has them.
    pub collections: Vec<PathBuf>,
}

/// Reads `workspace.yml`.
pub fn workspace(root: &Path) -> Option<Workspace> {
    let text = std::fs::read_to_string(root.join("workspace.yml")).ok()?;
    let yaml: Value = serde_yaml_ng::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let root = root.canonicalize().ok()?;
    let name = yaml
        .get("info")
        .and_then(|i| i.get("name"))
        .or_else(|| yaml.get("name"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            root.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
    let collections = yaml
        .get("collections")
        .and_then(Value::as_sequence)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("path").and_then(Value::as_str))
        .filter_map(|path| root.join(path).canonicalize().ok())
        .filter(|path| is_collection(path))
        .collect();
    Some(Workspace {
        root,
        name,
        collections,
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub collections: Vec<PathBuf>,
    pub workspaces: Vec<PathBuf>,
}

impl Found {
    fn add(&mut self, collection: PathBuf) {
        if !self.collections.contains(&collection) {
            self.collections.push(collection);
        }
    }

    fn add_workspace(&mut self, root: &Path) {
        let Some(found) = workspace(root) else { return };
        if !self.workspaces.contains(&found.root) {
            self.workspaces.push(found.root);
        }
        for collection in found.collections {
            self.add(collection);
        }
    }
}

/// What choosing `folder` opens: the collection it is, the members of the
/// workspace it is, the collections inside it, or else the collection it is
/// part of. Nothing found leaves the result empty.
pub fn find(folder: &Path) -> Found {
    let mut found = Found::default();
    let Ok(folder) = folder.canonicalize() else {
        return found;
    };
    if is_workspace(&folder) {
        found.add_workspace(&folder);
    }
    if is_collection(&folder) {
        found.add(folder);
        return found;
    }
    if !found.workspaces.is_empty() {
        return found;
    }
    let mut scanned = 0;
    let mut level = vec![folder.clone()];
    for _ in 0..SCAN_DEPTH {
        let mut next = Vec::new();
        for parent in level {
            let Ok(entries) = std::fs::read_dir(&parent) else {
                continue;
            };
            let mut children: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                // Links are not followed here: a search must stay small.
                .filter(|e| e.file_type().is_ok_and(|kind| kind.is_dir()))
                .filter(|e| {
                    let name = e.file_name();
                    let name = name.to_string_lossy();
                    !name.starts_with('.') && name != "node_modules" && name != "target"
                })
                .map(|e| e.path())
                .collect();
            children.sort();
            for child in children {
                scanned += 1;
                if scanned > MAX_SCANNED {
                    return found;
                }
                if is_workspace(&child) {
                    found.add_workspace(&child);
                }
                if is_collection(&child) {
                    found.add(child);
                } else {
                    next.push(child);
                }
            }
        }
        level = next;
    }
    if found.collections.is_empty() {
        if let Some(outer) = folder.ancestors().skip(1).find(|f| is_collection(f)) {
            found.add(outer.to_path_buf());
        }
    }
    found
}

/// The workspace whose global environments `collection` sees: a known one
/// that lists it, else one it is inside, else `fallback`.
pub fn workspace_of(
    collection: &Path,
    known: &[PathBuf],
    fallback: Option<&Path>,
) -> Option<PathBuf> {
    known
        .iter()
        .find(|root| workspace(root).is_some_and(|w| w.collections.iter().any(|c| c == collection)))
        .cloned()
        .or_else(|| {
            collection
                .ancestors()
                .skip(1)
                .find(|f| is_workspace(f))
                .map(Path::to_path_buf)
        })
        .or_else(|| fallback.filter(|f| is_workspace(f)).map(Path::to_path_buf))
}

/// What the Bruno application has open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bruno {
    pub found: Found,
    pub default_workspace: Option<PathBuf>,
}

/// The folders Bruno may keep its data in, by how it was installed.
pub fn bruno_folders() -> Vec<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let mut folders = Vec::new();
    if cfg!(target_os = "macos") {
        folders.extend(var("HOME").map(|h| h.join("Library/Application Support/bruno")));
    } else if cfg!(windows) {
        folders.extend(var("APPDATA").map(|a| a.join("bruno")));
    } else {
        folders.extend(
            var("XDG_CONFIG_HOME")
                .or_else(|| var("HOME").map(|h| h.join(".config")))
                .map(|c| c.join("bruno")),
        );
        if let Some(home) = var("HOME") {
            folders.push(home.join(".var/app/com.usebruno.Bruno/config/bruno"));
            folders.push(home.join("snap/bruno/current/.config/bruno"));
        }
    }
    folders
}

/// Reads what Bruno has open from the data folders that exist. Nothing is
/// written there.
pub fn bruno(folders: &[PathBuf]) -> Bruno {
    let mut result = Bruno::default();
    for data in folders {
        let preferences: serde_json::Value = std::fs::read_to_string(data.join("preferences.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let paths = |pointer: &str| -> Vec<PathBuf> {
            preferences
                .pointer(pointer)
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
                .map(PathBuf::from)
                .collect()
        };
        let default = preferences
            .pointer("/general/defaultWorkspacePath")
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
            .filter(|p| is_workspace(p))
            .or_else(|| {
                // The newest numbered folder is the one in use.
                (0..20)
                    .rev()
                    .map(|i| match i {
                        0 => data.join("default-workspace"),
                        i => data.join(format!("default-workspace-{i}")),
                    })
                    .find(|p| is_workspace(p))
            });
        if let Some(default) = &default {
            result.found.add_workspace(default);
            result
                .default_workspace
                .get_or_insert_with(|| default.clone());
        }
        for workspace in paths("/workspaces/lastOpenedWorkspaces") {
            result.found.add_workspace(&workspace);
        }
        for collection in paths("/lastOpenedCollections") {
            if let Ok(collection) = collection.canonicalize() {
                if is_collection(&collection) {
                    result.found.add(collection);
                }
            }
        }
    }
    result
}
