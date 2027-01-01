//! Runner reports: JSON (in the shape of `bru run`'s), JUnit XML and HTML.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use crate::collection::dotenv;
use crate::{Context, Progress};

const MASK: &str = "********";
/// Header values that are credentials by themselves.
const CREDENTIAL_HEADERS: [&str; 4] = [
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
];
/// Shorter secrets would blank out ordinary text.
const MIN_SECRET: usize = 3;

/// What a report leaves out. Credential headers and `secrets` are always
/// masked.
#[derive(Debug, Clone, Default)]
pub struct ReportOptions {
    /// Values replaced wherever they appear.
    pub secrets: Vec<String>,
    /// Header names left out.
    pub skip_headers: Vec<String>,
    pub skip_all_headers: bool,
    pub skip_request_body: bool,
    pub skip_response_body: bool,
}

impl ReportOptions {
    /// Masks the context's secret variables and the collection's `.env`.
    pub fn for_context(context: &Context) -> ReportOptions {
        let dotenv = context.root.iter().flat_map(|root| dotenv(root));
        ReportOptions {
            secrets: context
                .secrets
                .iter()
                .cloned()
                .chain(context.external.iter().flat_map(|s| s.values()))
                .chain(dotenv)
                .chain(
                    context
                        .global
                        .iter()
                        .filter(|(name, _)| context.global_secrets.contains(name))
                        .cloned(),
                )
                .map(|(_, value)| value)
                .collect(),
            ..ReportOptions::default()
        }
    }

    /// `text` without the secret values.
    pub fn mask(&self, text: &str) -> String {
        let mut secrets: Vec<&str> = self
            .secrets
            .iter()
            .map(String::as_str)
            .filter(|s| s.len() >= MIN_SECRET)
            .collect();
        // The longest first, so that a secret inside another one goes with it.
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        let mut text = text.to_string();
        for secret in secrets {
            text = text.replace(secret, MASK);
            let encoded = percent_encode(secret);
            if encoded != secret {
                text = text.replace(&encoded, MASK);
            }
        }
        text
    }

    fn headers(&self, headers: &[(String, String)]) -> Value {
        if self.skip_all_headers {
            return Value::Object(Map::new());
        }
        headers
            .iter()
            .filter(|(name, _)| {
                !self
                    .skip_headers
                    .iter()
                    .any(|skip| skip.eq_ignore_ascii_case(name))
            })
            .map(|(name, value)| {
                let credential = CREDENTIAL_HEADERS
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case(name));
                let value = if credential {
                    MASK.to_string()
                } else {
                    self.mask(value)
                };
                (name.clone(), Value::String(value))
            })
            .collect::<Map<_, _>>()
            .into()
    }
}

fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// How a request ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pass,
    /// An assertion or a test failed.
    Fail,
    /// No response, or a script failed.
    Error,
    Skipped,
}

