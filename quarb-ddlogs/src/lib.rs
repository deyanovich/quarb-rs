//! Datadog Logs adapter for the Quarb query engine.
//!
//! The logs-family design sheet, over Datadog's Logs Search API:
//! a mount is a *bounded snapshot* — `since=` and/or `limit=` are
//! mandatory — of whatever a `query=` (Datadog's own search
//! syntax, applied server-side) selects across the org's indexed
//! logs. Entries sit at the root as `/entry` children, oldest
//! first.
//!
//! Datadog's envelope calls severity `status` and threads
//! correlation through `dd.trace_id`; both get family spellings
//! on top of their native ones:
//!
//! - **Properties**: `::status` (native) with the lowercased
//!   status as a trait (`/entry<error>`) and the numeric family
//!   rank at `:::severity`; `::timestamp` (a typed instant),
//!   `::service`, `::host`, `::trace` (minted from
//!   `dd.trace_id` when present — the join key). Anything else
//!   falls through to the event's custom attributes, then its
//!   tags — a `env:prod` tag answers `::env`.
//! - **The default value** (`::`) is the log message.
//! - **Children**: the custom-attribute tree, and `tags`.
//! - **Metadata**: `:::severity`, `:::id`, `:::index`.
//!
//! **Transport and auth**: `POST /api/v2/logs/events/search`
//! with `DD-API-KEY` + `DD-APPLICATION-KEY` from `$DD_API_KEY` /
//! `$DD_APP_KEY`; the site from `site=` or `$DD_SITE`
//! (`datadoghq.com` default — EU orgs want `datadoghq.eu`).
//! `endpoint=` overrides the URL (the bottled test server).
//!
//! **Target**:
//! `ddl:?since=1h&until=…&query=…&limit=N&site=…&endpoint=…`
//! (`datadog:` works too).

use quarb::temporal::parse_iso;
use quarb::{ArborAdapter, NodeId, Value};
use quarb_logs::{Field, decode_json, duration_secs, is_duration, percent_decode, str_value};
use serde_json::Value as Json;
use serde_json::json;
use std::cell::RefCell;

/// An error connecting to or reading Datadog Logs.
#[derive(Debug, thiserror::Error)]
pub enum DdlError {
    #[error("datadog: {0}")]
    Api(String),
    #[error(
        "ddlogs target: {0} (expected ddl:?since=1h&query=…&limit=N; \
         a mount must be bounded — give it since= and/or limit=)"
    )]
    Target(quarb::target::Quoted),
}

/// One log event, decoded.
#[derive(Clone)]
struct Event {
    secs: i64,
    nanos: u32,
    offset_min: Option<i16>,
    status: String,
    rank: i64,
    service: Option<String>,
    host: Option<String>,
    message: Option<String>,
    /// `dd.trace_id`, when present.
    trace: Option<String>,
    id: Option<String>,
    index: Option<String>,
    /// The event's custom attributes.
    attrs: Vec<(String, Field)>,
    /// `key:value` tags, split.
    tags: Vec<(String, String)>,
}

enum Kind {
    Root,
    Entry(usize),
    Field(Field),
}

struct Node {
    kind: Kind,
    name: Option<String>,
    parent: Option<NodeId>,
    children: RefCell<Option<Vec<NodeId>>>,
}

/// A bounded snapshot of Datadog log events.
pub struct DdlAdapter {
    events: Vec<Event>,
    nodes: RefCell<Vec<Node>>,
}

/// The family severity rank for Datadog's status words.
fn status_rank(s: &str) -> i64 {
    match s.to_ascii_lowercase().as_str() {
        "emergency" => 800,
        "alert" => 700,
        "critical" => 600,
        "error" => 500,
        "warn" | "warning" => 400,
        "notice" => 300,
        "info" => 200,
        "debug" | "trace" => 100,
        _ => 0,
    }
}

struct Target {
    since: Option<String>,
    until: Option<String>,
    query: Option<String>,
    limit: Option<u64>,
    site: Option<String>,
    endpoint: Option<String>,
}

