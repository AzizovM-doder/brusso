//! Saving an edited request back to its file.
//!
//! The file is never truncated in place: the new text goes to a temporary file
//! next to it, which then replaces it in one rename. A file that another
//! program changed since it was read is left alone unless the user says
//! otherwise.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use brusso_bru::{Document, UpdateError};

use crate::format::Format;
use crate::yml;

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("the file was changed by another program")]
    Changed,
    #[error("the file was deleted or moved")]
    Missing,
    #[error("the file is read-only")]
    ReadOnly,
    #[error(transparent)]
    Invalid(#[from] UpdateError),
    #[error("{0}")]
    Yaml(String),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl SaveError {
    /// Whether saving again with `overwrite` would go through.
    pub fn can_overwrite(&self) -> bool {
        matches!(self, SaveError::Changed | SaveError::Missing)
    }
}

/// Writes `doc` to `path` and returns the new content of the file.
///
/// `loaded` is the content `doc` was read from. With `overwrite` the file is
/// written even if it no longer holds that.
pub fn save(
    path: &Path,
    doc: &Document,
    loaded: &str,
    overwrite: bool,
) -> Result<String, SaveError> {
    let text = render(path, doc, loaded)?;
    // Write through a symlink instead of replacing it with a regular file.
    let (target, permissions) = match path.canonicalize() {
        Ok(target) => {
            let meta = fs::metadata(&target)?;
            if !meta.is_file() {
                return Err(io::Error::other("not a regular file").into());
            }
            let on_disk = fs::read(&target)?;
            if on_disk == text.as_bytes() {
                return Ok(text);
            }
            if on_disk != loaded.as_bytes() && !overwrite {
                return Err(SaveError::Changed);
            }
            if meta.permissions().readonly() {
                return Err(SaveError::ReadOnly);
            }
            (target, Some(meta.permissions()))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if !overwrite {
                return Err(SaveError::Missing);
            }
            (path.to_path_buf(), None)
        }
        Err(error) => return Err(error.into()),
    };
    write_atomic(&target, text.as_bytes(), permissions)?;
    Ok(text)
}

/// Puts `new` where `old` was read from, unless the file changed meanwhile.
pub(crate) fn replace(path: &Path, old: &str, new: &str) -> Result<(), SaveError> {
    let target = path.canonicalize()?;
    let meta = fs::metadata(&target)?;
    if fs::read(&target)? != old.as_bytes() {
        return Err(SaveError::Changed);
    }
    if meta.permissions().readonly() {
        return Err(SaveError::ReadOnly);
    }
    write_atomic(&target, new.as_bytes(), Some(meta.permissions()))?;
    Ok(())
}

/// The new content of `path`, in its own format.
pub(crate) fn render(path: &Path, doc: &Document, loaded: &str) -> Result<String, SaveError> {
    match Format::of_file(path) {
        Format::Bru => Ok(doc.update(loaded)?),
        Format::Yml => yml::write(doc, loaded).map_err(SaveError::Yaml),
    }
}

/// A name that no `.bru` or `.yml` listing picks up.
fn temporary(folder: &Path) -> PathBuf {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    folder.join(format!(".brusso-{}-{count}.tmp", std::process::id()))
}

fn write_atomic(target: &Path, bytes: &[u8], permissions: Option<Permissions>) -> io::Result<()> {
    let folder = match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let temporary = temporary(folder);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    // Private until it has the permissions of the file it replaces.
    #[cfg(unix)]
    if permissions.is_some() {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    let mut file = options.open(&temporary)?;

    let written = (|| {
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, target)
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    // Makes the rename itself survive a crash. The file is already in place,
    // so a filesystem that cannot do this is not an error.
    #[cfg(unix)]
    let _ = File::open(folder).and_then(|folder| folder.sync_all());
    Ok(())
}
