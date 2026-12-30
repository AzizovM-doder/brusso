use std::sync::Arc;

use brusso_script::{
    run, Host, Input, Job, NoHost, Output, ScriptRequest, ScriptResponse, Variable,
};
use serde_json::json;

fn input() -> Input {
    Input {
        req: ScriptRequest {
            name: "Get users".into(),
            method: "GET".into(),
            url: "{{base}}/users".into(),
            headers: vec![("Accept".into(), "application/json".into())],
            ..ScriptRequest::default()
        },
        res: Some(ScriptResponse {
            status: 200,
            status_text: "OK".into(),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: r#"{"id":7,"name":"Ali","tags":["a","b"],"nested":{"ok":true}}"#.into(),
            response_time: 12,
            size: 60,
            url: "http://x/users".into(),
        }),
        ..Input::default()
    }
}

fn script(code: &str) -> Output {
    let job = Job {
        scripts: vec![code.to_string()],
        ..Job::default()
    };
    run(&input(), &job, Arc::new(NoHost))
}

fn pairs(list: &[(&str, &str)]) -> Vec<Variable> {
    list.iter()
        .map(|(name, value)| Variable {
            name: name.to_string(),
            value: value.to_string(),
        })
        .collect()
}

#[test]
fn a_script_changes_the_request_and_variables() {
    let out = script(
        "req.setHeader('x-id', '1'); req.setUrl('http://y'); req.setMethod('post');\n\
         req.setBody({a: 1}); req.setTimeout(500);\n\
         bru.setVar('n', 5); bru.setEnvVar('token', 'abc'); console.log('hi', {a: 1});",
    );
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(out.url.as_deref(), Some("http://y"));
    assert_eq!(out.method.as_deref(), Some("POST"));
    assert_eq!(out.headers.unwrap().len(), 2);
    assert_eq!(out.body.as_deref(), Some("{\n  \"a\": 1\n}"));
    assert_eq!(out.timeout, Some(500));
    assert_eq!(out.vars.runtime["n"], json!(5));
    assert_eq!(out.vars.env["token"], json!("abc"));
    assert_eq!(out.logs[0].text, "hi {\"a\":1}");
}

#[test]
fn an_untouched_request_stays_untouched() {
    let out = script("const x = req.getUrl(); req.getBody();");
    assert!(out.url.is_none() && out.headers.is_none() && out.body.is_none());
    assert!(out.timeout.is_none() && out.max_redirects.is_none());
}

#[test]
fn tests_report_passes_and_failures() {
    let out = script(
        "test('status', () => expect(res.getStatus()).to.equal(200));\n\
         test('name', () => expect(res.body.name).to.equal('Vali'));\n\
         test('async', async () => { await bru.sleep(1); expect(res('nested.ok')).to.be.true; });\n\
         test('json', () => { expect(res.body).to.be.json; expect(res.body).to.have.jsonBody('tags[1]', 'b'); });",
    );
    let statuses: Vec<_> = out.results.iter().map(|r| r.status.as_str()).collect();
    assert_eq!(
        statuses,
        ["pass", "fail", "pass", "pass"],
        "{:?}",
        out.results
    );
    assert!(out.results[1].error.as_deref().unwrap().contains("Vali"));
}

#[test]
fn assertions_and_response_variables() {
    let job = Job {
        variables: pairs(&[("userId", "res.body.id"), ("bad", "res.nope.x")]),
        assertions: pairs(&[
            ("res.status", "eq 200"),
            ("res.status", "200"),
            ("res.body.id", "gt 5"),
            ("res.body.id", "between 1, 9"),
            ("res.body.name", "startsWith A"),
            ("res.body.name", "matches ^A.i$"),
            ("res.body.tags", "length 2"),
            ("res.body.id", "eq {{userId}}"),
            ("res.body.name", "in Ali, Vali"),
            ("res.body.name", "isString"),
            ("res.body.missing", "isUndefined"),
            ("res.body.nested", "isJson"),
            ("res.body.id", "neq 7"),
        ]),
        ..Job::default()
    };
    let out = run(&input(), &job, Arc::new(NoHost));
    assert_eq!(out.vars.runtime["userId"], json!(7));
    assert_eq!(out.errors.len(), 1, "{:?}", out.errors);
    let failed: Vec<_> = out.results.iter().filter(|r| !r.passed()).collect();
    assert_eq!(failed.len(), 1, "{:?}", out.results);
    assert!(failed[0].description.contains("neq 7"));
}