fn parse_target(target: &str) -> Result<Target, DdlError> {
    let rest = target
        .strip_prefix("ddl:")
        .or_else(|| target.strip_prefix("datadog:"))
        .ok_or_else(|| DdlError::Target(quarb::target::Quoted::of(target)))?;
    let rest = rest.trim_start_matches("//").trim_start_matches('?');
    let query_string = rest;
    // an option the scheme does not take is refused, naming the
    // ones it takes (ruling 2026-11-29, decision 10): it was read
    // as absent, a misspelt option with it
    if let Some(why) = quarb::target::unknown_option(
        Some(query_string),
        &["endpoint", "limit", "query", "since", "site", "until"],
    ) {
        return Err(DdlError::Target(quarb::target::Quoted::of(&why)));
    }
    let param = |k: &str| {
        query_string
            .split('&')
            .find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(percent_decode))
    };
    let since = param("since");
    if let Some(s) = &since
        && !is_duration(s)
        && parse_iso(s).is_none()
    {
        return Err(DdlError::Target(quarb::target::Quoted::of(
            &quarb_logs::not_a_span(s),
        )));
    }
    let until = param("until");
    if let Some(u) = &until
        && parse_iso(u).is_none()
    {
        return Err(DdlError::Target(quarb::target::Quoted::of(&format!(
            "until={u}: not an ISO instant"
        ))));
    }
    let limit = match param("limit") {
        None => None,
        Some(l) => Some(l.parse::<u64>().map_err(|_| {
            DdlError::Target(quarb::target::Quoted::of(&format!(
                "limit={l}: not a number"
            )))
        })?),
    };
    if since.is_none() && limit.is_none() {
        return Err(DdlError::Target(quarb::target::Quoted::of(&format!(
            "{target}: unbounded — an org's indexes hold more logs than \
             you want to snapshot"
        ))));
    }
    Ok(Target {
        since,
        until,
        query: param("query"),
        limit,
        site: param("site"),
        endpoint: param("endpoint"),
    })
}

