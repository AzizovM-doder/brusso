//! The fields of every authentication mode.

/// How one field is edited.
#[derive(Clone, Copy)]
pub enum Kind {
    Text,
    Secret,
    Choice(&'static [&'static str]),
    /// A checkbox with its default.
    Flag(bool),
}

pub struct Field {
    pub mode: &'static str,
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    /// Shown, and used by Brusso, while the file does not have the key.
    pub default: &'static str,
}

const fn field(mode: &'static str, key: &'static str, label: &'static str, kind: Kind) -> Field {
    Field {
        mode,
        key,
        label,
        kind,
        default: "",
    }
}

const fn choice(
    mode: &'static str,
    key: &'static str,
    label: &'static str,
    values: &'static [&'static str],
) -> Field {
    Field {
        mode,
        key,
        label,
        kind: Kind::Choice(values),
        default: values[0],
    }
}

use Kind::{Flag, Secret, Text};

pub const FIELDS: &[Field] = &[
    field("basic", "username", "Username", Text),
    field("basic", "password", "Password", Secret),
    field("bearer", "token", "Token", Secret),
    field("apikey", "key", "Key", Text),
    field("apikey", "value", "Value", Secret),
    choice("apikey", "placement", "Add to", &["header", "queryparams"]),
    field("digest", "username", "Username", Text),
    field("digest", "password", "Password", Secret),
    field("ntlm", "username", "Username", Text),
    field("ntlm", "password", "Password", Secret),
    field("ntlm", "domain", "Domain", Text),
    field("wsse", "username", "Username", Text),
    field("wsse", "password", "Password", Secret),
    field("awsv4", "accessKeyId", "Access key ID", Text),
    field("awsv4", "secretAccessKey", "Secret access key", Secret),
    field("awsv4", "sessionToken", "Session token", Secret),
    field("awsv4", "service", "Service", Text),
    field("awsv4", "region", "Region", Text),
    field("awsv4", "profileName", "Profile name", Text),
    field("oauth1", "consumer_key", "Consumer key", Text),
    field("oauth1", "consumer_secret", "Consumer secret", Secret),
    field("oauth1", "access_token", "Access token", Secret),
    field("oauth1", "token_secret", "Token secret", Secret),
    choice(
        "oauth1",
        "signature_method",
        "Signature method",
        &[
            "HMAC-SHA1",
            "HMAC-SHA256",
            "HMAC-SHA512",
            "RSA-SHA1",
            "RSA-SHA256",
            "RSA-SHA512",
            "PLAINTEXT",
        ],
    ),
    field(
        "oauth1",
        "private_key",
        "Private key, or @file(path)",
        Secret,
    ),
    field("oauth1", "callback_url", "Callback URL", Text),
    field("oauth1", "verifier", "Verifier", Text),
    field("oauth1", "timestamp", "Timestamp", Text),
    field("oauth1", "nonce", "Nonce", Text),
    field("oauth1", "version", "Version", Text),
    field("oauth1", "realm", "Realm", Text),
    choice(
        "oauth1",
        "placement",
        "Add to",
        &["header", "query", "body"],
    ),
    field(
        "oauth1",
        "include_body_hash",
        "Include body hash",
        Flag(false),
    ),
    choice(
        "oauth2",
        "grant_type",
        "Grant type",
        &[
            "authorization_code",
            "client_credentials",
            "password",
            "implicit",
        ],
    ),
    field(
        "oauth2",
        "callback_url",
        "Callback URL (http://localhost:PORT/path)",
        Text,
    ),
    field("oauth2", "authorization_url", "Authorization URL", Text),
    field("oauth2", "access_token_url", "Access token URL", Text),
    field("oauth2", "refresh_token_url", "Refresh token URL", Text),
    field("oauth2", "username", "Username", Text),
    field("oauth2", "password", "Password", Secret),
    field("oauth2", "client_id", "Client ID", Text),
    field("oauth2", "client_secret", "Client secret", Secret),
    field("oauth2", "scope", "Scope", Text),
    field("oauth2", "state", "State", Text),
    field("oauth2", "pkce", "Use PKCE", Flag(false)),
    choice(
        "oauth2",
        "credentials_placement",
        "Send client credentials in",
        &["body", "basic_auth_header"],
    ),
    field("oauth2", "credentials_id", "Credentials ID", Text),
    choice(
        "oauth2",
        "token_source",
        "Token to use",
        &["access_token", "id_token"],
    ),
    choice(
        "oauth2",
        "token_placement",
        "Add token to",
        &["header", "url"],
    ),
    Field {
        mode: "oauth2",
        key: "token_header_prefix",
        label: "Header prefix",
        kind: Text,
        default: "Bearer",
    },
    field("oauth2", "token_query_key", "Query parameter name", Text),
    field(
        "oauth2",
        "auto_fetch_token",
        "Fetch a token automatically",
        Flag(true),
    ),
    field(
        "oauth2",
        "auto_refresh_token",
        "Refresh an expired token",
        Flag(false),
    ),
    field("akamai-edgegrid", "access_token", "Access token", Secret),
    field("akamai-edgegrid", "client_token", "Client token", Secret),
    field("akamai-edgegrid", "client_secret", "Client secret", Secret),
    field("akamai-edgegrid", "nonce", "Nonce", Text),
    field("akamai-edgegrid", "timestamp", "Timestamp", Text),
    field("akamai-edgegrid", "base_url", "Base URL", Text),
    field(
        "akamai-edgegrid",
        "headers_to_sign",
        "Headers to sign",
        Text,
    ),
    field("akamai-edgegrid", "max_body_size", "Max body size", Text),
];

/// Whether an OAuth 2 field is used by `grant`.
pub fn oauth2_uses(grant: &str, key: &str) -> bool {
    let code = matches!(grant, "authorization_code" | "");
    let browser = code || grant == "implicit";
    match key {
        "callback_url" | "authorization_url" | "state" => browser,
        "pkce" => code,
        "username" | "password" => grant == "password",
        "access_token_url"
        | "refresh_token_url"
        | "client_secret"
        | "credentials_placement"
        | "auto_refresh_token" => grant != "implicit",
        _ => true,
    }
}
