//! Writing requests to disk.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use brusso_bru::parse;
use brusso_ui::draft;
use brusso_ui::save::{save, SaveError};

const REQUEST: &str = "meta {
  name: R
}

get {
  url: http://api.test/a
  body: none
  auth: none
}

headers {
  x-long: '''
    first
    second
  '''
  x-a: 1
}

custom-block {
     keep   this
}
";

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "brusso-save-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    fn request(&self) -> PathBuf {
        let path = self.0.join("r.bru");
        fs::write(&path, REQUEST).unwrap();
        path
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn edited() -> brusso_bru::Document {
    let mut doc = parse(REQUEST).unwrap();
    draft::set_url(&mut doc, "http://api.test/b");
    doc
}

#[test]
fn writes_the_edit_and_leaves_nothing_behind() {
    let folder = Folder::new();
    let path = folder.request();
    let written = save(&path, &edited(), REQUEST, false).unwrap();

    assert_eq!(fs::read_to_string(&path).unwrap(), written);
    assert_eq!(
        written,
        REQUEST.replace("http://api.test/a", "http://api.test/b")
    );
    assert_eq!(folder.names(), ["r.bru"]);
}

#[test]
fn a_file_changed_elsewhere_is_not_replaced_unasked() {
    let folder = Folder::new();
    let path = folder.request();
    let theirs = REQUEST.replace("name: R", "name: Theirs");
    fs::write(&path, &theirs).unwrap();

    let error = save(&path, &edited(), REQUEST, false).unwrap_err();
    assert!(matches!(error, SaveError::Changed) && error.can_overwrite());
    assert_eq!(fs::read_to_string(&path).unwrap(), theirs);

    let written = save(&path, &edited(), REQUEST, true).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), written);
    assert!(written.contains("name: R\n"));
}

#[test]
fn a_deleted_file_is_not_recreated_unasked() {
    let folder = Folder::new();
    let path = folder.0.join("gone.bru");
    assert!(matches!(
        save(&path, &edited(), REQUEST, false),
        Err(SaveError::Missing)
    ));
    assert!(folder.names().is_empty());
    save(&path, &edited(), REQUEST, true).unwrap();
    assert_eq!(folder.names(), ["gone.bru"]);
}

#[test]
fn a_document_that_cannot_be_written_leaves_the_file_alone() {
    let folder = Folder::new();
    let path = folder.request();
    let mut doc = parse(REQUEST).unwrap();
    draft::set_field(&mut doc, "headers", "~broken", "1");
    for overwrite in [false, true] {
        let error = save(&path, &doc, REQUEST, overwrite).unwrap_err();
        assert!(matches!(error, SaveError::Invalid(_)), "{error}");
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), REQUEST);
    assert_eq!(folder.names(), ["r.bru"]);
}

#[cfg(unix)]
#[test]
fn permissions_and_symlinks_survive() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let folder = Folder::new();
    let path = folder.request();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let link = folder.0.join("link.bru");
    symlink(&path, &link).unwrap();

    save(&link, &edited(), REQUEST, false).unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o640
    );
    assert!(fs::read_to_string(&path).unwrap().contains("api.test/b"));

    fs::write(&path, REQUEST).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o440)).unwrap();
    assert!(matches!(
        save(&path, &edited(), REQUEST, false),
        Err(SaveError::ReadOnly)
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), REQUEST);
}

#[cfg(unix)]
#[test]
fn a_failed_write_keeps_the_old_file() {
    let folder = Folder::new();
    let path = folder.0.join("r.bru");
    // A folder in the way of the rename.
    fs::create_dir(&path).unwrap();
    assert!(matches!(
        save(&path, &edited(), REQUEST, true),
        Err(SaveError::Io(_))
    ));
    assert_eq!(folder.names(), ["r.bru"]);
}

#[test]
fn editing_a_table_keeps_a_multiline_value_its_input_flattened() {
    let mut doc = parse(REQUEST).unwrap();
    // What the table reads back: the one-line input dropped the line break.
    let mut rows = doc.headers();
    rows[0].value = "firstsecond".to_string();
    rows[1].value = "2".to_string();
    draft::set_rows(&mut doc, "headers", &rows);

    assert_eq!(
        doc.update(REQUEST).unwrap(),
        REQUEST.replace("x-a: 1", "x-a: 2")
    );
}
