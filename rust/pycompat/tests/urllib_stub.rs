//! Replays tests/fixtures/urllib.json (recorded from CPython 3.14 by tests/gen/gen.py)
//! against `pycompat::urllib`: the same stub server (here in Rust) serves the routes of
//! tests/gen/scenarios.json, each scenario runs in a fresh child process (this test binary,
//! re-executed) with the scenario's environment, and both the result (body, or exception
//! class / str / repr) and every request the stub received must equal Python's.
#![cfg(not(target_vendor = "apple"))]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openssl::ssl::{SslAcceptor, SslFiletype, SslMethod, SslStream};
use serde_json::Value;

const SPEC_VAR: &str = "PYCOMPAT_URLLIB_SPEC";

fn gen_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("gen")
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&x| char::from(x)).collect()
}

fn to_latin1(s: &str) -> Vec<u8> {
    s.chars().map(|c| c as u32 as u8).collect()
}

/// The child side: run one urlopen and print the result between markers.
#[test]
#[ignore]
fn child() {
    let Ok(spec) = std::env::var(SPEC_VAR) else {
        return;
    };
    let spec: Value = serde_json::from_str(&spec).unwrap_or(Value::Null);
    let url = spec["url"].as_str().unwrap_or("");
    let timeout = spec["timeout"].as_f64().unwrap_or(2.0);
    let r = match spec["data"].as_str() {
        Some(d) => pycompat::urllib::urlopen_request(
            url,
            Some(d.as_bytes()),
            &[("Content-Type", "application/json")],
            timeout,
        ),
        None => pycompat::urllib::urlopen(url, timeout),
    };
    let out = match r {
        Ok(body) => serde_json::json!({"ok": latin1(&body)}),
        Err(e) => serde_json::json!({"class": e.class, "str": e.msg, "repr": e.repr}),
    };
    println!("<<<{out}>>>");
}

enum S {
    Tcp(TcpStream),
    Tls(Box<SslStream<TcpStream>>),
}

impl Read for S {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            S::Tcp(s) => s.read(b),
            S::Tls(s) => s.read(b),
        }
    }
}

impl Write for S {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        match self {
            S::Tcp(s) => s.write(b),
            S::Tls(s) => s.write(b),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            S::Tcp(s) => s.flush(),
            S::Tls(s) => s.flush(),
        }
    }
}

#[derive(Clone)]
struct Stub {
    routes: Arc<serde_json::Map<String, Value>>,
    ports: Arc<BTreeMap<String, u16>>,
    log: Arc<Mutex<Vec<String>>>,
    ca: Arc<SslAcceptor>,
    selfsigned: Arc<SslAcceptor>,
}

fn acceptor(cert: &str, key: &str) -> SslAcceptor {
    let dir = gen_dir().join("certs");
    let mut b = SslAcceptor::mozilla_intermediate_v5(SslMethod::tls_server())
        .unwrap_or_else(|e| panic!("{e}"));
    b.set_certificate_chain_file(dir.join(cert))
        .unwrap_or_else(|e| panic!("{e}"));
    b.set_private_key_file(dir.join(key), SslFiletype::PEM)
        .unwrap_or_else(|e| panic!("{e}"));
    b.build()
}

impl Stub {
    fn fill(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (k, v) in self.ports.iter() {
            out = out.replace(&format!("{{{k}}}"), &v.to_string());
        }
        out
    }

