//! Secrets an environment takes from a secret manager: HashiCorp Vault, AWS
//! Secrets Manager, Azure Key Vault, Google Cloud Secret Manager or 1Password. The environment file only names them,
//! in Bruno's `externalSecrets`. How to sign in comes from a separate file the
//! user chooses (Bruno's `--secrets-env-file`), and the values are only ever
//! held in memory.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use brusso_bru::{Content, Document, Entry, Item, KeyValue, Node};
use brusso_http::auth::AwsV4;
use brusso_http::{interpolate, rs256, Auth, Body, Client, Request, Variables};
use serde_json::Value;

const BLOCK: &str = "vars:externalsecrets:";
const TIMEOUT: Duration = Duration::from_secs(30);
/// Pages of a listing that are followed.
const MAX_PAGES: usize = 50;

/// The providers Brusso can fetch from, by the name Bruno writes.
pub const PROVIDERS: [(&str, &str); 5] = [
    ("hashicorp-vault-server", "HashiCorp Vault"),
    ("aws-secrets-manager", "AWS Secrets Manager"),
    ("azure-key-vault", "Azure Key Vault"),
    ("gcp-secrets-manager", "Google Cloud Secret Manager"),
    ("one-password", "1Password"),
];

/// The key that holds a secret's address in the YAML format.
pub(crate) fn identifier(provider: &str) -> Option<&'static str> {
    Some(match provider {
        "hashicorp-vault-server" | "hashicorp-vault-cloud" => "path",
        "aws-secrets-manager" => "secretName",
        "azure-key-vault" => "vaultName",
        "gcp-secrets-manager" => "projectId",
        "one-password" => "secretReference",
        _ => return None,
    })
}

/// An environment's `externalSecrets`: each row is the name requests use and
/// where the provider keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct External {
    pub provider: String,
    pub entries: Vec<KeyValue>,
}

impl External {
    pub fn of(doc: &Document) -> Option<External> {
        doc.nodes.iter().find_map(|node| {
            let Item::Block(block) = &node.item else {
                return None;
            };
            let provider = block.name.strip_prefix(BLOCK)?;
            Some(External {
                provider: provider.to_string(),
                entries: doc.key_values(&block.name),
            })
        })
    }

    /// Writes this, or nothing, as the external secrets of `doc`.
    pub fn put(external: Option<&External>, doc: &mut Document) {
        let at = doc
            .nodes
            .iter()
            .position(|n| matches!(&n.item, Item::Block(b) if b.name.starts_with(BLOCK)));
        doc.nodes
            .retain(|n| !matches!(&n.item, Item::Block(b) if b.name.starts_with(BLOCK)));
        let Some(external) = external else { return };
        let entries = external
            .entries
            .iter()
            .filter(|row| !row.name.trim().is_empty())
            .map(|row| {
                let mut entry = Entry::new(row.name.trim(), row.value.trim());
                entry.enabled = row.enabled;
                entry
            })
            .collect();
        let node = Node {
            blank_lines_before: 1,
            item: Item::Block(brusso_bru::Block {
                name: format!("{BLOCK}{}", external.provider),
                content: Content::Dict(entries),
            }),
        };
        let at = at.unwrap_or(doc.nodes.len()).min(doc.nodes.len());
        doc.nodes.insert(at, node);
    }
}

/// What one fetch gave.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fetched {
    /// `name.key` and `$secrets.name.key`, or `name` for a plain value.
    pub values: Vec<(String, String)>,
    pub errors: Vec<String>,
}

impl Fetched {
    fn add(&mut self, name: &str, data: Value) {
        let mut put = |name: String, value: &Value| {
            let value = match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            self.values
                .push((format!("$secrets.{name}"), value.clone()));
            self.values.push((name, value));
        };
        match &data {
            Value::Object(map) => {
                for (key, value) in map {
                    put(format!("{name}.{key}"), value);
                }
            }
            Value::Null => self.errors.push(format!("{name}: no data")),
            value => put(name.to_string(), value),
        }
    }
}

/// The secrets of one environment and the values fetched for them.
#[derive(Debug)]
pub struct Source {
    pub external: External,
    /// The file with the keys to the secret manager.
    pub file: PathBuf,
    cache: Mutex<Option<Fetched>>,
    /// One fetch at a time.
    gate: tokio::sync::Mutex<()>,
    /// Stands in for the Azure and Google addresses; only tests set it.
    stand_in: Option<String>,
    /// The 1Password CLI; only tests change it.
    op: Option<PathBuf>,
}

impl Source {
    pub fn new(external: External, file: PathBuf) -> Source {
        Source {
            external,
            file,
            cache: Mutex::default(),
            gate: tokio::sync::Mutex::default(),
            stand_in: None,
            op: None,
        }
    }

    fn cache(&self) -> MutexGuard<'_, Option<Fetched>> {
        self.cache.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What has been fetched so far.
    pub fn values(&self) -> Vec<(String, String)> {
        self.cache()
            .as_ref()
            .map(|f| f.values.clone())
            .unwrap_or_default()
    }

    /// Makes the next use fetch again.
    pub fn forget(&self) {
        *self.cache() = None;
    }

