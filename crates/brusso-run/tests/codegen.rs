//! Generated code, run for real where the tool is installed: what it sends must
//! be what Brusso would send.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::{Arc, Mutex};

use brusso_http::{Body, Part, PartData, Request};
use brusso_run::codegen::{generate, Language};

/// Request line, the `x-*`, `content-type` and `authorization` headers, body.
type Seen = Arc<Mutex<Vec<(String, Vec<String>, String)>>>;

fn serve() -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Seen = Seen::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let first = line.trim().to_string();
            let mut headers = Vec::new();
            let mut length = 0;
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                let header = header.trim();
                if header.is_empty() {
                    break;
                }
                let (name, value) = header.split_once(':').unwrap_or((header, ""));
                let name = name.to_ascii_lowercase();
                if name == "content-length" {
                    length = value.trim().parse().unwrap();
                }
                if name.starts_with("x-") || name == "authorization" || name == "content-type" {
                    headers.push(format!("{name}: {}", value.trim()));
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            headers.sort();
            log.lock()
                .unwrap()
                .push((first, headers, String::from_utf8_lossy(&body).into_owned()));
            let _ = reader
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok");
        }
    });
    (url, seen)
}

fn installed(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .output()
        .is_ok_and(|o| o.status.success())
}

/// `test` keeps the two tests, which run at once, out of each other's folders.
fn run(test: &str, language: Language, code: &str) -> Option<()> {
    let folder = std::env::temp_dir().join(format!(
        "brusso-code-{}-{test}-{language:?}",
        std::process::id()
    ));
    std::fs::create_dir_all(&folder).unwrap();
    let mut command = match language {
        Language::Curl if installed("curl", &["--version"]) => {
            std::fs::write(folder.join("s.sh"), code).unwrap();
            let mut c = Command::new("sh");
            c.arg(folder.join("s.sh"));
            c
        }
        Language::Fetch if installed("node", &["-v"]) => {
            std::fs::write(folder.join("s.mjs"), code).unwrap();
            let mut c = Command::new("node");
            c.arg(folder.join("s.mjs"));
            c
        }
        Language::Python if installed("python3", &["-I", "-c", "import requests"]) => {
            std::fs::write(folder.join("s.py"), code).unwrap();
            let mut c = Command::new("python3");
            c.arg("-I").arg(folder.join("s.py"));
            c
        }
        Language::Go if installed("go", &["version"]) => {
            std::fs::write(folder.join("s.go"), code).unwrap();
            let mut c = Command::new("go");
            c.arg("run").arg(folder.join("s.go"));
            c
        }
        _ => return None,
    };
    for name in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"] {
        command.env_remove(name);
    }
    let output = command.output().unwrap();
    let _ = std::fs::remove_dir_all(&folder);
    assert!(
        output.status.success(),
        "{language:?}: {}\n{code}",
        String::from_utf8_lossy(&output.stderr)
    );
    Some(())
}

const AWKWARD: &str = "it's \"quoted\" $HOME `id` \\n {{x}} Тоҷикӣ";

#[test]
fn generated_code_sends_the_same_request() {
    let (url, seen) = serve();
    let request = Request {
        method: "PUT".into(),
        url: format!("{url}/a%20b?q=1&r=%27"),
        headers: vec![
            ("content-type".into(), "text/plain".into()),
            ("x-awkward".into(), "it's \"q\" $HOME `id`".into()),
            ("authorization".into(), "Bearer abc".into()),
        ],
        body: Some(Body::Bytes(format!("{AWKWARD}\nsecond line").into_bytes())),
        ..Request::default()
    };
    let mut ran = Vec::new();
    for language in Language::ALL {
        let code = generate(&request, language);
        if run("body", language, &code).is_some() {
            ran.push(language);
            let (first, headers, body) = seen.lock().unwrap().pop().unwrap();
            assert_eq!(first, "PUT /a%20b?q=1&r=%27 HTTP/1.1", "{code}");
            assert_eq!(
                headers,
                [
                    "authorization: Bearer abc",
                    "content-type: text/plain",
                    "x-awkward: it's \"q\" $HOME `id`",
                ],
                "{code}"
            );
            assert_eq!(body, format!("{AWKWARD}\nsecond line"), "{code}");
        }
    }
    eprintln!("ran: {ran:?}");
    assert!(ran.contains(&Language::Curl));
}

#[test]
fn generated_forms_send_text_and_files() {
    let (url, seen) = serve();
    let file = std::env::temp_dir().join(format!("brusso-code-{}.txt", std::process::id()));
    std::fs::write(&file, "from the file").unwrap();
    let request = Request {
        method: "POST".into(),
        url,
        headers: vec![(
            "content-type".into(),
            "multipart/form-data; boundary=zzz".into(),
        )],
        body: Some(Body::Multipart {
            boundary: "zzz".into(),
            parts: vec![
                Part {
                    name: "text".into(),
                    content_type: None,
                    data: PartData::Text("@not-a-file;type=x".into()),
                },
                Part {
                    name: "upload".into(),
                    content_type: Some("text/csv".into()),
                    data: PartData::File(file.clone()),
                },
            ],
        }),
        ..Request::default()
    };
    for language in Language::ALL {
        let code = generate(&request, language);
        if run("form", language, &code).is_some() {
            let sent = seen.lock().unwrap().pop();
            let (_, headers, body) =
                sent.unwrap_or_else(|| panic!("{language:?} sent nothing:\n{code}"));
            assert!(
                headers[0].starts_with("content-type: multipart/form-data; boundary="),
                "{headers:?}"
            );
            for part in ["name=\"text\"", "@not-a-file;type=x", "from the file"] {
                assert!(body.contains(part), "{language:?}: {body}");
            }
        }
    }
    let _ = std::fs::remove_file(file);
}
