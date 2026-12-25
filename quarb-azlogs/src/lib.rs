//! Azure Monitor Logs adapter for the Quarb query engine.
//!
//! The logs-family design sheet, over Log Analytics: a mount is
//! a *bounded snapshot* — `since=` and/or `limit=` are mandatory
//! — of one or more workspace tables, fetched through the KQL
//! query endpoint. The adapter writes the KQL itself (a table
//! scan with the time bound, your `filter=` as a `| where`
//! clause, and the limit); you never leave query-language home.
//!
//! One table in the target puts its rows at the root as
//! `/entry` children, oldest first; a comma list mounts each
//! table as a root child. Column values become properties by
//! column name — `datetime` columns as typed instants, `dynamic`
//! (JSON) columns decoded into attribute subtrees with the
//! family's property fallthrough. The default value (`::`) is
//! the row's `Message` / `message` column when the table has
//! one, or a synthesized request line (`Name` + `ResultCode`,
//! the AppRequests shape).
//!
//! - **Metadata**: `:::table`, `:::workspace`, `:::type` (the
//!   row's `Type` column when present).
//! - **The join**: Azure threads `OperationId` through
//!   application tables — the family's correlation key on this
//!   provider (`::operation_Id`/`::OperationId` fall through
//!   like everything else).
//!
//! **Transport and auth**: `POST /v1/workspaces/{id}/query`
//! with an AAD bearer token — from `$AZURE_LOG_TOKEN`, or `az
//! account get-access-token --resource https://api.loganalytics.io`
//! when the az CLI is present (`QUARB_AZ` overrides the
//! binary). `endpoint=` overrides the URL (the bottled test
//! server).
//!
//! **Target**:
//! `azl:WORKSPACE_ID?table=AppRequests[,AppTraces]&since=1h&until=…&filter=…&limit=N&endpoint=…`
//! (`azlogs:` works too). `filter` is a raw KQL boolean
//! expression, applied server-side.

use quarb::temporal::parse_iso;
use quarb::{ArborAdapter, NodeId, Value};
use quarb_logs::{Field, decode_json, duration_secs as span_secs, percent_decode, str_value};
use serde_json::Value as Json;
use serde_json::json;
use std::cell::RefCell;

/// An error connecting to or reading Azure Monitor Logs.
#[derive(Debug, thiserror::Error)]
pub enum AzlError {
    #[error("azure monitor: {0}")]
    Api(String),
    #[error(
        "azlogs target: {0} (expected \
         azl:WORKSPACE?table=AppRequests&since=1h&limit=N; a mount \
         must name its table(s) and be bounded — give it since= \
         and/or limit=)"
    )]
    Target(quarb::target::Quoted),
}

/// One row, decoded against its table's columns.
#[derive(Clone)]
struct Row {
    secs: i64,
    nanos: u32,
    /// (column name, decoded value) in column order.
    cells: Vec<(String, Field)>,
}

