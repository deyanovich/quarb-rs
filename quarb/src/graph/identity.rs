//! Identities: a node's name-path from its root, and the canonical
//! identity of what a document is mounted from (a path folded and
//! made absolute, a URL kept as written).

use super::*;
use std::collections::HashMap;

/// The node's name-path from the adapter's root: `/teams/1/members/1`.
pub fn name_path<A: ArborAdapter + ?Sized>(adapter: &A, node: NodeId) -> String {
    let mut parts = Vec::new();
    let mut cur = Some(node);
    while let Some(n) = cur {
        if adapter.parent(n).is_none() {
            break;
        }
        if let Some(t) = adapter.name(n) {
            parts.push(t);
        }
        cur = adapter.parent(n);
    }
    parts.reverse();
    format!("/{}", parts.join("/"))
}

/// The repeats among the children of the parents asked about, kept
/// by a layer that answers many paths over one adapter (a composing
/// layer, an export) and by an adapter over a document it holds in
/// memory, whose nodes are printed many at a time: for a child whose
/// name another child of its parent shares, its ordinal among the
/// children of that name, counted from one in document order. A
/// child alone of its name is not held. One listing a parent,
/// however many of its children are asked for. (Asked with none
/// held, [`locator_path`] lists the parent for every node: the
/// 20,000 functions of one source file printed in 73 seconds.)
#[derive(Default, Debug)]
pub struct SiblingOrdinals {
    by_parent: std::cell::RefCell<HashMap<NodeId, std::sync::Arc<HashMap<NodeId, u32>>>>,
}

impl SiblingOrdinals {
    /// Forget what was learnt: the source was read again, and its
    /// nodes are no longer those listed.
    pub fn clear(&self) {
        self.by_parent.borrow_mut().clear();
    }

    fn of<A: ArborAdapter + ?Sized>(
        &self,
        adapter: &A,
        parent: NodeId,
    ) -> std::sync::Arc<HashMap<NodeId, u32>> {
        if let Some(held) = self.by_parent.borrow().get(&parent) {
            return held.clone();
        }
        let made = std::sync::Arc::new(repeats_under(adapter, parent));
        self.by_parent.borrow_mut().insert(parent, made.clone());
        made
    }
}

/// The ordinals of the children of `parent` whose names repeat.
fn repeats_under<A: ArborAdapter + ?Sized>(adapter: &A, parent: NodeId) -> HashMap<NodeId, u32> {
    let mut by_name: HashMap<String, Vec<NodeId>> = HashMap::new();
    for child in adapter.children(parent) {
        if let Some(name) = adapter.name(child) {
            by_name.entry(name).or_default().push(child);
        }
    }
    let mut ordinals = HashMap::new();
    for nodes in by_name.into_values().filter(|nodes| nodes.len() > 1) {
        for (i, child) in nodes.into_iter().enumerate() {
            ordinals.insert(child, i as u32 + 1);
        }
    }
    ordinals
}

/// The node's locator path from the adapter's root (spec: Provenance
/// of a Value, the address; the user's ruling of 2026-12-05, D5.1):
/// its name-path with the ordinal wherever a name repeats among
/// siblings, `/shelf/scroll[2]`, `/row[3]`. A name that a bare step
/// does not spell stands in quotes. So the path names one node, and
/// typed again as a query it finds that node and no other.
///
/// The siblings are listed only where the adapter says its arbor may
/// be walked ([`ArborAdapter::walks_for_references`]: a document held
/// in memory) or that it holds them already
/// ([`ArborAdapter::siblings_held`]: a topic's messages, whose keys
/// repeat). A store's rows and a directory's files are named by
/// their keys and their file names, which do not repeat, and to list
/// a table for one row's path would read the table.
pub fn locator_path<A: ArborAdapter + ?Sized>(adapter: &A, node: NodeId) -> String {
    // (inside a run, what the run learnt of this adapter's siblings:
    // the paths of a file's rows list the file once)
    let at = std::ptr::from_ref(adapter).cast::<u8>() as usize;
    match super::run::run_ordinals(at) {
        Some(held) => locator_path_held(adapter, node, &held),
        None => locator_path_held(adapter, node, &SiblingOrdinals::default()),
    }
}

/// [`locator_path`] for a layer that answers many: what `held`
/// learnt of a parent's children it does not ask again.
pub fn locator_path_held<A: ArborAdapter + ?Sized>(
    adapter: &A,
    node: NodeId,
    held: &SiblingOrdinals,
) -> String {
    let listed = adapter.walks_for_references();
    let mut parts = Vec::new();
    let mut cur = node;
    while let Some(parent) = adapter.parent(cur) {
        if let Some(name) = adapter.name(cur) {
            let step = crate::syntax::unparse::written_name(&name);
            let ordinal = if listed || adapter.siblings_held(parent) {
                held.of(adapter, parent).get(&cur).copied()
            } else {
                None
            };
            parts.push(match ordinal {
                Some(k) => format!("{step}[{k}]"),
                None => step,
            });
        }
        cur = parent;
    }
    parts.reverse();
    format!("/{}", parts.join("/"))
}

