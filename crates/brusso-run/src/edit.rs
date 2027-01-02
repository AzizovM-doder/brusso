//! Creating, renaming and deleting the files of a collection.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use brusso_bru::{Block, Content, Document, Entry, Item, KeyValue, ListItem, Node};
use brusso_bru::{MultipartField, PartValue};

use crate::collection::{self, read_source};
use crate::curl::{Body, Curl};
use crate::draft::{self, MultipartRow};
use crate::format::Format;
use crate::save;
use crate::yml;

/// A file or folder name made from what the user typed.
pub fn file_name(name: &str) -> io::Result<String> {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .take(120)
        .collect();
    let cleaned = cleaned.trim_matches(['.', ' ']).to_string();
    if cleaned.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the name is empty",
        ));
    }
    Ok(cleaned)
}

/// Writes a file that must not exist yet.
fn create(path: &Path, text: &str) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(text.as_bytes())
}

fn dict(name: &str, pairs: &[(&str, &str)]) -> Node {
    Node {
        blank_lines_before: 0,
        item: Item::Block(Block {
            name: name.to_string(),
            content: Content::Dict(pairs.iter().map(|(n, v)| Entry::new(*n, *v)).collect()),
        }),
    }
}

fn render(mut nodes: Vec<Node>) -> io::Result<String> {
    for node in nodes.iter_mut().skip(1) {
        node.blank_lines_before = 1;
    }
    Document { nodes, crlf: false }
        .to_bru()
        .map_err(io::Error::other)
}

/// One past the highest `seq` of the requests in `folder`.
fn next_seq(folder: &Path, format: Format) -> u32 {
    let highest = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?.to_string();
            let settings = name == format.folder_file() || name == format.collection_file();
            let path = if path.is_dir() {
                path.join(format.folder_file())
            } else if settings || path.extension().is_none_or(|e| e != format.extension()) {
                return None;
            } else {
                path
            };
            let (_, document) = read_source(&path).ok()?;
            document.get("meta", "seq")?.parse::<u32>().ok()
        })
        .max();
    highest.map_or(1, |n| n.saturating_add(1))
}

/// The format of the collection `folder` is in.
fn format_in(folder: &Path) -> Format {
    Format::containing(&folder.join("new"))
}

/// The file of a request called `name` in `folder`.
fn request_file(folder: &Path, name: &str, format: Format) -> io::Result<PathBuf> {
    let file = format!("{}.{}", file_name(name)?, format.extension());
    if file == format.folder_file() || file == format.collection_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "this name is reserved",
        ));
    }
    Ok(folder.join(file))
}

/// Creates an empty request and returns its file.
pub fn new_request(folder: &Path, name: &str) -> io::Result<PathBuf> {
    let format = format_in(folder);
    let file = request_file(folder, name, format)?;
    let seq = next_seq(folder, format);
    let text = match format {
        Format::Bru => render(vec![
            dict(
                "meta",
                &[
                    ("name", name.trim()),
                    ("type", "http"),
                    ("seq", &seq.to_string()),
                ],
            ),
            dict("get", &[("url", ""), ("body", "none"), ("auth", "inherit")]),
        ])?,
        Format::Yml => yml::new_request(name.trim(), seq).map_err(io::Error::other)?,
    };
    create(&file, &text)?;
    Ok(file)
}

/// Creates an App over the collection and returns its file.
pub fn new_app(folder: &Path, name: &str) -> io::Result<PathBuf> {
    let format = format_in(folder);
    let file = request_file(folder, name, format)?;
    let seq = next_seq(folder, format).to_string();
    let text = match format {
        Format::Bru => render(vec![dict(
            "meta",
            &[("name", name.trim()), ("type", "app"), ("seq", &seq)],
        )])?,
        Format::Yml => yml::new_app(name.trim(), &seq).map_err(io::Error::other)?,
    };
    create(&file, &text)?;
    if let Err(error) = crate::apps::write(&file, crate::apps::TEMPLATE_COLLECTION, false) {
        let _ = fs::remove_file(&file);
        return Err(io::Error::other(error));
    }
    Ok(file)
}

