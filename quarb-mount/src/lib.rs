//! Mount adapter for Quarb.
//!
//! Composes any set of adapters under one synthetic root, each as a
//! named child — so one query spans several documents, and the
//! correlation operator (`<=>`) joins *across* them:
//!
//! ```text
//! //measurements/row <=> //stations/row[::location = $$0::location]
//! ```
//!
//! The mounts may be heterogeneous (a CSV beside a JSON beside an
//! XML document), which makes cross-format joins ordinary queries.
//!
//! Node identities are kept apart by packing a mount index into the
//! high byte of the `NodeId` (each inner adapter may use ids up to
//! 2^56 - 1). The synthetic root is id 0 and unnamed; each mount's
//! root carries the mount name.
//!
//! A mount may be *latent*: declared with its name, its target and
//! an opener ([`Latent`]), and opened the first time a query reaches
//! it — a step by its name, a listing of the root's children, a
//! reference landing on its declared identity. Laziness is
//! unobservable: an unanchored `//x` or `/*` lists the root's
//! children and so activates every declared mount before the
//! engine memoizes anything; a question about "every mount"
//! (`quantifier_bound`, `unit_scale`, `document_by_ref`) consults
//! the active ones, since an inactive mount has not been reached.
//! [`ArborAdapter::tree_identities`] answers for a latent mount from
//! its declaration, with a stand-in root id that resolves to the
//! real root (opening the mount) when the engine touches it.

use quarb::{ArborAdapter, NodeId, Value};

/// One mounted adapter: a name (the root child's name) and the
/// adapter itself.
pub struct Mount {
    pub name: String,
    /// The target the mount was opened from (a path, a URL, a
    /// connection string). The mount's NAME is what `:source`
    /// answers (the user's ruling of 2026-12-05); the target says
    /// which file's modification time fills an instant, and is what
    /// the name stands for in a run's table of mounts. `None` when
    /// the host constructed the adapter without one.
    pub target: Option<String>,
    pub adapter: Box<dyn ArborAdapter>,
}

/// What a mounted adapter says of a node, with the source left to
/// the mount (spec: Data Provenance: the mount answers the source
/// for every node beneath it, and no adapter does). A source an
/// adapter names all the same is the data's own claim, and is kept
/// as that where the adapter made none. (Until 0.80 one source
/// stayed, the derivation that a node a model elevated answered;
/// such a node answers the sources of its value since, and no
/// adapter says a derivation.)
fn own_claim(mut said: quarb::Provenance) -> quarb::Provenance {
    if let Some(named) = said.source.take() {
        said.claim.get_or_insert(named);
    }
    said
}

/// The identity a mount's target gives its root: a URL as itself;
/// a path made absolute, a directory's with a trailing `/` (a base
/// over its files); a reading prefix (`text:book.atd`) stripped
/// when what follows it is a path; anything else as written.
fn mount_identity(target: &str) -> Option<String> {
    let t = target.trim();
    if t.is_empty() {
        return None;
    }
    if quarb::is_url(t) {
        return Some(quarb::canonical_identity_at_open(t));
    }
    let path = match t.split_once(':') {
        Some((prefix, rest))
            if !prefix.is_empty()
                && prefix
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
                && !rest.starts_with("//")
                && std::path::Path::new(rest).exists() =>
        {
            rest
        }
        _ => t,
    };
    let p = std::path::Path::new(path);
    if !p.exists() {
        return Some(t.to_string());
    }
    let mut identity = quarb::canonical_identity_at_open(path);
    if p.is_dir() && !identity.ends_with('/') {
        identity.push('/');
    }
    Some(identity)
}

/// What opens a latent mount when it is first reached.
pub type Opener = Box<dyn FnOnce() -> Result<Box<dyn ArborAdapter>, String>>;

/// A declared mount, opened when first reached
/// ([`MountAdapter::declare`]).
pub struct Latent {
    pub name: String,
    pub target: Option<String>,
    pub opener: Opener,
    /// What the target holds, said without opening it (a listing,
    /// a central directory, a `stat`), by literal path under the
    /// mount and told where it may stop counting: the plan's
    /// estimate for a step under the mount while it is latent.
    /// `None`: unknown until opened.
    pub catalog: Option<quarb::CatalogLookup>,
}

/// One entry of the table: active (its adapter in the cell) or
/// latent (its opener waiting).
struct Entry {
    name: String,
    target: Option<String>,
    /// Identities declared for the root beyond the target's own (a
    /// page's URL for a file fetched from it).
    identities: Vec<String>,
    cell: std::cell::OnceCell<Box<dyn ArborAdapter>>,
    opener: std::cell::RefCell<Option<Opener>>,
    catalog: Option<quarb::CatalogLookup>,
    /// What the mount has learnt of the names that repeat among a
    /// parent's children, for the paths it answers.
    ordinals: quarb::SiblingOrdinals,
}

impl Entry {
    fn active(mount: Mount) -> Entry {
        let cell = std::cell::OnceCell::new();
        let _ = cell.set(mount.adapter);
        Entry {
            name: mount.name,
            target: mount.target,
            identities: Vec::new(),
            cell,
            opener: std::cell::RefCell::new(None),
            catalog: None,
            ordinals: quarb::SiblingOrdinals::default(),
        }
    }
}

/// The adapter a latent mount stands on when its opener failed: an
/// unnamed root with nothing under it (the refusal was recorded).
struct Empty;

impl ArborAdapter for Empty {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, _node: NodeId) -> Vec<NodeId> {
        Vec::new()
    }
    fn name(&self, _node: NodeId) -> Option<String> {
        None
    }
    /// Its one node is an `<empty>` root (spec: Traits).
    fn traits(&self, _node: NodeId) -> Vec<String> {
        vec!["empty".to_string()]
    }
}

/// The locator of a node of the mount `name`, from its source's own
/// locator of it. The source's root, `/` to the source, is the
/// mount's own path, `/name` (the user's ruling of 2026-12-01: it
/// printed `/name/`, which no path spells: `/lib/` is a syntax error
/// where `/lib` answers).
pub fn mounted_locator(name: &str, inner: &str) -> String {
    if inner == "/" {
        format!("/{name}")
    } else {
        format!("/{name}{inner}")
    }
}

/// The inner id standing for a latent mount's root before the
/// mount is opened (no inner adapter uses it: ids stop at
/// 2^56 - 2). [`MountAdapter::decode`] resolves it to the real
/// root, opening the mount.
const ROOT_ALIAS: u64 = INNER_MASK;