    /// Fetches the secrets unless they are here already, and says what went
    /// wrong. A fetch that failed in part is tried again next time.
    pub async fn ensure(&self, client: &Client, variables: &Variables) -> Vec<String> {
        let _one = self.gate.lock().await;
        if self.cache().as_ref().is_some_and(|f| f.errors.is_empty()) {
            return Vec::new();
        }
        let fetched = self.fetch(client, variables).await;
        let errors = fetched.errors.clone();
        *self.cache() = Some(fetched);
        errors
    }

    async fn fetch(&self, client: &Client, variables: &Variables) -> Fetched {
        let mut fetched = Fetched::default();
        let entries: Vec<(String, String)> = self
            .external
            .entries
            .iter()
            .filter(|row| row.enabled && !row.name.is_empty())
            .map(|row| {
                let id = interpolate(&row.value, variables).text;
                (row.name.clone(), id.trim().to_string())
            })
            .filter(|(_, id)| !id.is_empty())
            .collect();
        if entries.is_empty() {
            return fetched;
        }
        let keys = match std::fs::read_to_string(&self.file) {
            Ok(text) => Keys(parse_env(&text)),
            Err(error) => {
                fetched.errors.push(format!(
                    "cannot read the secrets file {}: {error}",
                    self.file.display()
                ));
                return fetched;
            }
        };
        let session = match self.external.provider.as_str() {
            "hashicorp-vault-server" => Session::vault(client, &keys).await,
            "aws-secrets-manager" => Session::aws(&keys),
            "azure-key-vault" => Session::azure(client, &keys).await,
            "gcp-secrets-manager" => Session::google(client, &keys, self.stand_in.as_deref()).await,
            "one-password" => Session::one_password(&keys, self.op.as_deref()),
            other => Err(format!("Brusso cannot fetch from {other}")),
        };
        let session = match session {
            Ok(session) => session,
            Err(error) => {
                fetched.errors.push(error);
                return fetched;
            }
        };
        for (name, id) in entries {
            let data = match &session {
                Session::Vault {
                    url,
                    token,
                    namespace,
                } => vault_read(client, url, token, namespace, &id).await,
                Session::Aws { endpoint, keys } => aws_read(client, endpoint, keys, &id).await,
                Session::Azure { token } => {
                    azure_read(client, token, &id, self.stand_in.as_deref()).await
                }
                Session::Google { token } => {
                    google_read(client, token, &id, self.stand_in.as_deref()).await
                }
                Session::OnePassword { token, program } => op_read(program, token, &id).await,
            };
            match data {
                Ok(data) => fetched.add(&name, data),
                Err(error) => fetched.errors.push(format!("{name}: {error}")),
            }
        }
        fetched
    }
}

/// `KEY=value` lines, with optional quotes and `export`.
pub(crate) fn parse_env(text: &str) -> BTreeMap<String, String> {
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

/// The secrets file. Each setting has the name Bruno exports and the usual
/// shorter ones.
struct Keys(BTreeMap<String, String>);

impl Keys {
    fn get(&self, names: &[&str]) -> String {
        names
            .iter()
            .find_map(|n| self.0.get(*n).filter(|v| !v.is_empty()))
            .cloned()
            .unwrap_or_default()
    }

    fn need(&self, names: &[&str]) -> Result<String, String> {
        Some(self.get(names))
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("the secrets file has no {}", names[0]))
    }
}

enum Session {
    Vault {
        url: String,
        token: String,
        namespace: String,
    },
    Aws {
        endpoint: String,
        keys: AwsV4,
    },
    Azure {
        token: String,
    },
    Google {
        token: String,
    },
    OnePassword {
        token: String,
        program: PathBuf,
    },
}

/// A request that never follows a redirect, so that no key goes elsewhere.
fn request(method: &str, url: String, headers: Vec<(&str, String)>) -> Request {
    let mut request = Request {
        method: method.to_string(),
        url,
        headers: headers
            .into_iter()
            .map(|(n, v)| (n.to_string(), v))
            .collect(),
        ..Request::default()
    };
    request.options.follow_redirects = false;
    request.options.timeout = Some(TIMEOUT);
    request
}

/// The JSON of a successful answer, or why there is none.
async fn send(client: &Client, request: Request) -> Result<Value, String> {
    let response = client.send(&request).await.map_err(|e| e.to_string())?;
    let body: Value = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
    if response.status == 200 {
        return Ok(body);
    }
    // Only the provider's message, never the answer as a whole.
    let message = [
        body.pointer("/errors/0"),
        body.pointer("/error/message"),
        body.pointer("/error_description"),
        body.get("message"),
        body.get("Message"),
        body.get("__type"),
    ]
    .into_iter()
    .flatten()
    .find_map(Value::as_str)
    .map(|m| m.lines().next().unwrap_or_default().to_string())
    .unwrap_or_else(|| response.status_text.clone());
    Err(format!("{} {message}", response.status))
}

fn text_at<'a>(value: &'a Value, pointer: &str) -> Result<&'a str, String> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "the answer held no token".to_string())
}

