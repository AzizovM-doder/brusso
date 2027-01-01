//! `brusso run` against a small local server.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use brusso_run::cli;

/// Answers `{"name": <the name query parameter>}`.
fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut length = 0;
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                if let Some(n) = header.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            let name = first
                .split_once("name=")
                .and_then(|(_, rest)| rest.split([' ', '&']).next())
                .unwrap_or_default();
            let body = format!("{{\"name\":\"{name}\"}}");
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            reader.get_mut().write_all(answer.as_bytes()).unwrap();
        }
    });
    address
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write(folder: &Path, name: &str, text: &str) {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn collection(name: &str) -> Folder {
    let root = std::env::temp_dir().join(format!("brusso-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let url = server();
    write(&root, "bruno.json", r#"{"name":"cli","version":"1"}"#);
    write(
        &root,
        "environments/local.bru",
        &format!("vars {{\n  url: {url}\n}}\nvars:secret [\n  token\n]\n"),
    );
    write(
        &root,
        "hello.bru",
        "meta {\n  name: hello\n  seq: 1\n  tags: [\n    smoke\n  ]\n}\n\n\
         get {\n  url: {{url}}/?name={{name}}\n}\n\n\
         headers {\n  Authorization: Bearer {{token}}\n  X-Key: k-{{token}}\n}\n\n\
         assert {\n  res.status: eq 200\n}\n\n\
         tests {\n  test(\"echo\", function() {\n    \
         expect(res.body.name).to.equal(String(bru.runner.iterationData.get(\"name\")));\n    \
         expect(bru.runner.iterationData.has(\"name\")).to.equal(true);\n    \
         expect(bru.runner.totalIterations).to.equal(2);\n    \
         expect(req.getExecutionMode()).to.equal(\"runner\");\n  });\n}\n",
    );
    write(
        &root,
        "inner/bad.bru",
        "meta {\n  name: bad <&>\n  seq: 1\n}\n\nget {\n  url: {{url}}/?name=x\n}\n\n\
         assert {\n  res.status: eq 500\n}\n",
    );
    Folder(root)
}

fn run(args: &[&str]) -> i32 {
    cli::run(args.iter().map(|a| a.to_string()).collect())
}

#[test]
fn runs_a_data_file_and_writes_reports_without_secrets() {
    let folder = collection("data");
    let root = &folder.0;
    write(root, "rows.csv", "\u{feff}name,age\nada, 36\n\nlin,7\n");
    let path = |name: &str| root.join(name).display().to_string();

    let code = run(&[
        &path("hello.bru"),
        "--env",
        "local",
        "--env-var",
        "token=s3cret-value",
        "--csv-file-path",
        &path("rows.csv"),
        "--reporter-json",
        &path("out.json"),
        "--reporter-junit",
        &path("out.xml"),
        "--reporter-html",
        &path("out.html"),
    ]);
    assert_eq!(code, 0);

    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
    for name in ["out.json", "out.xml", "out.html"] {
        let report = read(name);
        assert!(!report.contains("s3cret-value"), "{name}: {report}");
    }
    let report: serde_json::Value = serde_json::from_str(&read("out.json")).unwrap();
    assert_eq!(report.as_array().unwrap().len(), 2);
    let second = &report[1];
    assert_eq!(second["iterationIndex"], 1);
    assert_eq!(second["summary"]["passedRequests"], 1);
    assert_eq!(second["summary"]["passedAssertions"], 1);
    assert_eq!(second["summary"]["passedTests"], 1);
    let result = &second["results"][0];
    assert_eq!(result["response"]["data"]["name"], "lin");
    assert_eq!(result["request"]["headers"]["Authorization"], "********");
    assert_eq!(result["request"]["headers"]["X-Key"], "k-********");
    assert_eq!(result["assertionResults"][0]["lhsExpr"], "res.status");
    assert!(read("out.xml").contains("<testsuite name=\"hello\""));
    assert!(read("out.html").contains("Iteration 2"));
}

#[test]
fn fails_filters_and_reports_bad_input_by_exit_code() {
    let folder = collection("codes");
    let root = &folder.0;
    let path = |name: &str| root.join(name).display().to_string();
    write(root, "rows.json", r#"[{"name":"a"},{"name":2}]"#);
    let env = ["--env", "local", "--json-file-path"];
    let data = path("rows.json");

    // The folder inside is only run with -r, and it holds a failing request.
    assert_eq!(run(&[&path(""), env[0], env[1], env[2], &data]), 0);
    assert_eq!(run(&[&path(""), "-r", env[0], env[1], env[2], &data]), 1);
    let filtered = [
        &path(""),
        "-r",
        env[0],
        env[1],
        env[2],
        &data,
        "--tags",
        "smoke",
    ];
    assert_eq!(run(&filtered), 0);

    let failing = path("inner/bad.bru");
    let junit = path("bad.xml");
    assert_eq!(
        run(&[&failing, env[0], env[1], "--reporter-junit", &junit]),
        1
    );
    let xml = std::fs::read_to_string(&junit).unwrap();
    assert!(xml.contains("name=\"bad &lt;&amp;&gt;\""), "{xml}");
    assert!(xml.contains("failures=\"1\""), "{xml}");

    assert_eq!(run(&[&path("missing.bru")]), 5);
    assert_eq!(run(&[&path(""), "--env", "nope"]), 6);
    assert_eq!(run(&[&path(""), "--env-var", "novalue"]), 8);
    assert_eq!(
        run(&[&path(""), "--json-file-path", &path("bruno.json")]),
        10
    );
    assert_eq!(
        run(&[&path(""), "--reporter-json", &path("no/such/out.json")]),
        2
    );
    assert_eq!(run(&[&path(""), "--parallel"]), 255);
    assert_eq!(run(&["/"]), 4);
    assert_eq!(run(&["--help"]), 0);
}

#[test]
fn takes_an_environment_file_and_one_output() {
    let folder = collection("envfile");
    let root = folder.0.to_str().unwrap().to_string();
    // The url comes from `--env`, the name from the file.
    write(
        &folder.0,
        "name.bru",
        "vars {\n  name: file\n  token: t\n}\n",
    );
    write(
        &folder.0,
        "one.bru",
        "meta {\n  name: one\n}\n\nget {\n  url: {{url}}/?name={{name}}\n}\n\n\
         assert {\n  res.body.name: eq file\n}\n",
    );
    write(
        &folder.0,
        "certs.json",
        r#"{"enabled":true,"certs":[{"domain":"x","type":"cert","certFilePath":"no.pem","keyFilePath":"no.key"}]}"#,
    );
    let code = run(&[
        &format!("{root}/one.bru"),
        "--env",
        "local",
        "--env-file",
        &format!("{root}/name.bru"),
        "--client-cert-config",
        &format!("{root}/certs.json"),
        "-o",
        &format!("{root}/out.xml"),
        "-f",
        "junit",
    ]);
    assert_eq!(code, 0);
    let written = std::fs::read_to_string(folder.0.join("out.xml")).unwrap();
    assert!(written.contains("<testsuite"), "{written}");
    assert_eq!(run(&[&root, "--env-file", "/nonexistent.json"]), 6);
    assert_eq!(run(&[&root, "-o", "x", "-f", "yaml"]), 255);
}
