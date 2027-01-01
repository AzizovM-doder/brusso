//! Client certificates and the proxy, as `bruno.json` and
//! `opencollection.yml` describe them.

use std::path::Path;

use brusso_http::{
    identity_from_pem, identity_from_pkcs12, interpolate, ClientCertificate, Network, ProxyChoice,
    Variables,
};
use serde_json::{json, Value};

use crate::format::Format;
use crate::yml;

/// One entry of the collection's certificate list, variables not filled in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CertConfig {
    pub domain: String,
    /// The PFX file, or the PEM certificate.
    pub file: String,
    /// The PEM key; empty for PFX.
    pub key: String,
    pub pfx: bool,
    pub passphrase: String,
    pub disabled: bool,
}

/// How a collection reaches the network.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkConfig {
    pub certificates: Vec<CertConfig>,
    pub proxy: ProxyConfig,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyMode {
    /// The application's setting, otherwise the system's.
    Inherit,
    Off,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyConfig {
    pub mode: ProxyMode,
    pub protocol: String,
    pub hostname: String,
    pub port: String,
    pub username: String,
    pub password: String,
    pub auth: bool,
    pub bypass: String,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        ProxyConfig {
            mode: ProxyMode::Inherit,
            protocol: "http".to_string(),
            hostname: String::new(),
            port: String::new(),
            username: String::new(),
            password: String::new(),
            auth: false,
            bypass: String::new(),
        }
    }
}

