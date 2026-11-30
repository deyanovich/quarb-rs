//! A request that fails after the connect is told, and is never read
//! as an empty answer. The listings threw the failure away for an
//! empty list: a class with no member and an endpoint that timed out
//! looked the same, exit 0, and the class called itself complete
//! (lang's finding of 2026-11-29, met on a public endpoint).
//!
//! The endpoint here is a listener on this machine: it answers the
//! first request, the connect's sweep of the classes, with one class,
//! and every later one with a status 500.

use quarb_sparql::SparqlAdapter;
use std::io::{Read, Write};
use std::net::TcpListener;

fn endpoint() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut served = 0;
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            // the request: its head, then the body its length names
            let mut request = Vec::new();
            let mut chunk = [0u8; 4096];
            let mut wanted: Option<usize> = None;
            loop {
                let n = match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                request.extend_from_slice(&chunk[..n]);
                if wanted.is_none()
                    && let Some(i) = request.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    let head = String::from_utf8_lossy(&request[..i]).to_ascii_lowercase();
                    let body: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    wanted = Some(i + 4 + body);
                }
                if wanted.is_some_and(|w| request.len() >= w) {
                    break;
                }
            }
            let response = if served == 0 {
                let body = r#"{"results":{"bindings":[{"t":{"type":"uri","value":"http://example.org/Thing"}}]}}"#;
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/sparql-results+json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            } else {
                "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\
                 Connection: close\r\n\r\n"
                    .to_string()
            };
            served += 1;
            let _ = stream.write_all(response.as_bytes());
        }
    });
    format!("sparql:http://127.0.0.1:{port}/sparql")
}

#[test]
fn a_failed_listing_is_told_and_is_no_empty_class() {
    let a = SparqlAdapter::connect(&endpoint()).unwrap();
    // the connect's sweep was answered: one class, by its name
    match quarb::run("/*:name", &a).unwrap() {
        quarb::QueryResult::Values(vs) => {
            let names: Vec<String> = vs.iter().map(|v| v.to_string()).collect();
            assert_eq!(names, ["Thing"]);
        }
        other => panic!("{other:?}"),
    }
    // its members: the request fails, and the run is that failure,
    // naming what was asked (and not the endpoint's URL, which may
    // carry a password)
    let e = quarb::run("/Thing/* @| count", &a).unwrap_err().to_string();
    assert!(
        e.contains("sparql: listing the members of <http://example.org/Thing>: status code 500"),
        "{e}"
    );
    assert!(!e.contains("127.0.0.1"), "{e}");
}