/// Creates a WebSocket request to `url` and returns its file.
pub fn new_socket_request(folder: &Path, name: &str, url: &str) -> io::Result<PathBuf> {
    let format = format_in(folder);
    let file = request_file(folder, name, format)?;
    let seq = next_seq(folder, format).to_string();
    let text = match format {
        Format::Bru => render(vec![
            dict(
                "meta",
                &[("name", name.trim()), ("type", "ws"), ("seq", &seq)],
            ),
            dict("ws", &[("url", url), ("body", "ws"), ("auth", "inherit")]),
            dict(
                "body:ws",
                &[("name", "message 1"), ("type", "json"), ("content", "{}")],
            ),
        ])?,
        Format::Yml => yml::new_socket(name.trim(), &seq, url).map_err(io::Error::other)?,
    };
    create(&file, &text)?;
    Ok(file)
}

/// Creates a gRPC request to `url` and returns its file.
pub fn new_grpc_request(folder: &Path, name: &str, url: &str) -> io::Result<PathBuf> {
    let format = format_in(folder);
    let file = request_file(folder, name, format)?;
    let seq = next_seq(folder, format).to_string();
    let text = match format {
        Format::Bru => render(vec![
            dict(
                "meta",
                &[("name", name.trim()), ("type", "grpc"), ("seq", &seq)],
            ),
            dict(
                "grpc",
                &[("url", url), ("body", "grpc"), ("auth", "inherit")],
            ),
            dict("body:grpc", &[("name", "message 1"), ("content", "{}")]),
        ])?,
        Format::Yml => yml::new_grpc(name.trim(), &seq, url).map_err(io::Error::other)?,
    };
    create(&file, &text)?;
    Ok(file)
}

/// Creates a request that sends what `spec` describes and returns its file.
pub fn new_request_from(
    folder: &Path,
    name: &str,
    spec: &Curl,
    graphql: bool,
) -> io::Result<PathBuf> {
    let file = new_request(folder, name)?;
    let written = fill(&file, spec, graphql);
    if let Err(error) = written {
        // A half-made request is worse than none.
        let _ = fs::remove_file(&file);
        return Err(error);
    }
    Ok(file)
}

fn fill(file: &Path, spec: &Curl, graphql: bool) -> io::Result<()> {
    let (source, mut doc) = read_source(file).map_err(io::Error::other)?;
    if graphql {
        draft::set_field(&mut doc, "meta", "type", "graphql");
    }
    if !spec.method.is_empty() {
        draft::set_method(&mut doc, &spec.method);
    }
    draft::set_url(&mut doc, &spec.url);

    let headers: Vec<KeyValue> = spec
        .headers
        .iter()
        .map(|(name, value)| KeyValue {
            name: name.clone(),
            value: value.clone(),
            enabled: true,
            description: String::new(),
        })
        .collect();
    if !headers.is_empty() {
        draft::set_rows(&mut doc, "headers", &headers);
    }

    match &spec.body {
        Body::None if graphql => draft::set_body_mode(&mut doc, "graphql"),
        Body::None => {}
        Body::Json(text) | Body::Xml(text) | Body::Text(text) => {
            let mode = match spec.body {
                Body::Json(_) => "json",
                Body::Xml(_) => "xml",
                _ => "text",
            };
            draft::set_body_mode(&mut doc, mode);
            draft::set_body(&mut doc, mode, text);
        }
        Body::Form(rows) => {
            draft::set_body_mode(&mut doc, "formUrlEncoded");
            draft::set_rows(&mut doc, "body:form-urlencoded", rows);
        }
        Body::Multipart(parts) => {
            let rows: Vec<MultipartRow> = parts
                .iter()
                .map(|part| MultipartRow {
                    original: None,
                    field: MultipartField {
                        name: part.name.clone(),
                        value: if part.file {
                            PartValue::Files(vec![part.value.clone()])
                        } else {
                            PartValue::Text(part.value.clone())
                        },
                        content_type: part.content_type.clone(),
                        enabled: true,
                    },
                })
                .collect();
            draft::set_body_mode(&mut doc, "multipartForm");
            draft::set_multipart(&mut doc, &rows);
        }
        Body::File(path) => {
            let kind = spec
                .headers
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case("content-type"))
                .map(|(_, v)| v.as_str())
                .unwrap_or_default();
            draft::set_body_mode(&mut doc, "file");
            draft::set_body_file(&mut doc, path, kind);
        }
    }

    if let Some((user, password)) = &spec.basic {
        draft::set_auth_mode(&mut doc, "basic");
        draft::set_field(&mut doc, "auth:basic", "username", user);
        draft::set_field(&mut doc, "auth:basic", "password", password);
    }

    save::save(file, &doc, &source, false).map_err(io::Error::other)?;
    Ok(())
}

