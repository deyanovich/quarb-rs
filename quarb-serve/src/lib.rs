//! The Quarb **serve protocol**: any tool exposes its data to
//! `qua` over a child process — no linking, no adapter crate in
//! the engine workspace, no Rust required on the tool's side.
//!
//! The shape is LSP's: the *protocol* is the extension surface.
//! A tool that owns an interesting data model (a note vault, an
//! issue tracker, a build graph) implements a `quarb-serve`
//! subcommand; `qua` spawns it and navigates over line-oriented
//! JSON on stdin/stdout, one request per line, one response per
//! line, mirroring the `ArborAdapter` methods:
//!
//! ```text
//! → {"op":"hello","typed":true}
//! ← {"serve":1,"name":"cuj","typed":true}
//! → {"op":"children","node":0}
//! ← {"nodes":[1,2,3]}
//! → {"op":"property","node":7,"name":"tags"}
//! ← {"value":"inbox urgent"}
//! → {"op":"link_property","source":7,"label":"cites","target":9,"name":"tags"}
//! ← {"value":{"t":"list","v":[{"t":"str","v":"key"}]}}
//! ```
//!
//! **Server side** (the tool): implement `ArborAdapter` over your
//! own model and hand it to [`serve`] — three lines. Non-Rust
//! tools implement the protocol directly; it is a small fixed set
//! of operations over JSON, one per `ArborAdapter` method (plus the
//! `hello`/`format`/`locator` session ops).
//!
//! **Client side** (`qua`): [`ServeAdapter::spawn`] runs a
//! command line and presents the child as an ordinary adapter —
//! mountable beside every other source, responses cached per
//! node so navigation does not re-ask.
//!
//! **Two wire formats, one logical protocol.** The handshake is
//! always JSON (the universal floor); the server's hello
//! advertises `"formats"`, and when `daiv` is offered — every
//! server built with [`serve`] offers it — the session upgrades:
//! each message becomes a kaiv (`.daiv`) frame, blank-line
//! terminated, with the same fields as typed leaves under
//! `/@serve` — values ride natively typed (`!int`, `!float`,
//! `!bool`, `!str`, `!null`) instead of JSON-tagged. kaiv is the
//! house format and the richer wire; JSON remains for foreign
//! tools that want the five-minute integration. In JSON frames,
//! values wire tagged: `{"t":"int","v":5}`, `{"t":"list","v":
//! [...]}`, `null`. Node ids are opaque `u64`s owned by the
//! server either way. The protocol is read-only by construction:
//! there is no mutating operation to implement.
//!
//! **Typed values.** A client that understands them asks in the
//! handshake (`{"op":"hello","typed":true}`); the server echoes
//! the grant and thereafter wires instants, durations, and
//! quantities structurally:
//!
//! ```text
//! {"t":"instant","v":{"secs":…,"nanos":…,"offset_min":…|null}}
//! {"t":"duration","v":{"secs":…,"nanos":…}}
//! {"t":"quantity","v":{"value":…,"base":"B",
//!                      "written":{"value":…,"unit":"…"}|null}}
//! ```
//!
//! Either side may be legacy: an old server ignores the unknown
//! hello field and an old client never asks, so both fall back to
//! the display-string encoding (`{"t":"str"}`) — no version bump,
//! `"serve": 1` unchanged. Records stay stringly on every wire.

use quarb::{ArborAdapter, NodeId, Value};
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};

/// An error spawning or speaking to a served adapter.
#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error("serve: {0}")]
    Io(#[from] std::io::Error),
    #[error("serve: {0}")]
    Protocol(String),
}

// ---------------------------------------------------------------
// Value wire form
// ---------------------------------------------------------------

/// Encode a value for the wire. `typed` is the session's negotiated
/// capability: when the client's hello asked for typed values,
/// instants, durations, and quantities ride structured tags; for a
/// legacy peer they fall back to their display strings, exactly the
/// pre-negotiation wire. Records stay stringly on both — no adapter
/// mints them today, and the display form is faithful JSON.
fn value_to_json(v: &Value, typed: bool) -> Json {
    match v {
        Value::Null => Json::Null,
        Value::Bool(b) => json!({"t": "bool", "v": b}),
        Value::Int(n) => json!({"t": "int", "v": n}),
        Value::Float(f) => json!({"t": "float", "v": f}),
        Value::Str(s) => json!({"t": "str", "v": s}),
        Value::List(items) => {
            json!({"t": "list", "v": items.iter().map(|i| value_to_json(i, typed)).collect::<Vec<_>>()})
        }
        Value::Instant {
            secs,
            nanos,
            offset_min,
            ..
        } if typed => {
            json!({"t": "instant", "v": {"secs": secs, "nanos": nanos, "offset_min": offset_min}})
        }
        Value::Quantity {
            value,
            base,
            written,
            ..
        } if typed => {
            let written = written
                .as_ref()
                .map(|(v, u)| json!({"value": v, "unit": u}));
            json!({"t": "quantity", "v": {"value": value, "base": base, "written": written}})
        }
        other => json!({"t": "str", "v": other.to_string()}),
    }
}