/// A Quarb adapter over a set of named mounts.
pub struct MountAdapter {
    mounts: Vec<Entry>,
    /// Whether the engine asked for whole listings
    /// (`ArborAdapter::whole_listings`), to tell a mount opened later.
    whole_listings: std::cell::Cell<bool>,
}

// The mount index rides the high byte (bits 56–63); an inner adapter
// gets the low 56 bits. Every inner adapter — including a
// `ComposeAdapter`, whose graft tag therefore sits below bit 56, not
// at bit 63 — must keep its ids within `INNER_MASK`, or `encode`
// would spill into the mount byte and `decode` mis-route the node.
const SHIFT: u32 = 56;

/// How many mounts fit the id's high byte (255 is the root's).
pub const MAX_MOUNTS: usize = 254;
const INNER_MASK: u64 = (1 << SHIFT) - 1;

impl MountAdapter {
    /// Panics past [`MAX_MOUNTS`]; a host that takes its mounts from
    /// the command line uses [`MountAdapter::try_new`].
    pub fn new(mounts: Vec<Mount>) -> Self {
        Self::try_new(mounts).expect("at most 254 mounts (the mount index is the id's high byte)")
    }

    /// The adapter over `mounts`, or a refusal when there are more
    /// than [`MAX_MOUNTS`] of them (the mount index rides the
    /// node id's high byte).
    pub fn try_new(mounts: Vec<Mount>) -> Result<Self, String> {
        if mounts.len() > MAX_MOUNTS {
            return Err(format!(
                "{} mounts; at most {MAX_MOUNTS} can be mounted together",
                mounts.len()
            ));
        }
        Ok(MountAdapter {
            mounts: mounts.into_iter().map(Entry::active).collect(),
            whole_listings: std::cell::Cell::new(false),
        })
    }

    /// Add an opened mount to a live table (a session acquiring a
    /// document); its index, or a refusal past [`MAX_MOUNTS`] or on
    /// a name already mounted.
    pub fn push(&mut self, mount: Mount) -> Result<usize, String> {
        self.admit(&mount.name)?;
        self.mounts.push(Entry::active(mount));
        Ok(self.mounts.len() - 1)
    }

    /// Declare a latent mount: named and identified now, opened
    /// when first reached. Its index, or a refusal as for
    /// [`push`](Self::push).
    pub fn declare(&mut self, latent: Latent) -> Result<usize, String> {
        self.admit(&latent.name)?;
        self.mounts.push(Entry {
            name: latent.name,
            target: latent.target,
            identities: Vec::new(),
            cell: std::cell::OnceCell::new(),
            opener: std::cell::RefCell::new(Some(latent.opener)),
            catalog: latent.catalog,
            ordinals: quarb::SiblingOrdinals::default(),
        });
        Ok(self.mounts.len() - 1)
    }

    fn admit(&self, name: &str) -> Result<(), String> {
        if self.mounts.len() >= MAX_MOUNTS {
            return Err(format!(
                "{} mounts; at most {MAX_MOUNTS} can be mounted together",
                self.mounts.len() + 1
            ));
        }
        if self.mounts.iter().any(|e| e.name == name) {
            return Err(format!("'{name}' is already mounted"));
        }
        Ok(())
    }

    /// Declare one more identity for the `idx`-th mount's root (a
    /// page's URL for a file fetched from it): a reference naming it
    /// lands on the mount, opening it if latent.
    pub fn declare_identity(&mut self, idx: usize, identity: String) {
        let e = &mut self.mounts[idx];
        if !e.identities.contains(&identity) {
            e.identities.push(identity);
        }
    }

    /// How many mounts the table holds, active or latent.
    pub fn len(&self) -> usize {
        self.mounts.len()
    }

    /// Whether the table holds no mounts.
    pub fn is_empty(&self) -> bool {
        self.mounts.is_empty()
    }

    /// Whether the `idx`-th mount has been opened.
    pub fn is_active(&self, idx: usize) -> bool {
        self.mounts[idx].cell.get().is_some()
    }

    /// Open the `idx`-th mount now (a replay plan prefetching what
    /// the cells name); the opener's error, when it fails — the
    /// mount then stands on an empty adapter.
    pub fn activate(&self, idx: usize) -> Result<(), String> {
        self.open(idx).map(|_| ())
    }

    /// The `idx`-th mount's adapter, opened on first use; a failed
    /// opener is reported as a refusal and the mount stands empty.
    fn adapter(&self, m: usize) -> &dyn ArborAdapter {
        match self.open(m) {
            Ok(a) => a,
            Err(_) => self.mounts[m].cell.get().expect("set on failure").as_ref(),
        }
    }

    fn open(&self, m: usize) -> Result<&dyn ArborAdapter, String> {
        let e = &self.mounts[m];
        if let Some(a) = e.cell.get() {
            return Ok(a.as_ref());
        }
        let opened = match e.opener.borrow_mut().take() {
            Some(open) => open(),
            None => Ok(Box::new(Empty) as Box<dyn ArborAdapter>),
        };
        match opened {
            Ok(a) => {
                if self.whole_listings.get() {
                    a.whole_listings();
                }
                let _ = e.cell.set(a);
                Ok(e.cell.get().expect("just set").as_ref())
            }
            Err(err) => {
                quarb::record_refusal(format!("mount '{}': {err}", e.name));
                let _ = e.cell.set(Box::new(Empty));
                Err(err)
            }
        }
    }

    /// The adapter of an active mount; `None` while latent.
    fn active(&self, m: usize) -> Option<&dyn ArborAdapter> {
        self.mounts[m].cell.get().map(|a| a.as_ref())
    }

    /// Which mount a node belongs to, with the inner id — `None` for
    /// the synthetic root. A latent mount's stand-in root resolves
    /// to the real one, opening the mount.
    pub fn decode(&self, node: NodeId) -> Option<(usize, NodeId)> {
        let m = (node.0 >> SHIFT) as usize;
        if m == 0 {
            None
        } else {
            let inner = NodeId(node.0 & INNER_MASK);
            if inner.0 == ROOT_ALIAS {
                Some((m - 1, self.adapter(m - 1).root()))
            } else {
                Some((m - 1, inner))
            }
        }
    }

    /// The name of the `idx`-th mount.
    pub fn mount_name(&self, idx: usize) -> &str {
        &self.mounts[idx].name
    }

    fn encode(&self, mount: usize, inner: NodeId) -> NodeId {
        debug_assert!(inner.0 <= INNER_MASK, "inner id exceeds 2^56 - 1");
        NodeId(((mount as u64 + 1) << SHIFT) | inner.0)
    }