pub fn new_folder(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let format = format_in(parent);
    let folder = parent.join(file_name(name)?);
    let seq = next_seq(parent, format);
    let text = match format {
        Format::Bru => render(vec![dict(
            "meta",
            &[("name", name.trim()), ("seq", &seq.to_string())],
        )])?,
        Format::Yml => yml::new_folder(name.trim(), Some(seq)).map_err(io::Error::other)?,
    };
    fs::create_dir(&folder)?;
    create(&folder.join(format.folder_file()), &text)?;
    Ok(folder)
}

/// Makes `parent/name` a new collection. New collections use OpenCollection
/// YAML, as Bruno's do.
pub fn new_collection(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let folder = parent.join(file_name(name)?);
    let text = yml::new_collection(name.trim()).map_err(io::Error::other)?;
    fs::create_dir(&folder)?;
    create(&folder.join("opencollection.yml"), &text)?;
    Ok(folder)
}

/// The settings file of the collection or of a folder, created empty if
/// missing.
pub fn settings_file(folder: &Path, root: bool) -> io::Result<PathBuf> {
    let format = if root {
        Format::of_collection(folder)
    } else {
        format_in(folder)
    };
    let file = folder.join(if root {
        format.collection_file()
    } else {
        format.folder_file()
    });
    if !file.exists() {
        let name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let text = match (format, root) {
            (Format::Bru, true) => render(vec![dict("auth", &[("mode", "none")])])?,
            (Format::Bru, false) => render(vec![dict("meta", &[("name", &name)])])?,
            (Format::Yml, true) => yml::new_collection(&name).map_err(io::Error::other)?,
            (Format::Yml, false) => yml::new_folder(&name, None).map_err(io::Error::other)?,
        };
        create(&file, &text)?;
    }
    Ok(file)
}

fn set_name(file: &Path, name: &str) -> io::Result<()> {
    let (source, mut document) = read_source(file).map_err(io::Error::other)?;
    draft::set_field(&mut document, "meta", "name", name);
    save::save(file, &document, &source, false).map_err(io::Error::other)?;
    Ok(())
}

/// Renames a request or a folder, both on disk and in `meta.name`.
pub fn rename(path: &Path, name: &str) -> io::Result<PathBuf> {
    let clean = file_name(name)?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("nothing to rename"))?;
    let is_folder = path.is_dir();
    let target = if is_folder {
        parent.join(&clean)
    } else {
        request_file(parent, name, Format::of_file(path))?
    };
    if target != path && target.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "something else already has this name",
        ));
    }
    if is_folder {
        let file = settings_file(path, false)?;
        set_name(&file, name.trim())?;
    } else {
        set_name(path, name.trim())?;
    }
    fs::rename(path, &target)?;
    Ok(target)
}

/// Copies a request next to itself.
pub fn duplicate(file: &Path) -> io::Result<PathBuf> {
    let parent = file
        .parent()
        .ok_or_else(|| io::Error::other("nothing to copy"))?;
    copy_request(file, parent)
}

