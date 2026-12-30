//! Authentication that needs the finished request, or a conversation with the
//! server, before it can be added.

mod awsv4;
mod digest;
mod edgegrid;
mod ntlm;
mod oauth1;
mod oauth2;

pub use awsv4::AwsV4;
pub use digest::Digest;
pub use edgegrid::EdgeGrid;
pub use ntlm::Ntlm;
pub use oauth1::OAuth1;
pub use oauth2::{Browser, ExtraParam, Grant, OAuth2, OAuth2Error, Step, Token, TokenStore};

pub(crate) use oauth2::fetch_token;

/// Everything here has had its variables filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Auth {
    Digest(Digest),
    Ntlm(Ntlm),
    AwsV4(AwsV4),
    OAuth1(Box<OAuth1>),
    OAuth2(Box<OAuth2>),
    EdgeGrid(Box<EdgeGrid>),
}

/// A request as it is about to leave, for the schemes that sign it.
pub(crate) struct Outgoing<'a> {
    pub method: &'a str,
    pub url: &'a mut url::Url,
    pub headers: &'a mut Vec<(String, String)>,
    pub body: &'a mut Vec<u8>,
}

impl Outgoing<'_> {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn set_header(&mut self, name: &str, value: String) {
        self.headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
        self.headers.push((name.to_string(), value));
    }

    /// `host`, with the port only when it is not the scheme's own.
    pub fn host(&self) -> String {
        let host = self.url.host_str().unwrap_or_default();
        match self.url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_string(),
        }
    }
}

/// Signs the request in place. Schemes that answer a challenge do nothing here.
pub(crate) fn sign(auth: &Auth, request: &mut Outgoing<'_>) -> Result<(), String> {
    match auth {
        Auth::AwsV4(aws) => aws.sign(request, &crate::util::Utc::now()),
        Auth::OAuth1(oauth) => oauth.sign(request),
        Auth::EdgeGrid(edge) => edge.sign(request),
        Auth::Digest(_) | Auth::Ntlm(_) | Auth::OAuth2(_) => Ok(()),
    }
}
