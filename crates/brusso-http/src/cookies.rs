//! The cookies kept between requests, readable and editable.

use std::sync::RwLock;

use cookie_store::{CookieDomain, CookieExpiration, CookieStore, RawCookie};
use reqwest::header::HeaderValue;
use url::Url;

/// One stored cookie, as a cookie manager lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookieInfo {
    pub domain: String,
    pub path: String,
    pub name: String,
    pub value: String,
    pub secure: bool,
    pub http_only: bool,
    /// Whether it ends with the program.
    pub session: bool,
}

/// The cookie jar of a [`crate::Client`]. Clients can share one.
#[derive(Debug, Default)]
pub struct Cookies(RwLock<CookieStore>);

impl Cookies {
    /// Reads back what [`Cookies::to_json`] wrote. Anything else is an empty jar.
    pub fn from_json(json: &str) -> Self {
        let store = cookie_store::serde::json::load(json.as_bytes()).unwrap_or_default();
        Cookies(RwLock::new(store))
    }

    /// The cookies that outlive the program: unexpired, with an expiry date.
    pub fn to_json(&self) -> Option<String> {
        let mut out = Vec::new();
        cookie_store::serde::json::save(&self.read(), &mut out).ok()?;
        String::from_utf8(out).ok()
    }

    pub fn list(&self) -> Vec<CookieInfo> {
        let mut list: Vec<CookieInfo> = self
            .read()
            .iter_unexpired()
            .map(|cookie| CookieInfo {
                domain: match &cookie.domain {
                    CookieDomain::HostOnly(domain) | CookieDomain::Suffix(domain) => domain.clone(),
                    CookieDomain::NotPresent | CookieDomain::Empty => String::new(),
                },
                path: cookie.path.as_ref().to_string(),
                name: cookie.name().to_string(),
                value: cookie.value().to_string(),
                secure: cookie.secure().unwrap_or(false),
                http_only: cookie.http_only().unwrap_or(false),
                session: cookie.expires == CookieExpiration::SessionEnd,
            })
            .collect();
        list.sort_by(|a, b| (&a.domain, &a.path, &a.name).cmp(&(&b.domain, &b.path, &b.name)));
        list
    }

    /// Stores a `Set-Cookie` line as if `url` had answered with it.
    pub fn set(&self, url: &str, line: &str) -> Result<(), String> {
        let url = Url::parse(url).map_err(|e| e.to_string())?;
        self.write()
            .parse(line, &url)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn remove(&self, domain: &str, path: &str, name: &str) {
        self.write().remove(domain, path, name);
    }

    pub fn clear(&self) {
        self.write().clear();
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, CookieStore> {
        self.0
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, CookieStore> {
        self.0
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl reqwest::cookie::CookieStore for Cookies {
    fn set_cookies(&self, headers: &mut dyn Iterator<Item = &HeaderValue>, url: &Url) {
        let cookies = headers.filter_map(|value| {
            let line = std::str::from_utf8(value.as_bytes()).ok()?;
            RawCookie::parse(line.to_owned()).ok()
        });
        self.write().store_response_cookies(cookies, url);
    }

    fn cookies(&self, url: &Url) -> Option<HeaderValue> {
        let line = self
            .read()
            .get_request_values(url)
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("; ");
        if line.is_empty() {
            return None;
        }
        HeaderValue::from_str(&line).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_lists_saves_and_removes() {
        let jar = Cookies::default();
        jar.set("https://api.example.com/a/b", "sid=1; HttpOnly")
            .unwrap();
        jar.set(
            "https://api.example.com/",
            "theme=dark; Domain=example.com; Path=/; Max-Age=3600",
        )
        .unwrap();
        let list = jar.list();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].domain, "api.example.com");
        assert!(list[0].session && list[0].http_only);
        assert_eq!(list[1].domain, "example.com");

        let again = Cookies::from_json(&jar.to_json().unwrap());
        assert_eq!(again.list().len(), 1, "session cookies are not written");
        assert_eq!(again.list()[0].name, "theme");

        jar.remove("example.com", "/", "theme");
        assert_eq!(jar.list().len(), 1);
        jar.clear();
        assert!(jar.list().is_empty());
        assert!(Cookies::from_json("not json").list().is_empty());
    }
}
