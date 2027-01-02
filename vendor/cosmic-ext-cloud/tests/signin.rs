use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use cosmic_ext_cloud::signin::{Config, Error, Page, Session, SignIn};

/// A token address that gives each reply in turn, and hands the request bodies back.
fn tokens(replies: Vec<(u16, &'static str)>) -> (Config, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for (status, body) in replies {
            let (stream, _) = listener.accept().unwrap();
            let mut r = BufReader::new(stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut got = vec![0; length];
            r.read_exact(&mut got).unwrap();
            tx.send(String::from_utf8(got).unwrap()).unwrap();
            let mut s = r.into_inner();
            write!(
                s,
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let mut c = Config::google("an-id", "a-secret");
    c.token_url = format!("http://127.0.0.1:{port}/token");
    (c, rx)
}

/// What the browser gets from the redirect address for `query`.
fn browse(redirect: &str, query: &str) -> String {
    let addr = redirect.strip_prefix("http://").unwrap();
    let mut s = TcpStream::connect(addr).unwrap();
    write!(s, "GET /?{query} HTTP/1.1\r\nHost: {addr}\r\n\r\n").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

#[test]
fn a_wrong_state_is_refused() {
    let (config, sent) = tokens(vec![(
        200,
        r#"{"access_token":"a1","refresh_token":"r1","expires_in":3600}"#,
    )]);
    let signin = SignIn::start(&config, "drive.file").unwrap();
    let url = signin.url();
    let part = |name: &str| {
        let v = url.split(&format!("{name}=")).nth(1).unwrap();
        v.split('&').next().unwrap().to_string()
    };
    let state = part("state");
    let redirect = part("redirect_uri")
        .replace("%3A", ":")
        .replace("%2F", "/")
        .replace("%2E", ".");
    let page = Page::default();
    let waiting =
        thread::spawn(move || signin.wait(&page, Duration::from_secs(20), &AtomicBool::new(false)));
    assert!(browse(&redirect, "state=wrong&code=stolen").starts_with("HTTP/1.1 400"));
    assert!(browse(&redirect, &format!("state={state}&code=good")).starts_with("HTTP/1.1 200"));
    assert_eq!(waiting.join().unwrap().unwrap().refresh_token(), "r1");
    let body = sent.recv().unwrap();
    assert!(body.contains("code=good"));
    assert!(!body.contains("stolen"));
}

#[test]
fn a_refused_refresh_token_says_to_sign_in_again() {
    let (config, _sent) = tokens(vec![(400, r#"{"error":"invalid_grant"}"#)]);
    let mut s = Session::new(config, "old");
    assert_eq!(s.access_token(), Err(Error::SignInAgain));
}