impl Status {
    pub fn of(progress: &Progress) -> Status {
        let outcome = &progress.outcome;
        if outcome.skipped {
            Status::Skipped
        } else if outcome.error.is_some() || !outcome.script_errors.is_empty() {
            Status::Error
        } else if outcome.results().all(|r| r.passed()) {
            Status::Pass
        } else {
            Status::Fail
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Count {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
}

impl Count {
    fn add(&mut self, passed: bool) {
        self.total += 1;
        if passed {
            self.passed += 1;
        } else {
            self.failed += 1;
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    /// `total` counts the skipped ones too; `failed` counts errors too.
    pub requests: Count,
    pub errors: usize,
    pub skipped: usize,
    pub assertions: Count,
    pub tests: Count,
}

impl Summary {
    pub fn of<'a>(results: impl IntoIterator<Item = &'a Progress>) -> Summary {
        let mut summary = Summary::default();
        for progress in results {
            match Status::of(progress) {
                Status::Skipped => {
                    summary.requests.total += 1;
                    summary.skipped += 1;
                }
                status => {
                    summary.requests.add(status == Status::Pass);
                    summary.errors += usize::from(status == Status::Error);
                }
            }
            for result in &progress.outcome.assertions {
                summary.assertions.add(result.passed());
            }
            for result in &progress.outcome.tests {
                summary.tests.add(result.passed());
            }
        }
        summary
    }

    pub fn passed(&self) -> bool {
        self.requests.failed == 0
    }

    fn json(&self) -> Value {
        json!({
            "totalRequests": self.requests.total,
            "passedRequests": self.requests.passed,
            "failedRequests": self.requests.failed - self.errors,
            "errorRequests": self.errors,
            "skippedRequests": self.skipped,
            "totalAssertions": self.assertions.total,
            "passedAssertions": self.assertions.passed,
            "failedAssertions": self.assertions.failed,
            "totalTests": self.tests.total,
            "passedTests": self.tests.passed,
            "failedTests": self.tests.failed,
        })
    }
}

/// The request's file, relative to the collection, with `/` separators.
fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// `text` as JSON if it is JSON, otherwise as a string.
fn body(text: &str, options: &ReportOptions) -> Value {
    let text = options.mask(text);
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

fn entry(progress: &Progress, root: &Path, options: &ReportOptions) -> Value {
    let outcome = &progress.outcome;
    let file = relative(root, &progress.item.path);
    let suite = file
        .rsplit_once('.')
        .map_or(file.as_str(), |(stem, _)| stem);
    let request = match &outcome.sent {
        Some(sent) => json!({
            "method": sent.method,
            "url": options.mask(&sent.url),
            "headers": options.headers(&sent.headers),
            "data": if options.skip_request_body || sent.body.is_empty() {
                Value::Null
            } else {
                body(&sent.body, options)
            },
        }),
        None => json!({ "method": null, "url": null, "headers": {}, "data": null }),
    };
    let response = match &outcome.response {
        Some(r) => json!({
            "status": r.status,
            "statusText": r.status_text,
            "headers": options.headers(&r.headers),
            "data": if options.skip_response_body {
                Value::Null
            } else {
                body(&r.text(), options)
            },
            "responseTime": r.elapsed_ms() as u64,
        }),
        None => json!({
            "status": if outcome.skipped { "skipped" } else { "error" },
            "statusText": null,
            "headers": {},
            "data": null,
            "responseTime": 0,
        }),
    };
    let errors: Vec<String> = outcome
        .error
        .iter()
        .chain(&outcome.script_errors)
        .map(|e| options.mask(e))
        .collect();
    let result = |r: &brusso_script::TestResult| {
        json!({
            "description": options.mask(&r.description),
            "status": r.status,
            "error": r.error.as_deref().map(|e| options.mask(e)),
        })
    };
    let assertions: Vec<Value> = outcome
        .assertions
        .iter()
        .map(|r| {
            let (left, right) = r
                .description
                .split_once(": ")
                .unwrap_or((r.description.as_str(), ""));
            json!({
                "lhsExpr": options.mask(left),
                "rhsExpr": options.mask(right),
                "status": r.status,
                "error": r.error.as_deref().map(|e| options.mask(e)),
            })
        })
        .collect();
    json!({
        "test": { "filename": file },
        "request": request,
        "response": response,
        "error": if errors.is_empty() { Value::Null } else { errors.join("\n").into() },
        "status": match Status::of(progress) {
            Status::Pass => "pass",
            Status::Fail => "fail",
            Status::Error => "error",
            Status::Skipped => "skipped",
        },
        "assertionResults": assertions,
        "testResults": outcome.tests.iter().map(result).collect::<Vec<_>>(),
        "runDuration": progress.duration.as_secs_f64(),
        "name": options.mask(&progress.item.name),
        "path": file,
        "suitename": suite,
        "iterationIndex": progress.iteration,
    })
}

fn iterations(results: &[Progress]) -> impl Iterator<Item = &[Progress]> {
    results.chunk_by(|a, b| a.iteration == b.iteration)
}

/// An array with one object per iteration.
pub fn json(results: &[Progress], root: &Path, options: &ReportOptions) -> String {
    let report: Vec<Value> = iterations(results)
        .map(|run| {
            json!({
                "iterationIndex": run[0].iteration,
                "results": run.iter().map(|p| entry(p, root, options)).collect::<Vec<_>>(),
                "summary": Summary::of(run).json(),
            })
        })
        .collect();
    format!("{:#}\n", Value::Array(report))
}

/// Escapes text for XML and HTML, dropping the characters XML cannot hold.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            '\t' | '\n' | '\r' => escaped.push(c),
            '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            c => escaped.push(c),
        }
    }
    escaped
}

/// `2026-01-31T12:00:00`, in UTC.
fn timestamp(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs();
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Howard Hinnant's days-to-date, for days since 1970-01-01.
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// One `testsuite` per request; assertions and tests are its test cases.
pub fn junit(results: &[Progress], root: &Path, options: &ReportOptions) -> String {
    let now = timestamp(SystemTime::now());
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites>\n");
    for progress in results {
        let e = entry(progress, root, options);
        let text = |value: &Value| escape(value.as_str().unwrap_or_default());
        let class = text(&e["suitename"]);
        let time = progress.duration.as_secs_f64();
        let checks: Vec<(String, &Value)> = e["assertionResults"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| {
                let name = format!("{} {}", text(&a["lhsExpr"]), text(&a["rhsExpr"]));
                (name, a)
            })
            .chain(
                e["testResults"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|t| (text(&t["description"]), t)),
            )
            .collect();
        let status = Status::of(progress);
        let failures = checks.iter().filter(|(_, c)| c["status"] == "fail").count();
        let errors = usize::from(status == Status::Error);
        let skipped = usize::from(status == Status::Skipped);
        let mut cases = String::new();
        let each = time / checks.len().max(1) as f64;
        for (name, check) in &checks {
            cases.push_str(&format!(
                "    <testcase name=\"{name}\" classname=\"{class}\" time=\"{each:.3}\""
            ));
            if check["status"] == "fail" {
                cases.push_str(&format!(
                    ">\n      <failure type=\"failure\" message=\"{}\"/>\n    </testcase>\n",
                    text(&check["error"])
                ));
            } else {
                cases.push_str("/>\n");
            }
        }
        if status == Status::Error {
            cases.push_str(&format!(
                "    <testcase name=\"Test suite has no errors\" classname=\"{class}\" \
                 time=\"{time:.3}\">\n      <error type=\"error\" message=\"{}\"/>\n    \
                 </testcase>\n",
                text(&e["error"])
            ));
        }
        if status == Status::Skipped {
            cases.push_str("    <skipped message=\"Request skipped\"/>\n");
        }
        xml.push_str(&format!(
            "  <testsuite name=\"{}\" file=\"{}\" tests=\"{}\" failures=\"{failures}\" \
             errors=\"{errors}\" skipped=\"{skipped}\" time=\"{time:.3}\" timestamp=\"{now}\">\n\
             {cases}  </testsuite>\n",
            text(&e["name"]),
            text(&e["path"]),
            checks.len() + errors,
        ));
    }
    xml.push_str("</testsuites>\n");
    xml
}

const STYLE: &str = "body{font:14px system-ui,sans-serif;margin:24px;color:#222}\
table{border-collapse:collapse}td,th{border:1px solid #ddd;padding:4px 10px;text-align:right}\
details{border-bottom:1px solid #eee;padding:6px 0}summary{cursor:pointer}\
pre{background:#f6f6f6;padding:8px;overflow:auto;max-height:320px}\
.pass{color:#137a3d}.fail,.error{color:#b3261e}.skipped{color:#777}li{margin:2px 0}";

/// A page with no scripts and nothing loaded from elsewhere.
pub fn html(results: &[Progress], root: &Path, options: &ReportOptions) -> String {
    let total = Summary::of(results);
    let row = |name: &str, c: Count| {
        format!(
            "<tr><th>{name}</th><td>{}</td><td class=\"pass\">{}</td>\
             <td class=\"fail\">{}</td></tr>",
            c.total, c.passed, c.failed
        )
    };
    let mut page = format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <title>Brusso run report</title><style>{STYLE}</style></head><body>\n\
         <h1>Brusso run report</h1>\n<p>{} UTC</p>\n\
         <table><tr><th></th><th>Total</th><th>Passed</th><th>Failed</th></tr>{}{}{}</table>\n\
         <p>{} skipped</p>\n",
        timestamp(SystemTime::now()).replace('T', " "),
        row("Requests", total.requests),
        row("Assertions", total.assertions),
        row("Tests", total.tests),
        total.skipped,
    );
    for run in iterations(results) {
        page.push_str(&format!("<h2>Iteration {}</h2>\n", run[0].iteration + 1));
        for progress in run {
            let e = entry(progress, root, options);
            let text = |value: &Value| match value {
                Value::Null => String::new(),
                Value::String(s) => escape(s),
                other => escape(&format!("{other:#}")),
            };
            let status = e["status"].as_str().unwrap_or_default();
            page.push_str(&format!(
                "<details><summary><span class=\"{status}\">{status}</span> \
                 <b>{}</b> {} {} — {} {} ms</summary>\n",
                text(&e["name"]),
                text(&e["request"]["method"]),
                text(&e["request"]["url"]),
                text(&e["response"]["status"]),
                text(&e["response"]["responseTime"]),
            ));
            if !e["error"].is_null() {
                page.push_str(&format!(
                    "<pre class=\"error\">{}</pre>\n",
                    text(&e["error"])
                ));
            }
            let checks = e["assertionResults"]
                .as_array()
                .into_iter()
                .chain(e["testResults"].as_array())
                .flatten();
            page.push_str("<ul>");
            for check in checks {
                let status = check["status"].as_str().unwrap_or_default();
                let name = match check.get("description") {
                    Some(description) => text(description),
                    None => format!("{} {}", text(&check["lhsExpr"]), text(&check["rhsExpr"])),
                };
                page.push_str(&format!(
                    "<li class=\"{status}\">{status}: {name} {}</li>",
                    text(&check["error"])
                ));
            }
            page.push_str("</ul>\n");
            for (title, value) in [
                ("Request headers", &e["request"]["headers"]),
                ("Request body", &e["request"]["data"]),
                ("Response headers", &e["response"]["headers"]),
                ("Response body", &e["response"]["data"]),
            ] {
                let empty = value.is_null() || value.as_object().is_some_and(Map::is_empty);
                if !empty {
                    page.push_str(&format!("<h4>{title}</h4><pre>{}</pre>\n", text(value)));
                }
            }
            page.push_str("</details>\n");
        }
    }
    page.push_str("</body></html>\n");
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_a_utc_time() {
        let time = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        assert_eq!(timestamp(time), "2027-01-15T08:00:00");
        assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01T00:00:00");
    }
}