enum Kind {
    Root,
    /// A mounted table's slot in `tables`.
    Table(usize),
    Entry {
        table: usize,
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

/// A bounded snapshot of Log Analytics tables.
pub struct AzlAdapter {
    workspace: String,
    tables: Vec<(String, Vec<Row>)>,
    nodes: RefCell<Vec<Node>>,
}

/// A KQL timespan for `since=` durations: `30m` → `PT30M`,
/// `2d` → `P2D`.
fn kql_ago(s: &str) -> Option<String> {
    // (a KQL timespan literal: a span written as digits and one of
    // s, m, h, d goes as written, other span text in seconds)
    quarb_logs::service_span(s)
}

struct Target {
    workspace: String,
    tables: Vec<String>,
    since: Option<String>,
    until: Option<String>,
    filter: Option<String>,
    limit: Option<u64>,
}

fn parse_target(target: &str) -> Result<(Target, Option<String>), AzlError> {
    let rest = target
        .strip_prefix("azl:")
        .or_else(|| target.strip_prefix("azlogs:"))
        .ok_or_else(|| AzlError::Target(quarb::target::Quoted::of(target)))?;
    let rest = rest.trim_start_matches("//");
    let (workspace, query) = match rest.split_once('?') {
        Some((w, q)) => (w, Some(q)),
        None => (rest, None),
    };
    if workspace.is_empty() {
        return Err(AzlError::Target(quarb::target::Quoted::of(target)));
    }
    // an option the scheme does not take is refused, naming the
    // ones it takes (ruling 2026-11-29, decision 10): it was read
    // as absent, a misspelt option with it
    if let Some(why) = quarb::target::unknown_option(
        query,
        &["endpoint", "filter", "limit", "since", "table", "until"],
    ) {
        return Err(AzlError::Target(quarb::target::Quoted::of(&why)));
    }
    let param = |k: &str| {
        query.and_then(|q| {
            q.split('&')
                .find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(percent_decode))
        })
    };
    let tables: Vec<String> = param("table")
        .map(|t| {
            t.split(',')
                .map(str::to_string)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if tables.is_empty() {
        return Err(AzlError::Target(quarb::target::Quoted::of(&format!(
            "{target}: no table= — Log Analytics queries name a table \
             (AppRequests, AppTraces, AzureDiagnostics, …)"
        ))));
    }
    let since = param("since");
    if let Some(s) = &since
        && kql_ago(s).is_none()
        && parse_iso(s).is_none()
    {
        return Err(AzlError::Target(quarb::target::Quoted::of(
            &quarb_logs::not_a_span(s),
        )));
    }
    let until = param("until");
    if let Some(u) = &until
        && parse_iso(u).is_none()
    {
        return Err(AzlError::Target(quarb::target::Quoted::of(&format!(
            "until={u}: not an ISO instant"
        ))));
    }
    let limit = match param("limit") {
        None => None,
        Some(l) => Some(l.parse::<u64>().map_err(|_| {
            AzlError::Target(quarb::target::Quoted::of(&format!(
                "limit={l}: not a number"
            )))
        })?),
    };
    if since.is_none() && limit.is_none() {
        return Err(AzlError::Target(quarb::target::Quoted::of(&format!(
            "{target}: unbounded — a busy workspace holds more rows than \
             you want to snapshot"
        ))));
    }
    Ok((
        Target {
            workspace: workspace.to_string(),
            tables,
            since,
            until,
            filter: param("filter"),
            limit,
        },
        param("endpoint"),
    ))
}

/// Compose the KQL for one table: the bounded scan.
fn compose_kql(t: &Target, table: &str) -> String {
    let mut q = table.to_string();
    // Pinned invocation instant: a relative window becomes an
    // absolute datetime bound, so the workspace answers against
    // *our* instant and a pinned run replays. Unpinned, `ago()`
    // rides the provider's clock as before.
    let pinned = quarb::invocation_instant().map(|(secs, _)| secs);
    if let Some(s) = &t.since {
        if let (Some(now), Some(d)) = (pinned, span_secs(s)) {
            let at = quarb::temporal::format_instant(now - d, 0, Some(0));
            q.push_str(&format!(" | where TimeGenerated >= datetime({at})"));
        } else if let Some(span) = kql_ago(s) {
            q.push_str(&format!(" | where TimeGenerated >= ago({span})"));
        } else {
            q.push_str(&format!(" | where TimeGenerated >= datetime({s})"));
        }
    }
    if let Some(u) = &t.until {
        q.push_str(&format!(" | where TimeGenerated <= datetime({u})"));
    }
    if let Some(f) = &t.filter
        && !f.trim().is_empty()
    {
        q.push_str(&format!(" | where {}", f.trim()));
    }
    q.push_str(" | sort by TimeGenerated asc");
    if let Some(l) = t.limit {
        q.push_str(&format!(" | take {l}"));
    }
    q
}

/// Decode one KQL result table (columns + row arrays) into rows.
fn decode_table(t: &Json) -> Vec<Row> {
    let cols: Vec<(String, String)> = t
        .pointer("/columns")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    Some((
                        c.pointer("/name")?.as_str()?.to_string(),
                        c.pointer("/type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("string")
                            .to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut rows: Vec<Row> = Vec::new();
    for r in t
        .pointer("/rows")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        let Some(vals) = r.as_array() else { continue };
        let mut secs = 0i64;
        let mut nanos = 0u32;
        let mut cells: Vec<(String, Field)> = Vec::new();
        for ((name, ty), v) in cols.iter().zip(vals) {
            let field = match ty.as_str() {
                // A `dynamic` column is JSON — sometimes as a
                // string, sometimes inline.
                "dynamic" => match v {
                    Json::String(s) => serde_json::from_str::<Json>(s)
                        .map(|d| decode_json(&d))
                        .unwrap_or_else(|_| Field::Scalar(str_value(s))),
                    other => decode_json(other),
                },
                _ => decode_json(v),
            };
            if name == "TimeGenerated"
                && let Some(Value::Instant {
                    secs: s, nanos: n, ..
                }) = field.scalar()
            {
                secs = s;
                nanos = n;
            }
            cells.push((name.clone(), field));
        }
        rows.push(Row { secs, nanos, cells });
    }
    rows.sort_by(|a, b| (a.secs, a.nanos).cmp(&(b.secs, b.nanos)));
    rows
}

/// The AAD bearer token: `$AZURE_LOG_TOKEN`, or the az CLI.
fn bearer_token() -> Result<String, AzlError> {
    if let Ok(t) = std::env::var("AZURE_LOG_TOKEN")
        && !t.trim().is_empty()
    {
        return Ok(t.trim().to_string());
    }
    // under the offline switch az is run only as its stand-in
    quarb_http::check_tool(
        "az",
        Some("QUARB_AZ"),
        Some("AZURE_LOG_TOKEN holds a token to send"),
    )
    .map_err(AzlError::Api)?;
    let bin = std::env::var("QUARB_AZ").unwrap_or_else(|_| "az".into());
    let out = std::process::Command::new(&bin)
        .args([
            "account",
            "get-access-token",
            "--resource",
            "https://api.loganalytics.io",
            "--query",
            "accessToken",
            "-o",
            "tsv",
        ])
        .output()
        .map_err(|e| {
            AzlError::Api(format!(
                "no token: $AZURE_LOG_TOKEN unset and running {bin} failed: {e}"
            ))
        })?;
    if !out.status.success() {
        return Err(AzlError::Api(format!(
            "az account get-access-token: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

impl AzlAdapter {
    /// Open a bounded snapshot of the target's tables.
    pub fn open(target: &str) -> Result<Self, AzlError> {
        let (t, endpoint) = parse_target(target)?;
        let token = bearer_token()?;
        let base = endpoint.unwrap_or_else(|| "https://api.loganalytics.io".to_string());
        let url = format!(
            "{}/v1/workspaces/{}/query",
            base.trim_end_matches('/'),
            t.workspace
        );
        let mut tables: Vec<(String, Vec<Row>)> = Vec::new();
        for table in &t.tables {
            let body = json!({ "query": compose_kql(&t, table) });
            let resp = quarb_http::agent()
                .post(&url)
                .set("Authorization", &format!("Bearer {token}"))
                .set("Content-Type", "application/json")
                .send_string(&body.to_string())
                .map_err(|e| AzlError::Api(format!("{table}: {e}")))?;
            let text = quarb::source::text_from_reader(resp.into_reader())
                .map_err(|e| AzlError::Api(format!("{table}: {e}")))?;
            let doc: Json =
                serde_json::from_str(&text).map_err(|e| AzlError::Api(format!("{table}: {e}")))?;
            let rows = doc
                .pointer("/tables")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .map(decode_table)
                .unwrap_or_default();
            tables.push((table.clone(), rows));
        }
        Ok(Self::build(&t.workspace, tables))
    }

    /// Build the arbor from externally decoded rows — the test
    /// fixture's entry point.
    pub fn from_tables(workspace: &str, tables: Vec<(String, Vec<Row2>)>) -> Self {
        let tables: Vec<(String, Vec<Row>)> = tables
            .into_iter()
            .map(|(n, rows)| (n, rows.into_iter().map(Into::into).collect()))
            .collect();
        Self::build(workspace, tables)
    }

    fn build(workspace: &str, tables: Vec<(String, Vec<Row>)>) -> Self {
        let adapter = AzlAdapter {
            workspace: workspace.to_string(),
            tables,
            nodes: RefCell::new(vec![Node {
                kind: Kind::Root,
                name: None,
                parent: None,
                children: RefCell::new(None),
            }]),
        };
        let root_kids: Vec<NodeId> = if adapter.tables.len() == 1 {
            (0..adapter.tables[0].1.len())
                .map(|idx| {
                    adapter.push(Node {
                        kind: Kind::Entry { table: 0, idx },
                        name: Some("entry".into()),
                        parent: Some(NodeId(0)),
                        children: RefCell::new(None),
                    })
                })
                .collect()
        } else {
            (0..adapter.tables.len())
                .map(|ti| {
                    let name = adapter.tables[ti].0.clone();
                    adapter.push(Node {
                        kind: Kind::Table(ti),
                        name: Some(name),
                        parent: Some(NodeId(0)),
                        children: RefCell::new(None),
                    })
                })
                .collect()
        };
        *adapter.nodes.borrow()[0].children.borrow_mut() = Some(root_kids);
        adapter
    }

    fn push(&self, node: Node) -> NodeId {
        let mut nodes = self.nodes.borrow_mut();
        let id = NodeId(nodes.len() as u64);
        nodes.push(node);
        id
    }

    /// The table and the `_ItemId` of the entry the node is, or stands
    /// in, where the reading has that column: two steps, each written
    /// as a step writes a name, the id as the table before it (the
    /// user's ruling of 2026-12-23, L123: "every step is written as a
    /// step writes a name, in quotes where a bare name does not spell
    /// it, whatever the source and whoever made the identifier").
    /// Until 0.80 the id stood at the end as the service writes it.
    fn entry_id(&self, node: NodeId) -> Option<String> {
        let nodes = self.nodes.borrow();
        let mut at = Some(node);
        while let Some(id) = at {
            let n = &nodes[id.0 as usize];
            if let Kind::Entry { table, idx } = &n.kind {
                return {
                    let (name, rows) = &self.tables[*table];
                    rows[*idx].cells.iter().find_map(|(k, f)| match f {
                        Field::Scalar(Value::Str(id)) if k == "_ItemId" => Some(format!(
                            "{}/{}",
                            quarb::step_name(name),
                            quarb::step_name(id)
                        )),
                        _ => None,
                    })
                };
            }
            at = n.parent;
        }
        None
    }

    /// A human-readable locator: `[Table/]entry[N]/…`.
    pub fn locator(&self, node: NodeId) -> String {
        let mut parts = Vec::new();
        let mut cur = Some(node);
        while let Some(id) = cur {
            let nodes = self.nodes.borrow();
            let n = &nodes[id.0 as usize];
            match &n.kind {
                Kind::Root => {}
                Kind::Entry { idx, .. } => parts.push(format!("entry[{}]", idx + 1)),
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
            Table(usize),
            Entry(usize, usize),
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
                    Kind::Table(ti) => Plan::Table(*ti),
                    Kind::Entry { table, idx } => Plan::Entry(*table, *idx),
                    Kind::Field(Field::Map(entries)) => Plan::Fields(entries.clone()),
                    Kind::Field(Field::List(items)) => Plan::Items(items.clone()),
                    Kind::Field(Field::Scalar(_)) => Plan::Leaf,
                }
            }
        };
        let made = match plan {
            Plan::Done(k) => return k,
            Plan::Leaf => Vec::new(),
            Plan::Table(ti) => (0..self.tables[ti].1.len())
                .map(|idx| {
                    self.push(Node {
                        kind: Kind::Entry { table: ti, idx },
                        name: Some("entry".into()),
                        parent: Some(node),
                        children: RefCell::new(None),
                    })
                })
                .collect(),
            Plan::Entry(t, i) => {
                // Children: only the dynamic (tree-shaped) cells —
                // scalar columns stay properties.
                let cells = self.tables[t].1[i].cells.clone();
                cells
                    .into_iter()
                    .filter(|(_, f)| !matches!(f, Field::Scalar(_)))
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

    fn entry_at(&self, node: NodeId) -> Option<(usize, usize)> {
        match self.nodes.borrow()[node.0 as usize].kind {
            Kind::Entry { table, idx } => Some((table, idx)),
            _ => None,
        }
    }
}

/// The public row shape for [`AzlAdapter::from_tables`] — what a
/// test fixture builds without touching the private decode.
pub struct Row2 {
    pub secs: i64,
    pub nanos: u32,
    pub cells: Vec<(String, serde_json::Value)>,
}

impl From<Row2> for Row {
    fn from(r: Row2) -> Row {
        Row {
            secs: r.secs,
            nanos: r.nanos,
            cells: r
                .cells
                .into_iter()
                .map(|(k, v)| (k, decode_json(&v)))
                .collect(),
        }
    }
}

impl ArborAdapter for AzlAdapter {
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

    /// A table's entries stand in the order the log gave them and bear
    /// no name (spec: Digests, "The chain and the nesting"): `entry`
    /// is this reader's word for each. The root holds the entries of
    /// the one table that is mounted, or else the tables, a set under
    /// their names.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        use quarb::adapter::ChildrenStand;
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root if self.tables.len() != 1 => Some(ChildrenStand::Members),
            Kind::Root | Kind::Table(_) => Some(ChildrenStand::Items),
            // an entry's fields: a set under their names
            Kind::Entry { .. } => Some(ChildrenStand::Members),
            Kind::Field(_) => None,
        }
    }

    /// `<table>`, `<entry>`, `<list>`, or the scalar's kind. A map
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
            Kind::Table(_) => vec!["table".into()],
            Kind::Entry { .. } => vec!["entry".into()],
            Kind::Field(f) => match f {
                Field::Map(_) => Vec::new(),
                Field::List(_) => vec!["list".into()],
                Field::Scalar(v) => vec![quarb::adapter::value_kind(v).into()],
            },
        }
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        if let Some((t, i)) = self.entry_at(node) {
            let row = &self.tables[t].1[i];
            if name == "timestamp" {
                return Some(Value::Instant {
                    secs: row.secs,
                    nanos: row.nanos,
                    offset_min: Some(0),
                    calendar: Default::default(),
                });
            }
            if let Some(v) = row
                .cells
                .iter()
                .find(|(k, _)| k == name)
                .and_then(|(_, f)| f.scalar())
            {
                return Some(v);
            }
            // Fallthrough into dynamic cells' top level.
            for (_, f) in &row.cells {
                if let Field::Map(fields) = f
                    && let Some(v) = fields
                        .iter()
                        .find(|(k, _)| k == name)
                        .and_then(|(_, f)| f.scalar())
                {
                    return Some(v);
                }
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
        if let Some((t, i)) = self.entry_at(node) {
            let row = &self.tables[t].1[i];
            let get = |k: &str| {
                row.cells
                    .iter()
                    .find(|(key, _)| key == k)
                    .and_then(|(_, f)| f.scalar())
            };
            for k in ["Message", "message"] {
                if let Some(v) = get(k) {
                    return Some(v);
                }
            }
            // The AppRequests shape: name + result code.
            if let Some(n) = get("Name") {
                let code = get("ResultCode")
                    .map(|c| format!(" {c}"))
                    .unwrap_or_default();
                return Some(Value::Str(format!("{n}{code}")));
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
        &["table", "workspace", "type"]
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
        let (t, i) = self.entry_at(node)?;
        match key {
            "table" => Some(Value::Str(self.tables[t].0.clone())),
            "workspace" => Some(Value::Str(self.workspace.clone())),
            "type" => self.tables[t].1[i]
                .cells
                .iter()
                .find(|(k, _)| k == "Type")
                .and_then(|(_, f)| f.scalar()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_and_bound_are_enforced() {
        assert!(matches!(
            parse_target("azl:ws-1?since=1h"),
            Err(AzlError::Target(_))
        ));
        assert!(matches!(
            parse_target("azl:ws-1?table=AppRequests"),
            Err(AzlError::Target(_))
        ));
        assert!(parse_target("azl:ws-1?table=AppRequests&since=1h").is_ok());
        assert!(parse_target("azlogs:ws-1?table=A,B&limit=50").is_ok());
    }

    #[test]
    fn kql_composition() {
        let (t, _) =
            parse_target("azl:ws?table=AppRequests&since=1h&filter=Success%20==%20false&limit=100")
                .unwrap();
        assert_eq!(
            compose_kql(&t, "AppRequests"),
            "AppRequests | where TimeGenerated >= ago(1h) \
             | where Success == false | sort by TimeGenerated asc | take 100"
        );
        let (t, _) =
            parse_target("azl:ws?table=T&since=2026-07-25T00:00:00Z&until=2026-07-25T12:00:00Z")
                .unwrap();
        assert_eq!(
            compose_kql(&t, "T"),
            "T | where TimeGenerated >= datetime(2026-07-25T00:00:00Z) \
             | where TimeGenerated <= datetime(2026-07-25T12:00:00Z) \
             | sort by TimeGenerated asc"
        );
    }

    #[test]
    fn rows_decode_and_query() {
        let doc: Json = serde_json::json!({
            "tables": [{
                "name": "PrimaryResult",
                "columns": [
                    {"name": "TimeGenerated", "type": "datetime"},
                    {"name": "Name", "type": "string"},
                    {"name": "ResultCode", "type": "string"},
                    {"name": "DurationMs", "type": "real"},
                    {"name": "Properties", "type": "dynamic"},
                    {"name": "OperationId", "type": "string"}
                ],
                "rows": [
                    ["2026-07-25T14:02:07.5Z", "POST /pay", "500", 2912.0,
                     "{\"order\": \"o-1402\", \"region\": \"eu\"}", "77cc41090e"],
                    ["2026-07-25T14:00:02.3Z", "POST /pay", "200", 87.0,
                     "{\"order\": \"o-1401\", \"region\": \"eu\"}", "9ab2277d10"]
                ]
            }]
        });
        let rows = decode_table(&doc.pointer("/tables/0").unwrap());
        let a = AzlAdapter::build("ws-demo", vec![("AppRequests".into(), rows)]);
        let run = |q: &str| match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| a.locator(*n)).collect(),
        };
        // Oldest first regardless of response order; :: synthesizes
        // the request line.
        assert_eq!(run("/entry::"), vec!["POST /pay 200", "POST /pay 500"]);
        // Columns are properties; dynamic cells fall through.
        assert_eq!(run("/entry[::DurationMs > 1000]::order"), vec!["o-1402"]);
        // TimeGenerated is a typed instant behind ::timestamp.
        assert_eq!(run("/entry[::timestamp > 2026-07-25] @| count"), vec!["2"]);
        // Metadata names the table.
        assert_eq!(run("/entry[1]:::table"), vec!["AppRequests"]);
    }

    /// An entry's path has the ordinal its print has, and the path of
    /// every node below starts with it (spec: Provenance of a Value,
    /// the path "with its ordinal among the siblings of that name
    /// wherever the name repeats"). Typed again, the print finds its
    /// node and no other. Until 0.78 the adapter said no path, and
    /// the line of the second entry said `/entry`.
    #[test]
    fn a_node_says_the_path_it_prints() {
        let table = |code: &str| {
            let doc: Json = serde_json::json!({
                "name": "PrimaryResult",
                "columns": [
                    {"name": "TimeGenerated", "type": "datetime"},
                    {"name": "Name", "type": "string"},
                    {"name": "ResultCode", "type": "string"},
                    {"name": "Properties", "type": "dynamic"}
                ],
                "rows": [
                    ["2026-07-25T14:02:07.5Z", "POST /pay", code, "{\"order\": \"o-1402\"}"],
                    ["2026-07-25T14:00:02.3Z", "POST /pay", "200", "{\"order\": \"o-1401\"}"]
                ]
            });
            decode_table(&doc)
        };
        // two tables: each entry stands under its table, numbered there
        let a = AzlAdapter::build(
            "ws-demo",
            vec![
                ("AppRequests".into(), table("500")),
                ("AppExceptions".into(), table("502")),
            ],
        );
        let tables = a.children(a.root());
        let under: Vec<String> = tables
            .iter()
            .flat_map(|t| a.children(*t))
            .map(|n| a.locator(n))
            .collect();
        assert_eq!(
            under,
            vec![
                "/AppRequests/entry[1]",
                "/AppRequests/entry[2]",
                "/AppExceptions/entry[1]",
                "/AppExceptions/entry[2]"
            ]
        );
        let printed: Vec<String> = a.children(a.root()).iter().map(|n| a.locator(*n)).collect();
        assert_eq!(printed, vec!["/AppRequests", "/AppExceptions"]);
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
        assert!(seen > 5, "{seen} nodes");
    }

    /// An entry answers its table and its `_ItemId` where the reading
    /// has that column, a node that stands in the entry answers the
    /// entry's, and an entry of a reading without the column answers
    /// none. (No test held a store's identifier. The review of
    /// 2026-12-17.) The table and the id are a step each, written as
    /// a step writes a name: the id in quotes where a bare step does
    /// not spell it, as the third's here, which holds a colon (the
    /// user's ruling of 2026-12-23, L123). Until 0.80 the id stood at
    /// the end as the service writes it.
    #[test]
    fn an_entry_answers_its_table_and_item_id() {
        let table = |with_id: bool| {
            let mut columns = vec![
                serde_json::json!({"name": "TimeGenerated", "type": "datetime"}),
                serde_json::json!({"name": "Properties", "type": "dynamic"}),
            ];
            let mut rows = vec![
                vec![
                    serde_json::json!("2026-07-25T14:00:02.3Z"),
                    serde_json::json!("{\"order\": \"o-1401\"}"),
                ],
                vec![
                    serde_json::json!("2026-07-25T14:02:07.5Z"),
                    serde_json::json!("{\"order\": \"o-1402\"}"),
                ],
                vec![
                    serde_json::json!("2026-07-25T14:03:00.0Z"),
                    serde_json::json!("{\"order\": \"o-1403\"}"),
                ],
            ];
            if with_id {
                columns.push(serde_json::json!({"name": "_ItemId", "type": "string"}));
                rows[0].push(serde_json::json!("a1b2"));
                rows[1].push(serde_json::json!("c3d4"));
                rows[2].push(serde_json::json!("e5:f6"));
            }
            decode_table(&serde_json::json!({
                "name": "PrimaryResult", "columns": columns, "rows": rows
            }))
        };
        let a = AzlAdapter::build(
            "ws-demo",
            vec![
                ("AppRequests".into(), table(true)),
                ("AppTraces".into(), table(false)),
            ],
        );
        let entries: Vec<NodeId> = a
            .children(a.root())
            .iter()
            .flat_map(|t| a.children(*t))
            .collect();
        let ids: Vec<Option<String>> = entries.iter().map(|n| a.provenance(*n).dpid).collect();
        assert_eq!(
            ids,
            vec![
                Some("AppRequests/a1b2".to_string()),
                Some("AppRequests/c3d4".to_string()),
                Some(r#"AppRequests/"e5:f6""#.to_string()),
                None,
                None,
                None
            ]
        );
        let below = a.children(entries[0]);
        assert!(!below.is_empty());
        assert!(below.iter().all(|n| a.provenance(*n).dpid == ids[0]));
    }

    /// A map below an entry, a `dynamic` cell that holds an object or
    /// an object inside one, carries no trait: it is a node and nothing
    /// more, so its kind reads `node`, a word that is no trait, and
    /// `<!*>` selects it (the user's ruling of 2026-12-22, AT9: "In
    /// quarb, arrays are @-prefixed, scalars are properties, and
    /// objects are nodes", which lang reads as of the container and of
    /// no format). A list keeps `list`, a scalar its type, and an entry
    /// `entry`. It carried `map` until 0.80: `:kind` answered "map",
    /// `<map>` selected it and `<!*>` selected nothing.
    #[test]
    fn a_map_carries_no_trait() {
        let rows = decode_table(&serde_json::json!({
            "name": "PrimaryResult",
            "columns": [
                {"name": "TimeGenerated", "type": "datetime"},
                {"name": "Message", "type": "string"},
                {"name": "Properties", "type": "dynamic"}
            ],
            "rows": [
                ["2026-07-25T14:00:02.3Z", "catalogued",
                 "{\"shelf\": {\"title\": \"Iliad\", \"lines\": 15693}, \
                   \"authors\": [\"Homer\", {\"name\": \"Herodotus\"}]}"]
            ]
        }));
        let a = AzlAdapter::build("ws-demo", vec![("AppTraces".into(), rows)]);
        let run = |q: &str| match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| a.locator(*n)).collect(),
        };
        // the cell, a map inside it, and one in a list
        for map in [
            "/entry/Properties",
            "/entry/Properties/shelf",
            "/entry/Properties/authors/2",
        ] {
            assert_eq!(
                run(&format!("{map} | @(:kind; :traits)")),
                [r#"@("node"; @())"#],
                "{map}"
            );
        }
        assert_eq!(
            run("//*<!*>"),
            [
                "/entry[1]/Properties",
                "/entry[1]/Properties/shelf",
                "/entry[1]/Properties/authors/2"
            ]
        );
        // a list keeps `list`, a scalar its type, an entry its word
        assert_eq!(
            run("/entry/Properties/authors | @(:kind; :traits)"),
            [r#"@("list"; @("list"))"#]
        );
        assert_eq!(
            run("/entry/Properties/shelf/* | @(:kind; :traits)"),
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

    /// A table's entries stand in the order the log gave them and
    /// bear no name (spec: Digests, "The chain and the nesting"):
    /// `entry` is this reader's word for each. The root holds the
    /// entries of the one table that is mounted, or else the tables,
    /// a set under their names.
    #[test]
    fn the_entries_are_items() {
        use quarb::adapter::ChildrenStand;
        let one = AzlAdapter::build("ws-demo", vec![("AppRequests".into(), Vec::new())]);
        assert_eq!(one.children_stand(one.root()), Some(ChildrenStand::Items));
        let two = AzlAdapter::build(
            "ws-demo",
            vec![
                ("AppRequests".into(), Vec::new()),
                ("AppTraces".into(), Vec::new()),
            ],
        );
        assert_eq!(two.children_stand(two.root()), Some(ChildrenStand::Members));
        let tables = two.children(two.root());
        assert_eq!(tables.len(), 2);
        for table in tables {
            assert_eq!(two.children_stand(table), Some(ChildrenStand::Items));
        }
    }
}
