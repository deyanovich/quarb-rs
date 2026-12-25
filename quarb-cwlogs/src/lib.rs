//! AWS CloudWatch Logs adapter for the Quarb query engine.
//!
//! The gcplogs design sheet, over AWS: a mount is a *bounded
//! snapshot* — `since=` and/or `limit=` are mandatory, an
//! unbounded target is refused — and log events become an arbor.
//! With a group named in the target, its events sit at the root
//! as `/entry` children, oldest first; without one, the root
//! holds a child per log group (short name = the path's last
//! segment), each group's events fetched lazily on first touch.
//!
//! CloudWatch's envelope is thinner than GCP's — no severity, no
//! trace — so the payload matters more: a JSON `message` decodes
//! into an attribute subtree with property fallthrough, which
//! makes `::level`, `::requestId`, or whatever your services log
//! addressable as plain properties, and any shared field a
//! `<=>` join key across groups.
//!
//! - **Properties**: `::timestamp` (a typed instant),
//!   `::logStream`; everything else falls through to the decoded
//!   payload's top level.
//! - **The default value** (`::`) is the raw message for text
//!   events, or the `message`/`logMessage` convention inside
//!   JSON payloads.
//! - **Metadata**: `:::group` (the full log-group name),
//!   `:::stream`, `:::received` (ingestion instant), `:::id`
//!   (the event id).
//!
//! **Transport and auth**: SigV4-signed calls to the
//! `Logs_20140328` JSON protocol via the shared `quarb-aws`
//! plumbing — the credential chain (env, `~/.aws/credentials`)
//! and region resolution behave as every other AWS adapter here.
//! `endpoint=` overrides the URL (LocalStack, and the bottled
//! test server).
//!
//! **Target**:
//! `cwl:[GROUP]?since=1h&until=…&filter=…&limit=N&region=…&endpoint=…`
//! (`cloudwatch:` works too). `since` takes a duration (`30m`,
//! `1h`, `2d`) or an ISO instant; `filter` is a CloudWatch
//! filter pattern, applied server-side.

use quarb::temporal::parse_iso;
use quarb::{ArborAdapter, NodeId, Value};
use quarb_logs::{Field, decode_json, duration_ms, percent_decode};
use serde_json::Value as Json;
use serde_json::json;
use std::cell::RefCell;

/// An error connecting to or reading CloudWatch Logs.
#[derive(Debug, thiserror::Error)]
pub enum CwlError {
    #[error("cloudwatch: {0}")]
    Api(String),
    #[error(
        "cwlogs target: {0} (expected cwl:[GROUP]?since=1h&filter=…&limit=N; \
         a mount must be bounded — give it since= and/or limit=)"
    )]
    Target(quarb::target::Quoted),
}

/// One log event, decoded.
#[derive(Clone)]
struct Event {
    secs: i64,
    nanos: u32,
    received: Option<(i64, u32)>,
    stream: Option<String>,
    id: Option<String>,
    /// The raw message when it is not JSON.
    text: Option<String>,
    /// The JSON message as a field tree.
    payload: Option<Field>,
}

enum Kind {
    Root,
    /// A log group (full name, short node name), events lazy.
    Group(String),
    Event {
        group: usize,
        idx: usize,
    },
    Field(Field),
}

struct Node {
    kind: Kind,
    name: Option<String>,
    parent: Option<NodeId>,
    children: RefCell<Option<Vec<NodeId>>>,
}

/// A bounded snapshot of CloudWatch log events.
pub struct CwlAdapter {
    t: Target,
    creds: quarb_aws::Credentials,
    region: String,
    endpoint: String,
    /// Full group names, indexed by the `Kind::Event.group` slot;
    /// events cached per group after the first fetch.
    groups: RefCell<Vec<(String, Vec<Event>)>>,
    nodes: RefCell<Vec<Node>>,
}

struct Target {
    group: Option<String>,
    since_ms: Option<i64>,
    until_ms: Option<i64>,
    filter: Option<String>,
    limit: Option<u64>,
}