/// Decode one v2 log event.
fn decode_event(o: &Json) -> Option<Event> {
    let a = o.pointer("/attributes")?;
    let ts = a.pointer("/timestamp")?.as_str()?;
    let (secs, nanos, offset_min) = parse_iso(ts)?;
    let status = a
        .pointer("/status")
        .and_then(|v| v.as_str())
        .unwrap_or("info")
        .to_string();
    let attrs: Vec<(String, Field)> = a
        .pointer("/attributes")
        .and_then(|v| v.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), decode_json(v))).collect())
        .unwrap_or_default();
    let trace = a.pointer("/attributes/dd/trace_id").and_then(|v| match v {
        Json::String(s) => Some(s.clone()),
        Json::Number(n) => Some(n.to_string()),
        _ => None,
    });
    let tags: Vec<(String, String)> = a
        .pointer("/tags")
        .and_then(|v| v.as_array())
        .map(|ts| {
            ts.iter()
                .filter_map(|t| t.as_str())
                .filter_map(|t| {
                    t.split_once(':')
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Event {
        secs,
        nanos,
        offset_min,
        rank: status_rank(&status),
        status,
        service: a
            .pointer("/service")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        host: a
            .pointer("/host")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        message: a
            .pointer("/message")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        trace,
        id: o
            .pointer("/id")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        index: a
            .pointer("/index")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        attrs,
        tags,
    })
}

impl DdlAdapter {
    /// Open a bounded snapshot of the org's logs.
    pub fn open(target: &str) -> Result<Self, DdlError> {
        let t = parse_target(target)?;
        let api_key = std::env::var("DD_API_KEY")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| DdlError::Api("no $DD_API_KEY in the environment".into()))?;
        let app_key = std::env::var("DD_APP_KEY")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| DdlError::Api("no $DD_APP_KEY in the environment".into()))?;
        let site = t
            .site
            .clone()
            .or_else(|| {
                std::env::var("DD_SITE")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_else(|| "datadoghq.com".into());
        let base = t
            .endpoint
            .clone()
            .unwrap_or_else(|| format!("https://api.{site}"));
        let url = format!("{}/api/v2/logs/events/search", base.trim_end_matches('/'));

        // With the invocation instant pinned (`qua --now`), a
        // relative window resolves against *it* rather than the
        // provider's clock: the request carries absolute bounds,
        // so a pinned run replays. Unpinned, the provider's own
        // `now-…` arithmetic stands as before.
        let pinned = quarb::invocation_instant().map(|(secs, _)| secs);
        let (from, to) = match pinned {
            Some(now) => {
                let iso = |secs: i64| quarb::temporal::format_instant(secs, 0, Some(0));
                let from = match &t.since {
                    Some(s) if is_duration(s) => iso(now - duration_secs(s).unwrap_or(0)),
                    Some(s) => s.clone(),
                    None => iso(now - 900),
                };
                let to = t.until.clone().unwrap_or_else(|| iso(now));
                (from, to)
            }
            None => {
                let from = match &t.since {
                    // (the service's relative time: a span written as
                    // digits and one of s, m, h, d goes as written,
                    // other span text in seconds)
                    Some(s) if is_duration(s) => {
                        format!("now-{}", quarb_logs::service_span(s).unwrap_or_default())
                    }
                    Some(s) => s.clone(),
                    None => "now-15m".into(),
                };
                (from, t.until.clone().unwrap_or_else(|| "now".into()))
            }
        };

        let mut events: Vec<Event> = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut filter = json!({ "from": from, "to": to });
            if let Some(q) = &t.query
                && !q.trim().is_empty()
            {
                filter["query"] = json!(q.trim());
            }
            let page_limit = t
                .limit
                .map(|l| (l - (events.len() as u64).min(l)).clamp(1, 1000))
                .unwrap_or(1000);
            let mut page = json!({ "limit": page_limit });
            if let Some(c) = &cursor {
                page["cursor"] = json!(c);
            }
            let body = json!({ "filter": filter, "page": page, "sort": "timestamp" });
            let resp = quarb_http::agent()
                .post(&url)
                .set("DD-API-KEY", api_key.trim())
                .set("DD-APPLICATION-KEY", app_key.trim())
                .set("Content-Type", "application/json")
                .send_string(&body.to_string())
                .map_err(|e| DdlError::Api(format!("logs/events/search: {e}")))?;
            let text = quarb::source::text_from_reader(resp.into_reader())
                .map_err(|e| DdlError::Api(format!("logs/events/search: {e}")))?;
            let doc: Json = serde_json::from_str(&text)
                .map_err(|e| DdlError::Api(format!("logs/events/search: {e}")))?;
            for e in doc
                .pointer("/data")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
            {
                if let Some(ev) = decode_event(e) {
                    events.push(ev);
                }
            }
            if let Some(l) = t.limit
                && events.len() as u64 >= l
            {
                events.truncate(l as usize);
                break;
            }
            cursor = doc
                .pointer("/meta/page/after")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            if cursor.is_none() {
                break;
            }
        }
        Ok(Self::from_events(events))
    }

    /// Build from already-fetched v2 log-event objects — the test
    /// fixture's entry point.
    pub fn from_json(docs: &[Json]) -> Self {
        Self::from_events(docs.iter().filter_map(decode_event).collect())
    }

    fn from_events(mut events: Vec<Event>) -> Self {
        events.sort_by(|a, b| (a.secs, a.nanos, &a.id).cmp(&(b.secs, b.nanos, &b.id)));
        let adapter = DdlAdapter {
            events,
            nodes: RefCell::new(vec![Node {
                kind: Kind::Root,
                name: None,
                parent: None,
                children: RefCell::new(None),
            }]),
        };
        let ids: Vec<NodeId> = (0..adapter.events.len())
            .map(|i| {
                adapter.push(Node {
                    kind: Kind::Entry(i),
                    name: Some("entry".into()),
                    parent: Some(NodeId(0)),
                    children: RefCell::new(None),
                })
            })
            .collect();
        *adapter.nodes.borrow()[0].children.borrow_mut() = Some(ids);
        adapter
    }

    fn push(&self, node: Node) -> NodeId {
        let mut nodes = self.nodes.borrow_mut();
        let id = NodeId(nodes.len() as u64);
        nodes.push(node);
        id
    }

    /// The id the service gives the entry the node is, or stands in.
    /// It is one step, written as a step writes a name, so in quotes
    /// where a bare name does not spell it (the user's ruling of
    /// 2026-12-23, L123: "one that a source keeps as a single text is
    /// one step"). Until 0.80 the id stood as the service writes it.
    fn entry_id(&self, node: NodeId) -> Option<String> {
        let nodes = self.nodes.borrow();
        let mut at = Some(node);
        while let Some(id) = at {
            let n = &nodes[id.0 as usize];
            if let Kind::Entry(i) = &n.kind {
                return self.events[*i].id.as_deref().map(quarb::step_name);
            }
            at = n.parent;
        }
        None
    }

    /// A human-readable locator: `/entry[N]/…`.
    pub fn locator(&self, node: NodeId) -> String {
        let mut parts = Vec::new();
        let mut cur = Some(node);
        while let Some(id) = cur {
            let nodes = self.nodes.borrow();
            let n = &nodes[id.0 as usize];
            match &n.kind {
                Kind::Root => {}
                Kind::Entry(i) => parts.push(format!("entry[{}]", i + 1)),
                Kind::Field(_) => {
                    parts.push(quarb::step_name(n.name.as_deref().unwrap_or_default()))
                }
            }
            cur = n.parent;
        }
        parts.reverse();
        format!("/{}", parts.join("/"))
    }

    fn kids_of(&self, node: NodeId) -> Vec<NodeId> {
        enum Plan {
            Done(Vec<NodeId>),
            Leaf,
            Entry(usize),
            Fields(Vec<(String, Field)>),
            Items(Vec<Field>),
        }
        let plan = {
            let nodes = self.nodes.borrow();
            let n = &nodes[node.0 as usize];
            if let Some(k) = &*n.children.borrow() {
                Plan::Done(k.clone())
            } else {
                match &n.kind {
                    Kind::Root => Plan::Leaf,
                    Kind::Entry(i) => Plan::Entry(*i),
                    Kind::Field(Field::Map(entries)) => Plan::Fields(entries.clone()),
                    Kind::Field(Field::List(items)) => Plan::Items(items.clone()),
                    Kind::Field(Field::Scalar(_)) => Plan::Leaf,
                }
            }
        };
        let made = match plan {
            Plan::Done(k) => return k,
            Plan::Leaf => Vec::new(),
            Plan::Entry(i) => {
                let e = &self.events[i];
                let mut kids: Vec<(String, Field)> = e.attrs.clone();
                if !e.tags.is_empty() {
                    kids.push((
                        "tags".into(),
                        Field::Map(
                            e.tags
                                .iter()
                                .map(|(k, v)| (k.clone(), Field::Scalar(str_value(v))))
                                .collect(),
                        ),
                    ));
                }
                kids.into_iter()
                    .map(|(k, f)| {
                        self.push(Node {
                            kind: Kind::Field(f),
                            name: Some(k),
                            parent: Some(node),
                            children: RefCell::new(None),
                        })
                    })
                    .collect()
            }
            Plan::Fields(entries) => entries
                .into_iter()
                .map(|(k, f)| {
                    self.push(Node {
                        kind: Kind::Field(f),
                        name: Some(k),
                        parent: Some(node),
                        children: RefCell::new(None),
                    })
                })
                .collect(),
            Plan::Items(items) => items
                .into_iter()
                // (an item is named by its place, as every list's is:
                // `quarb::item_name`)
                .enumerate()
                .map(|(i, f)| {
                    self.push(Node {
                        kind: Kind::Field(f),
                        name: Some(quarb::item_name(i)),
                        parent: Some(node),
                        children: RefCell::new(None),
                    })
                })
                .collect(),
        };
        *self.nodes.borrow()[node.0 as usize].children.borrow_mut() = Some(made.clone());
        made
    }

    fn entry_of(&self, node: NodeId) -> Option<usize> {
        match self.nodes.borrow()[node.0 as usize].kind {
            Kind::Entry(i) => Some(i),
            _ => None,
        }
    }
}

impl ArborAdapter for DdlAdapter {
    /// This source defines no references to resolve.
    fn resolves_references(&self) -> bool {
        false
    }

    fn root(&self) -> NodeId {
        NodeId(0)
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.kids_of(node)
    }

    /// An entry's path has the ordinal its print has (spec: Provenance
    /// of a Value, the path "with its ordinal among the siblings of
    /// that name wherever the name repeats"). Every entry is named
    /// `entry`, and the engine lists a node's siblings for a walked
    /// document only: until 0.78 the provenance string and a reference
    /// of the third entry said `/entry`, where it prints `/entry[3]`.
    /// The place is the entry's among those this reading fetched,
    /// which another reading may give to another entry.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        quarb::Provenance {
            path: Some(self.locator(node)),
            dpid: self.entry_id(node),
            ..Default::default()
        }
    }

    fn name(&self, node: NodeId) -> Option<String> {
        self.nodes.borrow()[node.0 as usize].name.clone()
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.nodes.borrow()[node.0 as usize].parent
    }

    /// The events stand in the order the log gave them and bear no
    /// name (spec: Digests, "The chain and the nesting"): `entry` is
    /// this reader's word for each.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => Some(quarb::adapter::ChildrenStand::Items),
            // an entry's fields: a set under their names
            Kind::Entry(_) => Some(quarb::adapter::ChildrenStand::Members),
            Kind::Field(_) => None,
        }
    }

    /// `<entry>` with its status beside it, `<list>`, or the scalar's
    /// kind. A map below an entry carries no trait: the container that
    /// holds its members under names is a node and nothing more, so its
    /// kind reads `node` and `<!*>` selects it (the user's ruling of
    /// 2026-12-22, AT9: "In quarb, arrays are @-prefixed, scalars are
    /// properties, and objects are nodes", which lang reads as of the
    /// container and of no format). It carried `map` until 0.80. An
    /// entry keeps `<entry>`.
    fn traits(&self, node: NodeId) -> Vec<String> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => vec!["log".into()],
            Kind::Entry(i) => vec!["entry".into(), self.events[*i].status.to_ascii_lowercase()],
            Kind::Field(f) => match f {
                Field::Map(_) => Vec::new(),
                Field::List(_) => vec!["list".into()],
                Field::Scalar(v) => vec![quarb::adapter::value_kind(v).into()],
            },
        }
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        if let Some(i) = self.entry_of(node) {
            let e = &self.events[i];
            let envelope = match name {
                "status" => Some(Value::Str(e.status.clone())),
                "timestamp" => Some(Value::Instant {
                    secs: e.secs,
                    nanos: e.nanos,
                    offset_min: e.offset_min,
                    calendar: Default::default(),
                }),
                "service" => e.service.clone().map(Value::Str),
                "host" => e.host.clone().map(Value::Str),
                "trace" => e.trace.clone().map(Value::Str),
                _ => None,
            };
            if envelope.is_some() {
                return envelope;
            }
            if let Some(v) = e
                .attrs
                .iter()
                .find(|(k, _)| k == name)
                .and_then(|(_, f)| f.scalar())
            {
                return Some(v);
            }
            if let Some((_, v)) = e.tags.iter().find(|(k, _)| k == name) {
                return Some(str_value(v));
            }
            return None;
        }
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Field(Field::Map(entries)) => entries
                .iter()
                .find(|(k, _)| k == name)
                .and_then(|(_, f)| f.scalar()),
            _ => None,
        }
    }

    fn default_value(&self, node: NodeId) -> Option<Value> {
        if let Some(i) = self.entry_of(node) {
            return self.events[i].message.clone().map(Value::Str);
        }
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Field(f) => f.scalar(),
            _ => None,
        }
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones

    /// a node answers).

    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &["severity", "id", "index"]
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        // (the trait a keyed container carried until 0.80, for the
        // engine's note: KIND_RENAMED)
        if key == quarb::adapter::KINDS_RENAMED {
            return (node == self.root()).then(|| quarb::adapter::keyed_trait_renamed("map"));
        }
        // (the trait a list node carried until 0.79, for the
        // engine's note: KIND_RENAMED)
        if key == quarb::adapter::KINDS_RENAMED {
            return (node == self.root()).then(quarb::adapter::list_trait_renamed);
        }
        let i = self.entry_of(node)?;
        let e = &self.events[i];
        match key {
            "severity" => Some(Value::Int(e.rank)),
            "id" => e.id.clone().map(Value::Str),
            "index" => e.index.clone().map(Value::Str),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<Json> {
        serde_json::from_str(
            r#"[
              {"id": "d-2", "type": "log", "attributes": {
                "timestamp": "2026-07-25T14:02:07.610Z",
                "status": "error", "service": "checkout",
                "host": "gke-node-7",
                "message": "processor timeout",
                "index": "main",
                "tags": ["env:prod", "team:payments"],
                "attributes": {"order": "o-1402", "timeout_ms": 2800,
                               "dd": {"trace_id": "77cc41090e"}}}},
              {"id": "d-1", "type": "log", "attributes": {
                "timestamp": "2026-07-25T14:02:07.550Z",
                "status": "info", "service": "gateway",
                "message": "POST /pay 500",
                "tags": ["env:prod"],
                "attributes": {"http": {"status_code": 500},
                               "dd": {"trace_id": "77cc41090e"}}}}
            ]"#,
        )
        .unwrap()
    }

    #[test]
    fn bounded_mount_is_enforced() {
        assert!(matches!(parse_target("ddl:"), Err(DdlError::Target(_))));
        assert!(matches!(
            parse_target("ddl:?query=service:checkout"),
            Err(DdlError::Target(_))
        ));
        assert!(parse_target("ddl:?since=1h").is_ok());
        assert!(parse_target("datadog:?limit=500&site=datadoghq.eu").is_ok());
    }

    #[test]
    fn events_decode_and_query() {
        let a = DdlAdapter::from_json(&fixture());
        let run = |q: &str| match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| a.locator(*n)).collect(),
        };
        // Oldest first; :: is the message; the status is a trait
        // and an ordered rank.
        assert_eq!(run("/entry::"), vec!["POST /pay 500", "processor timeout"]);
        assert_eq!(run("/entry<error>::service"), vec!["checkout"]);
        assert_eq!(run("/entry[:::severity >= 400] @| count"), vec!["1"]);
        // Fallthrough: custom attributes, then tags.
        assert_eq!(run("/entry[::order]::order"), vec!["o-1402"]);
        assert_eq!(run("/entry[::team]::team"), vec!["payments"]);
        // Nested custom attributes navigate as children.
        assert_eq!(
            run("/entry[/http/status_code:: = 500]::service"),
            vec!["gateway"]
        );
        // The minted trace joins the two services.
        let joined = run(
            "/entry<error> <=> /entry[::service = 'gateway'][::trace = $$0::trace] \
             | %(::order; edge = $$1::)",
        );
        assert_eq!(
            joined,
            vec!["%(order = \"o-1402\"; edge = \"POST /pay 500\")"]
        );
    }

    /// An entry's path has the ordinal its print has, and the path of
    /// every node below starts with it (spec: Provenance of a Value,
    /// the path "with its ordinal among the siblings of that name
    /// wherever the name repeats"). Typed again, the print finds its
    /// node and no other. Until 0.78 the adapter said no path, and
    /// the line of the second entry said `/entry`.
    #[test]
    fn a_node_says_the_path_it_prints() {
        let a = DdlAdapter::from_json(&fixture());
        let printed: Vec<String> = a.children(a.root()).iter().map(|n| a.locator(*n)).collect();
        assert_eq!(printed, vec!["/entry[1]", "/entry[2]"]);
        let mut below = a.children(a.root());
        let mut seen = 0;
        while let Some(n) = below.pop() {
            let path = a.locator(n);
            assert_eq!(a.provenance(n).path.as_deref(), Some(path.as_str()));
            match quarb::run(&path, &a).unwrap() {
                quarb::QueryResult::Nodes(found) => assert_eq!(found, vec![n], "{path}"),
                quarb::QueryResult::Values(_) => panic!("{path}: values"),
            }
            seen += 1;
            below.extend(a.children(n));
        }
        assert!(seen > 8, "{seen} nodes");
    }

    /// An entry answers the id the service gives it, a node that
    /// stands in the entry answers the entry's, and an entry the
    /// service gave no id answers none. (No test held a store's
    /// identifier. The review of 2026-12-17.) The id is one step,
    /// written as a step writes a name: in quotes where a bare step
    /// does not spell it, as the last here, which holds a colon (the
    /// user's ruling of 2026-12-23, L123).
    #[test]
    fn an_entry_answers_the_services_id() {
        let mut docs = fixture();
        docs.push(
            serde_json::from_str(
                r#"{"type": "log", "attributes": {
                    "timestamp": "2026-07-25T14:03:00.000Z",
                    "status": "info", "message": "no id"}}"#,
            )
            .unwrap(),
        );
        docs.push(
            serde_json::from_str(
                r#"{"id": "d:3", "type": "log", "attributes": {
                    "timestamp": "2026-07-25T14:04:00.000Z",
                    "status": "info", "message": "an id with a colon"}}"#,
            )
            .unwrap(),
        );
        let a = DdlAdapter::from_json(&docs);
        let entries = a.children(a.root());
        let ids: Vec<Option<String>> = entries.iter().map(|n| a.provenance(*n).dpid).collect();
        assert_eq!(
            ids,
            vec![
                Some("d-1".to_string()),
                Some("d-2".to_string()),
                None,
                Some(r#""d:3""#.to_string())
            ]
        );
        let below = a.children(entries[0]);
        assert!(!below.is_empty());
        assert!(below.iter().all(|n| a.provenance(*n).dpid == ids[0]));
    }

    /// A map below an entry, one of the attributes or the one the
    /// reader makes of the tags, carries no trait: it is a node and
    /// nothing more, so its kind reads `node`, a word that is no trait,
    /// and `<!*>` selects it (the user's ruling of 2026-12-22, AT9: "In
    /// quarb, arrays are @-prefixed, scalars are properties, and
    /// objects are nodes", which lang reads as of the container and of
    /// no format). A list keeps `list`, a scalar its type, and an entry
    /// `entry` with its status. It carried `map` until 0.80: `:kind`
    /// answered "map", `<map>` selected it and `<!*>` selected nothing.
    #[test]
    fn a_map_carries_no_trait() {
        let docs: Vec<Json> = serde_json::from_str(
            r#"[
              {"id": "c-1", "type": "log", "attributes": {
                "timestamp": "2026-07-25T14:00:00.000Z",
                "status": "info", "service": "library",
                "message": "catalogued",
                "tags": ["room:east"],
                "attributes": {"shelf": {"title": "Iliad", "lines": 15693},
                               "authors": ["Homer", {"name": "Herodotus"}]}}}
            ]"#,
        )
        .unwrap();
        let a = DdlAdapter::from_json(&docs);
        let run = |q: &str| match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| a.locator(*n)).collect(),
        };
        // a map of the attributes, one in a list, and the tags
        for map in ["/entry/shelf", "/entry/authors/2", "/entry/tags"] {
            assert_eq!(
                run(&format!("{map} | @(:kind; :traits)")),
                [r#"@("node"; @())"#],
                "{map}"
            );
        }
        assert_eq!(
            run("//*<!*>"),
            ["/entry[1]/shelf", "/entry[1]/authors/2", "/entry[1]/tags"]
        );
        // a list keeps `list`, a scalar its type, an entry its words
        assert_eq!(
            run("/entry/authors | @(:kind; :traits)"),
            [r#"@("list"; @("list"))"#]
        );
        assert_eq!(
            run("/entry/shelf/* | @(:kind; :traits)"),
            [r#"@("string"; @("string"))"#, r#"@("number"; @("number"))"#]
        );
        assert_eq!(
            run("/entry | @(:kind; :traits)"),
            [r#"@("entry"; @("entry"; "info"))"#]
        );
        // the old word and the kind's word are no traits
        assert_eq!(run("//*<map> @| count"), ["0"]);
        assert_eq!(run("//*<node> @| count"), ["0"]);
    }

    /// The events stand in the order the log gave them and bear no
    /// name (spec: Digests, "The chain and the nesting"): `entry` is
    /// this reader's word for each. An entry holds its fields as a
    /// set under their names; a map among them and a list say
    /// nothing, and their traits decide.
    #[test]
    fn the_entries_are_items() {
        use quarb::adapter::ChildrenStand;
        let a = DdlAdapter::from_json(&fixture());
        assert_eq!(a.children_stand(a.root()), Some(ChildrenStand::Items));
        let entries = a.children(a.root());
        assert!(!entries.is_empty());
        for entry in entries {
            assert_eq!(a.children_stand(entry), Some(ChildrenStand::Members));
            for field in a.children(entry) {
                assert_eq!(a.children_stand(field), None);
            }
        }
    }
}