    fn read_request(c: &mut S) -> Option<Vec<u8>> {
        let mut data = Vec::new();
        let mut buf = [0u8; 65536];
        while !data.windows(4).any(|w| w == b"\r\n\r\n") {
            match c.read(&mut buf) {
                Ok(0) | Err(_) => return if data.is_empty() { None } else { Some(data) },
                Ok(n) => data.extend_from_slice(&buf[..n]),
            }
        }
        let end = data.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(0) + 4;
        let head = latin1(&data[..end]);
        let len: usize = head
            .split("\r\n")
            .skip(1)
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                (k.trim().eq_ignore_ascii_case("content-length")).then(|| v.trim().parse().ok())?
            })
            .unwrap_or(0);
        while data.len() < end + len {
            match c.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => data.extend_from_slice(&buf[..n]),
            }
        }
        Some(data)
    }

    fn route(req: &[u8]) -> String {
        let text = latin1(req);
        let line = text.split("\r\n").next().unwrap_or("");
        let parts: Vec<&str> = line.split(' ').collect();
        if parts[0] == "CONNECT" {
            let target = parts.get(1).copied().unwrap_or("");
            let host = target.rsplit_once(':').map_or(target, |(h, _)| h);
            return format!("CONNECT:{}", host.trim_matches(['[', ']']));
        }
        let mut target = parts.get(1).copied().unwrap_or("/").to_string();
        if let Some((_, rest)) = target.split_once("://") {
            target = match rest.split_once('/') {
                Some((_, p)) => format!("/{p}"),
                None => "/".into(),
            };
        }
        let t = target.trim_start_matches('/');
        let seg = t.split('/').next().unwrap_or("");
        seg.split('?').next().unwrap_or("").to_string()
    }

    fn handle(&self, mut c: S) {
        loop {
            let Some(req) = Stub::read_request(&mut c) else {
                return;
            };
            if let Ok(mut l) = self.log.lock() {
                l.push(latin1(&req));
            }
            let key = Stub::route(&req);
            let default = serde_json::json!([{"send": "HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\nnf"}]);
            let actions = self.routes.get(&key).unwrap_or(&default).clone();
            let mut again = false;
            for a in actions.as_array().into_iter().flatten() {
                if let Some(s) = a.get("send").and_then(Value::as_str) {
                    if c.write_all(&to_latin1(&self.fill(s))).is_err() {
                        return;
                    }
                } else if let Some(t) = a.get("sleep").and_then(Value::as_f64) {
                    std::thread::sleep(Duration::from_secs_f64(t));
                } else if let Some(kind) = a.get("tls").and_then(Value::as_str) {
                    let S::Tcp(tcp) = c else { return };
                    let acc = if kind == "ca" {
                        &self.ca
                    } else {
                        &self.selfsigned
                    };
                    match acc.accept(tcp) {
                        Ok(s) => c = S::Tls(Box::new(s)),
                        Err(_) => return,
                    }
                    again = true;
                } else if a.get("close").is_some() {
                    return;
                }
            }
            if !again {
                return;
            }
        }
    }

    fn serve(&self, l: TcpListener, kind: &'static str) {
        for c in l.incoming().flatten() {
            let me = self.clone();
            std::thread::spawn(move || match kind {
                "plain" => me.handle(S::Tcp(c)),
                "ca" | "self" => {
                    let acc = if kind == "ca" { &me.ca } else { &me.selfsigned };
                    if let Ok(s) = acc.accept(c) {
                        me.handle(S::Tls(Box::new(s)));
                    }
                }
                "hang" => {
                    std::thread::sleep(Duration::from_secs(30));
                    drop(c);
                }
                "garbage" => {
                    let mut c = c;
                    let _ = c.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
                    std::thread::sleep(Duration::from_millis(200));
                }
                "eof" => {
                    std::thread::sleep(Duration::from_millis(200));
                }
                "readeof" => {
                    let mut c = c;
                    let mut b = [0u8; 65536];
                    let _ = c.read(&mut b);
                }
                _ => {}
            });
        }
    }
}

