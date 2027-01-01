//! OpenCollection YAML, Bruno's second file format.
//!
//! A file is read into the same [`Document`] a `.bru` file gives, so the rest
//! of the application does not care which one is on disk. Writing patches the
//! original YAML: only what changed is rewritten, and everything Brusso does
//! not model (examples, descriptions, typed values, unknown keys) stays.
//! Comments are not kept.

mod emit;
mod model;
mod read;
mod write;

use serde_yaml_ng::{Mapping, Value};

use brusso_bru::Document;

use model::Model;

use crate::collection::Manifest;

/// What a file holds, which decides where things are in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Request,
    Folder,
    Collection,
    Environment,
}

const PROTOCOLS: [&str; 4] = ["http", "graphql", "grpc", "websocket"];

fn kind_of(root: &Mapping) -> Kind {
    if root.contains_key("opencollection") {
        return Kind::Collection;
    }
    let info = root.get("info").and_then(Value::as_mapping);
    let folder = info.and_then(|i| i.get("type")).and_then(Value::as_str) == Some("folder");
    if folder {
        Kind::Folder
    } else if info.is_some() || PROTOCOLS.iter().any(|p| root.contains_key(*p)) {
        Kind::Request
    } else {
        Kind::Environment
    }
}

fn parse(text: &str) -> Result<Mapping, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.trim().is_empty() {
        return Ok(Mapping::new());
    }
    match serde_yaml_ng::from_str::<Value>(text).map_err(|e| e.to_string())? {
        Value::Mapping(map) => Ok(map),
        Value::Null => Ok(Mapping::new()),
        _ => Err("the file does not hold a YAML mapping".to_string()),
    }
}

/// Reads one `.yml` file of a collection.
pub fn read(text: &str) -> Result<Document, String> {
    let root = parse(text)?;
    Ok(read::document(&root, kind_of(&root)))
}

/// The new content of the file holding `original`, so that it reads back as
/// `doc`. Returns `original` itself when nothing Brusso models has changed.
pub fn write(doc: &Document, original: &str) -> Result<String, String> {
    let old_root = parse(original)?;
    let kind = kind_of(&old_root);
    let old = Model::of(&read::document(&old_root, kind), kind);
    let new = Model::of(doc, kind);
    if old == new {
        return Ok(original.to_string());
    }
    let mut root = old_root;
    write::patch(&mut root, kind, &old, &new);
    let mut text = emit::emit(&Value::Mapping(root))?;
    // Never hand out text that would not read back as the edited request.
    if Model::of(&read(&text)?, kind) != new {
        return Err("this change cannot be written in the YAML format".to_string());
    }
    if original.contains("\r\n") {
        text = text.replace('\n', "\r\n");
    }
    Ok(text)
}

/// The text of the file whose tree is `root`, with `items` as its examples.
pub(crate) fn set_examples(root: &mut Mapping, items: Vec<Value>) -> Result<String, String> {
    write::set_examples(root, items);
    let value = Value::Mapping(root.clone());
    let text = emit::emit(&value)?;
    // Never hand out text that would not read back as the same tree.
    if serde_yaml_ng::from_str::<Value>(&text).map_err(|e| e.to_string())? != value {
        return Err("this change cannot be written in the YAML format".to_string());
    }
    Ok(text)
}

/// Replaces `config.proxy` and `config.clientCertificates`; `None` removes
/// the key.
pub(crate) fn set_network(
    text: &str,
    proxy: Option<Value>,
    certificates: Option<Value>,
) -> Result<String, String> {
    let mut root = parse(text)?;
    let mut config = root
        .get("config")
        .and_then(Value::as_mapping)
        .cloned()
        .unwrap_or_default();
    for (key, value) in [("proxy", proxy), ("clientCertificates", certificates)] {
        match value {
            Some(value) => {
                config.insert(Value::from(key), value);
            }
            None => {
                config.shift_remove(key);
            }
        }
    }
    if config.is_empty() {
        root.shift_remove("config");
    } else {
        root.insert(Value::from("config"), Value::Mapping(config));
    }
    let value = Value::Mapping(root);
    let text = emit::emit(&value)?;
    // Never hand out text that would not read back as the same tree.
    if serde_yaml_ng::from_str::<Value>(&text).map_err(|e| e.to_string())? != value {
        return Err("this change cannot be written in the YAML format".to_string());
    }
    Ok(text)
}