/// Parse the target; `region`/`endpoint` come back separately so
/// the pure part stays testable.
fn parse_target(target: &str) -> Result<(Target, Option<String>, Option<String>), CwlError> {
    let rest = target
        .strip_prefix("cwl:")
        .or_else(|| target.strip_prefix("cloudwatch:"))
        .ok_or_else(|| CwlError::Target(quarb::target::Quoted::of(target)))?;
    let rest = rest.trim_start_matches("//");
    let (group, query) = match rest.split_once('?') {
        Some((g, q)) => (g, Some(q)),
        None => (rest, None),
    };
    // an option the scheme does not take is refused, naming the
    // ones it takes (ruling 2026-11-29, decision 10): it was read
    // as absent, a misspelt option with it
    if let Some(why) = quarb::target::unknown_option(
        query,
        &["endpoint", "filter", "limit", "region", "since", "until"],
    ) {
        return Err(CwlError::Target(quarb::target::Quoted::of(&why)));
    }
    let param = |k: &str| {
        query.and_then(|q| {
            q.split('&')
                .find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(percent_decode))
        })
    };
    // The pinned invocation instant resolves `since=` (see
    // quarb::now_secs) — a pinned run's window replays.
    let now_ms = quarb::now_secs() * 1000;
    let since_ms = match param("since") {
        None => None,
        Some(s) => Some(if let Some(d) = duration_ms(&s) {
            now_ms - d
        } else if let Some((secs, nanos, _)) = parse_iso(&s) {
            secs * 1000 + (nanos / 1_000_000) as i64
        } else {
            return Err(CwlError::Target(quarb::target::Quoted::of(
                &quarb_logs::not_a_span(&s),
            )));
        }),
    };
    let until_ms = match param("until") {
        None => None,
        Some(u) => match parse_iso(&u) {
            Some((secs, nanos, _)) => Some(secs * 1000 + (nanos / 1_000_000) as i64),
            None => {
                return Err(CwlError::Target(quarb::target::Quoted::of(&format!(
                    "until={u}: not an ISO instant"
                ))));
            }
        },
    };
    let limit = match param("limit") {
        None => None,
        Some(l) => Some(l.parse::<u64>().map_err(|_| {
            CwlError::Target(quarb::target::Quoted::of(&format!(
                "limit={l}: not a number"
            )))
        })?),
    };
    if since_ms.is_none() && limit.is_none() {
        return Err(CwlError::Target(quarb::target::Quoted::of(&format!(
            "{target}: unbounded — a busy group holds more events than \
             you want to snapshot"
        ))));
    }
    Ok((
        Target {
            group: (!group.is_empty()).then(|| group.to_string()),
            since_ms,
            until_ms,
            filter: param("filter"),
            limit,
        },
        param("region"),
        param("endpoint"),
    ))
}

/// Decode one FilterLogEvents event.
fn decode_event(o: &Json) -> Option<Event> {
    let ms = o.pointer("/timestamp")?.as_i64()?;
    let message = o.pointer("/message").and_then(|v| v.as_str()).unwrap_or("");
    let trimmed = message.trim();
    let (text, payload) = if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(v) = serde_json::from_str::<Json>(trimmed)
    {
        (None, Some(decode_json(&v)))
    } else {
        (Some(message.trim_end().to_string()), None)
    };
    Some(Event {
        secs: ms.div_euclid(1000),
        nanos: (ms.rem_euclid(1000) as u32) * 1_000_000,
        received: o
            .pointer("/ingestionTime")
            .and_then(|v| v.as_i64())
            .map(|ms| {
                (
                    ms.div_euclid(1000),
                    (ms.rem_euclid(1000) as u32) * 1_000_000,
                )
            }),
        stream: o
            .pointer("/logStreamName")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        id: o
            .pointer("/eventId")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        text,
        payload,
    })
}

/// A group's short node name: the last path segment
/// (`/aws/lambda/checkout` → `checkout`).
fn short_group(full: &str) -> String {
    full.rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or(full)
        .to_string()
}

impl CwlAdapter {
    /// Open a bounded snapshot of `target`'s log events.
    pub fn open(target: &str) -> Result<Self, CwlError> {
        let (t, region, endpoint) = parse_target(target)?;
        let creds = quarb_aws::load_credentials().ok_or_else(|| {
            CwlError::Api(
                "no AWS credentials (env AWS_ACCESS_KEY_ID/… or ~/.aws/credentials)".into(),
            )
        })?;
        let region = quarb_aws::region(region.as_deref());
        let endpoint = endpoint.unwrap_or_else(|| format!("https://logs.{region}.amazonaws.com/"));
        let adapter = CwlAdapter {
            t,
            creds,
            region,
            endpoint,
            groups: RefCell::new(Vec::new()),
            nodes: RefCell::new(vec![Node {
                kind: Kind::Root,
                name: None,
                parent: None,
                children: RefCell::new(None),
            }]),
        };
        adapter.seed()?;
        Ok(adapter)
    }