/// The nearest node above both `a` and `b` by the adapter's own
/// parents, either of them where it stands above the other: the
/// common ancestor that a value's entry for many names (spec:
/// Provenance of a Value). `None` where the two have no node above
/// both, and for a chain of parents longer than any arbor's.
pub fn common_ancestor<A: ArborAdapter + ?Sized>(
    adapter: &A,
    a: NodeId,
    b: NodeId,
) -> Option<NodeId> {
    // (the longest way up that is followed: an adapter whose parents
    // formed a cycle must not trap the fold)
    const DEEPEST: usize = 4096;
    if a == b {
        return Some(a);
    }
    // the way up from `a`, itself first; in a fold `a` is the
    // running ancestor, which stands high and has a short way up
    let mut up = vec![a];
    let mut at = a;
    while let Some(parent) = adapter.parent(at) {
        if up.len() >= DEEPEST {
            return None;
        }
        up.push(parent);
        at = parent;
    }
    let mut at = b;
    for _ in 0..DEEPEST {
        if up.contains(&at) {
            return Some(at);
        }
        at = adapter.parent(at)?;
    }
    None
}

/// When the file behind a mount's target was last modified: the
/// source rung of a datum's instant, which the mount supplies to
/// every node beneath it (spec: Data Provenance, the ladder). The
/// file is what the target names with no reading in front and no
/// option after ([`crate::target_source`]). `None` where the target
/// is no file of this machine: a directory, a store, an address.
pub fn source_modified(target: &str) -> Option<(i64, u32)> {
    let file = crate::target_source(target);
    let md = std::fs::metadata(file).ok().filter(|md| md.is_file())?;
    let at = md
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some((at.as_secs() as i64, at.subsec_nanos()))
}

/// Whether `text` is a URL with a scheme and a host (`https://…`),
/// as against a path or an opaque identity.
pub fn is_url(text: &str) -> bool {
    url::Url::parse(text).is_ok_and(|u| u.has_host() || u.cannot_be_a_base()) && text.contains(':')
}

/// An identity in the form the tree registry compares: a URL
/// normalized (scheme and host lowercased, the default port
/// dropped, no fragment); an absolute path with `.` and `..` folded
/// (symlinks left alone); any other string as it is. A trailing
/// `/` is kept: it marks a base. Pure: evaluation never touches the
/// filesystem — a relative path is made absolute when its tree is
/// registered ([`canonical_identity_at_open`]).
pub fn canonical_identity(text: &str) -> String {
    if is_url(text)
        && let Ok(mut u) = url::Url::parse(text)
    {
        u.set_fragment(None);
        return u.to_string();
    }
    if !text.starts_with('/') {
        return text.to_string();
    }
    fold_path(std::path::Path::new(text), text)
}

/// [`canonical_identity`] for the mount layer, at open time: a
/// relative path (`./notes.html`, a bare file name that exists) is
/// made absolute against the working directory first. The one
/// place an identity reads the filesystem.
pub fn canonical_identity_at_open(text: &str) -> String {
    if is_url(text) || text.starts_with('/') {
        return canonical_identity(text);
    }
    let looks_like_path =
        text.starts_with("./") || text.starts_with("../") || text == "." || text == "..";
    if !looks_like_path && !std::path::Path::new(text).exists() {
        return text.to_string();
    }
    let base = std::env::current_dir().unwrap_or_default();
    fold_path(&base.join(text), text)
}

/// An absolute path with `.` and `..` folded, keeping `text`'s
/// trailing `/`.
fn fold_path(joined: &std::path::Path, text: &str) -> String {
    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    for c in joined.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::RootDir | std::path::Component::Prefix(_) => {
                parts.clear();
            }
            std::path::Component::Normal(p) => parts.push(p.to_os_string()),
        }
    }
    let mut out = String::from("/");
    out.push_str(
        &parts
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/"),
    );
    if text.ends_with('/') && !out.ends_with('/') {
        out.push('/');
    }
    out
}

/// A reference made absolute against the identity of the tree it
/// was written in: a URL by RFC 3986 where the base is a URL, a
/// path joined to the base's directory and folded where the base is
/// a path; a reference absolute in its own terms (a URL, a `/`-led
/// path) and a reference with no base stay as they are, canonical.
pub(crate) fn absolute_identity(reference: &str, base: Option<&str>) -> String {
    if is_url(reference) {
        return canonical_identity(reference);
    }
    match base {
        Some(b) if is_url(b) => match url::Url::parse(b).and_then(|u| u.join(reference)) {
            Ok(mut u) => {
                u.set_fragment(None);
                u.to_string()
            }
            Err(_) => canonical_identity(reference),
        },
        Some(b) if b.starts_with('/') && !reference.starts_with('/') => {
            let dir = if b.ends_with('/') {
                b.to_string()
            } else {
                b.rsplit_once('/')
                    .map_or("/".to_string(), |(d, _)| format!("{d}/"))
            };
            canonical_identity(&format!("{dir}{reference}"))
        }
        _ => canonical_identity(reference),
    }
}