    /// The mount a declared scope `/NAME<rest>` names, and the rest:
    /// the scope as the mounted source declared it.
    fn mount_scope<'a>(&self, scope: &'a str) -> Option<(usize, &'a str)> {
        let rest = scope.strip_prefix('/')?;
        let m = self.mounts.iter().position(|e| {
            rest.starts_with(e.name.as_str()) && rest[e.name.len()..].starts_with('/')
        })?;
        Some((m, &rest[self.mounts[m].name.len()..]))
    }

    /// The nodes as the mount `m` knows them; None when one of them
    /// is another mount's or the layer's own.
    fn inner_nodes(&self, m: usize, nodes: &[NodeId]) -> Option<Vec<NodeId>> {
        nodes
            .iter()
            .map(|n| match self.decode(*n) {
                Some((mm, inner)) if mm == m => Some(inner),
                _ => None,
            })
            .collect()
    }
}

impl MountAdapter {
    /// [`ArborAdapter::estimate`] for a step from the table's root.
    fn estimate_root(&self, plan: &quarb::StepPlan<'_>) -> Option<quarb::Estimate> {
        let n = self.mounts.len() as u64;
        if plan.axis == quarb::PlanAxis::Child {
            return Some(quarb::Estimate {
                nodes: if plan.name.is_some() { (0, 1) } else { (n, n) },
                bytes: Some((0, 0)),
                requests: Some(0),
                latency: quarb::Latency::Memory,
                confidence: quarb::Confidence::Exact,
            });
        }
        let mut acc: Option<quarb::Estimate> = None;
        for m in 0..self.mounts.len() {
            let e = match self.active(m) {
                Some(a) => a.estimate(&[], plan)?,
                None => {
                    let c = self.mounts[m].catalog.as_ref()?(&quarb::Ask {
                        scope: &[],
                        cap: plan.cap,
                        conjuncts: &plan.conjuncts,
                        traits: &plan.traits,
                    })?;
                    quarb::Estimate::from_catalog(&c, plan)
                }
            };
            acc = Some(match acc {
                Some(a) => a.beside(&e),
                None => e,
            });
        }
        acc
    }
}

impl ArborAdapter for MountAdapter {
    fn root(&self) -> NodeId {
        NodeId(0)
    }

    /// The first mount that answers wins: every adapter shares the
    /// built-in table, so the order only decides collisions between
    /// unit-aware mounts' custom namespaces.
    fn unit_scale(&self, expr: &str) -> Option<(f64, String)> {
        (0..self.mounts.len())
            .filter_map(|m| self.active(m))
            .find_map(|a| a.unit_scale(expr))
    }

    /// The names the open mounts add to the table, together: the
    /// parser judges `convert(U)` against them, and a unit a mounted
    /// document declares was "no unit 'U'" under a mount's name where
    /// the same file opened alone read it (`unit_scale` answered, its
    /// listing twin did not).
    fn unit_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for a in (0..self.mounts.len()).filter_map(|m| self.active(m)) {
            for n in a.unit_names() {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
        names
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        match self.decode(node) {
            // Listing the root reaches every mount: each opens.
            None => (0..self.mounts.len())
                .map(|m| self.encode(m, self.adapter(m).root()))
                .collect(),
            Some((m, inner)) => self
                .adapter(m)
                .children(inner)
                .into_iter()
                .map(|c| self.encode(m, c))
                .collect(),
        }
    }

    /// Forward the inner adapter's name-addressed fast path (git's
    /// `rev-parse`, a remote tree's direct lookup), which may alias.
    fn child_host(&self, node: NodeId) -> NodeId {
        match self.decode(node) {
            None => node,
            Some((m, inner)) => self.encode(m, self.adapter(m).child_host(inner)),
        }
    }

    fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
        match self.decode(node) {
            None => Vec::new(),
            Some((m, inner)) => self.adapter(m).properties(inner),
        }
    }

    /// The walk is open when every mount opens to it.
    fn walks_for_references(&self) -> bool {
        (0..self.mounts.len())
            .filter_map(|m| self.active(m))
            .all(|a| a.walks_for_references())
    }
    /// Within one mount its own answer, and a mount that may be
    /// walked holds its nodes whatever stands beside it: a document
    /// mounted beside a store lost the ordinals of its repeated
    /// names, two nodes under one path.
    fn siblings_held(&self, parent: NodeId) -> bool {
        self.decode(parent).is_some_and(|(m, inner)| {
            let a = self.adapter(m);
            a.walks_for_references() || a.siblings_held(inner)
        })
    }
    /// Within one mount its own declarations answer; across mounts
    /// only a reference property of the source's own can reach.
    fn can_refer_to(&self, source: NodeId, target: NodeId) -> Option<bool> {
        let (m, s) = self.decode(source)?;
        match self.decode(target) {
            Some((n, t)) if n == m => self.adapter(m).can_refer_to(s, t),
            _ => self.adapter(m).ref_property(s).map(|_| true),
        }
    }
    fn reference_properties(&self, source: NodeId, target: NodeId) -> Vec<String> {
        let Some((m, s)) = self.decode(source) else {
            return Vec::new();
        };
        match self.decode(target) {
            Some((n, t)) if n == m => self.adapter(m).reference_properties(s, t),
            _ => self.adapter(m).ref_property(s).into_iter().collect(),
        }
    }
    fn resolves_references(&self) -> bool {
        (0..self.mounts.len())
            .filter_map(|m| self.active(m))
            .any(|a| a.resolves_references())
    }
    /// A scope inside the target's own mount (`/db/books/*`) is the
    /// mount's to answer, under its own path.
    fn index_referrers(
        &self,
        scope: &str,
        property: &str,
        label: Option<&str>,
        target: NodeId,
    ) -> Option<Vec<NodeId>> {
        let (m, inner) = self.decode(target)?;
        let rest = scope
            .strip_prefix('/')?
            .strip_prefix(self.mounts[m].name.as_str())?;
        if !rest.starts_with('/') {
            return None;
        }
        let v = self
            .adapter(m)
            .index_referrers(rest, property, label, inner)?;
        Some(v.into_iter().map(|t| self.encode(m, t)).collect())
    }
    fn reverse_label(&self, target: NodeId) -> Option<String> {
        let (m, inner) = self.decode(target)?;
        self.adapter(m).reverse_label(inner)
    }
    /// Every mount's own target is an identity of its root,
    /// canonicalized: a file's absolute path, a directory as a base
    /// over its files (its path with a trailing `/`), a URL as
    /// itself. A reading prefix (`text:`, `json2:`) is not part of
    /// the identity. Then whatever the mounts declare inside.
    fn tree_identities(&self) -> Vec<(String, NodeId)> {
        let mut out = Vec::new();
        for (m, mount) in self.mounts.iter().enumerate() {
            // A latent mount answers from its declaration, its root
            // the stand-in that opens it when touched.
            let active = self.active(m);
            let root = match active {
                Some(a) => self.encode(m, a.root()),
                None => self.encode(m, NodeId(ROOT_ALIAS)),
            };
            if let Some(target) = mount.target.as_deref()
                && let Some(identity) = mount_identity(target)
            {
                out.push((identity, root));
            }
            out.extend(mount.identities.iter().map(|i| (i.clone(), root)));
            if let Some(a) = active {
                out.extend(
                    a.tree_identities()
                        .into_iter()
                        .map(|(i, n)| (i, self.encode(m, n))),
                );
            }
        }
        out
    }
    fn resolve_needs_label(&self, node: NodeId, property: &str) -> bool {
        self.decode(node)
            .is_some_and(|(m, inner)| self.adapter(m).resolve_needs_label(inner, property))
    }
    fn property_names(&self, node: NodeId) -> Vec<String> {
        match self.decode(node) {
            Some((m, inner)) => self.adapter(m).property_names(inner),
            None => Vec::new(),
        }
    }

