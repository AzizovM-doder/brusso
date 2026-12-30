//! Folding the collection and folder settings into a request.

use std::path::{Path, PathBuf};

use brusso_bru::{Block, Content, Document, Entry, Item, KeyValue, Node};

use crate::collection::read_document;
use crate::draft;
use crate::format::Format;

/// The collection settings followed by those of every folder down to the
/// request, outermost first.
#[derive(Debug, Clone, Default)]
pub struct Chain {
    pub collection: Option<Document>,
    pub folders: Vec<Document>,
    /// Files that exist but cannot be read.
    pub warnings: Vec<String>,
}

impl Chain {
    pub fn load(root: &Path, request: &Path) -> Self {
        let mut chain = Chain::default();
        let mut read = |path: PathBuf| {
            if !path.exists() {
                return None;
            }
            match read_document(&path) {
                Ok(document) => Some(document),
                Err(error) => {
                    chain.warnings.push(format!("{}: {error}", path.display()));
                    None
                }
            }
        };
        let format = Format::of_collection(root);
        let collection = read(root.join(format.collection_file()));
        let mut folders = Vec::new();
        if let Ok(relative) = request.strip_prefix(root) {
            let mut folder = root.to_path_buf();
            let parts: Vec<_> = relative.parent().into_iter().flatten().collect();
            for part in parts {
                folder.push(part);
                folders.extend(read(folder.join(format.folder_file())));
            }
        }
        chain.collection = collection;
        chain.folders = folders;
        chain
    }

    /// Outermost first.
    pub fn documents(&self) -> impl DoubleEndedIterator<Item = &Document> {
        self.collection.iter().chain(&self.folders)
    }

    /// The pairs of `block` across the chain and `request`; a later name
    /// replaces an earlier one.
    pub fn merged(&self, request: &Document, block: &str, ignore_case: bool) -> Vec<KeyValue> {
        let mut merged: Vec<KeyValue> = Vec::new();
        for document in self.documents().chain([request]) {
            for pair in document.key_values(block) {
                if !pair.enabled {
                    continue;
                }
                let same = |other: &KeyValue| {
                    if ignore_case {
                        other.name.eq_ignore_ascii_case(&pair.name)
                    } else {
                        other.name == pair.name
                    }
                };
                match merged.iter_mut().find(|other| same(other)) {
                    Some(other) => *other = pair,
                    None => merged.push(pair),
                }
            }
        }
        merged
    }

    /// Where an inheriting request gets its authentication: the innermost
    /// folder that names a mode, otherwise the collection.
    pub fn auth_source(&self) -> Option<(&Document, &str)> {
        let mode = |d: &Document| d.get("auth", "mode").map(str::to_string);
        let folder = self
            .folders
            .iter()
            .rev()
            .find(|d| mode(d).is_some_and(|m| !matches!(m.as_str(), "" | "none" | "inherit")));
        let document = folder.or(self.collection.as_ref())?;
        let mode = document.get("auth", "mode")?;
        (!matches!(mode, "" | "none" | "inherit")).then_some((document, mode))
    }

    /// The request as it is sent: headers of the chain added and `inherit`
    /// replaced by the real authentication.
    pub fn apply(&self, request: &Document) -> Document {
        let mut effective = request.clone();
        let headers = self.merged(request, "headers", true);
        if headers.len() != request.headers().iter().filter(|h| h.enabled).count()
            || self.documents().any(|d| !d.headers().is_empty())
        {
            let entries = headers
                .iter()
                .map(|h| Entry::new(&h.name, &h.value))
                .collect::<Vec<_>>();
            replace_dict(&mut effective, "headers", entries);
        }
        if request.auth_mode() == "inherit" {
            match self.auth_source() {
                Some((source, mode)) => {
                    let prefix = format!("auth:{mode}");
                    effective.nodes.retain(
                        |node| !matches!(&node.item, Item::Block(b) if b.name.starts_with(&prefix)),
                    );
                    for node in &source.nodes {
                        if matches!(&node.item, Item::Block(b) if b.name.starts_with(&prefix)) {
                            effective.nodes.push(node.clone());
                        }
                    }
                    draft::set_auth_mode(&mut effective, mode);
                }
                None => draft::set_auth_mode(&mut effective, "none"),
            }
        }
        effective
    }
}

fn replace_dict(document: &mut Document, name: &str, entries: Vec<Entry>) {
    document
        .nodes
        .retain(|node| !matches!(&node.item, Item::Block(b) if b.name == name));
    if !entries.is_empty() {
        document.nodes.push(Node {
            blank_lines_before: 1,
            item: Item::Block(Block {
                name: name.to_string(),
                content: Content::Dict(entries),
            }),
        });
    }
}