/// A path inside the server, which cannot climb out of it or add a query.
fn safe_path(path: &str) -> Result<&str, String> {
    let path = path.trim_matches('/');
    let bad = path.is_empty()
        || path.contains(['?', '#', '\\', '%'])
        || path.chars().any(char::is_control)
        || path.split('/').any(|part| part == "." || part == "..");
    if bad {
        Err(format!("`{path}` is not a secret path"))
    } else {
        Ok(path)
    }
}

impl Session {
    async fn vault(client: &Client, keys: &Keys) -> Result<Session, String> {
        macro_rules! k {
            ($name:literal) => {
                concat!("BRUNO_HASHICORP_VAULT_SERVER_", $name)
            };
        }
        let url = keys.need(&[k!("URL"), "VAULT_ADDR"])?;
        let url = url.trim_end_matches('/').to_string();
        let namespace = keys.get(&[k!("NAMESPACE"), "VAULT_NAMESPACE"]);
        let token = keys.get(&[k!("TOKEN"), "VAULT_TOKEN"]);
        let role_id = keys.get(&[k!("APPROLE_ROLE_ID"), "VAULT_ROLE_ID"]);
        let method = match keys.get(&[k!("AUTH_METHOD")]).as_str() {
            "" if !token.is_empty() => "token".to_string(),
            "" if !role_id.is_empty() => "app_role".to_string(),
            "" => "token".to_string(),
            given => given.to_string(),
        };
        let login = |path: String, body: Value| {
            let mut headers = vec![("content-type", "application/json".to_string())];
            if !namespace.is_empty() {
                headers.push(("x-vault-namespace", namespace.clone()));
            }
            let mut sent = request("POST", format!("{url}/v1/{path}"), headers);
            sent.body = Some(Body::Bytes(body.to_string().into_bytes()));
            sent
        };
        let token = match method.as_str() {
            "token" => Some(token)
                .filter(|t| !t.is_empty())
                .ok_or_else(|| format!("the secrets file has no {}", k!("TOKEN")))?,
            "app_role" => {
                let secret_id = keys.get(&[k!("APPROLE_SECRET_ID"), "VAULT_SECRET_ID"]);
                let mount = keys.get(&[k!("APPROLE_MOUNT_PATH")]);
                let mount = if mount.is_empty() { "approle" } else { &mount };
                let path = format!("auth/{}/login", safe_path(mount)?);
                let body = serde_json::json!({ "role_id": role_id, "secret_id": secret_id });
                let answer = send(client, login(path, body))
                    .await
                    .map_err(|e| format!("AppRole sign-in failed: {e}"))?;
                text_at(&answer, "/auth/client_token")?.to_string()
            }
            "ldap" => {
                let user = keys.need(&[k!("LDAP_USERNAME")])?;
                let password = keys.need(&[k!("LDAP_PASSWORD")])?;
                let path = format!("auth/ldap/login/{}", safe_path(&user)?);
                let body = serde_json::json!({ "password": password });
                let answer = send(client, login(path, body))
                    .await
                    .map_err(|e| format!("LDAP sign-in failed: {e}"))?;
                text_at(&answer, "/auth/client_token")?.to_string()
            }
            other => return Err(format!("unknown Vault sign-in method `{other}`")),
        };
        Ok(Session::Vault {
            url,
            token,
            namespace,
        })
    }

    fn aws(keys: &Keys) -> Result<Session, String> {
        macro_rules! k {
            ($name:literal) => {
                [
                    concat!("BRUNO_AWS_SECRETS_MANAGER_", $name),
                    concat!("BRUNO_AWS_", $name),
                    concat!("AWS_", $name),
                ]
            };
        }
        let region = keys.need(&k!("REGION"))?;
        if !region
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(format!("`{region}` is not an AWS region"));
        }
        let profile = keys.get(&["BRUNO_AWS_SECRETS_MANAGER_PROFILE_NAME", "AWS_PROFILE"]);
        let by_profile = keys.get(&["BRUNO_AWS_SECRETS_MANAGER_AUTH_METHOD"]) == "aws-cli"
            || (keys.get(&k!("ACCESS_KEY_ID")).is_empty() && !profile.is_empty());
        let mut signing = AwsV4 {
            service: "secretsmanager".to_string(),
            region: region.clone(),
            ..AwsV4::default()
        };
        if by_profile {
            signing.profile_name = if profile.is_empty() {
                "default".to_string()
            } else {
                profile
            };
        } else {
            signing.access_key_id = keys.need(&k!("ACCESS_KEY_ID"))?;
            signing.secret_access_key = keys.need(&k!("SECRET_ACCESS_KEY"))?;
            signing.session_token = keys.get(&k!("SESSION_TOKEN"));
        }
        // The AWS variable for a local stand-in such as LocalStack.
        let endpoint = keys.get(&["AWS_ENDPOINT_URL_SECRETS_MANAGER"]);
        let endpoint = if endpoint.is_empty() {
            format!("https://secretsmanager.{region}.amazonaws.com")
        } else {
            endpoint.trim_end_matches('/').to_string()
        };
        Ok(Session::Aws {
            endpoint,
            keys: signing,
        })
    }

    async fn azure(client: &Client, keys: &Keys) -> Result<Session, String> {
        macro_rules! k {
            ($name:literal) => {
                [
                    concat!("BRUNO_AZURE_KEY_VAULT_", $name),
                    concat!("BRUNO_AZURE_", $name),
                    concat!("AZURE_", $name),
                ]
            };
        }
        if keys.get(&["BRUNO_AZURE_AUTH_METHOD"]) == "cli" {
            return Ok(Session::Azure {
                token: az_token().await?,
            });
        }
        let tenant = keys.need(&k!("TENANT_ID"))?;
        if !tenant
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        {
            return Err("that is not an Azure tenant id".to_string());
        }
        let authority = keys.get(&["AZURE_AUTHORITY_HOST"]);
        let authority = if authority.is_empty() {
            "https://login.microsoftonline.com".to_string()
        } else {
            authority.trim_end_matches('/').to_string()
        };
        let form: String = [
            ("grant_type", "client_credentials".to_string()),
            ("client_id", keys.need(&k!("CLIENT_ID"))?),
            ("client_secret", keys.need(&k!("CLIENT_SECRET"))?),
            ("scope", "https://vault.azure.net/.default".to_string()),
        ]
        .iter()
        .map(|(name, value)| format!("{name}={}", encoded(value)))
        .collect::<Vec<_>>()
        .join("&");
        let mut sent = request(
            "POST",
            format!("{authority}/{tenant}/oauth2/v2.0/token"),
            vec![("content-type", "application/x-www-form-urlencoded".into())],
        );
        sent.body = Some(Body::Bytes(form.into_bytes()));
        let answer = send(client, sent)
            .await
            .map_err(|e| format!("Azure sign-in failed: {e}"))?;
        Ok(Session::Azure {
            token: text_at(&answer, "/access_token")?.to_string(),
        })
    }
}