    /// Every mount's non-tree nodes, mount by mount.
    fn non_tree_nodes(&self) -> Vec<NodeId> {
        (0..self.mounts.len())
            .filter_map(|m| self.active(m).map(|a| (m, a)))
            .flat_map(|(m, a)| {
                a.non_tree_nodes()
                    .into_iter()
                    .map(move |n| self.encode(m, n))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// At the synthetic root the children are the mount roots, keyed
    /// by mount name — matching what [`name`](Self::name) reports.
    fn children_named(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        match self.decode(node) {
            // A step by name reaches that mount alone: it opens.
            None => (0..self.mounts.len())
                .filter(|&m| self.mounts[m].name == name)
                .map(|m| self.encode(m, self.adapter(m).root()))
                .collect(),
            Some((m, inner)) => self
                .adapter(m)
                .children_named(inner, name)
                .into_iter()
                .map(|c| self.encode(m, c))
                .collect(),
        }
    }

    fn name(&self, node: NodeId) -> Option<String> {
        let (m, inner) = self.decode(node)?;
        let a = self.adapter(m);
        if inner == a.root() {
            Some(self.mounts[m].name.clone())
        } else {
            a.name(inner)
        }
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        let (m, inner) = self.decode(node)?;
        let a = self.adapter(m);
        if inner == a.root() {
            Some(NodeId(0))
        } else {
            a.parent(inner).map(|p| self.encode(m, p))
        }
    }

    /// The root over the mounts is a `<forest>` (spec: Traits); a
    /// mounted node answers with its own adapter's traits.
    fn traits(&self, node: NodeId) -> Vec<String> {
        match self.decode(node) {
            None => vec!["forest".to_string()],
            Some((m, inner)) => self.adapter(m).traits(inner),
        }
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        let (m, inner) = self.decode(node)?;
        self.adapter(m).property(inner, name)
    }

    fn default_value(&self, node: NodeId) -> Option<Value> {
        let (m, inner) = self.decode(node)?;
        self.adapter(m).default_value(inner)
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        let Some((m, inner)) = self.decode(node) else {
            // The names the kinds of the sources
            // mounted here bore: the root is none of them, and the
            // engine asks the root after a run. Every mount that is
            // open answers for it, its fields gathered; a mount no
            // step entered stays closed and is not opened for this.
            // (`play=lit:hamlet.tei.xml`, the named mount every page
            // uses, was not told that `dialogue` is `speech`.)
            if key != quarb::adapter::KINDS_RENAMED {
                return None;
            }
            let mut renamed: Vec<(String, Value)> = Vec::new();
            for m in 0..self.mounts.len() {
                let Some(a) = self.active(m) else { continue };
                if let Some(Value::Record(fields)) = a.metadata(a.root(), key) {
                    for (was, now) in fields.iter() {
                        if !renamed.iter().any(|(k, _)| k == was) {
                            renamed.push((was.clone(), now.clone()));
                        }
                    }
                }
            }
            return (!renamed.is_empty()).then(|| Value::record(renamed));
        };
        self.adapter(m).metadata(inner, key)
    }

    fn metadata_keys(&self, node: NodeId) -> Vec<String> {
        match self.decode(node) {
            Some((m, inner)) => self.adapter(m).metadata_keys(inner),
            None => Vec::new(),
        }
    }

    /// Per node, because each mount brings its own list: a git
    /// mount aliases `short`, the JSON mount beside it aliases
    /// nothing.
    fn aliased_metadata(&self, node: NodeId) -> &'static [&'static str] {
        match self.decode(node) {
            Some((m, inner)) => self.adapter(m).aliased_metadata(inner),
            None => &[],
        }
    }

    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        match self.decode(node) {
            None => Vec::new(),
            Some((m, inner)) => self
                .adapter(m)
                .links(inner)
                .into_iter()
                .map(|(l, t)| (l, self.encode(m, t)))
                .collect(),
        }
    }

    fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        match self.decode(node) {
            None => Vec::new(),
            Some((m, inner)) => self
                .adapter(m)
                .backlinks(inner)
                .into_iter()
                .map(|(l, s)| (l, self.encode(m, s)))
                .collect(),
        }
    }

