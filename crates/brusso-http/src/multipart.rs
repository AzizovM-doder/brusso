//! `multipart/form-data` bodies.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher as _, Hasher as _};
use std::path::PathBuf;

use crate::client::HttpError;

/// One part of a `multipart/form-data` body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    /// When absent, a file gets the type of its extension and text gets none.
    pub content_type: Option<String>,
    pub data: PartData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartData {
    Text(String),
    /// Read when the request is sent.
    File(PathBuf),
}

/// A separator that the content will not hold by chance.
pub(crate) fn boundary() -> String {
    // Every `RandomState` has its own keys.
    let random = || RandomState::new().build_hasher().finish();
    format!("brusso-{:016x}{:016x}", random(), random())
}

/// Keeps a name or a file name inside its quoted string, as browsers do.
fn quoted(text: &str) -> String {
    text.replace('\r', "%0D")
        .replace('\n', "%0A")
        .replace('"', "%22")
}

/// The body bytes. Files are held in memory while the request is sent.
pub(crate) async fn encode(boundary: &str, parts: &[Part]) -> Result<Vec<u8>, HttpError> {
    let mut body = Vec::new();
    for part in parts {
        let mut head = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"",
            quoted(&part.name)
        );
        let mut content_type = part.content_type.clone();
        let data = match &part.data {
            PartData::Text(text) => text.clone().into_bytes(),
            PartData::File(path) => {
                let fail = |reason: String| HttpError::File {
                    path: path.display().to_string(),
                    reason,
                };
                // Refuses folders, and pipes and devices that never end.
                let meta = tokio::fs::metadata(path)
                    .await
                    .map_err(|e| fail(e.to_string()))?;
                if !meta.is_file() {
                    return Err(fail("not a regular file".to_string()));
                }
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                head.push_str(&format!("; filename=\"{}\"", quoted(&name)));
                content_type.get_or_insert_with(|| {
                    mime_guess::from_path(path)
                        .first_or_octet_stream()
                        .to_string()
                });
                tokio::fs::read(path)
                    .await
                    .map_err(|e| fail(e.to_string()))?
            }
        };
        head.push_str("\r\n");
        if let Some(content_type) = content_type {
            if content_type.contains(['\r', '\n']) {
                return Err(HttpError::Header(format!(
                    "content type of part `{}`",
                    part.name
                )));
            }
            head.push_str(&format!("Content-Type: {content_type}\r\n"));
        }
        head.push_str("\r\n");
        body.extend_from_slice(head.as_bytes());
        body.extend_from_slice(&data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Ok(body)
}