impl Session {
    /// Signs in with a service account key, as Bruno does.
    async fn google(
        client: &Client,
        keys: &Keys,
        stand_in: Option<&str>,
    ) -> Result<Session, String> {
        let email = keys.need(&["BRUNO_GCP_SECRETS_MANAGER_CLIENT_EMAIL"])?;
        // Bruno writes the key on one line, with `\n` for its line ends.
        let key = keys
            .need(&["BRUNO_GCP_SECRETS_MANAGER_PRIVATE_KEY"])?
            .replace("\\n", "\n");
        let address = match stand_in {
            Some(base) => format!("{base}/google/token"),
            None => "https://oauth2.googleapis.com/token".to_string(),
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |t| t.as_secs());
        let part = |value: Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let signed = format!(
            "{}.{}",
            part(serde_json::json!({ "alg": "RS256", "typ": "JWT" })),
            part(serde_json::json!({
                "iss": email,
                "scope": "https://www.googleapis.com/auth/cloud-platform",
                "aud": address,
                "iat": now,
                "exp": now + 3600,
            }))
        );
        let signature = rs256(&key, signed.as_bytes())
            .ok_or("BRUNO_GCP_SECRETS_MANAGER_PRIVATE_KEY is not a PEM RSA key")?;
        let assertion = format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature));
        let form = format!(
            "grant_type={}&assertion={assertion}",
            encoded("urn:ietf:params:oauth:grant-type:jwt-bearer")
        );
        let mut sent = request(
            "POST",
            address,
            vec![("content-type", "application/x-www-form-urlencoded".into())],
        );
        sent.body = Some(Body::Bytes(form.into_bytes()));
        let answer = send(client, sent)
            .await
            .map_err(|e| format!("Google sign-in failed: {e}"))?;
        Ok(Session::Google {
            token: text_at(&answer, "/access_token")?.to_string(),
        })
    }

    fn one_password(keys: &Keys, program: Option<&Path>) -> Result<Session, String> {
        Ok(Session::OnePassword {
            token: keys.need(&[
                "BRUNO_ONE_PASSWORD_SERVICE_ACCOUNT_TOKEN",
                "OP_SERVICE_ACCOUNT_TOKEN",
            ])?,
            program: program.map_or_else(|| PathBuf::from("op"), Path::to_path_buf),
        })
    }
}

/// Windows would open a console window for a command line tool.
fn quiet(command: tokio::process::Command) -> tokio::process::Command {
    #[cfg(windows)]
    let command = {
        let mut command = command;
        command.creation_flags(crate::NO_WINDOW);
        command
    };
    command
}

/// One `op://vault/item/field`, read with the 1Password CLI.
async fn op_read(program: &Path, token: &str, reference: &str) -> Result<Value, String> {
    if !reference.starts_with("op://") || reference.chars().any(char::is_control) {
        return Err(format!("`{reference}` is not an op:// reference"));
    }
    let run = quiet(tokio::process::Command::new(program))
        .args(["read", "--no-newline", reference])
        .env("OP_SERVICE_ACCOUNT_TOKEN", token)
        // Connect settings would be used instead of the token.
        .env_remove("OP_CONNECT_HOST")
        .env_remove("OP_CONNECT_TOKEN")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(TIMEOUT, run)
        .await
        .map_err(|_| "the 1Password CLI did not answer".to_string())?
        .map_err(|e| format!("cannot run the 1Password CLI (`op`): {e}"))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(said.lines().next().unwrap_or("op failed").to_string());
    }
    String::from_utf8(output.stdout)
        .map(Value::String)
        .map_err(|_| "the value is not text".to_string())
}