    // The row-bearing forms and the edges `edges` collects answer
    // from the mounted adapter too, each node and each row's identity
    // translated: the trait defaults would read `links` and lose the
    // row (spec: Edge rows) and the mounted level's own edge rule
    // (the web level's page-to-page edges).
    fn link_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        match self.decode(node) {
            None => Vec::new(),
            Some((m, inner)) => self
                .adapter(m)
                .link_rows(inner)
                .into_iter()
                .map(|(l, t, row)| (l, self.encode(m, t), row.map(|r| self.encode(m, r))))
                .collect(),
        }
    }

    // A step that names one label: the mounted source reads the one
    // reference.
    fn link_rows_by(&self, node: NodeId, label: &str) -> Vec<(String, NodeId, Option<NodeId>)> {
        match self.decode(node) {
            None => Vec::new(),
            Some((m, inner)) => self
                .adapter(m)
                .link_rows_by(inner, label)
                .into_iter()
                .map(|(l, t, row)| (l, self.encode(m, t), row.map(|r| self.encode(m, r))))
                .collect(),
        }
    }

    fn backlink_rows_by(&self, node: NodeId, label: &str) -> Vec<(String, NodeId, Option<NodeId>)> {
        match self.decode(node) {
            None => Vec::new(),
            Some((m, inner)) => self
                .adapter(m)
                .backlink_rows_by(inner, label)
                .into_iter()
                .map(|(l, s, row)| (l, self.encode(m, s), row.map(|r| self.encode(m, r))))
                .collect(),
        }
    }

    fn edge_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        match self.decode(node) {
            None => Vec::new(),
            Some((m, inner)) => self
                .adapter(m)
                .edge_rows(inner)
                .into_iter()
                .map(|(l, t, row)| (l, self.encode(m, t), row.map(|r| self.encode(m, r))))
                .collect(),
        }
    }

    fn backlink_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        match self.decode(node) {
            None => Vec::new(),
            Some((m, inner)) => self
                .adapter(m)
                .backlink_rows(inner)
                .into_iter()
                .map(|(l, s, row)| (l, self.encode(m, s), row.map(|r| self.encode(m, r))))
                .collect(),
        }
    }

    // A mounted source that cannot walk its links back says so
    // through the mount, for its own nodes alone.
    fn backlinks_unsupported(&self, node: NodeId, label: Option<&str>) -> bool {
        match self.decode(node) {
            None => false,
            Some((m, inner)) => self.adapter(m).backlinks_unsupported(inner, label),
        }
    }

    fn link_consumed(&self, source: NodeId, label: &str) -> bool {
        match self.decode(source) {
            None => false,
            Some((m, inner)) => self.adapter(m).link_consumed(inner, label),
        }
    }

    fn link_property(
        &self,
        source: NodeId,
        label: &str,
        target: NodeId,
        name: &str,
    ) -> Option<Value> {
        let (m, src) = self.decode(source)?;
        let (mt, tgt) = self.decode(target)?;
        // An edge lives inside a single mount; there is no cross-mount
        // relationship to carry a property.
        if m != mt {
            return None;
        }
        self.adapter(m).link_property(src, label, tgt, name)
    }

    /// The names of an edge's properties, from the mount the edge
    /// lives in: `@| edges` lists a column per name, and under a
    /// mount's name the columns were gone while `$-::rel` still read
    /// (`link_property` was forwarded, its listing twin was not).
    fn link_property_names(&self, source: NodeId, label: &str, target: NodeId) -> Vec<String> {
        match (self.decode(source), self.decode(target)) {
            (Some((m, src)), Some((mt, tgt))) if m == mt => {
                self.adapter(m).link_property_names(src, label, tgt)
            }
            _ => Vec::new(),
        }
    }

    fn edge_weights(
        &self,
        source: NodeId,
        label: &str,
        target: NodeId,
        row: Option<NodeId>,
        forward: bool,
    ) -> Vec<Value> {
        let (Some((m, src)), Some((mt, tgt))) = (self.decode(source), self.decode(target)) else {
            return Vec::new();
        };
        // An edge lives inside a single mount, its row with it.
        if m != mt {
            return Vec::new();
        }
        let row = row.and_then(|r| match self.decode(r) {
            Some((mr, inner)) if mr == m => Some(inner),
            _ => None,
        });
        self.adapter(m).edge_weights(src, label, tgt, row, forward)
    }

    fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
        let (m, inner) = self.decode(node)?;
        // Resolution stays within the node's own mount.
        self.adapter(m)
            .resolve(inner, property, hint)
            .map(|t| self.encode(m, t))
    }

    fn external_ref(
        &self,
        node: NodeId,
        property: &str,
        hint: Option<&str>,
    ) -> Option<quarb::ExternalRef> {
        // The identifier is document-external by definition — no
        // id translation, plain delegation to the node's mount.
        let (m, inner) = self.decode(node)?;
        self.adapter(m).external_ref(inner, property, hint)
    }

    fn ref_property(&self, node: NodeId) -> Option<String> {
        let (m, inner) = self.decode(node)?;
        self.adapter(m).ref_property(inner)
    }

    fn ref_label(&self, node: NodeId, property: &str) -> Option<String> {
        let (m, inner) = self.decode(node)?;
        self.adapter(m).ref_label(inner, property)
    }

    fn resolve_fragment(&self, node: NodeId, fragment: &str) -> Option<NodeId> {
        // The fragment lands within the node's own mount.
        let (m, inner) = self.decode(node)?;
        self.adapter(m)
            .resolve_fragment(inner, fragment)
            .map(|t| self.encode(m, t))
    }

    /// The first mount holding a document under `id` answers.
    fn document_by_ref(&self, id: &str) -> Option<NodeId> {
        (0..self.mounts.len())
            .filter_map(|m| self.active(m).map(|a| (m, a)))
            .find_map(|(m, a)| a.document_by_ref(id).map(|t| self.encode(m, t)))
    }

    /// A reverse index answers within the node's own mount; the
    /// other mounts cannot reference into it.
    fn reverse_resolve(
        &self,
        node: NodeId,
        property: Option<&str>,
        hint: Option<&str>,
    ) -> Option<Vec<NodeId>> {
        let (m, inner) = self.decode(node)?;
        let v = self.adapter(m).reverse_resolve(inner, property, hint)?;
        Some(v.into_iter().map(|t| self.encode(m, t)).collect())
    }

    fn descendants_named(&self, node: NodeId, name: &str) -> Option<Vec<(NodeId, usize)>> {
        let (m, inner) = self.decode(node)?;
        let v = self.adapter(m).descendants_named(inner, name)?;
        Some(v.into_iter().map(|(t, d)| (self.encode(m, t), d)).collect())
    }

    fn descendants_where(
        &self,
        node: NodeId,
        name: &str,
        property: &str,
        value: &Value,
    ) -> Option<Vec<(NodeId, usize)>> {
        let (m, inner) = self.decode(node)?;
        let v = self
            .adapter(m)
            .descendants_where(inner, name, property, value)?;
        Some(v.into_iter().map(|(t, d)| (self.encode(m, t), d)).collect())
    }

    /// The rows' shape, from the source holding `node` (a model's
    /// `mount` of a CSV builds in the file's order as the command
    /// line's does; lang's finding 2026-11-06).
    fn row_columns(&self, node: NodeId) -> Option<Vec<String>> {
        let (m, inner) = self.decode(node)?;
        self.adapter(m).row_columns(inner)
    }

    /// The mounted source's surface, its container named from the
    /// mount's root (`/db/employees`).
    fn surface(&self, node: NodeId) -> Option<quarb::Surface> {
        let (m, inner) = self.decode(node)?;
        let surface = self.adapter(m).surface(inner)?;
        let at = self.encode(m, self.adapter(m).root());
        Some(surface.under(&quarb::name_path(self, at)))
    }

    fn judged_by_the_run(&self, node: NodeId, name: &str) -> bool {
        match self.decode(node) {
            Some((m, inner)) => self.adapter(m).judged_by_the_run(inner, name),
            None => true,
        }
    }

    /// The root holds named mounts: these.
    fn mount_names(&self) -> Option<Vec<String>> {
        Some(self.mounts.iter().map(|m| m.name.clone()).collect())
    }

    /// The root holds the sources, each under the name it was mounted
    /// under, which is the reader's and no data (spec: Digests, "The
    /// chain and the nesting"): they stand by their subtree digests
    /// with no name, and the root is no link of their chains, so that
    /// no digest moves with a mount's name. A mounted node answers as
    /// its own adapter does.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        match self.decode(node) {
            None => Some(quarb::adapter::ChildrenStand::Sources),
            Some((m, inner)) => self.adapter(m).children_stand(inner),
        }
    }

    /// The children the mounted source declares for the node: a
    /// database's tables and a workbook's sheets under the mount's
    /// name (`/erp/books`, UNKNOWN_TABLE). The root of the mounts
    /// declares none here: its sources are `mount_names`.
    fn declared_children(&self, node: NodeId) -> Option<quarb::adapter::DeclaredChildren> {
        let (m, inner) = self.decode(node)?;
        self.adapter(m).declared_children(inner)
    }

    fn intrinsic(&self, node: NodeId) -> NodeId {
        match self.decode(node) {
            Some((m, inner)) => self.encode(m, self.adapter(m).intrinsic(inner)),
            None => node,
        }
    }

    fn row_text(&self, node: NodeId, f: &mut dyn FnMut(&[&str])) -> bool {
        match self.decode(node) {
            Some((m, inner)) => self.adapter(m).row_text(inner, f),
            None => false,
        }
    }

    /// A count under a mount's node is the source's to answer (the
    /// pushdown scanning round, 2026-11-06); the mount root's
    /// children are the mounts, counted by the walk.
    fn count(&self, from: NodeId, plan: &quarb::StepPlan<'_>) -> Option<usize> {
        let (m, inner) = self.decode(from)?;
        self.adapter(m).count(inner, plan)
    }

    fn select(&self, from: NodeId, plan: &quarb::StepPlan<'_>) -> Option<quarb::Selection> {
        // The mount root's children are the mounts themselves.
        let Some((m, inner)) = self.decode(from) else {
            return quarb::adapter::select_by_hooks(self, from, plan);
        };
        let sel = self.adapter(m).select(inner, plan)?;
        Some(quarb::Selection {
            nodes: sel
                .nodes
                .into_iter()
                .map(|(t, d)| (self.encode(m, t), d))
                .collect(),
            applied: sel.applied,
        })
    }

    /// The scope names the mount first; an inactive mount cannot
    /// say (its catalog is not open), and the plan counts the
    /// conjuncts as the engine's.
    fn select_plan(&self, scope: &[&str], plan: &quarb::StepPlan<'_>) -> Option<Vec<bool>> {
        let (first, rest) = scope.split_first()?;
        let m = (0..self.mounts.len()).find(|&m| self.mounts[m].name == *first)?;
        self.active(m)?.select_plan(rest, plan)
    }

    /// An open mount answers for itself; a latent one answers from
    /// its catalog, without opening (a step from its root priced
    /// by it, a deeper step a bounded unknown). A step from the
    /// table's root is the mounts side by side: a child step
    /// reaches the mounts themselves, a descendant step what every
    /// mount's root step reaches, unknown if any mount's is.
    fn estimate(&self, scope: &[&str], plan: &quarb::StepPlan<'_>) -> Option<quarb::Estimate> {
        let Some((first, rest)) = scope.split_first() else {
            return self.estimate_root(plan);
        };
        let m = (0..self.mounts.len()).find(|&m| self.mounts[m].name == *first)?;
        match self.active(m) {
            Some(a) => a.estimate(rest, plan),
            None => {
                let lookup = self.mounts[m].catalog.as_ref()?;
                quarb::Estimate::at_catalog(&**lookup, rest, plan)
            }
        }
    }

    fn index_lookup(&self, scope: &str, property: &str, value: &Value) -> Option<Vec<NodeId>> {
        // The scope names the mount first: `/mount/rest…`.
        let rest = scope.strip_prefix('/')?;
        let m = (0..self.mounts.len()).find(|&m| {
            rest.strip_prefix(self.mounts[m].name.as_str())
                .is_some_and(|r| r.starts_with('/'))
        })?;
        let rest = &rest[self.mounts[m].name.len()..];
        let v = self.adapter(m).index_lookup(rest, property, value)?;
        Some(v.into_iter().map(|t| self.encode(m, t)).collect())
    }

    fn has_node(&self, node: NodeId) -> bool {
        // The id may be of another run, over other mounts (spec, the
        // node-id anchor: "An id the adapter never minted yields no
        // node"): its high bits may number a mount that is not
        // here. That is asked before the id is decoded, since
        // `decode` opens the mount it numbers. (It was not asked:
        // `((!N))` over the id of a third mount, with two mounted,
        // indexed past the mounts and ended the process, a session
        // with it.)
        let m = (node.0 >> SHIFT) as usize;
        if m > self.mounts.len() {
            return false;
        }
        match self.decode(node) {
            None => node == self.root(),
            Some((m, inner)) => self.adapter(m).has_node(inner),
        }
    }

    /// A mounted adapter's own word on names and traits (a web
    /// store's rows answer to their kind): inside a mount the
    /// adapter decides; the mount's root answers by its mount name.
    fn answers_to(&self, node: NodeId, name: &str) -> bool {
        match self.decode(node) {
            Some((m, inner)) if inner != self.adapter(m).root() => {
                self.adapter(m).answers_to(inner, name)
            }
            _ => self.name(node).as_deref() == Some(name),
        }
    }

    fn has_trait(&self, node: NodeId, name: &str) -> bool {
        match self.decode(node) {
            None => false,
            Some((m, inner)) => self.adapter(m).has_trait(inner, name),
        }
    }

    fn not_in_notation(&self, node: NodeId, name: &str) -> Option<String> {
        let (m, inner) = self.decode(node)?;
        self.adapter(m).not_in_notation(inner, name)
    }

    /// A node's own graft, and a named property's, are its mount's:
    /// the document's root carries that mount's tag.
    fn graft_node(
        &self,
        node: NodeId,
        notation: Option<&str>,
    ) -> Option<Result<NodeId, quarb::GraftRefusal>> {
        let (m, inner) = self.decode(node)?;
        Some(
            self.adapter(m)
                .graft_node(inner, notation)?
                .map(|n| self.encode(m, n)),
        )
    }

    fn graft_property(
        &self,
        node: NodeId,
        name: &str,
        notation: &str,
    ) -> Option<Result<NodeId, quarb::GraftRefusal>> {
        let (m, inner) = self.decode(node)?;
        Some(
            self.adapter(m)
                .graft_property(inner, name, notation)?
                .map(|n| self.encode(m, n)),
        )
    }

    fn may_hold_below(&self, node: NodeId, name: Option<&str>, traits: &[&str]) -> bool {
        match self.decode(node) {
            None => true,
            Some((m, inner)) => self.adapter(m).may_hold_below(inner, name, traits),
        }
    }

    /// Two positions of one text stand in one mount (`text:span`);
    /// two that stand in different mounts are refused (the user's
    /// ruling of 2026-11-27, to lang's recommendation: "agreed with
    /// recommendations").
    fn prose_between(
        &self,
        start: NodeId,
        start_at: Option<i64>,
        end: Option<NodeId>,
        end_at: Option<i64>,
    ) -> Option<String> {
        let (m, from) = self.decode(start)?;
        let to = match end {
            Some(end) => {
                let (other, to) = self.decode(end)?;
                if other != m {
                    quarb::record_refusal(
                        "text:span reads the prose between two positions of one text: these two \
                         stand in different mounts"
                            .to_string(),
                    );
                    return None;
                }
                Some(to)
            }
            None => None,
        };
        self.adapter(m).prose_between(from, start_at, to, end_at)
    }

    /// Every mount open so far hears it; one opened later hears it
    /// as it opens (`open`).
    fn whole_listings(&self) {
        self.whole_listings.set(true);
        for e in &self.mounts {
            if let Some(a) = e.cell.get() {
                a.whole_listings();
            }
        }
    }

    /// Every mount open so far looks again; one not opened yet has
    /// read nothing.
    fn refresh(&self) {
        for e in &self.mounts {
            if let Some(a) = e.cell.get() {
                a.refresh();
            }
            e.ordinals.clear();
        }
    }

    fn prefetch_links(&self, nodes: &[NodeId], dir: quarb::LinkDir) {
        let mut by_mount: Vec<Vec<NodeId>> = vec![Vec::new(); self.mounts.len()];
        for &n in nodes {
            if let Some((m, inner)) = self.decode(n) {
                by_mount[m].push(inner);
            }
        }
        for (m, inner) in by_mount.into_iter().enumerate() {
            if !inner.is_empty() {
                self.adapter(m).prefetch_links(&inner, dir);
            }
        }
    }

    fn prefetch_links_by(&self, nodes: &[NodeId], dir: quarb::LinkDir, by: quarb::LinkBy<'_>) {
        let mut by_mount: Vec<Vec<NodeId>> = vec![Vec::new(); self.mounts.len()];
        for &n in nodes {
            if let Some((m, inner)) = self.decode(n) {
                by_mount[m].push(inner);
            }
        }
        for (m, inner) in by_mount.into_iter().enumerate() {
            if !inner.is_empty() {
                self.adapter(m).prefetch_links_by(&inner, dir, by);
            }
        }
    }

    fn quantifier_bound(&self) -> usize {
        // A query spans every mount: the most permissive inner bound
        // must not be silently cut.
        (0..self.mounts.len())
            .filter_map(|m| self.active(m))
            .map(|a| a.quantifier_bound())
            .max()
            .unwrap_or(32)
    }

    /// A mount is transparent to a declared graph (spec: The graph
    /// library, declared graphs): every open mount's declarations,
    /// their scopes prefixed with the mount's path, so a measure the
    /// source stores is read through `/NAME//scope` as it is at the
    /// source's root.
    fn graph_declarations(&self) -> Vec<quarb::GraphDeclaration> {
        let mut out = Vec::new();
        for m in 0..self.mounts.len() {
            let Some(a) = self.active(m) else { continue };
            for d in a.graph_declarations() {
                out.push(quarb::GraphDeclaration {
                    scope: format!("/{}{}", self.mounts[m].name, d.scope),
                    step: d.step,
                    measures: d.measures,
                });
            }
        }
        out
    }

    fn graph_measure(
        &self,
        scope: &str,
        step: &str,
        measure: &str,
        nodes: &[NodeId],
    ) -> Option<Vec<Value>> {
        let (m, inner_scope) = self.mount_scope(scope)?;
        let inner = self.inner_nodes(m, nodes)?;
        self.active(m)?
            .graph_measure(inner_scope, step, measure, &inner)
    }

    fn store_graph_measure(
        &self,
        scope: &str,
        step: &str,
        measure: &str,
        nodes: &[NodeId],
        values: &[Value],
    ) {
        if let Some((m, inner_scope)) = self.mount_scope(scope)
            && let Some(inner) = self.inner_nodes(m, nodes)
            && let Some(a) = self.active(m)
        {
            a.store_graph_measure(inner_scope, step, measure, &inner, values);
        }
    }

    fn frontier_bound(&self) -> usize {
        (0..self.mounts.len())
            .filter_map(|m| self.active(m))
            .map(|a| a.frontier_bound())
            .max()
            .unwrap_or(100_000)
    }

    /// The graph bound of the most permissive open mount, as the two
    /// bounds above.
    fn graph_bound(&self) -> usize {
        (0..self.mounts.len())
            .filter_map(|m| self.active(m))
            .map(|a| a.graph_bound())
            .max()
            .unwrap_or(10_000_000)
    }

    /// A source's promise is about its own links, and no link of a
    /// mount leaves it (`links`, `resolve`): the mount that holds the
    /// node answers, so a history mounted by name keeps its promise
    /// beside a source that makes none (spec: Model Files, Acyclic
    /// links).
    fn acyclic_link(&self, node: NodeId, label: &str) -> Option<String> {
        let (m, inner) = self.decode(node)?;
        self.adapter(m).acyclic_link(inner, label)
    }

    fn property_withheld(&self, node: NodeId, name: &str) -> bool {
        match self.decode(node) {
            Some((m, inner)) => self.adapter(m).property_withheld(inner, name),
            None => false,
        }
    }

    /// What any open mount withholds. The engine asks before it
    /// builds a store's query, and a name one mount withholds is
    /// pushed into none of them: the engine judges that conjunct
    /// itself, and the answer is the same.
    fn withheld_properties(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for a in (0..self.mounts.len()).filter_map(|m| self.active(m)) {
            for n in a.withheld_properties() {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
        names
    }

    /// Asked once after the run, of the mounts the run opened: one
    /// never opened dropped nothing.
    fn nodes_withheld(&self) -> bool {
        (0..self.mounts.len())
            .filter_map(|m| self.active(m))
            .any(|a| a.nodes_withheld())
    }

    fn declared_notation(&self, node: NodeId) -> Option<String> {
        let (m, inner) = self.decode(node)?;
        self.adapter(m).declared_notation(inner)
    }

    /// The hint of a frontier's reads, each mount handed its own
    /// nodes.
    fn prefetch_properties(&self, nodes: &[NodeId], names: &[&str]) {
        let mut by_mount: Vec<Vec<NodeId>> = vec![Vec::new(); self.mounts.len()];
        for &n in nodes {
            if let Some((m, inner)) = self.decode(n) {
                by_mount[m].push(inner);
            }
        }
        for (m, inner) in by_mount.into_iter().enumerate() {
            if !inner.is_empty() {
                self.adapter(m).prefetch_properties(&inner, names);
            }
        }
    }

    /// The mount is a provenance layer: the inner adapter answers
    /// first with what its substrate records, and the mount fills a
    /// missing `:source` with its target (the real-world address;
    /// the query-local mount name only as a fallback).
    ///
    /// (`elevated` and `elevated_from` are left to the trait's
    /// defaults: they say that a node was made from a value and read
    /// from no source, as a model elevates one, and a model stands
    /// over the mounts and is mounted under none. The origins such a
    /// node answers are nodes of its own adapter, which are no nodes
    /// of this root.)
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        match self.decode(node) {
            None => quarb::Provenance::default(),
            Some((m, inner)) => {
                let said = own_claim(self.adapter(m).provenance(inner));
                let wants_path = said.path.is_none();
                said.or(self.source_fill(m, inner, wants_path))
            }
        }
    }
    /// The same layering, entry by entry.
    fn provenance_list(&self, node: NodeId) -> quarb::ProvenanceList {
        match self.decode(node) {
            None => quarb::ProvenanceList::default(),
            Some((m, inner)) => {
                let mut said = self.adapter(m).provenance_list(inner);
                said.entries = said.entries.into_iter().map(own_claim).collect();
                // A list holds no entry that is a path and nothing
                // else, so where the adapter records nothing more of
                // the node, the path it says is asked as the singular
                // answers it. An adapter says one where the names do
                // not give the node's place: a log's entry, the third
                // of those named `entry`. Until 0.78 the path of such
                // a node was made here of the names whatever the
                // adapter said, and its line and its `:path` lost the
                // ordinal the singular kept.
                let own = said
                    .entries
                    .is_empty()
                    .then(|| self.adapter(m).provenance(inner).path)
                    .flatten();
                let wants_path = own.is_none()
                    && (said.entries.is_empty() || said.entries.iter().any(|e| e.path.is_none()));
                let mut fill = self.source_fill(m, inner, wants_path);
                if own.is_some() {
                    fill.path = own;
                }
                said.or(fill)
            }
        }
    }

    /// A free graft lands in a mount's composing layer (every
    /// source gets one at the mount; spec: Grafting) and carries
    /// that mount's tag, so the thread walks on inside the layer.
    /// An open mount is preferred to opening a latent one.
    fn graft_text(
        &self,
        text: &str,
        notation: Option<&str>,
    ) -> Option<Result<NodeId, quarb::GraftRefusal>> {
        let m = self.grafting_mount()?;
        Some(
            self.adapter(m)
                .graft_text(text, notation)?
                .map(|n| self.encode(m, n)),
        )
    }

    fn grafts_on_demand(&self) -> bool {
        self.grafting_mount().is_some()
    }

    fn form_of(&self, node: NodeId) -> Option<quarb::Form> {
        let (m, inner) = self.decode(node)?;
        self.adapter(m).form_of(inner)
    }
}