/// Copies a request, or a folder with everything in it, into `folder`. The copy
/// keeps its name unless something there has it, and goes to the end.
pub fn copy_into(source: &Path, folder: &Path) -> io::Result<PathBuf> {
    if !source.is_dir() {
        return copy_request(source, folder);
    }
    if folder.canonicalize()?.starts_with(source.canonicalize()?) {
        return Err(io::Error::other("a folder cannot hold a copy of itself"));
    }
    let stem = source
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or_else(|| io::Error::other("nothing to copy"))?;
    let (suffix, target) = free_name(folder, &stem, "")?;
    copy_tree(source, &target)?;
    if !suffix.is_empty() {
        let file = settings_file(&target, false)?;
        let name = read_source(&file)
            .ok()
            .and_then(|(_, document)| document.name().map(str::to_string))
            .unwrap_or(stem);
        set_name(&file, &format!("{name}{suffix}"))?;
    }
    Ok(target)
}

/// `stem`, or `stem copy`, `stem copy 2` and so on, whichever is free.
fn free_name(folder: &Path, stem: &str, extension: &str) -> io::Result<(String, PathBuf)> {
    (0..1000)
        .map(|n| {
            let suffix = match n {
                0 => String::new(),
                1 => " copy".to_string(),
                n => format!(" copy {n}"),
            };
            let target = folder.join(format!("{stem}{suffix}{extension}"));
            (suffix, target)
        })
        .find(|(_, target)| !target.exists())
        .ok_or_else(|| io::Error::other("too many copies"))
}