fn value_from_json(j: &Json) -> Value {
    if j.is_null() {
        return Value::Null;
    }
    // The daiv wire delivers untagged natives.
    match j {
        Json::Bool(b) => return Value::Bool(*b),
        Json::Number(n) => {
            return n
                .as_i64()
                .map(Value::Int)
                .or_else(|| n.as_f64().map(Value::Float))
                .unwrap_or(Value::Null);
        }
        Json::String(s) if j.pointer("/t").is_none() => return Value::Str(s.clone()),
        Json::Array(a) => return Value::list(a.iter().map(value_from_json).collect()),
        _ => {}
    }
    let t = j.pointer("/t").and_then(|v| v.as_str()).unwrap_or("");
    let v = j.pointer("/v");
    match (t, v) {
        ("bool", Some(v)) => Value::Bool(v.as_bool().unwrap_or(false)),
        ("int", Some(v)) => Value::Int(v.as_i64().unwrap_or(0)),
        ("float", Some(v)) => Value::Float(v.as_f64().unwrap_or(0.0)),
        ("str", Some(v)) => Value::Str(v.as_str().unwrap_or("").to_string()),
        ("list", Some(v)) => Value::list(
            v.as_array()
                .map(|a| a.iter().map(value_from_json).collect())
                .unwrap_or_default(),
        ),
        ("instant", Some(v)) => Value::Instant {
            secs: v.pointer("/secs").and_then(|x| x.as_i64()).unwrap_or(0),
            nanos: v.pointer("/nanos").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            offset_min: v
                .pointer("/offset_min")
                .and_then(|x| x.as_i64())
                .map(|m| m as i16),
            calendar: Default::default(),
        },
        ("duration", Some(v)) => Value::seconds(
            v.pointer("/secs").and_then(|x| x.as_i64()).unwrap_or(0),
            v.pointer("/nanos").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        ),
        ("quantity", Some(v)) => Value::Quantity {
            value: v.pointer("/value").and_then(|x| x.as_f64()).unwrap_or(0.0),
            base: v
                .pointer("/base")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            written: v.pointer("/written").and_then(|w| {
                Some((
                    w.pointer("/value")?.as_f64()?,
                    w.pointer("/unit")?.as_str()?.into(),
                ))
            }),
            glued: false,
        },
        _ => Value::Null,
    }
}

fn nodes_json(ids: &[NodeId]) -> Json {
    json!(ids.iter().map(|n| n.0).collect::<Vec<u64>>())
}

fn links_json(ls: &[(String, NodeId)]) -> Json {
    json!(
        ls.iter()
            .map(|(l, n)| json!({"label": l, "node": n.0}))
            .collect::<Vec<_>>()
    )
}

// ---------------------------------------------------------------
// The daiv wire: one message = one blank-line-terminated .daiv
// frame; the JSON message shape flattens to typed leaves under
// /@serve (tagged values become native typed leaves).
// ---------------------------------------------------------------

/// Wire type marking a string leaf whose payload is JSON-encoded,
/// used as the fallback when the raw value cannot ride verbatim on
/// a daiv leaf (it leads with `$` or carries a line break). The
/// decoder keys on this type to un-encode; a plain `str` leaf is
/// always verbatim, so a string that merely *looks* like a
/// JSON-quoted literal (e.g. `"quoted"`) round-trips intact instead
/// of being silently un-quoted.
const DAIV_STR_JSON: &str = "str-json";

fn daiv_encode(msg: &Json) -> String {
    let mut b = kaiv::DaivBuilder::new();
    fn put(b: &mut kaiv::DaivBuilder, path: &str, key: &str, v: &Json) {
        // A tagged value ({"t":..,"v":..}) becomes a native leaf.
        if let (Some(t), Some(inner)) = (v.pointer("/t").and_then(|x| x.as_str()), v.pointer("/v"))
        {
            match t {
                "list" => {
                    if let Some(items) = inner.as_array() {
                        for (i, item) in items.iter().enumerate() {
                            put(b, &format!("{path}/{key}"), &i.to_string(), item);
                        }
                        // Mark the list container so empty lists survive.
                        let _ = b.leaf(&format!("{path}/{key}::kind"), "str", "list", None);
                        return;
                    }
                }
                "int" | "float" | "bool" | "str" => {
                    let payload = match inner {
                        Json::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    if b.leaf(&format!("{path}::{key}"), t, &payload, None)
                        .is_err()
                    {
                        let _ = b.leaf(
                            &format!("{path}::{key}"),
                            DAIV_STR_JSON,
                            &serde_json::to_string(&payload).unwrap_or_default(),
                            None,
                        );
                    }
                    return;
                }
                _ => {}
            }
        }
        match v {
            Json::Null => {
                let _ = b.leaf(&format!("{path}::{key}"), "null", "", None);
            }
            Json::Bool(x) => {
                let _ = b.leaf(&format!("{path}::{key}"), "bool", &x.to_string(), None);
            }
            Json::Number(n) => {
                let t = if n.is_i64() || n.is_u64() {
                    "int"
                } else {
                    "float"
                };
                let _ = b.leaf(&format!("{path}::{key}"), t, &n.to_string(), None);
            }
            Json::String(x) => {
                if b.leaf(&format!("{path}::{key}"), "str", x, None).is_err() {
                    let _ = b.leaf(
                        &format!("{path}::{key}"),
                        DAIV_STR_JSON,
                        &serde_json::to_string(x).unwrap_or_default(),
                        None,
                    );
                }
            }
            Json::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    put(b, &format!("{path}/{key}"), &i.to_string(), item);
                }
                let _ = b.leaf(&format!("{path}/{key}::kind"), "str", "list", None);
            }
            Json::Object(map) => {
                for (k, val) in map {
                    put(b, &format!("{path}/{key}"), k, val);
                }
            }
        }
    }
    if let Some(map) = msg.as_object() {
        for (k, v) in map {
            put(&mut b, "/@serve", k, v);
        }
    }
    // The flat canonical builder, deliberately: serve frames are a
    // machine wire format the decoder hand-parses line-per-leaf.
    // (qua's user-facing --kaiv export uses KaivBuilder's authored
    // form instead.)
    b.finish()
}