impl MountAdapter {
    /// The first mount whose adapter grafts on demand: among the
    /// open ones first, then opening the latent ones in order.
    fn grafting_mount(&self) -> Option<usize> {
        (0..self.mounts.len())
            .find(|&m| self.active(m).is_some_and(|a| a.grafts_on_demand()))
            .or_else(|| (0..self.mounts.len()).find(|&m| self.adapter(m).grafts_on_demand()))
    }

    /// The mount's fill (the user's ruling of 2026-12-05, D19):
    /// `:source` is the mount's NAME, the name the query itself
    /// reaches the datum under, so the source and the path together
    /// are the node's locator. `:path` is the node's locator path
    /// inside the mounted adapter. For a target that is a local file,
    /// the file's modification time is the source rung of the
    /// instant ladder.
    ///
    /// Until 0.78 the source was the mount's target as written: a
    /// store's user and password stood in every `:source` (lang's
    /// finding S26 of 2026-12-04), a file under a reading or an
    /// option answered both and lost its modification time (S15),
    /// and a lone source answered none where a named one answered
    /// its file (S4). A name holds no credentials, and a run's table
    /// of mounts says what each name stands for.
    ///
    /// `wants_path` where the mounted adapter said none: a composing
    /// layer says its own (it holds what it learnt of the siblings,
    /// and marks a graft's boundary), and the path is made here only
    /// for an adapter mounted bare.
    fn source_fill(&self, m: usize, inner: NodeId, wants_path: bool) -> quarb::Provenance {
        let mount = &self.mounts[m];
        // (the file behind the target, with no reading in front and
        // no option after: what the disk knows it as)
        let instant = mount
            .target
            .as_deref()
            .and_then(quarb::source_modified)
            .map(|(secs, nanos)| (secs, nanos, Some(0)));
        quarb::Provenance {
            source: Some(mount.name.clone()),
            path: wants_path
                .then(|| quarb::locator_path_held(self.adapter(m), inner, &mount.ordinals)),
            instant_from: instant.map(|_| quarb::InstantFrom::Source),
            instant,
            ..quarb::Provenance::default()
        }
    }
}

/// A shared handle to a concrete adapter, so a host can both mount
/// it (boxed) and keep using its concrete API (locators) for
/// rendering: `let a = Rc::new(adapter); Shared(a.clone())` mounts,
/// `a` stays usable.
pub struct Shared<A>(pub std::rc::Rc<A>);

impl<A: ArborAdapter> ArborAdapter for Shared<A> {
    quarb::forward_arbor_adapter!(0);
}