    /// One signed `Logs_20140328` call.
    fn call(&self, action: &str, body: &Json) -> Result<Json, CwlError> {
        let payload = serde_json::to_vec(body).map_err(|e| CwlError::Api(e.to_string()))?;
        let target = format!("Logs_20140328.{action}");
        let extra = [
            ("content-type", "application/x-amz-json-1.1"),
            ("x-amz-target", target.as_str()),
        ];
        let headers = quarb_aws::sign(
            &self.creds,
            "POST",
            &self.endpoint,
            &self.region,
            "logs",
            &payload,
            &extra,
        );
        let mut req = quarb_http::agent().post(&self.endpoint);
        for (k, v) in &headers {
            if k != "host" {
                req = req.set(k, v);
            }
        }
        let resp = req
            .send_bytes(&payload)
            .map_err(|e| CwlError::Api(format!("{action}: {e}")))?;
        let text = quarb::source::text_from_reader(resp.into_reader())
            .map_err(|e| CwlError::Api(format!("{action}: {e}")))?;
        serde_json::from_str(&text).map_err(|e| CwlError::Api(format!("{action}: {e}")))
    }

    /// Fill the root: the named group's events, or one child per
    /// discovered group (events lazy).
    fn seed(&self) -> Result<(), CwlError> {
        let root_kids: Vec<NodeId> = match self.t.group.clone() {
            Some(full) => {
                let events = self.fetch_events(&full, None)?;
                self.groups.borrow_mut().push((full, events));
                let n = self.groups.borrow()[0].1.len();
                (0..n)
                    .map(|idx| {
                        self.push(Node {
                            kind: Kind::Event { group: 0, idx },
                            name: Some("entry".into()),
                            parent: Some(NodeId(0)),
                            children: RefCell::new(None),
                        })
                    })
                    .collect()
            }
            None => {
                let mut names: Vec<String> = Vec::new();
                let mut token: Option<String> = None;
                loop {
                    let mut body = json!({});
                    if let Some(tk) = &token {
                        body["nextToken"] = json!(tk);
                    }
                    let resp = self.call("DescribeLogGroups", &body)?;
                    for g in resp
                        .pointer("/logGroups")
                        .and_then(|v| v.as_array())
                        .into_iter()
                        .flatten()
                    {
                        if let Some(n) = g.pointer("/logGroupName").and_then(|v| v.as_str()) {
                            names.push(n.to_string());
                        }
                    }
                    token = resp
                        .pointer("/nextToken")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    if token.is_none() {
                        break;
                    }
                }
                names.sort();
                names
                    .into_iter()
                    .map(|full| {
                        let short = short_group(&full);
                        self.push(Node {
                            kind: Kind::Group(full),
                            name: Some(short),
                            parent: Some(NodeId(0)),
                            children: RefCell::new(None),
                        })
                    })
                    .collect()
            }
        };
        *self.nodes.borrow()[0].children.borrow_mut() = Some(root_kids);
        Ok(())
    }

    /// One bounded FilterLogEvents sweep of a group, oldest first.
    /// The group's events in the mount's window, `cut` to a prefix
    /// where a step keeps one (the pushdown scanning round,
    /// 2026-11-06): the paging stops at the first `cut` events, the
    /// mount's `limit=` still the ceiling.
    fn fetch_events(&self, group: &str, cut: Option<usize>) -> Result<Vec<Event>, CwlError> {
        let mut events: Vec<Event> = Vec::new();
        let mut token: Option<String> = None;
        let limit = match (self.t.limit, cut) {
            (Some(l), Some(c)) => Some(l.min(c as u64)),
            (Some(l), None) => Some(l),
            (None, Some(c)) => Some(c as u64),
            (None, None) => None,
        };
        loop {
            let mut body = json!({ "logGroupName": group });
            if let Some(s) = self.t.since_ms {
                body["startTime"] = json!(s);
            }
            if let Some(u) = self.t.until_ms {
                body["endTime"] = json!(u);
            }
            if let Some(f) = &self.t.filter {
                body["filterPattern"] = json!(f);
            }
            if let Some(l) = limit {
                let want = l - (events.len() as u64).min(l);
                body["limit"] = json!(want.clamp(1, 10_000));
            }
            if let Some(tk) = &token {
                body["nextToken"] = json!(tk);
            }
            let resp = self.call("FilterLogEvents", &body)?;
            for e in resp
                .pointer("/events")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
            {
                if let Some(ev) = decode_event(e) {
                    events.push(ev);
                }
            }
            if let Some(l) = limit
                && events.len() as u64 >= l
            {
                events.truncate(l as usize);
                break;
            }
            token = resp
                .pointer("/nextToken")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            if token.is_none() {
                break;
            }
        }
        events.sort_by(|a, b| (a.secs, a.nanos, &a.id).cmp(&(b.secs, b.nanos, &b.id)));
        Ok(events)
    }