/// Copies a directory. Links are left out, so that nothing outside it is read.
fn copy_tree(source: &Path, target: &Path) -> io::Result<()> {
    fs::create_dir(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let to = target.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &to)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

fn copy_request(file: &Path, folder: &Path) -> io::Result<PathBuf> {
    let (source, mut document) = read_source(file).map_err(io::Error::other)?;
    let format = Format::of_file(file);
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = document.name().unwrap_or(&stem).to_string();
    let extension = format!(".{}", format.extension());
    let (suffix, target) = free_name(folder, &stem, &extension)?;
    draft::set_field(&mut document, "meta", "name", &format!("{name}{suffix}"));
    draft::set_field(
        &mut document,
        "meta",
        "seq",
        &next_seq(folder, format).to_string(),
    );
    let text = save::render(file, &document, &source).map_err(io::Error::other)?;
    create(&target, &text)?;
    Ok(target)
}

/// Removes a request, or a folder with everything in it. `root` guards against
/// removing anything outside the collection, or the collection itself.
pub fn delete(root: &Path, path: &Path) -> io::Result<()> {
    let inside = path.canonicalize()?;
    if inside == root.canonicalize()? || !inside.starts_with(root.canonicalize()?) {
        return Err(io::Error::other("not inside the collection"));
    }
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Where a dragged item is let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drop<'a> {
    /// At the end of a folder, or of the collection.
    Into(&'a Path),
    /// Before or after a request or a folder.
    Before(&'a Path),
    After(&'a Path),
}

/// Moves a request or a folder to where it was dropped and numbers its new
/// neighbours (`seq`) to match, as Bruno does. Returns where it is now.
/// `root` is the collection, which holds both ends.
pub fn move_item(root: &Path, source: &Path, drop: Drop<'_>) -> io::Result<PathBuf> {
    let (folder, anchor) = match drop {
        Drop::Into(folder) => (folder.to_path_buf(), None),
        Drop::Before(other) | Drop::After(other) => {
            if other == source {
                return Ok(source.to_path_buf());
            }
            let parent = other
                .parent()
                .ok_or_else(|| io::Error::other("nowhere to move to"))?;
            (parent.to_path_buf(), Some(other))
        }
    };
    let top = root.canonicalize()?;
    let from = source.canonicalize()?;
    let to = folder.canonicalize()?;
    if from == top || !from.starts_with(&top) || !to.starts_with(&top) {
        return Err(io::Error::other("not inside the collection"));
    }
    let is_folder = source.is_dir();
    if is_folder && to.starts_with(&from) {
        return Err(io::Error::other("a folder cannot go inside itself"));
    }
    let name = source
        .file_name()
        .ok_or_else(|| io::Error::other("nothing to move"))?;
    let target = folder.join(name);
    let moves = from.parent() != Some(to.as_path());
    if moves && target.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the folder already has something with this name",
        ));
    }
    if moves {
        fs::rename(source, &target)?;
    }

    // The neighbours of the same kind, in the order they are shown.
    let collection = collection::Collection::open(root)?;
    let mut order: Vec<PathBuf> = children(&collection.items, root, &folder)
        .into_iter()
        .filter(|(_, folder)| *folder == is_folder)
        .map(|(path, _)| path)
        .filter(|path| path.file_name() != Some(name))
        .collect();
    let at = anchor
        .and_then(|anchor| {
            order
                .iter()
                .position(|path| path.file_name() == anchor.file_name())
        })
        .map(|at| match drop {
            Drop::After(_) => at + 1,
            _ => at,
        })
        .unwrap_or(match drop {
            // A request dropped beside a folder comes first among requests;
            // a folder dropped beside a request comes last among folders.
            Drop::Before(other) | Drop::After(other) if other.is_dir() && !is_folder => 0,
            _ => order.len(),
        });
    order.insert(at, target.clone());
    for (number, path) in order.iter().enumerate() {
        set_seq(path, is_folder, number + 1)?;
    }
    Ok(target)
}

/// What `folder` holds, as paths with whether each is a folder.
fn children(items: &[collection::Item], at: &Path, folder: &Path) -> Vec<(PathBuf, bool)> {
    if at == folder {
        return items
            .iter()
            .map(|item| match item {
                collection::Item::Folder(f) => (f.path.clone(), true),
                collection::Item::Request(r) => (r.path.clone(), false),
            })
            .collect();
    }
    items
        .iter()
        .filter_map(|item| match item {
            collection::Item::Folder(f) if folder.starts_with(&f.path) => {
                Some(children(&f.items, &f.path, folder))
            }
            _ => None,
        })
        .flatten()
        .collect()
}

fn set_seq(path: &Path, folder: bool, seq: usize) -> io::Result<()> {
    let file = if folder {
        settings_file(path, false)?
    } else {
        path.to_path_buf()
    };
    // A file that cannot be read keeps its place.
    let Ok((source, mut document)) = read_source(&file) else {
        return Ok(());
    };
    let seq = seq.to_string();
    if document.get("meta", "seq") == Some(seq.as_str()) {
        return Ok(());
    }
    draft::set_field(&mut document, "meta", "seq", &seq);
    save::save(&file, &document, &source, false).map_err(io::Error::other)?;
    Ok(())
}

pub fn environment_file(root: &Path, name: &str) -> io::Result<PathBuf> {
    let extension = Format::of_collection(root).extension();
    Ok(root
        .join("environments")
        .join(format!("{}.{extension}", file_name(name)?)))
}

/// Writes an environment's variables and the names of its secrets. Other
/// parts of an existing file are kept.
pub fn save_environment(
    root: &Path,
    name: &str,
    variables: &[KeyValue],
    secrets: &[KeyValue],
) -> io::Result<()> {
    let file = environment_file(root, name)?;
    fs::create_dir_all(root.join("environments"))?;
    let existing = match fs::read_to_string(&file) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let source = match (&existing, Format::of_file(&file)) {
        (Some(text), _) => text.clone(),
        (None, Format::Bru) => String::new(),
        (None, Format::Yml) => yml::new_environment(name.trim()).map_err(io::Error::other)?,
    };
    let mut document = collection::parse(&file, &source).map_err(io::Error::other)?;
    let variables: Vec<KeyValue> = variables
        .iter()
        .filter(|v| !v.name.is_empty())
        .cloned()
        .collect();
    draft::set_rows(&mut document, "vars", &variables);
    let items: Vec<ListItem> = secrets
        .iter()
        .filter(|s| !s.name.is_empty())
        .map(|s| ListItem {
            annotations: Vec::new(),
            name: s.name.clone(),
            enabled: s.enabled,
        })
        .collect();
    let at = document
        .nodes
        .iter()
        .position(|n| matches!(&n.item, Item::Block(b) if b.name == "vars:secret"));
    let block = Item::Block(Block {
        name: "vars:secret".to_string(),
        content: Content::List(items.clone()),
    });
    match at {
        Some(at) if items.is_empty() => {
            document.nodes.remove(at);
        }
        Some(at) => document.nodes[at].item = block,
        None if items.is_empty() => {}
        None => document.nodes.push(Node {
            blank_lines_before: usize::from(!document.nodes.is_empty()),
            item: block,
        }),
    }
    match existing {
        Some(source) => {
            save::save(&file, &document, &source, false).map_err(io::Error::other)?;
        }
        None => {
            let text = save::render(&file, &document, &source).map_err(io::Error::other)?;
            create(&file, &text)?;
        }
    }
    Ok(())
}

/// Gives an environment another file name. Returns the name it has now.
pub fn rename_environment(root: &Path, name: &str, new: &str) -> io::Result<String> {
    let from = environment_file(root, name)?;
    let to = environment_file(root, new)?;
    let stored = file_name(new)?;
    if from == to {
        return Ok(stored);
    }
    if to.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "this environment already exists",
        ));
    }
    fs::rename(&from, &to)?;
    set_environment_name(&to, &stored)?;
    // Environments that inherit from it follow the new name.
    for child in collection::Collection::open(root)?.environments {
        if child.extends.as_deref() == Some(name) {
            set_environment_parent(root, &child.name, Some(&stored))?;
        }
    }
    Ok(stored)
}

