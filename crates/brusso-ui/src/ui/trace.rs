//! What the Dev Tools keep: lines of the console and requests that went out.

use std::time::SystemTime;

use brusso_run::Outcome;

/// Lines and requests kept, the oldest going first.
const KEPT: usize = 500;
/// How much of a body is kept for the details.
const BODY: usize = 64 * 1024;

pub struct Line {
    pub time: SystemTime,
    /// `log`, `info`, `warn`, `error` or `debug`.
    pub level: String,
    pub text: String,
}

#[derive(Clone)]
pub struct Exchange {
    pub time: SystemTime,
    pub method: String,
    pub url: String,
    /// `None` if there was no response.
    pub status: Option<u16>,
    pub status_text: String,
    pub millis: Option<u128>,
    pub size: Option<usize>,
    pub request_headers: Vec<(String, String)>,
    pub request_body: String,
    pub response_headers: Vec<(String, String)>,
    pub response_body: String,
}

#[derive(Default)]
pub struct Trace {
    pub console: Vec<Line>,
    pub network: Vec<Exchange>,
}

impl Trace {
    pub fn record(&mut self, outcome: &Outcome) {
        let time = SystemTime::now();
        let mut say = |level: &str, text: String| {
            self.console.push(Line {
                time,
                level: level.to_string(),
                text,
            });
        };
        for log in &outcome.logs {
            say(&log.level, log.text.clone());
        }
        for warning in &outcome.warnings {
            say("warn", warning.clone());
        }
        for error in outcome.error.iter().chain(&outcome.script_errors) {
            say("error", error.clone());
        }
        if let Some(sent) = &outcome.sent {
            let response = outcome.response.as_ref();
            self.network.push(Exchange {
                time,
                method: sent.method.clone(),
                url: sent.url.clone(),
                status: response.map(|r| r.status),
                status_text: response.map_or_else(String::new, |r| r.status_text.clone()),
                millis: response.map(|r| r.elapsed_ms()),
                size: response.map(|r| r.size()),
                request_headers: sent.headers.clone(),
                request_body: cut(sent.body.as_bytes()),
                response_headers: response.map_or_else(Vec::new, |r| r.headers.clone()),
                response_body: response.map_or_else(String::new, |r| cut(&r.body)),
            });
        }
        let lines = self.console.len().saturating_sub(KEPT);
        self.console.drain(..lines);
        let requests = self.network.len().saturating_sub(KEPT);
        self.network.drain(..requests);
    }

    /// How many errors the console holds, shown beside "Dev Tools".
    pub fn errors(&self) -> usize {
        self.console.iter().filter(|l| l.level == "error").count()
    }
}

fn cut(body: &[u8]) -> String {
    let shown = &body[..body.len().min(BODY)];
    if shown.iter().take(8192).any(|&b| b == 0) {
        return "(binary)".to_string();
    }
    String::from_utf8_lossy(shown).into_owned()
}

/// The time of day where the computer is, to the millisecond.
pub fn clock(time: SystemTime) -> String {
    jiff::Timestamp::try_from(time)
        .map(|at| {
            at.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%H:%M:%S%.3f")
                .to_string()
        })
        .unwrap_or_default()
}