fn daiv_decode(frame: &str) -> Result<Json, String> {
    let lines = kaiv::lex(frame.as_bytes(), kaiv::FileKind::Data)
        .map_err(|e| format!("daiv frame: {e:?}"))?;
    let mut root = Json::Object(serde_json::Map::new());
    for line in lines {
        let kaiv::lexer::LineKind::Content { left, value } = line.kind else {
            continue;
        };
        // left: !TYPE['?src']['#dpid']'NAMEPATH  (machine daiv).
        let Some(rest) = left.strip_prefix('!') else {
            continue;
        };
        let Some(q) = rest.find('\'') else { continue };
        let meta = &rest[..q];
        let namepath = &rest[q + 1..];
        let ty = meta.split(['?', '#']).next().unwrap_or("str");
        let Some(np) = namepath.strip_prefix("/@serve") else {
            continue;
        };
        let (segs, field) = match np.rsplit_once("::") {
            Some((s, f)) => (s, f),
            None => continue,
        };
        let typed: Json = match ty {
            "null" => Json::Null,
            "bool" => Json::Bool(value.trim() == "true"),
            "int" => value
                .trim()
                .parse::<i64>()
                .map(Json::from)
                .unwrap_or(Json::Null),
            "float" => value
                .trim()
                .parse::<f64>()
                .map(|f| json!(f))
                .unwrap_or(Json::Null),
            DAIV_STR_JSON => {
                // The encoder's fallback for a value that could not
                // ride verbatim: un-encode the JSON-quoted payload.
                serde_json::from_str::<String>(value)
                    .map(Json::String)
                    .unwrap_or_else(|_| Json::String(value.to_string()))
            }
            // A plain `str` leaf (and any other type) is verbatim:
            // never guess-decode, so JSON-looking strings survive.
            _ => Json::String(value.to_string()),
        };
        // Walk/create the container path.
        let mut cur = &mut root;
        for seg in segs.split('/').filter(|s| !s.is_empty()) {
            cur = cur
                .as_object_mut()
                .unwrap()
                .entry(seg)
                .or_insert_with(|| Json::Object(serde_json::Map::new()));
            if !cur.is_object() {
                return Err("daiv frame: path collision".into());
            }
        }
        cur.as_object_mut()
            .unwrap()
            .insert(field.to_string(), typed);
    }
    // Objects whose keys are all numeric (plus the list marker)
    // become arrays; leaf objects keep their shape.
    fn arrayify(v: Json) -> Json {
        match v {
            Json::Object(map) => {
                let is_list = map.get("kind").and_then(|k| k.as_str()) == Some("list")
                    && map
                        .keys()
                        .all(|k| k == "kind" || k.parse::<usize>().is_ok());
                if is_list {
                    let mut items: Vec<(usize, Json)> = map
                        .into_iter()
                        .filter(|(k, _)| k != "kind")
                        .filter_map(|(k, v)| k.parse::<usize>().ok().map(|i| (i, arrayify(v))))
                        .collect();
                    items.sort_by_key(|(i, _)| *i);
                    Json::Array(items.into_iter().map(|(_, v)| v).collect())
                } else {
                    Json::Object(map.into_iter().map(|(k, v)| (k, arrayify(v))).collect())
                }
            }
            other => other,
        }
    }
    Ok(arrayify(root))
}

/// The session's wire format.
#[derive(Clone, Copy, PartialEq)]
enum Wire {
    Json,
    Daiv,
}

fn write_msg(out: &mut impl Write, wire: Wire, msg: &Json) -> std::io::Result<()> {
    match wire {
        Wire::Json => writeln!(out, "{msg}"),
        Wire::Daiv => {
            let frame = daiv_encode(msg);
            out.write_all(frame.as_bytes())?;
            writeln!(out)
        }
    }?;
    out.flush()
}

/// Read one message: a line (JSON) or a blank-line-terminated
/// frame (daiv). `Ok(None)` on EOF.
fn read_msg(inp: &mut impl BufRead, wire: Wire) -> Result<Option<Json>, String> {
    match wire {
        Wire::Json => {
            let mut line = String::new();
            loop {
                line.clear();
                let n = inp.read_line(&mut line).map_err(|e| e.to_string())?;
                if n == 0 {
                    return Ok(None);
                }
                if !line.trim().is_empty() {
                    return serde_json::from_str(&line)
                        .map(Some)
                        .map_err(|e| format!("bad message: {e}"));
                }
            }
        }
        Wire::Daiv => {
            let mut frame = String::new();
            let mut line = String::new();
            loop {
                line.clear();
                let n = inp.read_line(&mut line).map_err(|e| e.to_string())?;
                if n == 0 {
                    return if frame.trim().is_empty() {
                        Ok(None)
                    } else {
                        daiv_decode(&frame).map(Some)
                    };
                }
                if line.trim().is_empty() {
                    if frame.trim().is_empty() {
                        continue;
                    }
                    return daiv_decode(&frame).map(Some);
                }
                frame.push_str(&line);
            }
        }
    }
}

// ---------------------------------------------------------------
// Server
// ---------------------------------------------------------------