/// Copies an environment next to itself. Returns the copy's name.
pub fn duplicate_environment(root: &Path, name: &str) -> io::Result<String> {
    let from = environment_file(root, name)?;
    for n in 1..1000 {
        let copy = if n == 1 {
            format!("{name} copy")
        } else {
            format!("{name} copy {n}")
        };
        let to = environment_file(root, &copy)?;
        if !to.exists() {
            create(&to, &fs::read_to_string(&from)?)?;
            set_environment_name(&to, &copy)?;
            return file_name(&copy);
        }
    }
    Err(io::Error::other("too many copies"))
}

/// A YAML environment also says its name inside the file.
fn set_environment_name(file: &Path, name: &str) -> io::Result<()> {
    if Format::of_file(file) != Format::Yml {
        return Ok(());
    }
    let text = fs::read_to_string(file)?;
    let quoted = serde_json::to_string(name).map_err(io::Error::other)?;
    let mut found = false;
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if !found && line.starts_with("name:") {
            found = true;
            out.push_str("name: ");
            out.push_str(&quoted);
            if line.ends_with('\n') {
                out.push('\n');
            }
        } else {
            out.push_str(line);
        }
    }
    if found {
        fs::write(file, out)?;
    }
    Ok(())
}

/// Sets or clears the environment `name` inherits from.
/// Names (or removes) an environment's secrets in a secret manager.
pub fn set_external_secrets(
    root: &Path,
    name: &str,
    external: Option<&crate::secrets::External>,
) -> io::Result<()> {
    let file = environment_file(root, name)?;
    let (source, mut document) = read_source(&file).map_err(io::Error::other)?;
    if crate::secrets::External::of(&document).as_ref() == external {
        return Ok(());
    }
    crate::secrets::External::put(external, &mut document);
    save::save(&file, &document, &source, false).map_err(io::Error::other)?;
    Ok(())
}

pub fn set_environment_parent(root: &Path, name: &str, parent: Option<&str>) -> io::Result<()> {
    let file = environment_file(root, name)?;
    let (source, mut document) = read_source(&file).map_err(io::Error::other)?;
    document
        .nodes
        .retain(|n| !matches!(&n.item, Item::Directive { key, .. } if key == "extends"));
    if let Some(parent) = parent {
        document.nodes.push(Node {
            blank_lines_before: usize::from(!document.nodes.is_empty()),
            item: Item::Directive {
                key: "extends".to_string(),
                value: parent.to_string(),
            },
        });
    }
    save::save(&file, &document, &source, false).map_err(io::Error::other)?;
    Ok(())
}
