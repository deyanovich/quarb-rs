//! Every listing the adapter asks carries its bound, and each one
//! that fills it is told (LISTING_BOUNDED; the user's ruling of
//! 2026-11-29, decision 10). The members of a class told; the facts
//! of a resource, what points at it and the classes of the graph
//! were cut with no word, so a fact that was there read as absent
//! and a count answered the bound (the review of 2026-12-17,
//! bridges-sql B-D2). And a resource names its properties, so `| %`
//! reads them: it was the empty record.
//!
//! The endpoint here is a listener on this machine that answers by
//! the query it is sent, and cuts its answer at the query's LIMIT
//! as a store does: two classes, two plays, four facts of one play
//! and three resources that cite it.

use quarb_sparql::SparqlAdapter;
use std::io::{Read, Write};
use std::net::TcpListener;

const EX: &str = "http://example.org/";

/// A form-encoded body's `query`, decoded.
fn query_of(request: &[u8]) -> String {
    let text = String::from_utf8_lossy(request);
    let body = text.split("\r\n\r\n").nth(1).unwrap_or_default();
    let raw = body
        .split('&')
        .find_map(|pair| pair.strip_prefix("query="))
        .unwrap_or_default();
    let bytes = raw.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("20");
                out.push(u8::from_str_radix(hex, 16).unwrap_or(b' '));
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The rows the stub holds for a query, each a binding of names to
/// values, before the query's LIMIT cuts them.
fn rows_for(query: &str) -> Vec<Vec<(&'static str, String)>> {
    let uri = |name: &str| format!("{EX}{name}");
    if query.contains("?s a ?t") {
        vec![vec![("t", uri("Play"))], vec![("t", uri("Poet"))]]
    } else if query.contains(&format!("?s a <{EX}Play>")) {
        vec![vec![("s", uri("Antigone"))], vec![("s", uri("Electra"))]]
    } else if query.contains(&format!("<{EX}Antigone> ?p ?o")) {
        vec![
            vec![("p", uri("author")), ("o", "Sophocles".to_string())],
            vec![("p", uri("lines")), ("o", "1353".to_string())],
            vec![("p", uri("year")), ("o", "-441".to_string())],
            vec![("p", uri("z")), ("o", "last".to_string())],
        ]
    } else if query.contains(&format!("?s ?p <{EX}Antigone>")) {
        vec![
            vec![("p", uri("cites")), ("s", uri("Essay1"))],
            vec![("p", uri("cites")), ("s", uri("Essay2"))],
            vec![("p", uri("cites")), ("s", uri("Essay3"))],
        ]
    } else {
        Vec::new()
    }
}

fn answer(query: &str) -> String {
    let limit = query
        .rsplit_once("LIMIT ")
        .and_then(|(_, n)| n.trim().parse::<usize>().ok())
        .unwrap_or(usize::MAX);
    let bindings: Vec<String> = rows_for(query)
        .into_iter()
        .take(limit)
        .map(|row| {
            let cells: Vec<String> = row
                .into_iter()
                .map(|(name, value)| {
                    let kind = if value.starts_with("http") {
                        "uri"
                    } else {
                        "literal"
                    };
                    format!(r#""{name}":{{"type":"{kind}","value":"{value}"}}"#)
                })
                .collect();
            format!("{{{}}}", cells.join(","))
        })
        .collect();
    format!(r#"{{"results":{{"bindings":[{}]}}}}"#, bindings.join(","))
}

fn endpoint(limit: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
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
            let body = answer(&query_of(&request));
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

/// A query's answer on one line and what the run was told.
fn asked(limit: usize, query: &str) -> (String, Vec<String>) {
    let a = SparqlAdapter::connect(&endpoint(limit)).unwrap();
    let out = quarb::Query::parse(query, &a)
        .unwrap()
        .run(&a, &quarb::Run::default())
        .unwrap();
    let answer = match out.result {
        quarb::QueryResult::Values(vs) => vs
            .iter()
            .map(|v| v.to_quarb())
            .collect::<Vec<_>>()
            .join(" "),
        quarb::QueryResult::Nodes(ns) => format!("{} nodes", ns.len()),
    };
    (answer, out.diagnostics.iter().map(|d| d.line()).collect())
}

/// The lines told under LISTING_BOUNDED, each up to its colon.
fn bounded(told: &[String]) -> Vec<&str> {
    told.iter()
        .filter(|line| line.starts_with("warning LISTING_BOUNDED "))
        .map(|line| line.split(" filled its bound").next().unwrap_or(line))
        .collect()
}

const GRAPH: &str = "warning LISTING_BOUNDED (the graph): the listing of the graph's classes";
const MEMBERS: &str = "warning LISTING_BOUNDED (<http://example.org/Play>): the listing of the \
                       members of <http://example.org/Play>";
const FACTS: &str = "warning LISTING_BOUNDED (<http://example.org/Antigone>): the listing of the \
                     facts of <http://example.org/Antigone>";
const POINTERS: &str = "warning LISTING_BOUNDED (<http://example.org/Antigone>): the listing of \
                        what points at <http://example.org/Antigone>";

#[test]
fn the_facts_of_a_resource_cut_at_the_bound_are_told() {
    // four facts under a bound of two: the fourth reads as absent,
    // and the run says the listing may be cut
    let (answer, told) = asked(2, "/Play/Antigone::z");
    assert_eq!(answer, "null");
    assert_eq!(bounded(&told), [GRAPH, MEMBERS, FACTS]);
    assert!(
        told.iter().any(|line| line
            == "warning LISTING_BOUNDED (<http://example.org/Antigone>): the listing of the \
                facts of <http://example.org/Antigone> filled its bound of 2 and may be cut \
                there: a fact past the bound reads as absent; raise it with '#limit=N' on the \
                target. Raise the bound: qua man LISTING_BOUNDED"),
        "{told:?}"
    );
    // under a bound that holds them all the fact is read, with no word
    let (answer, told) = asked(10, "/Play/Antigone::z");
    assert_eq!(answer, r#""last""#);
    assert!(told.is_empty(), "{told:?}");
}

#[test]
fn what_points_at_a_resource_cut_at_the_bound_is_told() {
    let (answer, told) = asked(2, "/Play/Antigone<-* @| count");
    assert_eq!(answer, "2");
    assert_eq!(bounded(&told), [GRAPH, MEMBERS, POINTERS]);
    let (answer, told) = asked(10, "/Play/Antigone<-* @| count");
    assert_eq!(answer, "3");
    assert!(told.is_empty(), "{told:?}");
}

#[test]
fn the_classes_of_a_graph_cut_at_the_bound_are_told() {
    let (answer, told) = asked(1, "/* @| count");
    assert_eq!(answer, "1");
    assert_eq!(bounded(&told), [GRAPH]);
    assert!(
        told[0].starts_with(
            "warning LISTING_BOUNDED (the graph): the listing of the graph's classes filled its \
             bound of 1 and may be cut there: a class past the bound is not listed; raise it \
             with '#limit=N' on the target"
        ),
        "{told:?}"
    );
    let (answer, told) = asked(10, "/* @| count");
    assert_eq!(answer, "2");
    assert!(told.is_empty(), "{told:?}");
}

#[test]
fn a_resource_names_its_properties() {
    let (answer, told) = asked(10, "/Play/Antigone | %");
    assert_eq!(
        answer,
        r#"%(author = "Sophocles"; lines = "1353"; year = "-441"; z = "last")"#
    );
    assert!(told.is_empty(), "{told:?}");
    let (answer, _) = asked(10, "/Play/Antigone:props");
    assert_eq!(answer, "@(::author; ::lines; ::year; ::z)");
    // and the property the query asked for in vain is told beside
    // the ones the resource has
    let (_, told) = asked(10, "/Play/Antigone::nosuch");
    assert!(
        told.iter().any(|line| line.starts_with(
            "warning UNKNOWN_PROPERTY (::nosuch): the one node read has no property 'nosuch'; \
             its properties: author, lines, year, z."
        )),
        "{told:?}"
    );
}

/// A resource's identifier is its IRI and a class's its own, each one
/// step, written as a step writes a name: in quotes, for the colon
/// and the slashes it holds (the user's ruling of 2026-12-23, L123:
/// "An identifier is steps, and every step is written as a step
/// writes a name, in quotes where a bare name does not spell it,
/// whatever the source and whoever made the identifier: one that a
/// source keeps as a single text is one step"). Until 0.80 the IRI
/// stood as it is, `http://example.org/Antigone`, four steps and a
/// mark to a reader of the identifier.
#[test]
fn a_resource_answers_its_iri_as_one_step() {
    let a = SparqlAdapter::connect(&endpoint(10)).unwrap();
    let dpid = |query: &str| match quarb::run(query, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(_) => Vec::new(),
    };
    assert_eq!(
        dpid("/Play/Antigone | :dpid"),
        [r#""http://example.org/Antigone""#]
    );
    assert_eq!(dpid("/Play | :dpid"), [r#""http://example.org/Play""#]);
}