/// Serve `adapter` on stdin/stdout until EOF. This is the whole
/// server side of a tool's `quarb-serve` subcommand:
///
/// ```ignore
/// let vault = my_tool::open(...)?;
/// quarb_serve::serve(&vault.arbor(), |n| vault.locator(n), "my-tool");
/// ```
pub fn serve(
    adapter: &impl ArborAdapter,
    locator: impl Fn(NodeId) -> String,
    name: &str,
) -> std::io::Result<()> {
    let stdin = std::io::stdin();
    let mut inp = BufReader::new(stdin.lock());
    let mut out = std::io::stdout().lock();
    let mut wire = Wire::Json;
    let mut typed = false;
    loop {
        let req = match read_msg(&mut inp, wire) {
            Ok(Some(r)) => r,
            Ok(None) => break,
            Err(e) => {
                write_msg(&mut out, wire, &json!({"error": e}))?;
                continue;
            }
        };
        // The format switch is the one op the dispatch cannot answer:
        // its ack must ride the OLD wire, then the session upgrades.
        if req.pointer("/op").and_then(|v| v.as_str()) == Some("format") {
            let want = req.pointer("/format").and_then(|v| v.as_str());
            if want == Some("daiv") {
                write_msg(&mut out, wire, &json!({"ok": true}))?;
                wire = Wire::Daiv;
                continue;
            }
            write_msg(&mut out, wire, &json!({"ok": want == Some("json")}))?;
            continue;
        }
        let resp = respond(adapter, &locator, name, &req, &mut typed);
        write_msg(&mut out, wire, &resp)?;
    }
    Ok(())
}

/// Answer one request. Pure dispatch (no I/O), so it is directly
/// testable; `typed` is the session's negotiated value capability,
/// set by the hello request's `"typed": true` field.
fn respond(
    adapter: &impl ArborAdapter,
    locator: &impl Fn(NodeId) -> String,
    name: &str,
    req: &Json,
    typed: &mut bool,
) -> Json {
    let op = req.pointer("/op").and_then(|v| v.as_str()).unwrap_or("");
    let node = NodeId(req.pointer("/node").and_then(|v| v.as_u64()).unwrap_or(0));
    let name_arg = req.pointer("/name").and_then(|v| v.as_str()).unwrap_or("");
    let value_json = |v: &Value| value_to_json(v, *typed);
    match op {
        "hello" => {
            // Capability negotiation: a client that understands typed
            // instant/duration/quantity encodings says so; the server
            // echoes the grant. Legacy peers (bare hello) keep the
            // string fallback. `"serve": 1` is load-bearing — old
            // clients hard-check it.
            *typed = req.pointer("/typed").and_then(|v| v.as_bool()) == Some(true);
            if *typed {
                json!({"serve": 1, "name": name, "formats": ["daiv", "json"], "typed": true})
            } else {
                json!({"serve": 1, "name": name, "formats": ["daiv", "json"]})
            }
        }
        "root" => json!({"node": adapter.root().0}),
        "children" => json!({"nodes": nodes_json(&adapter.children(node))}),
        "children_named" => {
            json!({"nodes": nodes_json(&adapter.children_named(node, name_arg))})
        }
        "name" => json!({"name": adapter.name(node)}),
        "child_host" => json!({"node": adapter.child_host(node).0}),
        "non_tree_nodes" => json!({"nodes": nodes_json(&adapter.non_tree_nodes())}),
        "walks_for_references" => json!({"value": adapter.walks_for_references()}),
        "properties" => json!({"properties": adapter
            .properties(node)
            .iter()
            .map(|(k, v)| json!({"name": k, "value": value_json(v)}))
            .collect::<Vec<_>>()}),
        "parent" => json!({"node": adapter.parent(node).map(|n| n.0)}),
        "traits" => json!({"traits": adapter.traits(node)}),
        "property" => json!({"value": adapter
            .property(node, name_arg)
            .as_ref()
            .map(value_json)}),
        "default_value" => {
            json!({"value": adapter.default_value(node).as_ref().map(value_json)})
        }
        "metadata" => json!({"value": adapter
            .metadata(node, name_arg)
            .as_ref()
            .map(value_json)}),
        "resolve" => {
            let hint = req.pointer("/hint").and_then(|v| v.as_str());
            json!({"node": adapter.resolve(node, name_arg, hint).map(|n| n.0)})
        }
        "links" => json!({"links": links_json(&adapter.links(node))}),
        "backlinks" => json!({"links": links_json(&adapter.backlinks(node))}),
        "link_property" => {
            let source = NodeId(req.pointer("/source").and_then(|v| v.as_u64()).unwrap_or(0));
            let target = NodeId(req.pointer("/target").and_then(|v| v.as_u64()).unwrap_or(0));
            let label = req.pointer("/label").and_then(|v| v.as_str()).unwrap_or("");
            json!({"value": adapter
                .link_property(source, label, target, name_arg)
                .as_ref()
                .map(value_json)})
        }
        "locator" => json!({"locator": locator(node)}),
        other => json!({"error": format!("unknown op: {other}")}),
    }
}

// ---------------------------------------------------------------
// Client
// ---------------------------------------------------------------

/// A served adapter: a child process speaking the protocol,
/// presented as an ordinary `ArborAdapter`.
pub struct ServeAdapter {
    child: RefCell<std::process::Child>,
    stdin: RefCell<std::process::ChildStdin>,
    stdout: RefCell<BufReader<std::process::ChildStdout>>,
    /// The tool's self-reported name (from the handshake).
    pub name: String,
    /// The negotiated wire (daiv when the server offers it).
    wire: RefCell<Wire>,
    cache: RefCell<HashMap<String, Json>>,
    /// The program as the mount wrote it, for SERVE_UNANSWERED.
    command: String,
    /// The stream is out of step and is read no more: a line that was
    /// no message stood where an answer was due ([`Self::call`]).
    out_of_step: std::cell::Cell<bool>,
}