fn pairs(pairs: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Mapping(
        pairs
            .into_iter()
            .map(|(k, v)| (Value::from(k), v))
            .collect(),
    )
}

/// The text of a new request file.
pub(crate) fn new_grpc(name: &str, seq: &str, url: &str) -> Result<String, String> {
    let item = pairs([("title", "message 1".into()), ("message", "{}".into())]);
    emit::emit(&pairs([
        (
            "info",
            pairs([
                ("name", name.into()),
                ("type", "grpc".into()),
                ("seq", seq.parse::<u32>().unwrap_or(1).into()),
            ]),
        ),
        (
            "grpc",
            pairs([
                ("url", url.into()),
                ("auth", "inherit".into()),
                ("message", Value::Sequence(vec![item])),
            ]),
        ),
    ]))
}

pub(crate) fn new_socket(name: &str, seq: &str, url: &str) -> Result<String, String> {
    let message = pairs([("type", "json".into()), ("data", "{}".into())]);
    let item = pairs([
        ("title", "message 1".into()),
        ("selected", true.into()),
        ("message", message),
    ]);
    emit::emit(&pairs([
        (
            "info",
            pairs([
                ("name", name.into()),
                ("type", "websocket".into()),
                ("seq", seq.parse::<u32>().unwrap_or(1).into()),
            ]),
        ),
        (
            "websocket",
            pairs([
                ("url", url.into()),
                ("auth", "inherit".into()),
                ("message", Value::Sequence(vec![item])),
            ]),
        ),
    ]))
}

pub(crate) fn new_request(name: &str, seq: u32) -> Result<String, String> {
    emit::emit(&pairs([
        (
            "info",
            pairs([
                ("name", name.into()),
                ("type", "http".into()),
                ("seq", seq.into()),
            ]),
        ),
        (
            "http",
            pairs([
                ("method", "GET".into()),
                ("url", "".into()),
                ("auth", "inherit".into()),
            ]),
        ),
        (
            "settings",
            pairs([
                ("encodeUrl", true.into()),
                ("timeout", 0.into()),
                ("followRedirects", true.into()),
                ("maxRedirects", 5.into()),
                ("forwardAuthorizationHeader", true.into()),
            ]),
        ),
    ]))
}

/// The text of a new `folder.yml`.
pub(crate) fn new_app(name: &str, seq: &str) -> Result<String, String> {
    let seq = seq
        .parse::<u64>()
        .map_or_else(|_| Value::from(seq), Value::from);
    let info = pairs([
        ("name", Value::from(name)),
        ("type", Value::from("app")),
        ("seq", seq),
    ]);
    emit::emit(&pairs([("info", info)]))
}

pub(crate) fn new_folder(name: &str, seq: Option<u32>) -> Result<String, String> {
    let mut info = vec![("name", name.into()), ("type", "folder".into())];
    if let Some(seq) = seq {
        info.push(("seq", seq.into()));
    }
    emit::emit(&pairs([("info", pairs(info))]))
}

/// The text of a new `opencollection.yml`.
pub(crate) fn new_collection(name: &str) -> Result<String, String> {
    emit::emit(&pairs([
        ("opencollection", "1.0.0".into()),
        ("info", pairs([("name", name.into())])),
        ("bundled", false.into()),
        (
            "extensions",
            pairs([(
                "bruno",
                pairs([(
                    "ignore",
                    Value::Sequence(vec!["node_modules".into(), ".git".into()]),
                )]),
            )]),
        ),
    ]))
}

/// The text of a new environment with nothing in it.
pub(crate) fn new_environment(name: &str) -> Result<String, String> {
    emit::emit(&pairs([("name", name.into())]))
}

/// What `opencollection.yml` says about how requests run.
pub(crate) fn manifest(text: &str) -> Manifest {
    let Ok(root) = parse(text) else {
        return Manifest::default();
    };
    let root = Value::Mapping(root);
    let bruno = root.get("extensions").and_then(|e| e.get("bruno"));
    let string = |value: Option<&Value>| value.and_then(Value::as_str).map(str::to_string);
    Manifest {
        name: string(root.get("info").and_then(|i| i.get("name"))),
        sequential_scripts: bruno
            .and_then(|b| b.get("scripts"))
            .and_then(|s| s.get("flow"))
            .and_then(Value::as_str)
            == Some("sequential"),
        default_environment: string(bruno.and_then(|b| b.get("defaultEnvironment"))),
        ignore: bruno
            .and_then(|b| b.get("ignore"))
            .and_then(Value::as_sequence)
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
    }
}