/// A project id, which goes into the address.
fn project_id(id: &str) -> bool {
    !id.is_empty()
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b':'))
}

/// Every secret of one project, by its id. One that holds a JSON object also
/// gives each of its keys, as `id.key`.
async fn google_read(
    client: &Client,
    token: &str,
    project: &str,
    stand_in: Option<&str>,
) -> Result<Value, String> {
    if !project_id(project) {
        return Err(format!("`{project}` is not a Google Cloud project id"));
    }
    let base = match stand_in {
        Some(base) => format!("{base}/google"),
        None => "https://secretmanager.googleapis.com".to_string(),
    };
    let secrets = format!("{base}/v1/projects/{project}/secrets");
    let get = |url: String| {
        let headers = vec![("authorization", format!("Bearer {token}"))];
        send(client, request("GET", url, headers))
    };
    let mut page = String::new();
    let mut found = serde_json::Map::new();
    for _ in 0..MAX_PAGES {
        let answer = get(format!("{secrets}?pageSize=250{page}")).await?;
        for item in answer["secrets"].as_array().into_iter().flatten() {
            let Some(id) = item["name"]
                .as_str()
                .and_then(|name| name.rsplit('/').next())
                .filter(|id| {
                    !id.is_empty()
                        && id
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                })
            else {
                continue;
            };
            // One that may not be read, or has no version, is left out.
            let Ok(version) = get(format!("{secrets}/{id}/versions/latest:access")).await else {
                continue;
            };
            let Some(text) = version
                .pointer("/payload/data")
                .and_then(Value::as_str)
                .and_then(|data| STANDARD.decode(data).ok())
                .and_then(|bytes| String::from_utf8(bytes).ok())
            else {
                continue;
            };
            if let Ok(Value::Object(inside)) = serde_json::from_str::<Value>(&text) {
                for (key, value) in inside {
                    found.insert(format!("{id}.{key}"), value);
                }
            }
            found.insert(id.to_string(), Value::String(text));
        }
        match answer["nextPageToken"].as_str() {
            Some(next) if !next.is_empty() => page = format!("&pageToken={}", encoded(next)),
            _ => break,
        }
    }
    Ok(Value::Object(found))
}

fn encoded(text: &str) -> String {
    percent_encoding::utf8_percent_encode(text, percent_encoding::NON_ALPHANUMERIC).to_string()
}

/// The token of the account signed in to the Azure CLI.
async fn az_token() -> Result<String, String> {
    let az = if cfg!(windows) { "az.cmd" } else { "az" };
    let run = quiet(tokio::process::Command::new(az))
        .args([
            "account",
            "get-access-token",
            "--resource",
            "https://vault.azure.net",
            "--query",
            "accessToken",
            "--output",
            "tsv",
        ])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(TIMEOUT, run)
        .await
        .map_err(|_| "the Azure CLI did not answer".to_string())?
        .map_err(|e| format!("cannot run the Azure CLI: {e}"))?;
    let token = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !output.status.success() || token.is_empty() {
        return Err("the Azure CLI gave no token: run `az login`".to_string());
    }
    Ok(token)
}

/// KV version 2 wraps the values in a second `data`.
async fn vault_read(
    client: &Client,
    url: &str,
    token: &str,
    namespace: &str,
    path: &str,
) -> Result<Value, String> {
    let mut headers = vec![("x-vault-token", token.to_string())];
    if !namespace.is_empty() {
        headers.push(("x-vault-namespace", namespace.to_string()));
    }
    let url = format!("{url}/v1/{}", safe_path(path)?);
    let mut answer = send(client, request("GET", url, headers)).await?;
    let mut data = answer["data"].take();
    if data.get("data").is_some_and(Value::is_object) && data.get("metadata").is_some() {
        data = data["data"].take();
    }
    Ok(data)
}

async fn aws_read(
    client: &Client,
    endpoint: &str,
    keys: &AwsV4,
    name: &str,
) -> Result<Value, String> {
    let mut sent = request(
        "POST",
        format!("{endpoint}/"),
        vec![
            ("content-type", "application/x-amz-json-1.1".into()),
            ("x-amz-target", "secretsmanager.GetSecretValue".into()),
        ],
    );
    sent.body = Some(Body::Bytes(
        serde_json::json!({ "SecretId": name })
            .to_string()
            .into_bytes(),
    ));
    sent.auth = Some(Auth::AwsV4(keys.clone()));
    let answer = send(client, sent).await?;
    let text = answer["SecretString"]
        .as_str()
        .ok_or("the secret has no text value")?;
    Ok(serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_string())))
}