/// Why a request has no answer.
#[derive(Debug)]
enum Unanswered {
    /// The program's stream closed before an answer.
    Closed,
    /// What the program wrote is no message, in the reader's words.
    NoMessage(String),
    /// An earlier line was no message: the stream is out of step and
    /// the request was not sent.
    OutOfStep,
    /// The program answered with an error, in its words.
    Refused(String),
    /// The request could not be written. A broken pipe is no such
    /// failure ([`exchange`]), and a pipe knows no other.
    Unwritten(std::io::Error),
}

/// The handshake refuses in these words, as it did.
impl From<Unanswered> for ServeError {
    fn from(unanswered: Unanswered) -> ServeError {
        match unanswered {
            Unanswered::Closed => ServeError::Protocol("server closed the stream".into()),
            Unanswered::OutOfStep => ServeError::Protocol(
                "the stream is out of step after a line that is no message".into(),
            ),
            Unanswered::NoMessage(why) | Unanswered::Refused(why) => ServeError::Protocol(why),
            Unanswered::Unwritten(e) => ServeError::Io(e),
        }
    }
}

/// One request and its answer. The request is written with SIGPIPE
/// blocked on this thread ([`quarb::env::sigpipe_blocked`]):
/// under the default disposition `qua` restores for its own stdout,
/// a write to a program that had exited killed `qua`, exit 141 and no
/// message: 42 of lang's 400 runs of `serve:echo hello` four at a
/// time on 2026-12-10, and none of nine run one at a time.
///
/// A program that has gone is one that did not read the request: the
/// broken pipe is no error of its own, and what the program left on
/// its standard output is read as its answer. So the run says the
/// same whether the program outlived the write or not: a first line
/// that is no message is "bad message", and nothing at all is
/// "server closed the stream".
fn exchange(
    out: &mut impl Write,
    inp: &mut impl BufRead,
    wire: Wire,
    req: &Json,
) -> Result<Json, Unanswered> {
    match quarb::env::sigpipe_blocked(|| write_msg(out, wire, req)) {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
        written => written.map_err(Unanswered::Unwritten)?,
    }
    let resp = read_msg(inp, wire)
        .map_err(Unanswered::NoMessage)?
        .ok_or(Unanswered::Closed)?;
    if let Some(err) = resp.pointer("/error").and_then(|v| v.as_str()) {
        return Err(Unanswered::Refused(err.to_string()));
    }
    Ok(resp)
}

impl ServeAdapter {
    /// Spawn `command` (through the shell) and handshake.
    pub fn spawn(command: &str) -> Result<Self, ServeError> {
        let mut child = std::process::Command::new("sh")
            .arg("-c")
            .arg(command)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = BufReader::new(child.stdout.take().expect("piped stdout"));
        let mut adapter = ServeAdapter {
            child: RefCell::new(child),
            stdin: RefCell::new(stdin),
            stdout: RefCell::new(stdout),
            name: String::new(),
            wire: RefCell::new(Wire::Json),
            cache: RefCell::new(HashMap::new()),
            command: command.to_string(),
            out_of_step: std::cell::Cell::new(false),
        };
        // `typed: true` asks for structured instant/duration/quantity
        // encodings; old servers ignore the unknown field and answer
        // with string fallbacks — graceful both ways.
        let hello = adapter.call(&json!({"op": "hello", "typed": true}))?;
        if hello.pointer("/serve").and_then(|v| v.as_u64()) != Some(1) {
            return Err(ServeError::Protocol(
                "handshake failed (no {\"serve\":1})".into(),
            ));
        }
        adapter.name = hello
            .pointer("/name")
            .and_then(|v| v.as_str())
            .unwrap_or("served")
            .to_string();
        // Upgrade to the daiv wire when offered (the default for
        // every first-party server; JSON stays the foreign floor).
        let daiv_offered = hello
            .pointer("/formats")
            .and_then(|v| v.as_array())
            .is_some_and(|a| a.iter().any(|f| f.as_str() == Some("daiv")));
        if daiv_offered {
            let ack = adapter.call(&json!({"op": "format", "format": "daiv"}))?;
            if ack.pointer("/ok").and_then(|v| v.as_bool()) == Some(true) {
                *adapter.wire.borrow_mut() = Wire::Daiv;
            }
        }
        Ok(adapter)
    }

    fn call(&self, req: &Json) -> Result<Json, Unanswered> {
        let key = req.to_string();
        if let Some(c) = self.cache.borrow().get(&key) {
            return Ok(c.clone());
        }
        // A line that is no message leaves the stream out of step:
        // the protocol carries no number of the request, so the
        // answer the program then writes to this request would be
        // read as the answer to the next, and so to the end of the
        // run, each kept in the cache under the wrong request. The
        // stream is read no more, and every request after takes its
        // default: "short or empty", as SERVE_UNANSWERED says. (The
        // requests went on: with one stray line before its first
        // `name` answer a shelf of three answered null, Iliad,
        // Odyssey, the second node under the first's name. The
        // review of 2026-12-17, frontends B3.)
        if self.out_of_step.get() {
            return Err(Unanswered::OutOfStep);
        }
        let wire = *self.wire.borrow();
        let resp = exchange(
            &mut *self.stdin.borrow_mut(),
            &mut *self.stdout.borrow_mut(),
            wire,
            req,
        )
        .inspect_err(|why| {
            if matches!(why, Unanswered::NoMessage(_)) {
                self.out_of_step.set(true);
            }
        })?;
        self.cache.borrow_mut().insert(key, resp.clone());
        Ok(resp)
    }