    fn push(&self, node: Node) -> NodeId {
        let mut nodes = self.nodes.borrow_mut();
        let id = NodeId(nodes.len() as u64);
        nodes.push(node);
        id
    }

    /// The stream and the event id of the event the node is, or stands
    /// in, its group before them where the mount holds several: a
    /// step each, written as a step writes a name, the event id as
    /// the names before it (the user's ruling of 2026-12-23, L123:
    /// "every step is written as a step writes a name, in quotes
    /// where a bare name does not spell it, whatever the source and
    /// whoever made the identifier"). Until 0.80 the event id stood
    /// at the end as the service writes it.
    fn entry_id(&self, node: NodeId) -> Option<String> {
        let nodes = self.nodes.borrow();
        let mut at = Some(node);
        while let Some(id) = at {
            let n = &nodes[id.0 as usize];
            if let Kind::Event { group, idx } = &n.kind {
                return {
                    let groups = self.groups.borrow();
                    let (full, events) = &groups[*group];
                    let e = &events[*idx];
                    let several = n
                        .parent
                        .is_some_and(|p| matches!(nodes[p.0 as usize].kind, Kind::Group(_)));
                    e.id.as_ref().map(|id| {
                        several
                            .then_some(full.as_str())
                            .into_iter()
                            .chain(e.stream.as_deref())
                            .chain(std::iter::once(id.as_str()))
                            .map(quarb::step_name)
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                };
            }
            at = n.parent;
        }
        None
    }

    /// A human-readable locator: `[group/]entry[N]/…`.
    pub fn locator(&self, node: NodeId) -> String {
        let mut parts = Vec::new();
        let mut cur = Some(node);
        while let Some(id) = cur {
            let nodes = self.nodes.borrow();
            let n = &nodes[id.0 as usize];
            match &n.kind {
                Kind::Root => {}
                Kind::Event { idx, .. } => parts.push(format!("entry[{}]", idx + 1)),
                _ => parts.push(quarb::step_name(n.name.as_deref().unwrap_or_default())),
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
            Group(String),
            Event(usize, usize),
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
                    Kind::Group(full) => Plan::Group(full.clone()),
                    Kind::Event { group, idx } => Plan::Event(*group, *idx),
                    Kind::Field(Field::Map(entries)) => Plan::Fields(entries.clone()),
                    Kind::Field(Field::List(items)) => Plan::Items(items.clone()),
                    Kind::Field(Field::Scalar(_)) => Plan::Leaf,
                }
            }
        };
        let made = match plan {
            Plan::Done(k) => return k,
            Plan::Leaf => Vec::new(),
            Plan::Group(full) => {
                // Refused and left uncached.
                let events = match self.fetch_events(&full, None) {
                    Ok(ev) => ev,
                    Err(e) => {
                        quarb::record_refusal(format!("cwlogs: reading group {full}: {e}"));
                        return Vec::new();
                    }
                };
                let gi = {
                    let mut groups = self.groups.borrow_mut();
                    groups.push((full, events));
                    groups.len() - 1
                };
                let n = self.groups.borrow()[gi].1.len();
                (0..n)
                    .map(|idx| {
                        self.push(Node {
                            kind: Kind::Event { group: gi, idx },
                            name: Some("entry".into()),
                            parent: Some(node),
                            children: RefCell::new(None),
                        })
                    })
                    .collect()
            }
            Plan::Event(g, i) => {
                let fields = match &self.groups.borrow()[g].1[i].payload {
                    Some(Field::Map(entries)) => entries.clone(),
                    _ => Vec::new(),
                };
                fields
                    .into_iter()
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

    fn event_at(&self, node: NodeId) -> Option<(usize, usize)> {
        match self.nodes.borrow()[node.0 as usize].kind {
            Kind::Event { group, idx } => Some((group, idx)),
            _ => None,
        }
    }
}

impl ArborAdapter for CwlAdapter {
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

    /// `/group/* @| [..k]` on a group not yet listed fetches k events
    /// and no more (the pushdown scanning round, 2026-11-06); the
    /// nodes stand on their own, the group's listing still to come
    /// when a later step asks for it whole.
    fn select(&self, from: NodeId, plan: &quarb::StepPlan<'_>) -> Option<quarb::Selection> {
        let k = plan.limit?;
        if plan.axis != quarb::PlanAxis::Child
            || !plan.conjuncts.is_empty()
            || !plan.traits.is_empty()
            || plan.name.is_some_and(|n| n != "entry")
        {
            return None;
        }
        let full = {
            let nodes = self.nodes.borrow();
            let n = &nodes[from.0 as usize];
            if n.children.borrow().is_some() {
                return None;
            }
            match &n.kind {
                Kind::Group(full) => full.clone(),
                _ => return None,
            }
        };
        let events = match self.fetch_events(&full, Some(k)) {
            Ok(ev) => ev,
            Err(e) => {
                quarb::record_refusal(format!("cwlogs: reading group {full}: {e}"));
                return None;
            }
        };
        let gi = {
            let mut groups = self.groups.borrow_mut();
            groups.push((full, events));
            groups.len() - 1
        };
        let n = self.groups.borrow()[gi].1.len();
        Some(quarb::Selection {
            nodes: (0..n)
                .map(|idx| {
                    let id = self.push(Node {
                        kind: Kind::Event { group: gi, idx },
                        name: Some("entry".into()),
                        parent: Some(from),
                        children: RefCell::new(None),
                    });
                    (id, 1)
                })
                .collect(),
            applied: Vec::new(),
        })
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

    /// A group's events stand in the order the log gave them and bear
    /// no name (spec: Digests, "The chain and the nesting"): `entry`
    /// is this reader's word for each. The root holds the events of
    /// the one group the mount names, or else the groups, a set under
    /// their names.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        use quarb::adapter::ChildrenStand;
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root if self.t.group.is_none() => Some(ChildrenStand::Members),
            Kind::Root | Kind::Group(_) => Some(ChildrenStand::Items),
            // an entry's fields: a set under their names
            Kind::Event { .. } => Some(ChildrenStand::Members),
            Kind::Field(_) => None,
        }
    }

    /// `<group>`, `<entry>`, `<list>`, or the scalar's kind. A map
    /// below an entry carries no trait: the container that holds its
    /// members under names is a node and nothing more, so its kind
    /// reads `node` and `<!*>` selects it (the user's ruling of
    /// 2026-12-22, AT9: "In quarb, arrays are @-prefixed, scalars are
    /// properties, and objects are nodes", which lang reads as of the
    /// container and of no format). It carried `map` until 0.80. An
    /// entry keeps `<entry>`.
    fn traits(&self, node: NodeId) -> Vec<String> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => vec!["log".into()],
            Kind::Group(_) => vec!["group".into()],
            Kind::Event { .. } => vec!["entry".into()],
            Kind::Field(f) => match f {
                Field::Map(_) => Vec::new(),
                Field::List(_) => vec!["list".into()],
                Field::Scalar(v) => vec![quarb::adapter::value_kind(v).into()],
            },
        }
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        if let Some((g, i)) = self.event_at(node) {
            let groups = self.groups.borrow();
            let e = &groups[g].1[i];
            let envelope = match name {
                // the service's epoch stamp, a point of the timeline
                "timestamp" => Some(Value::Instant {
                    secs: e.secs,
                    nanos: e.nanos,
                    offset_min: Some(0),
                    calendar: Default::default(),
                }),
                "logStream" => e.stream.clone().map(Value::Str),
                _ => None,
            };
            if envelope.is_some() {
                return envelope;
            }
            if let Some(Field::Map(fields)) = &e.payload {
                return fields
                    .iter()
                    .find(|(k, _)| k == name)
                    .and_then(|(_, f)| f.scalar());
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
        if let Some((g, i)) = self.event_at(node) {
            let groups = self.groups.borrow();
            let e = &groups[g].1[i];
            if let Some(t) = &e.text {
                return Some(Value::Str(t.clone()));
            }
            if let Some(Field::Map(fields)) = &e.payload {
                for k in ["message", "logMessage"] {
                    if let Some(v) = fields
                        .iter()
                        .find(|(key, _)| key == k)
                        .and_then(|(_, f)| f.scalar())
                    {
                        return Some(v);
                    }
                }
            }
            return None;
        }
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Field(f) => f.scalar(),
            _ => None,
        }
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones

    /// a node answers).

    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &["group", "stream", "received", "id"]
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
        let (g, i) = self.event_at(node)?;
        let groups = self.groups.borrow();
        let (full, events) = &groups[g];
        let e = &events[i];
        match key {
            "group" => Some(Value::Str(full.clone())),
            "stream" => e.stream.clone().map(Value::Str),
            "received" => e.received.map(|(secs, nanos)| Value::Instant {
                secs,
                nanos,
                offset_min: Some(0),
                calendar: Default::default(),
            }),
            "id" => e.id.clone().map(Value::Str),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_mount_is_enforced() {
        assert!(matches!(
            parse_target("cwl:/aws/lambda/fn"),
            Err(CwlError::Target(_))
        ));
        assert!(parse_target("cwl:/aws/lambda/fn?since=1h").is_ok());
        assert!(parse_target("cwl:?limit=100").is_ok());
        assert!(parse_target("cloudwatch:?since=2026-07-25T00:00:00Z").is_ok());
        assert!(matches!(
            parse_target("cwl:?since=fortnight"),
            Err(CwlError::Target(_))
        ));
        let (t, region, endpoint) =
            parse_target("cwl:api?since=1h&region=eu-west-1&endpoint=http://127.0.0.1:9/").unwrap();
        assert_eq!(t.group.as_deref(), Some("api"));
        assert_eq!(region.as_deref(), Some("eu-west-1"));
        assert_eq!(endpoint.as_deref(), Some("http://127.0.0.1:9/"));
    }

    #[test]
    fn event_decoding() {
        let e = decode_event(&serde_json::json!({
            "timestamp": 1753460402310i64,
            "message": "{\"level\": \"error\", \"message\": \"boom\", \"requestId\": \"r-9\"}",
            "logStreamName": "2026/07/25/[$LATEST]abc",
            "ingestionTime": 1753460403000i64,
            "eventId": "e-1"
        }))
        .unwrap();
        assert_eq!(e.secs, 1753460402);
        assert!(e.text.is_none());
        assert!(matches!(&e.payload, Some(Field::Map(m)) if m.len() == 3));

        let t = decode_event(&serde_json::json!({
            "timestamp": 1753460402310i64,
            "message": "plain line\n"
        }))
        .unwrap();
        assert_eq!(t.text.as_deref(), Some("plain line"));
        assert!(t.payload.is_none());
    }

    #[test]
    fn short_group_names() {
        assert_eq!(short_group("/aws/lambda/checkout"), "checkout");
        assert_eq!(short_group("my-flat-group"), "my-flat-group");
        assert_eq!(short_group("/ecs/api/"), "api");
    }

    /// A mount of one group whose events are read already, so that no
    /// step of a query asks the service: the root holds the entries,
    /// as a mount that names its group does.
    fn read(messages: &[&str]) -> CwlAdapter {
        let events: Vec<Event> = messages
            .iter()
            .enumerate()
            .filter_map(|(i, message)| {
                decode_event(&json!({
                    "timestamp": 1753460402310i64 + i as i64,
                    "message": message,
                    "eventId": format!("e-{i}"),
                }))
            })
            .collect();
        read_events(events)
    }

    /// The same mount over events decoded already.
    fn read_events(events: Vec<Event>) -> CwlAdapter {
        let (t, _, _) = parse_target("cwl:library?since=1h").unwrap();
        let entries = events.len();
        let a = CwlAdapter {
            t,
            creds: quarb_aws::Credentials {
                access_key: String::new(),
                secret_key: String::new(),
                session_token: None,
            },
            region: String::new(),
            endpoint: String::new(),
            groups: RefCell::new(vec![("library".to_string(), events)]),
            nodes: RefCell::new(vec![Node {
                kind: Kind::Root,
                name: None,
                parent: None,
                children: RefCell::new(None),
            }]),
        };
        let ids: Vec<NodeId> = (0..entries)
            .map(|idx| {
                a.push(Node {
                    kind: Kind::Event { group: 0, idx },
                    name: Some("entry".into()),
                    parent: Some(NodeId(0)),
                    children: RefCell::new(None),
                })
            })
            .collect();
        *a.nodes.borrow()[0].children.borrow_mut() = Some(ids);
        a
    }

    /// An event answers its stream and its event id, a step each,
    /// written as a step writes a name: a stream's name in quotes for
    /// its slashes, and the event id in quotes too where a bare step
    /// does not spell it, as the second's here, which holds a colon
    /// (the user's ruling of 2026-12-23, L123: "every step is written
    /// as a step writes a name, in quotes where a bare name does not
    /// spell it, whatever the source and whoever made the
    /// identifier"). Until 0.80 the event id stood at the end as the
    /// service writes it. A node below an event answers the event's.
    #[test]
    fn an_event_answers_its_stream_and_its_id() {
        let event = |ms: i64, stream: &str, id: &str| {
            decode_event(&json!({
                "timestamp": ms,
                "message": r#"{"line": "Sing, goddess"}"#,
                "logStreamName": stream,
                "eventId": id,
            }))
            .unwrap()
        };
        let a = read_events(vec![
            event(1753460402310, "iliad", "36812390872317981273498"),
            event(1753460402311, "2026/07/25/[$LATEST]abc", "e:1"),
        ]);
        let entries = a.children(a.root());
        let ids: Vec<Option<String>> = entries.iter().map(|n| a.provenance(*n).dpid).collect();
        assert_eq!(
            ids,
            vec![
                Some("iliad/36812390872317981273498".to_string()),
                Some(r#""2026/07/25/[$LATEST]abc"/"e:1""#.to_string())
            ]
        );
        let below = a.children(entries[1]);
        assert!(!below.is_empty());
        assert!(below.iter().all(|n| a.provenance(*n).dpid == ids[1]));
    }

    /// A map below an entry, an object inside a JSON message, carries
    /// no trait: it is a node and nothing more, so its kind reads
    /// `node`, a word that is no trait, and `<!*>` selects it (the
    /// user's ruling of 2026-12-22, AT9: "In quarb, arrays are
    /// @-prefixed, scalars are properties, and objects are nodes",
    /// which lang reads as of the container and of no format). A list
    /// keeps `list`, a scalar its type, and an entry `entry`. It
    /// carried `map` until 0.80: `:kind` answered "map", `<map>`
    /// selected it and `<!*>` selected nothing.
    #[test]
    fn a_map_carries_no_trait() {
        let a = read(&[
            r#"{"message": "catalogued", "shelf": {"title": "Iliad", "lines": 15693},
                "authors": ["Homer", {"name": "Herodotus"}]}"#,
        ]);
        let run = |q: &str| match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| a.locator(*n)).collect(),
        };
        // a map under a key and a map in a list
        for map in ["/entry/shelf", "/entry/authors/2"] {
            assert_eq!(
                run(&format!("{map} | @(:kind; :traits)")),
                [r#"@("node"; @())"#],
                "{map}"
            );
        }
        assert_eq!(run("//*<!*>"), ["/entry[1]/shelf", "/entry[1]/authors/2"]);
        // a list keeps `list`, a scalar its type, an entry its word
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
            [r#"@("entry"; @("entry"))"#]
        );
        // the old word and the kind's word are no traits
        assert_eq!(run("//*<map> @| count"), ["0"]);
        assert_eq!(run("//*<node> @| count"), ["0"]);
    }

    /// The events of the one group a mount names stand in the order the log gave them and bear no
    /// name (spec: Digests, "The chain and the nesting"): `entry` is
    /// this reader's word for each. An entry holds its fields as a
    /// set under their names; a map among them and a list say
    /// nothing, and their traits decide.
    #[test]
    fn the_entries_are_items() {
        use quarb::adapter::ChildrenStand;
        let a = read(&["Sing, goddess", "the wrath of Achilles"]);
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