/// Azure's rule for vault names. It also keeps the name from changing which
/// server gets the token.
fn vault_name(name: &str) -> bool {
    (3..=24).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && !name.ends_with('-')
        && !name.contains("--")
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Every enabled secret of one vault, by its name.
async fn azure_read(
    client: &Client,
    token: &str,
    vault: &str,
    stand_in: Option<&str>,
) -> Result<Value, String> {
    if !vault_name(vault) {
        return Err(format!("`{vault}` is not a Key Vault name"));
    }
    let base = match stand_in {
        Some(base) => format!("{base}/{vault}"),
        None => format!("https://{vault}.vault.azure.net"),
    };
    let get = |url: String| {
        let headers = vec![("authorization", format!("Bearer {token}"))];
        send(client, request("GET", url, headers))
    };
    // Links in an answer are followed only within the same vault.
    let inside = |link: &str| link.starts_with(&format!("{base}/"));
    let mut next = Some(format!("{base}/secrets?api-version=7.4"));
    let mut found = serde_json::Map::new();
    for _ in 0..MAX_PAGES {
        let Some(url) = next.take() else { break };
        let page = get(url).await?;
        for item in page["value"].as_array().into_iter().flatten() {
            if item.pointer("/attributes/enabled") == Some(&Value::Bool(false)) {
                continue;
            }
            let Some(id) = item["id"].as_str().filter(|id| inside(id)) else {
                continue;
            };
            let name = id.rsplit('/').next().unwrap_or_default().to_string();
            // One that may not be read is left out, as Bruno does.
            if let Ok(mut secret) = get(format!("{id}?api-version=7.4")).await {
                found.insert(name, secret["value"].take());
            }
        }
        next = page["nextLink"]
            .as_str()
            .filter(|link| inside(link))
            .map(str::to_string);
    }
    Ok(Value::Object(found))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serve::{self, Incoming, Reply};
    use rsa::pkcs8::EncodePrivateKey as _;

    fn json(status: u16, body: Value) -> Reply {
        Reply::new(status, "application/json", body.to_string())
    }

    /// Stands in for the three providers, and checks what each is sent.
    fn answer(incoming: Incoming) -> Reply {
        let header = |n: &str| incoming.header(n).unwrap_or_default().to_string();
        let body = String::from_utf8_lossy(&incoming.body).to_string();
        let host = format!("http://{}", header("host"));
        match (incoming.method.as_str(), incoming.path.as_str()) {
            ("POST", "/v1/auth/approle/login") => {
                if body.contains("\"role_id\":\"r1\"") && body.contains("\"secret_id\":\"s1\"") {
                    json(200, serde_json::json!({"auth": {"client_token": "t-role"}}))
                } else {
                    json(403, serde_json::json!({"errors": ["bad role"]}))
                }
            }
            ("GET", "/v1/secret/data/api") if header("x-vault-token").starts_with("t-") => {
                let data = serde_json::json!({"data": {"key": "v-123", "port": 8}, "metadata": {}});
                json(200, serde_json::json!({ "data": data }))
            }
            ("GET", "/v1/kv1/api") if header("x-vault-namespace") == "team" => {
                json(200, serde_json::json!({"data": {"key": "v-one"}}))
            }
            ("POST", "/") => {
                let signed = header("authorization");
                assert!(
                    signed.starts_with("AWS4-HMAC-SHA256 Credential=AKID/"),
                    "{signed}"
                );
                assert!(signed.contains("/eu-west-1/secretsmanager/aws4_request"));
                assert_eq!(header("x-amz-target"), "secretsmanager.GetSecretValue");
                if body.contains("\"prod/db\"") {
                    let secret = "{\"password\":\"p-456\"}";
                    json(200, serde_json::json!({ "SecretString": secret }))
                } else if body.contains("\"plain\"") {
                    json(200, serde_json::json!({"SecretString": "just-text"}))
                } else {
                    json(400, serde_json::json!({"Message": "not found"}))
                }
            }
            ("POST", "/tenant1/oauth2/v2.0/token") => {
                assert!(body.contains("client_secret=c%2Bs"), "{body}");
                json(200, serde_json::json!({"access_token": "az-token"}))
            }
            ("GET", "/myvault/secrets") => {
                assert_eq!(header("authorization"), "Bearer az-token");
                if incoming.query.contains("page=2") {
                    let items = [serde_json::json!({
                        "id": format!("{host}/myvault/secrets/second"),
                        "attributes": {"enabled": true}
                    })];
                    json(200, serde_json::json!({ "value": items }))
                } else {
                    let items = [
                        serde_json::json!({"id": format!("{host}/myvault/secrets/first")}),
                        serde_json::json!({
                            "id": format!("{host}/myvault/secrets/off"),
                            "attributes": {"enabled": false}
                        }),
                        // Elsewhere: must never get the token.
                        serde_json::json!({"id": "http://127.0.0.1:1/x/secrets/evil"}),
                    ];
                    let next = format!("{host}/myvault/secrets?page=2");
                    json(200, serde_json::json!({"value": items, "nextLink": next}))
                }
            }
            ("GET", "/myvault/secrets/first") => json(200, serde_json::json!({"value": "a-1"})),
            ("GET", "/myvault/secrets/second") => json(200, serde_json::json!({"value": "a-2"})),
            ("POST", "/google/token") => {
                assert!(
                    body.starts_with("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant%2Dtype%3Ajwt%2Dbearer&assertion=ey"),
                    "{body}"
                );
                assert_eq!(body.matches('.').count(), 2, "{body}");
                json(200, serde_json::json!({"access_token": "g-token"}))
            }
            ("GET", "/google/v1/projects/my-proj/secrets") => {
                assert_eq!(header("authorization"), "Bearer g-token");
                if incoming.query.contains("pageToken=p2") {
                    let items = [serde_json::json!({"name": "projects/1/secrets/db"})];
                    json(200, serde_json::json!({ "secrets": items }))
                } else {
                    let items = [serde_json::json!({"name": "projects/1/secrets/api-key"})];
                    json(
                        200,
                        serde_json::json!({"secrets": items, "nextPageToken": "p2"}),
                    )
                }
            }
            ("GET", "/google/v1/projects/my-proj/secrets/api-key/versions/latest:access") => json(
                200,
                serde_json::json!({"payload": {"data": STANDARD.encode("k-1")}}),
            ),
            ("GET", "/google/v1/projects/my-proj/secrets/db/versions/latest:access") => {
                let data = STANDARD.encode("{\"password\":\"p-2\"}");
                json(200, serde_json::json!({"payload": {"data": data}}))
            }
            _ => json(404, serde_json::json!({"errors": ["no route"]})),
        }
    }

    fn source(provider: &str, rows: &[(&str, &str)], keys: &str) -> (Source, PathBuf) {
        let file = std::env::temp_dir().join(format!(
            "brusso-secrets-{}-{provider}-{}",
            std::process::id(),
            keys.len()
        ));
        std::fs::write(&file, keys).unwrap();
        let entries = rows
            .iter()
            .map(|(name, value)| KeyValue {
                name: name.to_string(),
                value: value.to_string(),
                enabled: true,
                description: String::new(),
            })
            .collect();
        let external = External {
            provider: provider.to_string(),
            entries,
        };
        (Source::new(external, file.clone()), file)
    }

    fn get<'a>(values: &'a [(String, String)], name: &str) -> Option<&'a str> {
        values
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    #[tokio::test]
    async fn fetches_from_each_provider() {
        let server = serve::start(0, |i| async move { answer(i) }).await.unwrap();
        let url = server.url();
        let client = Client::builder().build().unwrap();
        let variables = Variables::from([("kind".to_string(), "api".to_string())]);

        let (vault, file) = source(
            "hashicorp-vault-server",
            &[
                ("app", "secret/data/{{kind}}"),
                ("bad", "../sys/x"),
                ("gone", "secret/data/no"),
            ],
            &format!(
                "BRUNO_HASHICORP_VAULT_SERVER_URL={url}\n\
                 BRUNO_HASHICORP_VAULT_SERVER_TOKEN=\"t-direct\"\n"
            ),
        );
        let errors = vault.ensure(&client, &variables).await;
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors[0].contains("is not a secret path"), "{errors:?}");
        assert!(errors[1].contains("404 no route"), "{errors:?}");
        let values = vault.values();
        assert_eq!(get(&values, "app.key"), Some("v-123"));
        assert_eq!(get(&values, "$secrets.app.key"), Some("v-123"));
        assert_eq!(get(&values, "app.port"), Some("8"));
        std::fs::remove_file(file).unwrap();

        let (vault, file) = source(
            "hashicorp-vault-server",
            &[("one", "kv1/api")],
            &format!(
                "export VAULT_ADDR={url}/\nVAULT_ROLE_ID=r1\nVAULT_SECRET_ID=s1\n\
                 VAULT_NAMESPACE=team\n"
            ),
        );
        assert!(vault.ensure(&client, &variables).await.is_empty());
        assert_eq!(get(&vault.values(), "one.key"), Some("v-one"));
        vault.forget();
        assert!(vault.values().is_empty());
        std::fs::remove_file(file).unwrap();

        let (aws, file) = source(
            "aws-secrets-manager",
            &[("db", "prod/db"), ("note", "plain"), ("none", "missing")],
            &format!(
                "BRUNO_AWS_ACCESS_KEY_ID=AKID\nBRUNO_AWS_SECRET_ACCESS_KEY=k\n\
                 BRUNO_AWS_REGION=eu-west-1\nAWS_ENDPOINT_URL_SECRETS_MANAGER={url}\n"
            ),
        );
        let errors = aws.ensure(&client, &variables).await;
        assert_eq!(errors, ["none: 400 not found"]);
        assert_eq!(get(&aws.values(), "db.password"), Some("p-456"));
        assert_eq!(get(&aws.values(), "note"), Some("just-text"));
        assert_eq!(get(&aws.values(), "$secrets.note"), Some("just-text"));
        std::fs::remove_file(file).unwrap();

        let (mut azure, file) = source(
            "azure-key-vault",
            &[("kv", "myvault"), ("bad", "evil.com/#")],
            &format!(
                "AZURE_TENANT_ID=tenant1\nAZURE_CLIENT_ID=c\nAZURE_CLIENT_SECRET=c+s\n\
                 AZURE_AUTHORITY_HOST={url}\n"
            ),
        );
        azure.stand_in = Some(url.clone());
        let errors = azure.ensure(&client, &variables).await;
        assert_eq!(errors, ["bad: `evil.com/#` is not a Key Vault name"]);
        let values = azure.values();
        assert_eq!(get(&values, "kv.first"), Some("a-1"));
        assert_eq!(get(&values, "kv.second"), Some("a-2"));
        assert_eq!(values.len(), 4, "{values:?}");
        std::fs::remove_file(file).unwrap();

        let (none, file) = source("aws-secrets-manager", &[("a", "b")], "X=1\n");
        let errors = none.ensure(&client, &variables).await;
        assert!(
            errors[0].contains("BRUNO_AWS_SECRETS_MANAGER_REGION"),
            "{errors:?}"
        );
        std::fs::remove_file(file).unwrap();
    }

    #[tokio::test]
    async fn fetches_from_google() {
        let server = serve::start(0, |i| async move { answer(i) }).await.unwrap();
        let client = Client::builder().build().unwrap();
        // A small key made for this run, on one line as Bruno exports it.
        let key = rsa::RsaPrivateKey::new(&mut rand::thread_rng(), 1024)
            .unwrap()
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .unwrap()
            .replace('\n', "\\n");
        let (mut google, file) = source(
            "gcp-secrets-manager",
            &[("app", "my-proj"), ("bad", "a/../b")],
            &format!(
                "BRUNO_GCP_SECRETS_MANAGER_CLIENT_EMAIL=a@b.iam.gserviceaccount.com\n\
                 BRUNO_GCP_SECRETS_MANAGER_PRIVATE_KEY=\"{key}\"\n"
            ),
        );
        google.stand_in = Some(server.url());
        let errors = google.ensure(&client, &Variables::new()).await;
        assert_eq!(errors, ["bad: `a/../b` is not a Google Cloud project id"]);
        let values = google.values();
        assert_eq!(get(&values, "app.api-key"), Some("k-1"));
        assert_eq!(get(&values, "app.db.password"), Some("p-2"));
        assert_eq!(get(&values, "$secrets.app.db.password"), Some("p-2"));
        std::fs::remove_file(file).unwrap();
    }

    /// A shell script stands in for the 1Password CLI.
    #[cfg(unix)]
    #[tokio::test]
    async fn reads_from_one_password() {
        use std::os::unix::fs::PermissionsExt as _;

        let op = std::env::temp_dir().join(format!("brusso-op-{}", std::process::id()));
        std::fs::write(
            &op,
            "#!/bin/sh\n[ \"$OP_SERVICE_ACCOUNT_TOKEN\" = ops_t ] || exit 2\n\
             case \"$3\" in op://Eng/db/password) printf 'pw 1' ;; \
             *) echo 'item not found' >&2; exit 1 ;; esac\n",
        )
        .unwrap();
        std::fs::set_permissions(&op, std::fs::Permissions::from_mode(0o700)).unwrap();
        let client = Client::builder().build().unwrap();
        let (mut one, file) = source(
            "one-password",
            &[
                ("db_pass", "op://Eng/db/password"),
                ("gone", "op://Eng/no/field"),
                ("flag", "--help"),
            ],
            "BRUNO_ONE_PASSWORD_SERVICE_ACCOUNT_TOKEN=ops_t\n",
        );
        one.op = Some(op.clone());
        let errors = one.ensure(&client, &Variables::new()).await;
        assert_eq!(
            errors,
            [
                "gone: item not found",
                "flag: `--help` is not an op:// reference"
            ]
        );
        assert_eq!(get(&one.values(), "db_pass"), Some("pw 1"));
        std::fs::remove_file(file).unwrap();
        std::fs::remove_file(op).unwrap();
    }

    #[test]
    fn the_environment_block_in_both_formats() {
        let yml = "name: e\nvariables:\n  - name: a\n    value: \"1\"\nexternalSecrets:\n  \
                   type: aws-secrets-manager\n  variables:\n    - name: db\n      \
                   secretName: x/y\n    - name: off\n      secretName: z\n      disabled: true\n";
        let mut doc = crate::yml::read(yml).unwrap();
        let mut external = External::of(&doc).unwrap();
        assert_eq!(external.provider, "aws-secrets-manager");
        assert_eq!(external.entries.len(), 2);
        assert_eq!(external.entries[0].value, "x/y");
        assert!(!external.entries[1].enabled);

        external.provider = "azure-key-vault".into();
        external.entries.truncate(1);
        external.entries[0].value = "myvault".into();
        External::put(Some(&external), &mut doc);
        let text = crate::yml::write(&doc, yml).unwrap();
        assert!(text.contains("type: azure-key-vault") && text.contains("vaultName: myvault"));
        assert!(
            !text.contains("secretName") && text.contains("value: \"1\""),
            "{text}"
        );
        assert_eq!(
            External::of(&crate::yml::read(&text).unwrap()),
            Some(external.clone())
        );

        External::put(None, &mut doc);
        let text = crate::yml::write(&doc, yml).unwrap();
        assert!(!text.contains("externalSecrets"), "{text}");

        // As Bruno's writer lays a .bru environment out.
        let bru = "vars {\n  a: 1\n}\nvars:externalsecrets:hashicorp-vault-server {\n  \
                   db: x/y\n  ~off: z\n}\n";
        let mut doc = brusso_bru::parse(bru).unwrap();
        let external = External::of(&doc).unwrap();
        assert_eq!(external.provider, "hashicorp-vault-server");
        assert!(external.entries[0].enabled && !external.entries[1].enabled);
        External::put(Some(&external), &mut doc);
        let read = brusso_bru::parse(&doc.to_bru().unwrap()).unwrap();
        assert_eq!(External::of(&read), Some(external));
    }
}