    /// A request after the handshake: its answer, or null where it
    /// has none, which every operation reads as its default. A
    /// program that answers with an error is the protocol at work
    /// (an older server errs on an operation it does not know) and
    /// stays silent. A program that left the request unanswered is
    /// told ([`Self::unanswered`]).
    fn call_ok(&self, req: Json) -> Json {
        match self.call(&req) {
            Ok(resp) => resp,
            Err(unanswered) => {
                self.unanswered(&req, &unanswered);
                Json::Null
            }
        }
    }

    /// SERVE_UNANSWERED (the user's ruling AS252 of 2026-12-11): the
    /// program stopped answering after the handshake, its stream
    /// closed or what it wrote no message. The request took its
    /// default in silence, and so did every one after it: a query
    /// over a program that had exited answered nothing, with no word
    /// and exit 0. Told once per mount in a run, naming the program
    /// as the mount wrote it and the first request left unanswered.
    fn unanswered(&self, req: &Json, why: &Unanswered) {
        let op = req.pointer("/op").and_then(|v| v.as_str()).unwrap_or("");
        let what = match why {
            // (out of step: the line that was no message is told)
            Unanswered::Refused(_) | Unanswered::Unwritten(_) | Unanswered::OutOfStep => return,
            Unanswered::Closed => {
                format!("its stream closed before it answered a '{op}' request")
            }
            Unanswered::NoMessage(reader) => {
                format!("what it wrote for a '{op}' request is no message ({reader})")
            }
        };
        quarb::warn_once_from_source(
            quarb::diagnostic::SERVE_UNANSWERED,
            "source",
            &format!(
                "the program of serve:{} stopped answering after the handshake: ",
                self.command
            ),
            &format!(
                "{what}; a request left unanswered takes what its operation answers by \
                 default, so the result can be short or empty"
            ),
        );
    }

    /// The served locator (`/jots/41`, whatever the tool says).
    pub fn locator(&self, node: NodeId) -> String {
        self.call_ok(json!({"op": "locator", "node": node.0}))
            .pointer("/locator")
            .and_then(|v| v.as_str())
            .unwrap_or("/")
            .to_string()
    }
}

impl Drop for ServeAdapter {
    fn drop(&mut self) {
        let _ = self.child.borrow_mut().kill();
    }
}

