//! The two ways Bruno stores a collection: `.bru` files with `bruno.json`,
//! or OpenCollection YAML with `opencollection.yml`.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Bru,
    Yml,
}

impl Format {
    /// The format of the collection in `root`.
    pub fn of_collection(root: &Path) -> Self {
        // A workspace's global environments are YAML too.
        if root.join("opencollection.yml").is_file()
            || (root.join("workspace.yml").is_file() && !root.join("bruno.json").is_file())
        {
            Format::Yml
        } else {
            Format::Bru
        }
    }

    /// The format of the collection `path` is part of: the nearest folder
    /// above it that names one. A file with no collection goes by itself.
    pub fn containing(path: &Path) -> Self {
        for folder in path.ancestors().skip(1) {
            if folder.join("opencollection.yml").is_file() {
                return Format::Yml;
            }
            if folder.join("bruno.json").is_file() {
                return Format::Bru;
            }
        }
        Self::of_file(path)
    }

    /// The format of one file, by its extension.
    pub fn of_file(path: &Path) -> Self {
        if path.extension().is_some_and(|e| e == "yml") {
            Format::Yml
        } else {
            Format::Bru
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Bru => "bru",
            Format::Yml => "yml",
        }
    }

    /// Settings of the whole collection, in its root.
    pub fn collection_file(self) -> &'static str {
        match self {
            Format::Bru => "collection.bru",
            Format::Yml => "opencollection.yml",
        }
    }

    /// Settings of one folder.
    pub fn folder_file(self) -> &'static str {
        match self {
            Format::Bru => "folder.bru",
            Format::Yml => "folder.yml",
        }
    }
}