/// A scalar as the text Brusso shows. Typed values (`{type, data}`) give
/// their data.
fn text_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Mapping(map) => map.get("data").map(text_of).unwrap_or_default(),
        _ => String::new(),
    }
}

/// Authentication fields of every mode but OAuth 2: `.bru` key, YAML key.
fn auth_keys(mode: &str) -> &'static [(&'static str, &'static str)] {
    match mode {
        "basic" | "digest" | "wsse" => &[("username", "username"), ("password", "password")],
        "bearer" => &[("token", "token")],
        "ntlm" => &[
            ("username", "username"),
            ("password", "password"),
            ("domain", "domain"),
        ],
        "apikey" => &[
            ("key", "key"),
            ("value", "value"),
            ("placement", "placement"),
        ],
        "awsv4" => &[
            ("accessKeyId", "accessKeyId"),
            ("secretAccessKey", "secretAccessKey"),
            ("sessionToken", "sessionToken"),
            ("service", "service"),
            ("region", "region"),
            ("profileName", "profileName"),
        ],
        "akamai-edgegrid" => &[
            ("accessToken", "accessToken"),
            ("clientToken", "clientToken"),
            ("clientSecret", "clientSecret"),
            ("nonce", "nonce"),
            ("timestamp", "timestamp"),
            ("baseURL", "baseURL"),
            ("headersToSign", "headersToSign"),
            ("maxBodySize", "maxBodySize"),
        ],
        "oauth1" => &[
            ("consumer_key", "consumerKey"),
            ("consumer_secret", "consumerSecret"),
            ("access_token", "accessToken"),
            ("token_secret", "accessTokenSecret"),
            ("callback_url", "callbackUrl"),
            ("verifier", "verifier"),
            ("signature_method", "signatureMethod"),
            ("private_key", "privateKey"),
            ("timestamp", "timestamp"),
            ("nonce", "nonce"),
            ("version", "version"),
            ("realm", "realm"),
            ("placement", "placement"),
            ("include_body_hash", "includeBodyHash"),
        ],
        _ => &[],
    }
}

/// OAuth 2 fields: `.bru` key and where it is in the YAML.
const OAUTH2_KEYS: &[(&str, &[&str])] = &[
    ("grant_type", &["flow"]),
    ("authorization_url", &["authorizationUrl"]),
    ("access_token_url", &["accessTokenUrl"]),
    ("refresh_token_url", &["refreshTokenUrl"]),
    ("callback_url", &["callbackUrl"]),
    ("client_id", &["credentials", "clientId"]),
    ("client_secret", &["credentials", "clientSecret"]),
    ("credentials_placement", &["credentials", "placement"]),
    ("username", &["resourceOwner", "username"]),
    ("password", &["resourceOwner", "password"]),
    ("scope", &["scope"]),
    ("state", &["state"]),
    ("credentials_id", &["tokenConfig", "id"]),
    ("token_source", &["tokenConfig", "source"]),
    ("auto_fetch_token", &["settings", "autoFetchToken"]),
    ("auto_refresh_token", &["settings", "autoRefreshToken"]),
];

/// OAuth 2 additional parameters: `.bru` block part, YAML list.
const OAUTH2_PARAMS: [(&str, &str); 3] = [
    ("auth_req", "authorizationRequest"),
    ("access_token_req", "accessTokenRequest"),
    ("refresh_token_req", "refreshTokenRequest"),
];

/// Where an additional parameter goes: `.bru` spelling, YAML spelling.
const PLACEMENTS: [(&str, &str); 3] = [
    ("headers", "header"),
    ("queryparams", "query"),
    ("body", "body"),
];

const SETTINGS: [&str; 5] = [
    "encodeUrl",
    "timeout",
    "followRedirects",
    "maxRedirects",
    "forwardAuthorizationHeader",
];