fn text(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn certificate(entry: &Value) -> CertConfig {
    let kind = text(entry, "type");
    let pfx = kind == "pfx" || kind == "pkcs12";
    let first = |keys: [&str; 2]| {
        keys.iter()
            .map(|key| text(entry, key))
            .find(|v| !v.is_empty())
            .unwrap_or_default()
    };
    CertConfig {
        domain: text(entry, "domain"),
        file: if pfx {
            first(["pfxFilePath", "pkcs12FilePath"])
        } else {
            first(["certFilePath", "certificateFilePath"])
        },
        key: if pfx {
            String::new()
        } else {
            first(["keyFilePath", "privateKeyFilePath"])
        },
        pfx,
        passphrase: text(entry, "passphrase"),
        disabled: flag(entry, "disabled"),
    }
}

/// The certificates of a file for `--client-cert-config`, in the shape `bru`
/// takes: `{"enabled": true, "certs": [...]}`.
pub fn certificates_from_file(path: &Path) -> Result<Vec<CertConfig>, String> {
    let source = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let value: Value = serde_json::from_str(&source)
        .map_err(|e| format!("{} is not valid JSON: {e}", path.display()))?;
    let certs = value
        .get("certs")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{} has no `certs` list", path.display()))?;
    if value.get("enabled").and_then(Value::as_bool) != Some(true) {
        return Ok(Vec::new());
    }
    Ok(certs.iter().map(certificate).collect())
}

/// Reads the `proxy` object, in today's shape or the older one with `enabled`.
fn proxy(value: &Value) -> ProxyConfig {
    let (mode, config) = match value.get("enabled") {
        Some(Value::Bool(true)) => (ProxyMode::Custom, value),
        Some(Value::Bool(false)) => (ProxyMode::Off, value),
        Some(_) => (ProxyMode::Inherit, value),
        None => {
            let mode = if flag(value, "disabled") {
                ProxyMode::Off
            } else if value.get("inherit").and_then(Value::as_bool) == Some(false) {
                ProxyMode::Custom
            } else {
                ProxyMode::Inherit
            };
            (mode, value.get("config").unwrap_or(&Value::Null))
        }
    };
    let auth = config.get("auth").unwrap_or(&Value::Null);
    let username = text(auth, "username");
    let on = match auth.get("enabled") {
        Some(enabled) => enabled.as_bool() == Some(true),
        None => !flag(auth, "disabled") && !username.is_empty(),
    };
    let protocol = text(config, "protocol");
    ProxyConfig {
        mode,
        protocol: if protocol.is_empty() {
            "http".to_string()
        } else {
            protocol
        },
        hostname: text(config, "hostname"),
        port: text(config, "port"),
        username,
        password: text(auth, "password"),
        auth: on,
        bypass: text(config, "bypassProxy"),
    }
}

/// The network settings of the collection in `root`; a missing or broken file
/// gives the defaults.
pub fn read(root: &Path) -> NetworkConfig {
    let yml = Format::of_collection(root) == Format::Yml;
    let name = if yml {
        "opencollection.yml"
    } else {
        "bruno.json"
    };
    let source = std::fs::read_to_string(root.join(name)).unwrap_or_default();
    let value: Value = if yml {
        serde_yaml_ng::from_str(&source).unwrap_or_default()
    } else {
        serde_json::from_str(&source).unwrap_or_default()
    };
    parse(&value, yml)
}

fn parse(value: &Value, yml: bool) -> NetworkConfig {
    let top = if yml {
        value.get("config").unwrap_or(&Value::Null)
    } else {
        value
    };
    let certificates = if yml {
        top.get("clientCertificates")
    } else {
        top.pointer("/clientCertificates/certs")
    };
    NetworkConfig {
        certificates: certificates
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(certificate)
            .collect(),
        proxy: top.get("proxy").map(proxy).unwrap_or_default(),
    }
}

/// The `proxy` object both formats use.
fn proxy_value(config: &ProxyConfig) -> Value {
    let port = config
        .port
        .parse::<u16>()
        .map_or_else(|_| Value::from(config.port.as_str()), Value::from);
    let mut value = json!({
        "inherit": config.mode != ProxyMode::Custom,
        "config": {
            "protocol": config.protocol,
            "hostname": config.hostname,
            "port": port,
            "auth": { "username": config.username, "password": config.password },
            "bypassProxy": config.bypass,
        },
    });
    if config.mode == ProxyMode::Off {
        value["disabled"] = Value::Bool(true);
    }
    if !config.auth {
        value["config"]["auth"]["disabled"] = Value::Bool(true);
    }
    value
}

fn certificate_value(certificate: &CertConfig, yml: bool) -> Value {
    let mut value = json!({
        "domain": certificate.domain,
        "type": match (certificate.pfx, yml) {
            (false, false) => "cert",
            (false, true) => "pem",
            (true, false) => "pfx",
            (true, true) => "pkcs12",
        },
    });
    match (certificate.pfx, yml) {
        (false, false) => {
            value["certFilePath"] = certificate.file.as_str().into();
            value["keyFilePath"] = certificate.key.as_str().into();
        }
        (false, true) => {
            value["certificateFilePath"] = certificate.file.as_str().into();
            value["privateKeyFilePath"] = certificate.key.as_str().into();
        }
        (true, false) => value["pfxFilePath"] = certificate.file.as_str().into(),
        (true, true) => value["pkcs12FilePath"] = certificate.file.as_str().into(),
    }
    value["passphrase"] = certificate.passphrase.as_str().into();
    if certificate.disabled {
        value["disabled"] = Value::Bool(true);
    }
    value
}

/// Writes the settings into `bruno.json` or `opencollection.yml`, keeping the
/// rest of the file.
pub fn save(root: &Path, config: &NetworkConfig) -> Result<(), String> {
    let yml = Format::of_collection(root) == Format::Yml;
    let path = root.join(if yml {
        "opencollection.yml"
    } else {
        "bruno.json"
    });
    let source = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let default = config.proxy == ProxyConfig::default();
    let proxy = (!default).then(|| proxy_value(&config.proxy));
    let certificates: Vec<Value> = config
        .certificates
        .iter()
        .map(|c| certificate_value(c, yml))
        .collect();
    let text = if yml {
        let convert = |value: Value| serde_yaml_ng::to_value(value).map_err(|e| e.to_string());
        let proxy = proxy.map(convert).transpose()?;
        let certificates = (!certificates.is_empty())
            .then(|| convert(Value::Array(certificates)))
            .transpose()?;
        yml::set_network(&source, proxy, certificates)?
    } else {
        let mut value: Value =
            serde_json::from_str(&source).map_err(|e| format!("bruno.json: {e}"))?;
        let object = value
            .as_object_mut()
            .ok_or("bruno.json does not hold an object")?;
        match proxy {
            Some(proxy) => {
                object.insert("proxy".to_string(), proxy);
            }
            None => {
                object.shift_remove("proxy");
            }
        }
        if certificates.is_empty() {
            object.shift_remove("clientCertificates");
        } else {
            object.insert(
                "clientCertificates".to_string(),
                json!({ "enabled": true, "certs": certificates }),
            );
        }
        format!("{value:#}\n")
    };
    crate::save::replace(&path, &source, &text).map_err(|e| e.to_string())
}

impl NetworkConfig {
    /// Fills in the variables and reads the certificate files. A file that
    /// cannot be read fails only the requests its domain matches.
    pub fn resolve(&self, root: &Path, variables: &Variables) -> Network {
        let fill = |text: &str| interpolate(text, variables).text;
        let read = |path: &str| -> Result<Vec<u8>, String> {
            let path = fill(path);
            // `join` keeps an absolute path as it is.
            std::fs::read(root.join(&path)).map_err(|e| format!("cannot read {path}: {e}"))
        };
        let pem = |path: &str| -> Result<String, String> {
            String::from_utf8(read(path)?).map_err(|_| format!("{path} is not a PEM file"))
        };
        let certificates = self
            .certificates
            .iter()
            .filter(|c| !c.disabled)
            .map(|c| {
                let passphrase = fill(&c.passphrase);
                let identity = if c.pfx {
                    read(&c.file).and_then(|data| identity_from_pkcs12(&data, &passphrase))
                } else {
                    pem(&c.file).and_then(|cert| {
                        pem(&c.key).and_then(|key| identity_from_pem(&cert, &key, &passphrase))
                    })
                };
                ClientCertificate {
                    domain: fill(&c.domain),
                    identity,
                }
            })
            .collect();
        let config = &self.proxy;
        let proxy = match config.mode {
            ProxyMode::Inherit => ProxyChoice::Inherit,
            ProxyMode::Off => ProxyChoice::Off,
            ProxyMode::Custom => {
                let host = fill(&config.hostname);
                let port = fill(&config.port);
                // The proxy looks the name up, as Bruno's SOCKS agent does.
                let protocol = match fill(&config.protocol).as_str() {
                    "socks5" | "socks" => "socks5h".to_string(),
                    "socks4" => "socks4a".to_string(),
                    other => other.to_string(),
                };
                let mut url = format!("{protocol}://{host}");
                if !port.is_empty() {
                    url.push(':');
                    url.push_str(&port);
                }
                // A proxy that cannot be parsed fails the request, rather than
                // letting it go out directly.
                ProxyChoice::Custom {
                    url,
                    username: if config.auth {
                        fill(&config.username)
                    } else {
                        String::new()
                    },
                    password: if config.auth {
                        fill(&config.password)
                    } else {
                        String::new()
                    },
                    bypass: fill(&config.bypass),
                }
            }
        };
        Network {
            certificates,
            proxy,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn writes_what_it_reads_and_keeps_the_rest() {
        let config = NetworkConfig {
            certificates: vec![
                CertConfig {
                    domain: "a.test".into(),
                    file: "c.pem".into(),
                    key: "k.pem".into(),
                    ..CertConfig::default()
                },
                CertConfig {
                    domain: "b.test".into(),
                    file: "d.p12".into(),
                    pfx: true,
                    passphrase: "{{pass}}".into(),
                    ..CertConfig::default()
                },
            ],
            proxy: ProxyConfig {
                mode: ProxyMode::Custom,
                hostname: "proxy.test".into(),
                port: "8080".into(),
                username: "u".into(),
                password: "p".into(),
                auth: true,
                bypass: "localhost".into(),
                ..ProxyConfig::default()
            },
        };
        for (name, source, kept) in [
            (
                "bruno.json",
                "{\"version\":\"1\",\"name\":\"x\"}",
                "\"version\": \"1\",\n  \"name\": \"x\"",
            ),
            (
                "opencollection.yml",
                "opencollection: 1.0.0\ninfo:\n  name: x\n",
                "name: x",
            ),
        ] {
            let root = std::env::temp_dir().join(format!(
                "brusso-net-{}-{}",
                std::process::id(),
                name.len()
            ));
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(root.join(name), source).unwrap();
            save(&root, &config).unwrap();
            assert_eq!(read(&root), config);
            let written = std::fs::read_to_string(root.join(name)).unwrap();
            assert!(written.contains(kept), "{written}");
            save(&root, &NetworkConfig::default()).unwrap();
            assert_eq!(read(&root), NetworkConfig::default());
            std::fs::remove_dir_all(&root).unwrap();
        }
    }

    #[test]
    fn reads_both_formats_and_the_old_proxy_shape() {
        let bru = parse(
            &json!({
                "proxy": { "inherit": false, "config": {
                    "protocol": "socks5", "hostname": "p", "port": 1080,
                    "auth": { "username": "u", "password": "s" }, "bypassProxy": "localhost"
                }},
                "clientCertificates": { "certs": [
                    { "domain": "a.test", "type": "cert", "certFilePath": "c", "keyFilePath": "k" },
                    { "domain": "b.test", "type": "pfx", "pfxFilePath": "p", "passphrase": "x" }
                ]}
            }),
            false,
        );
        let yml = parse(
            &json!({ "config": {
                "proxy": { "inherit": false, "config": {
                    "protocol": "socks5", "hostname": "p", "port": 1080,
                    "auth": { "username": "u", "password": "s" }, "bypassProxy": "localhost"
                }},
                "clientCertificates": [
                    { "domain": "a.test", "type": "pem",
                      "certificateFilePath": "c", "privateKeyFilePath": "k" },
                    { "domain": "b.test", "type": "pkcs12", "pkcs12FilePath": "p",
                      "passphrase": "x" }
                ]
            }}),
            true,
        );
        assert_eq!(bru, yml);
        assert_eq!(bru.proxy.mode, ProxyMode::Custom);
        assert_eq!(bru.proxy.port, "1080");
        assert!(bru.proxy.auth);
        assert!(bru.certificates[1].pfx);

        let old = parse(
            &json!({ "proxy": { "enabled": true, "hostname": "p",
                "auth": { "enabled": false, "username": "u" } } }),
            false,
        );
        assert_eq!(old.proxy.mode, ProxyMode::Custom);
        assert!(!old.proxy.auth);
        let off = parse(&json!({ "proxy": { "disabled": true } }), false);
        assert_eq!(off.proxy.mode, ProxyMode::Off);
        assert_eq!(parse(&json!({}), false).proxy.mode, ProxyMode::Inherit);
    }
}