#[test]
fn errors_and_endless_loops_are_reported() {
    let out = script("throw new TypeError('boom')");
    assert_eq!(out.errors[0].to_string(), "TypeError: boom");
    let out = script("this is not javascript");
    assert_eq!(out.errors.len(), 1);
    let out = script("await new Promise(() => {})");
    assert!(out.errors[0].message.contains("never"), "{:?}", out.errors);
}

#[test]
fn runner_controls() {
    let out =
        script("bru.runner.skipRequest(); bru.setNextRequest(null); bru.runner.stopExecution();");
    assert!(out.skip && out.stop && out.next_set && out.next.is_none());
}

#[test]
fn libraries_can_be_required() {
    let out = script(
        "const _ = require('lodash'); const C = require('crypto-js'); const moment = require('moment');\n\
         bru.setVar('a', _.sum([1, 2])); bru.setVar('b', C.SHA256('abc').toString().slice(0, 8));\n\
         bru.setVar('c', moment.utc(0).format('YYYY')); bru.setVar('d', require('uuid').v4().length);\n\
         bru.setVar('e', btoa('hi') + atob('aGk=') + Buffer.from('é').toString('base64'));",
    );
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(out.vars.runtime["a"], json!(3));
    assert_eq!(out.vars.runtime["b"], json!("ba7816bf"));
    assert_eq!(out.vars.runtime["c"], json!("1970"));
    assert_eq!(out.vars.runtime["d"], json!(36));
    assert_eq!(out.vars.runtime["e"], json!("aGk=hiw6k="));
}

struct Echo;

impl Host for Echo {
    fn send(&self, request: &str) -> Result<String, String> {
        let request: serde_json::Value =
            serde_json::from_str(request).map_err(|e| e.to_string())?;
        Ok(
            json!({"status": 200, "statusText": "OK", "headers": {}, "body": request.to_string()})
                .to_string(),
        )
    }
}

#[test]
fn send_request_goes_through_the_host() {
    let mut start = input();
    start.vars.env.insert("base".into(), json!("http://h"));
    let job = Job {
        scripts: vec![
            "const r = await bru.sendRequest({method: 'post', url: '{{base}}/t', data: {a: 1}});\n\
             bru.setVar('url', r.data.url); bru.setVar('body', r.data.body);"
                .into(),
        ],
        ..Job::default()
    };
    let out = run(&start, &job, Arc::new(Echo));
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(out.vars.runtime["url"], json!("http://h/t"));
    assert_eq!(out.vars.runtime["body"], json!("{\"a\":1}"));
}

#[test]
fn local_modules_stay_inside_the_collection() {
    let root = std::env::temp_dir().join(format!("brusso-mod-{}", std::process::id()));
    let inside = root.join("collection/lib");
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::write(inside.join("a.js"), "module.exports = require('./b').x + 1").unwrap();
    std::fs::write(inside.join("b.js"), "exports.x = 41").unwrap();
    std::fs::write(root.join("secret.js"), "module.exports = 'leak'").unwrap();
    let mut start = input();
    start.collection_path = root.join("collection").display().to_string();
    let job = Job {
        scripts: vec!["bru.setVar('v', require('./lib/a'));\nrequire('../secret');".to_string()],
        ..Job::default()
    };
    let out = run(&start, &job, Arc::new(NoHost));
    std::fs::remove_dir_all(&root).ok();
    assert_eq!(out.vars.runtime["v"], json!(42));
    assert!(
        out.errors[0].message.contains("Cannot find module"),
        "{:?}",
        out.errors
    );
}