impl ArborAdapter for ServeAdapter {
    fn root(&self) -> NodeId {
        NodeId(
            self.call_ok(json!({"op": "root"}))
                .pointer("/node")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
        )
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.call_ok(json!({"op": "children", "node": node.0}))
            .pointer("/nodes")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_u64()).map(NodeId).collect())
            .unwrap_or_default()
    }

    fn children_named(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        self.call_ok(json!({"op": "children_named", "node": node.0, "name": name}))
            .pointer("/nodes")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_u64()).map(NodeId).collect())
            .unwrap_or_default()
    }

    fn name(&self, node: NodeId) -> Option<String> {
        self.call_ok(json!({"op": "name", "node": node.0}))
            .pointer("/name")
            .and_then(|v| v.as_str())
            .map(str::to_string)
    }

    /// A server that predates the op answers with an error, which
    /// `call_ok` maps to Null → the node itself, the trait default.
    /// An older server errs on the op; the client takes none.
    fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
        self.call_ok(json!({"op": "properties", "node": node.0}))
            .pointer("/properties")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|e| {
                        Some((
                            e.pointer("/name")?.as_str()?.to_string(),
                            value_from_json(e.pointer("/value")?),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// An older server errs on the op; the client takes false.
    fn walks_for_references(&self) -> bool {
        self.call_ok(json!({"op": "walks_for_references"}))
            .pointer("/value")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    /// An older server errs on the op; the client takes none.
    fn non_tree_nodes(&self) -> Vec<NodeId> {
        self.call_ok(json!({"op": "non_tree_nodes"}))
            .pointer("/nodes")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_u64()).map(NodeId).collect())
            .unwrap_or_default()
    }

    fn child_host(&self, node: NodeId) -> NodeId {
        self.call_ok(json!({"op": "child_host", "node": node.0}))
            .pointer("/node")
            .and_then(|v| v.as_u64())
            .map(NodeId)
            .unwrap_or(node)
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.call_ok(json!({"op": "parent", "node": node.0}))
            .pointer("/node")
            .and_then(|v| v.as_u64())
            .map(NodeId)
    }

    fn traits(&self, node: NodeId) -> Vec<String> {
        self.call_ok(json!({"op": "traits", "node": node.0}))
            .pointer("/traits")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        let resp = self.call_ok(json!({"op": "property", "node": node.0, "name": name}));
        let v = resp.pointer("/value")?;
        if v.is_null() {
            return None;
        }
        Some(value_from_json(v))
    }

    fn default_value(&self, node: NodeId) -> Option<Value> {
        let resp = self.call_ok(json!({"op": "default_value", "node": node.0}));
        let v = resp.pointer("/value")?;
        if v.is_null() {
            return None;
        }
        Some(value_from_json(v))
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        let resp = self.call_ok(json!({"op": "metadata", "node": node.0, "name": key}));
        let v = resp.pointer("/value")?;
        if v.is_null() {
            return None;
        }
        Some(value_from_json(v))
    }

    fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
        let mut req = json!({"op": "resolve", "node": node.0, "name": property});
        if let Some(h) = hint {
            req["hint"] = json!(h);
        }
        self.call_ok(req)
            .pointer("/node")
            .and_then(|v| v.as_u64())
            .map(NodeId)
    }

    fn link_property(
        &self,
        source: NodeId,
        label: &str,
        target: NodeId,
        name: &str,
    ) -> Option<Value> {
        // An old server answers unknown-op with an error, which
        // call_ok maps to Null → None: bare-edge semantics, exactly
        // the trait default. (Errors are not cached, so a legacy
        // server is re-asked per edge — acceptable.)
        let resp = self.call_ok(json!({
            "op": "link_property",
            "source": source.0,
            "label": label,
            "target": target.0,
            "name": name,
        }));
        let v = resp.pointer("/value")?;
        if v.is_null() {
            return None;
        }
        Some(value_from_json(v))
    }

    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        self.call_ok(json!({"op": "links", "node": node.0}))
            .pointer("/links")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|l| {
                        Some((
                            l.pointer("/label")?.as_str()?.to_string(),
                            NodeId(l.pointer("/node")?.as_u64()?),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        self.call_ok(json!({"op": "backlinks", "node": node.0}))
            .pointer("/links")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|l| {
                        Some((
                            l.pointer("/label")?.as_str()?.to_string(),
                            NodeId(l.pointer("/node")?.as_u64()?),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Carry `v` as a server would carry a property value: wrap it in
    /// the `{"value": ...}` response, push it through the daiv wire,
    /// and read `/value` back on the client side.
    fn daiv_roundtrip(v: Json) -> Json {
        let frame = daiv_encode(&json!({ "value": v }));
        let back = daiv_decode(&frame).expect("frame decodes");
        back.pointer("/value").cloned().unwrap_or(Json::Null)
    }

    #[test]
    fn json_looking_string_survives_verbatim() {
        // A string whose content is literally `"quoted"` rides a plain
        // `str` leaf and must not be un-quoted in transit. This was
        // the bug: the decoder guess-decoded any JSON-looking payload.
        let wire = value_to_json(&Value::Str("\"quoted\"".into()), false);
        assert_eq!(daiv_roundtrip(wire), json!("\"quoted\""));
    }

    #[test]
    fn fallback_encoded_strings_roundtrip() {
        // Values that cannot ride a leaf verbatim (leading `$`, or an
        // embedded line break) take the JSON-encoded fallback and must
        // decode back to the original.
        for original in ["$ref", "line1\nline2"] {
            let wire = value_to_json(&Value::Str(original.to_string()), false);
            assert_eq!(daiv_roundtrip(wire), json!(original), "for {original:?}");
        }
    }

    #[test]
    fn plain_string_and_scalars_roundtrip() {
        assert_eq!(
            daiv_roundtrip(value_to_json(&Value::Str("hello".into()), false)),
            json!("hello")
        );
        assert_eq!(
            daiv_roundtrip(value_to_json(&Value::Int(42), false)),
            json!(42)
        );
        assert_eq!(
            daiv_roundtrip(value_to_json(&Value::Bool(true), false)),
            json!(true)
        );
    }

    fn sample_instant() -> Value {
        Value::Instant {
            secs: 1_700_000_000,
            nanos: 500,
            offset_min: Some(-120),
            calendar: Default::default(),
        }
    }

    #[test]
    fn typed_values_roundtrip_json() {
        for v in [
            sample_instant(),
            Value::seconds(3600, 0),
            Value::Quantity {
                value: 14.0,
                base: "B".into(),
                written: None,
                glued: false,
            },
            Value::Quantity {
                value: 42_000.0,
                base: "m".into(),
                written: Some((42.0, "km".into())),
                glued: false,
            },
            Value::list(vec![sample_instant(), Value::Int(1)]),
        ] {
            assert_eq!(value_from_json(&value_to_json(&v, true)), v, "for {v:?}");
        }
    }

    #[test]
    fn typed_values_roundtrip_daiv() {
        // The daiv wire has no native instant leaf: the tagged object
        // flows through the generic object flattener and reassembles
        // on the far side, where value_from_json reads the tag.
        for v in [
            sample_instant(),
            Value::seconds(5, 1),
            Value::Quantity {
                value: 14.0,
                base: "B".into(),
                written: None,
                glued: false,
            },
        ] {
            let back = daiv_roundtrip(value_to_json(&v, true));
            assert_eq!(value_from_json(&back), v, "for {v:?}");
        }
    }

    #[test]
    fn legacy_encoding_stays_stringly() {
        // Without the negotiated capability, typed values keep the
        // pre-negotiation wire: their display string.
        let wire = value_to_json(&sample_instant(), false);
        assert_eq!(
            wire.pointer("/t").and_then(|t| t.as_str()),
            Some("str"),
            "legacy instants must wire as strings"
        );
    }

    /// A two-node toy adapter with one annotated edge, for dispatch
    /// tests.
    struct Toy;
    impl ArborAdapter for Toy {
        fn root(&self) -> NodeId {
            NodeId(0)
        }
        fn children(&self, node: NodeId) -> Vec<NodeId> {
            if node.0 == 0 { vec![NodeId(1)] } else { vec![] }
        }
        fn name(&self, node: NodeId) -> Option<String> {
            (node.0 == 1).then(|| "leaf".into())
        }
        fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
            (node.0 == 1 && key == "created").then(sample_instant)
        }
        fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
            if node.0 == 0 {
                vec![("cites".into(), NodeId(1))]
            } else {
                vec![]
            }
        }
        fn link_property(
            &self,
            source: NodeId,
            label: &str,
            target: NodeId,
            name: &str,
        ) -> Option<Value> {
            (source.0 == 0 && label == "cites" && target.0 == 1 && name == "tags")
                .then(|| Value::list(vec![Value::Str("key".into())]))
        }
    }

    fn ask(req: Json, typed: &mut bool) -> Json {
        respond(&Toy, &|n| format!("/{}", n.0), "toy", &req, typed)
    }

    #[test]
    fn hello_negotiates_typed() {
        let mut typed = false;
        let resp = ask(json!({"op": "hello", "typed": true}), &mut typed);
        assert!(typed);
        assert_eq!(resp.pointer("/serve"), Some(&json!(1)));
        assert_eq!(resp.pointer("/typed"), Some(&json!(true)));
        // A legacy hello resets the grant and omits the field.
        let resp = ask(json!({"op": "hello"}), &mut typed);
        assert!(!typed);
        assert_eq!(resp.pointer("/typed"), None);
        assert_eq!(resp.pointer("/serve"), Some(&json!(1)));
    }

    #[test]
    fn link_property_dispatch() {
        let mut typed = true;
        let resp = ask(
            json!({"op": "link_property", "source": 0, "label": "cites",
                   "target": 1, "name": "tags"}),
            &mut typed,
        );
        assert_eq!(
            value_from_json(resp.pointer("/value").unwrap()),
            Value::list(vec![Value::Str("key".into())])
        );
        // A bare edge answers null.
        let resp = ask(
            json!({"op": "link_property", "source": 0, "label": "cites",
                   "target": 1, "name": "since"}),
            &mut typed,
        );
        assert!(resp.pointer("/value").unwrap().is_null());
    }

    #[test]
    fn typed_metadata_respects_session_flag() {
        let mut typed = false;
        ask(json!({"op": "hello", "typed": true}), &mut typed);
        let resp = ask(
            json!({"op": "metadata", "node": 1, "name": "created"}),
            &mut typed,
        );
        assert_eq!(
            resp.pointer("/value/t").and_then(|t| t.as_str()),
            Some("instant")
        );
        let mut legacy = false;
        ask(json!({"op": "hello"}), &mut legacy);
        let resp = ask(
            json!({"op": "metadata", "node": 1, "name": "created"}),
            &mut legacy,
        );
        assert_eq!(
            resp.pointer("/value/t").and_then(|t| t.as_str()),
            Some("str")
        );
    }

    #[test]
    fn unknown_op_still_errors() {
        let mut typed = false;
        let resp = ask(json!({"op": "mutate"}), &mut typed);
        assert!(resp.pointer("/error").is_some());
    }

    /// A writer whose every write fails as `kind`: the pipe of a
    /// program that has exited (`BrokenPipe`), or another failure.
    struct Fails(std::io::ErrorKind);

    impl Write for Fails {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(self.0.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(self.0.into())
        }
    }

    /// What one exchange answers, in words, where the program left
    /// `left` on its standard output.
    fn exchanged(out: &mut impl Write, left: &str) -> String {
        let mut inp = std::io::Cursor::new(left.as_bytes().to_vec());
        match exchange(out, &mut inp, Wire::Json, &json!({"op": "hello"})) {
            Ok(resp) => resp.to_string(),
            Err(unanswered) => ServeError::from(unanswered).to_string(),
        }
    }

    /// A program that has gone answers as one that stayed and did not
    /// read: the broken pipe is no error of its own, and what the
    /// program left is its answer.
    #[test]
    fn a_program_that_has_gone_answers_as_one_that_stayed() {
        let gone = || Fails(std::io::ErrorKind::BrokenPipe);
        let mut stayed: Vec<u8> = Vec::new();
        for left in ["hello\n", "", "{\"serve\":1}\n", "{\"error\":\"no\"}\n"] {
            assert_eq!(
                exchanged(&mut gone(), left),
                exchanged(&mut stayed, left),
                "left {left:?}"
            );
        }
        assert_eq!(
            exchanged(&mut gone(), "hello\n"),
            "serve: bad message: expected value at line 1 column 1"
        );
        assert_eq!(
            exchanged(&mut gone(), ""),
            "serve: server closed the stream"
        );
        assert_eq!(exchanged(&mut gone(), "{\"serve\":1}\n"), "{\"serve\":1}");
        assert_eq!(exchanged(&mut gone(), "{\"error\":\"no\"}\n"), "serve: no");
        // a failure of another kind is reported as it is
        let mut denied = Fails(std::io::ErrorKind::PermissionDenied);
        assert!(
            exchanged(&mut denied, "hello\n").starts_with("serve: permission denied"),
            "{}",
            exchanged(&mut denied, "hello\n")
        );
        // what each is to the warning after the handshake: the closed
        // stream and the line that is no message are told, a half
        // line among them, and an error answered is the protocol
        let unanswered = |out: &mut dyn Write, left: &str| {
            let mut out = out;
            let mut inp = std::io::Cursor::new(left.as_bytes().to_vec());
            exchange(&mut out, &mut inp, Wire::Json, &json!({"op": "root"})).unwrap_err()
        };
        assert!(matches!(unanswered(&mut gone(), ""), Unanswered::Closed));
        assert!(matches!(
            unanswered(&mut gone(), "hello\n"),
            Unanswered::NoMessage(_)
        ));
        assert!(matches!(
            unanswered(&mut gone(), "{\"node\":"),
            Unanswered::NoMessage(_)
        ));
        assert!(matches!(
            unanswered(&mut gone(), "{\"error\":\"no\"}\n"),
            Unanswered::Refused(_)
        ));
        assert!(matches!(
            unanswered(&mut denied, "hello\n"),
            Unanswered::Unwritten(_)
        ));
    }
}
