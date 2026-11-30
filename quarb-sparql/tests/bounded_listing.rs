//! A listing cut at the adapter's bound is told (LISTING_BOUNDED;
//! the user's ruling of 2026-11-29, decision 10, relayed by lang:
//! "agreed on all three"). The class listing carries a LIMIT
//! (`#limit=`, default 1000); a listing that filled it set
//! `:::complete` to false on the class and said nothing, so a count
//! over the class answered the bound as if it were the count.
//!
//! The endpoint here is a listener on this machine: it answers the
//! first request, the connect's sweep of the classes, with one
//! class, and every later one with the same two members.

use quarb_sparql::SparqlAdapter;
use std::io::{Read, Write};
use std::net::TcpListener;

fn endpoint(limit: usize) -> String {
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
            let body = if served == 0 {
                r#"{"results":{"bindings":[{"t":{"type":"uri","value":"http://example.org/Play"}}]}}"#
            } else {
                r#"{"results":{"bindings":[{"s":{"type":"uri","value":"http://example.org/Antigone"}},{"s":{"type":"uri","value":"http://example.org/Electra"}}]}}"#
            };
            served += 1;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/sparql-results+json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    format!("sparql:http://127.0.0.1:{port}/sparql#limit={limit}")
}

/// The count of the class's members and what the run was told.
fn counted(limit: usize) -> (String, Vec<String>) {
    let a = SparqlAdapter::connect(&endpoint(limit)).unwrap();
    let out = quarb::Query::parse("/Play/* @| count", &a)
        .unwrap()
        .run(&a, &quarb::Run::default())
        .unwrap();
    let answer = match out.result {
        quarb::QueryResult::Values(vs) => vs
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join(" "),
        other => panic!("{other:?}"),
    };
    (answer, out.diagnostics.iter().map(|d| d.line()).collect())
}

#[test]
fn a_listing_that_filled_its_bound_is_told() {
    // two members under a bound of two: the listing may be cut
    let (answer, told) = counted(2);
    assert_eq!(answer, "2");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with(
            "warning LISTING_BOUNDED (<http://example.org/Play>): the listing of the members \
             of <http://example.org/Play> filled its bound of 2 and may be cut there: a count \
             over it answers the bound; raise it with '#limit=N' on the target"
        ),
        "{told:?}"
    );
    // the same two under a bound of three: the whole listing, and
    // no word
    let (answer, told) = counted(3);
    assert_eq!(answer, "2");
    assert!(told.is_empty(), "{told:?}");
}