#[test]
fn urllib_matches_cpython() {
    let spec: Value = serde_json::from_str(
        &std::fs::read_to_string(gen_dir().join("scenarios.json")).unwrap_or_default(),
    )
    .unwrap_or(Value::Null);
    let fixtures: Value = serde_json::from_str(
        &std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join("fixtures")
                .join("urllib.json"),
        )
        .unwrap_or_default(),
    )
    .unwrap_or(Value::Null);
    let listen = || TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| panic!("{e}"));
    let kinds = [
        ("PORT", "plain"),
        ("TLSPORT", "ca"),
        ("SSPORT", "self"),
        ("HANGPORT", "hang"),
        ("GARBAGEPORT", "garbage"),
        ("EOFPORT", "eof"),
        ("READEOFPORT", "readeof"),
    ];
    let mut ports = BTreeMap::new();
    let mut listeners = Vec::new();
    for (name, kind) in kinds {
        let l = listen();
        ports.insert(
            name.to_string(),
            l.local_addr().map(|a| a.port()).unwrap_or(0),
        );
        listeners.push((l, kind));
    }
    let dead = listen();
    ports.insert(
        "DEADPORT".into(),
        dead.local_addr().map(|a| a.port()).unwrap_or(0),
    );
    drop(dead);
    let stub = Stub {
        routes: Arc::new(spec["routes"].as_object().cloned().unwrap_or_default()),
        ports: Arc::new(ports.clone()),
        log: Arc::new(Mutex::new(Vec::new())),
        ca: Arc::new(acceptor("server.pem", "server.key")),
        selfsigned: Arc::new(acceptor("self.pem", "self.key")),
    };
    for (l, kind) in listeners {
        let s = stub.clone();
        std::thread::spawn(move || s.serve(l, kind));
    }
    let hole = |text: &str| -> String {
        let mut items: Vec<(&String, &u16)> = ports.iter().collect();
        items.sort_by_key(|(_, v)| std::cmp::Reverse(v.to_string().len()));
        let mut out = text.to_string();
        for (k, v) in items {
            out = out.replace(&v.to_string(), &format!("{{{k}}}"));
        }
        out
    };
    let exe = std::env::current_exe().unwrap_or_default();
    let certs = gen_dir().join("certs");
    // The OpenSSL the fixture was recorded with, and the one this test links. Which
    // error OpenSSL raises for a broken handshake changes between builds, even within
    // one minor version, so openssl_dependent scenarios are exact only on the same build.
    let recorded_ssl = fixtures["openssl"].as_str().unwrap_or("").to_string();
    let runtime_ssl = openssl::version::version().to_string();
    let same_ssl = recorded_ssl == runtime_ssl;
    if !same_ssl {
        println!(
            "{runtime_ssl} here, fixture recorded with {recorded_ssl}: \
             openssl_dependent scenarios are checked for class and message shape only"
        );
    }
    let want: BTreeMap<String, Value> = fixtures["scenarios"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| (f["name"].as_str().unwrap_or("").to_string(), f.clone()))
        .collect();
    let mut failures = Vec::new();
    let mut count = 0;
    for sc in spec["scenarios"].as_array().into_iter().flatten() {
        let name = sc["name"].as_str().unwrap_or("");
        if let Ok(f) = std::env::var("URLLIB_ONLY")
            && !f.split(',').any(|x| x == name)
        {
            continue;
        }
        count += 1;
        if let Ok(mut l) = stub.log.lock() {
            l.clear();
        }
        let run = serde_json::json!({
            "url": stub.fill(sc["url"].as_str().unwrap_or("")),
            "data": sc.get("data").cloned().unwrap_or(Value::Null),
            "timeout": sc.get("timeout").and_then(Value::as_f64).unwrap_or(2.0),
        });
        let mut cmd = std::process::Command::new(&exe);
        cmd.args([
            "--exact",
            "child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("LANG", "C.UTF-8")
        .env(
            "HOME",
            std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()),
        )
        .env(SPEC_VAR, run.to_string());
        if let Some(env) = sc["env"].as_object() {
            for (k, v) in env {
                let v = stub
                    .fill(v.as_str().unwrap_or(""))
                    .replace("{CERTS}", &certs.to_string_lossy());
                cmd.env(k, v);
            }
        }
        let out = cmd.output().unwrap_or_else(|e| panic!("{e}"));
        let stdout = String::from_utf8_lossy(&out.stdout);
        let got = stdout
            .split_once("<<<")
            .and_then(|(_, r)| r.rsplit_once(">>>"))
            .map(|(j, _)| j.to_string())
            .unwrap_or_default();
        std::thread::sleep(Duration::from_millis(50));
        let got: Value = serde_json::from_str(&got).unwrap_or(Value::Null);
        let got: serde_json::Map<String, Value> = got
            .as_object()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|(k, v)| (k, Value::String(hole(v.as_str().unwrap_or("")))))
            .collect();
        let log: Vec<Value> = stub
            .log
            .lock()
            .map(|l| l.iter().map(|r| Value::String(hole(r))).collect())
            .unwrap_or_default();
        let Some(w) = want.get(name) else {
            failures.push(format!("{name}: no fixture"));
            continue;
        };
        let result_ok = if sc.get("openssl_dependent").is_some() && !same_ssl {
            same_ssl_shape(&w["result"], &Value::Object(got.clone()))
        } else {
            Value::Object(got.clone()) == w["result"]
        };
        if !result_ok {
            failures.push(format!(
                "{name}: result\n  python: {}\n  rust:   {}",
                w["result"],
                Value::Object(got)
            ));
        }
        let log = if sc.get("nolog").is_some() {
            Vec::new()
        } else {
            log
        };
        if Value::Array(log.clone()) != w["requests"] {
            failures.push(format!(
                "{name}: requests\n  python: {}\n  rust:   {}",
                w["requests"],
                Value::Array(log)
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {count} scenarios differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// For a scenario whose text OpenSSL chooses, recorded with another OpenSSL: the same
/// exception classes (outer and wrapped) and a message of the same shape,
/// `<urlopen error [LIB: REASON] text (_ssl.c:LINE)>` with the optional bracket part.
fn same_ssl_shape(want: &Value, got: &Value) -> bool {
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    if s(want, "class") != s(got, "class") || s(want, "class").is_empty() {
        return false;
    }
    let inner = |r: &str| -> String {
        let r = r.strip_prefix("URLError(").unwrap_or(r);
        r.split('(').next().unwrap_or("").to_string()
    };
    if inner(&s(want, "repr")) != inner(&s(got, "repr")) {
        return false;
    }
    let (ws, gs) = (s(want, "str"), s(got, "str"));
    let Some(cut) = ws.rfind(" (_ssl.c:") else {
        return ws == gs;
    };
    let (prefix, suffix) = ("<urlopen error ", &ws[cut..]);
    let Some(mid) = gs.strip_prefix(prefix).and_then(|m| m.strip_suffix(suffix)) else {
        return false;
    };
    let text = match mid.strip_prefix('[') {
        Some(rest) => match rest.split_once("] ") {
            Some((tag, text)) => {
                let ok = tag.split(": ").all(|p| {
                    !p.is_empty()
                        && p.bytes()
                            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                });
                if !ok {
                    return false;
                }
                text
            }
            None => return false,
        },
        None => mid,
    };
    !text.is_empty() && !text.contains('\n')
}