/// The tree `from` is written in: the nearest ancestor-or-self that
/// is the root of a document (a file of a directory, which says so:
/// `Provenance::document`) or of its source (its provenance path
/// empty), named by the identity declared for it, or the base
/// declared above it with the names down to it, else the automatic
/// one (its mount's target, a file's path).
///
/// A file said that it is a root by its path alone until 0.78, `/`.
/// Its path is now its place under the mount, `/guide/reading.html`,
/// and the walk went on past it to the directory's root: a link written
/// in a page of a subdirectory was resolved against the directory, so
/// `searching.html` beside `guide/reading.html` was not found.
pub(crate) fn identity_of(adapter: &impl ArborAdapter, from: NodeId) -> Option<String> {
    let mut document = from;
    loop {
        let p = adapter.provenance(document);
        let at_root = p.document || p.path.as_deref().is_none_or(|x| x.is_empty() || x == "/");
        if at_root {
            break;
        }
        match adapter.parent(document) {
            Some(q) => document = q,
            None => break,
        }
    }
    let entries = adapter.tree_identities();
    // nearest ancestor-or-self of the document that carries an
    // identity; a base carries its remainder
    let mut names: Vec<String> = Vec::new();
    let mut at = Some(document);
    while let Some(n) = at {
        if let Some((identity, _)) = entries.iter().find(|(_, node)| *node == n) {
            return Some(match identity.chars().last() {
                Some(sep) if !sep.is_alphanumeric() && n != document => {
                    let mut id = identity.clone();
                    names.reverse();
                    id.push_str(&names.join(&sep.to_string()));
                    id
                }
                _ => identity.clone(),
            });
        }
        if let Some(name) = adapter.name(n) {
            names.push(name);
        }
        at = adapter.parent(n);
    }
    adapter
        .provenance(document)
        .source
        .map(|s| canonical_identity(&s))
}

/// The node a reference's document part names: the identity made
/// absolute against the tree the reference was written in, then —
/// after the engine's own locator boundary `!/…` is split off — the
/// host's registration, the adapter's own lookup (a store of pages
/// answers by URL), an exact identity, and the longest base, whose
/// remainder's segments (split on the base's own separator) are
/// navigated by names beneath its node; then `!/…`, a Quarb path
/// evaluated inside the tree. `Err` carries the absolute identity,
/// for the run's record of unresolved references — or nothing,
/// for a relative reference with no tree to be relative to.
pub(crate) fn find_tree(
    adapter: &impl ArborAdapter,
    document: &str,
    from: NodeId,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    register: &[Reg],
) -> Result<NodeId, Option<String>> {
    let (identity, within) = match document.find("!/") {
        Some(i) => (&document[..i], Some(&document[i + 1..])),
        None => (document, None),
    };
    let base = identity_of(adapter, from);
    // A reference from a tree with no identity of its own (pasted
    // text, nowhere) is anchored only when it is absolute by
    // itself — a URL with a scheme. A relative one, and a `/`-led
    // one (a path, or a URL path: which, the missing base would
    // have said), names nothing: it resolves nothing and is not
    // recorded, since there is nothing to acquire.
    let anchored = base.is_some() || is_url(identity);
    let identity = absolute_identity(identity, base.as_deref());
    let found = ref_target(&identity)
        .or_else(|| adapter.document_by_ref(&identity))
        .or_else(|| {
            let entries = adapter.tree_identities();
            if let Some((_, n)) = entries
                .iter()
                .find(|(i, _)| canonical_identity(i) == identity)
            {
                return Some(*n);
            }
            let mut bases: Vec<(String, NodeId)> = entries
                .into_iter()
                .filter(|(i, _)| i.chars().last().is_some_and(|c| !c.is_alphanumeric()))
                .map(|(i, n)| (canonical_identity(&i), n))
                .filter(|(i, _)| identity.starts_with(i.as_str()))
                .collect();
            bases.sort_by_key(|(i, _)| std::cmp::Reverse(i.len()));
            let (base, node) = bases.into_iter().next()?;
            let sep = base.chars().last()?;
            let mut cur = node;
            for seg in identity[base.len()..].split(sep).filter(|s| !s.is_empty()) {
                cur = adapter.children_named(cur, seg).into_iter().next()?;
            }
            Some(cur)
        });
    let Some(node) = found else {
        return Err(anchored.then_some(identity));
    };
    // `!/…`: a Quarb path inside the tree, evaluated from its node.
    let Some(path) = within else {
        return Ok(node);
    };
    let elems = crate::syntax::parser::parse_scope_path(path)
        .map_err(|_| Some(format!("{identity}!{path}")))?;
    navigate_from(&elems.0, adapter, node, trace, outer, witness, register)
        .into_iter()
        .next()
        .ok_or_else(|| Some(format!("{identity}!{path}")))
}
