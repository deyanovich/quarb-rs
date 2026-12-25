//! Git repository adapter for the Quarb query engine.
//!
//! A repository is an arbor with a real DAG for its crosslink
//! fabric. The root exposes four names:
//!
//! - `/branches/<name>`, `/tags/<name>` — the refs. A ref node is
//!   an *alias for its commit*: same properties, same children.
//! - `/HEAD` — the checked-out commit, same alias treatment.
//! - `/commits/<hash>` — every commit. Navigating by literal name
//!   accepts anything `git rev-parse` does (unique prefixes,
//!   `HEAD~2`, `v1.0^{}`), without enumerating; enumeration
//!   (`/commits/*`) lists every commit reachable from any ref, in
//!   reverse chronological order, batched through one
//!   `rev-list --all`.
//!
//! A commit's properties are its header (`::author`, `::email`,
//! `::date` as an instant (the author date, offset preserved),
//! `::committer`, `::subject`,
//! `::message`, `::parent` — the first parent's hash); its
//! *children are its tree* — descend `/branches/master/src/lib.rs`
//! and the blob's content is the node's value (`::`), giving
//! time-travel file access at any commit. Tree entries carry
//! `:::type`, `:::mode`, `:::size`, and `:::hash`.
//!
//! References are inherent, no schema needed: `::parent-->`
//! resolves to the first parent, `->parent` enumerates all
//! parents (merges fan out), and `<-parent` finds the commits
//! that point *here* (children — served from the enumeration, so
//! it loads the commit list). Traits name what a node is:
//! `<commit>`, `<branch>`, `<tag>`, `<tree>`, `<blob>`. A blob
//! bears after its kind what a file of a directory bears by its
//! name: the class of its extension, the language and the extension
//! (`<text>`, `<rust>`, `<json>`), and `<hidden>` on a name that
//! begins with a dot. `<changed>` is on an entry that its commit's
//! diff touches.
//!
//! Everything is read through git plumbing over subprocess
//! (`rev-list`, `rev-parse`, `ls-tree`, `cat-file`, ...) — no
//! libgit2, no new dependencies — lazily, one object on first
//! touch. A walk along `parent` reads ahead: a commit the walk
//! arrives at is read together with the next of its ancestors (one
//! `rev-list -n k`, k doubling), so a walk of n commits starts
//! about log n git processes and not n. The tree and the commits
//! are kept for the adapter's lifetime; a blob's content is read
//! again at each read, through one open `cat-file --batch` pipe, so
//! a large file is never held. The adapter never writes.

use quarb::{ArborAdapter, NodeId, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

/// An error opening or reading a repository.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("git: {0}")]
    Git(String),
    #[error("git: running git: {0}")]
    Spawn(#[from] std::io::Error),
}

/// A commit's parsed header.
#[derive(Clone)]
struct CommitInfo {
    author: String,
    email: String,
    date: i64,
    /// The author date's UTC offset in minutes (from `%ai`),
    /// preserved for display on the minted instant.
    date_offset: Option<i16>,
    committer: String,
    subject: String,
    message: String,
    tree: String,
    parents: Vec<String>,
}

/// What a node is.
#[derive(Clone)]
enum Kind {
    Root,
    /// `branches`, `tags`, or `commits`.
    Dir(&'static str),
    /// A ref (branch, tag, or HEAD): an alias for its commit.
    Ref {
        name: String,
        commit: String,
    },
    Commit(String),
    /// A tree entry: a subtree or a blob.
    Entry {
        name: String,
        oid: String,
        entry_type: String, // "tree" | "blob"
        mode: String,
    },
}

struct Node {
    kind: Kind,
    parent: Option<NodeId>,
    children: RefCell<Option<Vec<NodeId>>>,
}

/// A git repository, exposed as an arbor.
pub struct GitAdapter {
    repo: PathBuf,
    /// The mount's rule at the source boundary: a blob's text
    /// decodes under it (`?encoding=`, else strict UTF-8).
    decoding: quarb::source::SourceDecoding,
    nodes: RefCell<Vec<Node>>,
    commits: RefCell<HashMap<String, CommitInfo>>,
    /// The parents of the commits held that are not held themselves:
    /// where a walk goes next (see `commit_info`).
    frontier: RefCell<std::collections::HashSet<String>>,
    /// How many commits the last read along a walk took.
    ahead: std::cell::Cell<usize>,
    /// The commits the listed refs point at, in the listings' order,
    /// and where each one not yet asked for stands in it: where a
    /// sweep of the refs goes next (see `commit_info`).
    tips: RefCell<Vec<String>>,
    tip_at: RefCell<HashMap<String, usize>>,
    /// How many commits the last read along a sweep of the refs took.
    tips_ahead: std::cell::Cell<usize>,
    /// The git processes started for commit headers (the tests'
    /// measure of what a walk costs).
    header_reads: std::cell::Cell<usize>,
    /// hash → its `/commits/<hash>` node.
    commit_nodes: RefCell<HashMap<String, NodeId>>,
    /// Whether `/commits` has been enumerated (rev-list --all).
    enumerated: RefCell<bool>,
    /// hash → the paths its diff (vs first parent) touches.
    changed: RefCell<HashMap<String, Vec<String>>>,
    /// commit hash → the tag names pointing at it (lazy).
    tag_map: RefCell<Option<HashMap<String, Vec<String>>>>,
    /// commit hash → the commits that list it as a parent (built
    /// once from the enumeration; `<--` over every commit is one
    /// pass, not one scan of the list per commit).
    children_of: RefCell<Option<HashMap<String, Vec<String>>>>,
    /// One `git cat-file --batch` (contents) and one `--batch-check`
    /// (sizes) kept open: a blob per request on a pipe, not a git
    /// process per blob.
    blobs: RefCell<Option<Batch>>,
    sizes: RefCell<Option<Batch>>,
    /// HEAD and every ref with its object, as the last look at them
    /// answered (see [`GitAdapter::refresh`]); `None` before the
    /// first look.
    refs_seen: RefCell<Option<String>>,
}

/// A `git cat-file --batch[-check]` child on a pipe.
struct Batch {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    out: std::io::BufReader<std::process::ChildStdout>,
}

impl Batch {
    fn spawn(repo: &std::path::Path, check: bool) -> std::io::Result<Batch> {
        let mut child = std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["cat-file", if check { "--batch-check" } else { "--batch" }])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take().expect("piped");
        let out = std::io::BufReader::new(child.stdout.take().expect("piped"));
        Ok(Batch { child, stdin, out })
    }

    /// Ask for `oid`: the header line (`<oid> <type> <size>`), or
    /// `None` when the object is missing.
    fn header(&mut self, oid: &str) -> std::io::Result<Option<u64>> {
        use std::io::{BufRead, Write};
        writeln!(self.stdin, "{oid}")?;
        self.stdin.flush()?;
        let mut line = String::new();
        self.out.read_line(&mut line)?;
        let mut parts = line.split_whitespace();
        let _oid = parts.next();
        match (parts.next(), parts.next()) {
            (Some("missing"), _) | (None, _) => Ok(None),
            (Some(_), Some(size)) => Ok(size.parse().ok()),
            _ => Ok(None),
        }
    }

    /// The object's bytes (after `header`, on a `--batch` child).
    fn body(&mut self, size: u64) -> std::io::Result<Vec<u8>> {
        use std::io::Read;
        let mut buf = vec![0u8; size as usize];
        self.out.read_exact(&mut buf)?;
        let mut nl = [0u8; 1];
        self.out.read_exact(&mut nl)?;
        Ok(buf)
    }
}

impl Drop for GitAdapter {
    fn drop(&mut self) {
        for b in [self.blobs.get_mut(), self.sizes.get_mut()] {
            if let Some(b) = b {
                let _ = b.child.kill();
                let _ = b.child.wait();
            }
        }
    }
}

const ROOT: NodeId = NodeId(0);
/// The most commits one read along a walk takes.
const AHEAD_MOST: usize = 1024;
const BRANCHES: NodeId = NodeId(1);
const TAGS: NodeId = NodeId(2);
const COMMITS: NodeId = NodeId(3);

impl GitAdapter {
    /// Open the repository at `path` (any directory inside it).
    pub fn open(path: &std::path::Path) -> Result<Self, GitError> {
        Self::open_with_decoding(path, quarb::source::SourceDecoding::default())
    }

    /// [`open`](Self::open) under a mount's source-boundary rule:
    /// blobs decode by `?encoding=`, a byte-order mark, else strict
    /// UTF-8 (a blob that decodes under none has no text).
    pub fn open_with_decoding(
        path: &std::path::Path,
        decoding: quarb::source::SourceDecoding,
    ) -> Result<Self, GitError> {
        let adapter = GitAdapter {
            repo: path.to_path_buf(),
            decoding,
            nodes: RefCell::new(vec![
                Node {
                    kind: Kind::Root,
                    parent: None,
                    children: RefCell::new(None),
                },
                Node {
                    kind: Kind::Dir("branches"),
                    parent: Some(ROOT),
                    children: RefCell::new(None),
                },
                Node {
                    kind: Kind::Dir("tags"),
                    parent: Some(ROOT),
                    children: RefCell::new(None),
                },
                Node {
                    kind: Kind::Dir("commits"),
                    parent: Some(ROOT),
                    children: RefCell::new(None),
                },
            ]),
            commits: RefCell::new(HashMap::new()),
            frontier: RefCell::new(std::collections::HashSet::new()),
            ahead: std::cell::Cell::new(1),
            tips: RefCell::new(Vec::new()),
            tip_at: RefCell::new(HashMap::new()),
            tips_ahead: std::cell::Cell::new(1),
            header_reads: std::cell::Cell::new(0),
            commit_nodes: RefCell::new(HashMap::new()),
            enumerated: RefCell::new(false),
            changed: RefCell::new(HashMap::new()),
            tag_map: RefCell::new(None),
            children_of: RefCell::new(None),
            blobs: RefCell::new(None),
            sizes: RefCell::new(None),
            refs_seen: RefCell::new(None),
        };
        // Probe: is this a repository at all?
        adapter.git(&["rev-parse", "--git-dir"])?;
        Ok(adapter)
    }

    /// Look at the refs again, as a standing session does before
    /// each query (the ruling of 2026-11-17: a session over a
    /// repository answers it as it stands, always): one
    /// `git show-ref --head`, HEAD and every ref with its object and
    /// nothing peeled, held against the answer of the look before.
    /// Where a ref moved, appeared or went, what was read off the
    /// refs is forgotten and reads again when asked: the HEAD node,
    /// the listings of `/branches`, `/tags` and `/commits`, the tag
    /// map, the children index, the sweep's order. Commits, trees
    /// and changed paths stay: a hash names them. Returns whether
    /// anything moved.
    ///
    /// The look costs 3 ms on a repository of 466 refs and grows
    /// with them (the Linux mainline has 956; 20,000 take 27 ms).
    /// Before it a session kept each listing from its first read:
    /// after a commit `/HEAD` and `/commits/*` answered the old
    /// state and `/commits/HEAD` the new.
    ///
    /// The nodes of the forgotten refs stay in the arena, unreached
    /// (some hundred a look that finds a change on a repository of
    /// some hundred refs): ids a caller holds from an earlier query
    /// keep their meaning.
    pub fn refresh(&self) -> bool {
        // no ref at all (a repository before its first commit) is
        // git's exit 1: an empty answer here
        let seen = self.git(&["show-ref", "--head"]).unwrap_or_default();
        let mut last = self.refs_seen.borrow_mut();
        match last.as_deref() {
            Some(prev) if prev == seen => false,
            // the first look: nothing it could differ from, and what
            // was read before it reads again
            _ => {
                let moved = last.is_some();
                *last = Some(seen);
                drop(last);
                self.forget_refs();
                moved
            }
        }
    }

    /// Forget what was read off the refs (see [`refresh`]).
    ///
    /// [`refresh`]: Self::refresh
    fn forget_refs(&self) {
        {
            let nodes = self.nodes.borrow();
            for dir in [ROOT, BRANCHES, TAGS, COMMITS] {
                *nodes[dir.0 as usize].children.borrow_mut() = None;
            }
        }
        *self.enumerated.borrow_mut() = false;
        *self.tag_map.borrow_mut() = None;
        *self.children_of.borrow_mut() = None;
        self.tips.borrow_mut().clear();
        self.tip_at.borrow_mut().clear();
        self.tips_ahead.set(1);
    }

    /// A human-readable locator: the node's path as every mount
    /// prints one, `/commits/<short>/path`, `/branches/<name>/path`,
    /// each name as a path step writes it (the user's ruling of
    /// 2026-12-05, AS110: a node prints as its source and its path,
    /// a repository's too). It is the path the node's provenance
    /// answers, and it reads as a query. The names were joined as
    /// they are, so a ref named with a slash printed as more steps
    /// than it is: `/branches/topic/epic` for the one node
    /// `/branches/"topic/epic"`.
    pub fn locator(&self, node: NodeId) -> String {
        quarb::locator_path(self, node)
    }

    /// Run git for structured output (headers, trees, refs): paths
    /// come unquoted (`core.quotepath=off`) and the output must be
    /// UTF-8 — the commands that print messages take
    /// `--encoding=UTF-8`, so git transcodes a commit written in
    /// another declared encoding. Output that still is not UTF-8
    /// is an error, never replaced.
    fn git(&self, args: &[&str]) -> Result<String, GitError> {
        let out = self.git_bytes(args)?;
        String::from_utf8(out).map_err(|e| {
            GitError::Git(format!(
                "git {}: output is not UTF-8 at byte {}",
                args.first().unwrap_or(&""),
                e.utf8_error().valid_up_to()
            ))
        })
    }

    /// A blob's bytes through the open `cat-file --batch` pipe; a
    /// pipe that fails is dropped and the one-shot command answers.
    fn blob_bytes(&self, oid: &str) -> Result<Vec<u8>, GitError> {
        let batched = (|| -> std::io::Result<Option<Vec<u8>>> {
            let mut slot = self.blobs.borrow_mut();
            if slot.is_none() {
                *slot = Some(Batch::spawn(&self.repo, false)?);
            }
            let b = slot.as_mut().expect("spawned");
            match b.header(oid)? {
                Some(size) => b.body(size).map(Some),
                None => Ok(None),
            }
        })();
        match batched {
            Ok(Some(bytes)) => Ok(bytes),
            Ok(None) => Err(GitError::Git(format!("blob {oid}: missing"))),
            Err(_) => {
                *self.blobs.borrow_mut() = None;
                self.git_bytes(&["cat-file", "blob", oid])
            }
        }
    }

    /// A blob's size through the open `cat-file --batch-check` pipe,
    /// with the same fallback.
    fn blob_size(&self, oid: &str) -> Option<u64> {
        let batched = (|| -> std::io::Result<Option<u64>> {
            let mut slot = self.sizes.borrow_mut();
            if slot.is_none() {
                *slot = Some(Batch::spawn(&self.repo, true)?);
            }
            slot.as_mut().expect("spawned").header(oid)
        })();
        match batched {
            Ok(size) => size,
            Err(_) => {
                *self.sizes.borrow_mut() = None;
                self.git(&["cat-file", "-s", oid])
                    .ok()
                    .and_then(|s| s.trim().parse().ok())
            }
        }
    }

    /// A blob's bytes as the repository stores them, by its node:
    /// what a layer that opens the blobs under their notations hands
    /// to a reader that takes bytes (an archive stored in a tree
    /// opens from them, with its members). `None` for a node that is
    /// no blob, and for a blob git does not answer.
    pub fn blob_octets(&self, node: NodeId) -> Option<Vec<u8>> {
        let oid = match &self.nodes.borrow().get(node.0 as usize)?.kind {
            Kind::Entry {
                oid, entry_type, ..
            } if entry_type == "blob" => oid.clone(),
            _ => return None,
        };
        self.blob_bytes(&oid).ok()
    }

    /// Why a blob's text cannot be read, where it cannot: git does
    /// not answer its bytes, or they do not decode under the mount's
    /// rule. `None` for a node that is no blob and for a blob that
    /// reads. A layer that opens the blobs under their notations
    /// tells of such a blob as it tells of a file that could not be
    /// read (READING), where the blob's value is null with no word.
    pub fn blob_unread(&self, node: NodeId) -> Option<String> {
        let oid = match &self.nodes.borrow().get(node.0 as usize)?.kind {
            Kind::Entry {
                oid, entry_type, ..
            } if entry_type == "blob" => oid.clone(),
            _ => return None,
        };
        match self.blob_bytes(&oid) {
            Ok(bytes) => self
                .decoding
                .decode(&oid, &bytes)
                .err()
                .map(|e| e.to_string()),
            Err(e) => Some(e.to_string()),
        }
    }

    /// The commits that list `hash` as a parent, from an index
    /// built once over the enumeration.
    fn children_of(&self, hash: &str) -> Vec<String> {
        self.enumerate_commits();
        if self.children_of.borrow().is_none() {
            let mut index: HashMap<String, Vec<String>> = HashMap::new();
            for (h, info) in self.commits.borrow().iter() {
                for p in &info.parents {
                    index.entry(p.clone()).or_default().push(h.clone());
                }
            }
            for v in index.values_mut() {
                v.sort();
            }
            *self.children_of.borrow_mut() = Some(index);
        }
        self.children_of
            .borrow()
            .as_ref()
            .and_then(|i| i.get(hash).cloned())
            .unwrap_or_default()
    }

    /// Run git for raw bytes (a blob): the caller decodes.
    fn git_bytes(&self, args: &[&str]) -> Result<Vec<u8>, GitError> {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(["-c", "core.quotepath=off"])
            .args(args)
            .output()?;
        if !out.status.success() {
            return Err(GitError::Git(
                String::from_utf8(out.stderr)
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|_| "(git's message is not UTF-8)".to_string()),
            ));
        }
        Ok(out.stdout)
    }

    fn push_node(&self, kind: Kind, parent: Option<NodeId>) -> NodeId {
        let mut nodes = self.nodes.borrow_mut();
        let id = NodeId(nodes.len() as u64);
        nodes.push(Node {
            kind,
            parent,
            children: RefCell::new(None),
        });
        id
    }

    /// The `/commits/<hash>` node for a full hash, interning it.
    fn commit_node(&self, hash: &str) -> NodeId {
        if let Some(&id) = self.commit_nodes.borrow().get(hash) {
            return id;
        }
        let id = self.push_node(Kind::Commit(hash.to_string()), Some(COMMITS));
        self.commit_nodes.borrow_mut().insert(hash.to_string(), id);
        id
    }

    /// Hold a commit's header, and note where a walk from it goes:
    /// its parents not yet held.
    fn learn(&self, hash: &str, info: CommitInfo) {
        let mut commits = self.commits.borrow_mut();
        let mut frontier = self.frontier.borrow_mut();
        frontier.remove(hash);
        for p in &info.parents {
            if !commits.contains_key(p) {
                frontier.insert(p.clone());
            }
        }
        commits.insert(hash.to_string(), info);
    }

    /// Note the commit a listed ref points at, for the sweep of the
    /// listing to read it with its neighbours.
    fn note_tip(&self, hash: &str) {
        if self.commits.borrow().contains_key(hash) {
            return;
        }
        let mut tips = self.tips.borrow_mut();
        let mut tip_at = self.tip_at.borrow_mut();
        if !tip_at.contains_key(hash) {
            tip_at.insert(hash.to_string(), tips.len());
            tips.push(hash.to_string());
        }
    }

    /// The git processes started so far for commit headers: one per
    /// keyed commit, one per read along a walk, one per listing.
    #[doc(hidden)]
    pub fn header_reads(&self) -> usize {
        self.header_reads.get()
    }

    /// A commit's parsed header, fetched on first touch.
    ///
    /// A commit that is the parent of one already held is a walk
    /// arriving: it is read together with the next of its ancestors,
    /// twice as many as the walk's last read took, up to
    /// [`AHEAD_MOST`] (one `rev-list -n k` from it, the listing's own
    /// format and parser, so the values are the listing's). A walk of
    /// n commits then starts about log n processes. It started one
    /// `git show` a commit: 400 commits took 1.7 s and a history of
    /// 1,568 took 5.8 s, where listing all of it takes 0.08 s. A
    /// commit asked for by name alone is still one commit read.
    ///
    /// A commit a listed ref points at is a sweep of the refs
    /// arriving (`/tags/* | ::subject`): it is read together with
    /// the commits of the refs that follow it in the listing, by
    /// the same doubling (one `rev-list --no-walk` of them). The
    /// sweep started one `git show` a ref: 448 tags on 167 commits
    /// took 0.7 s, where reading those commits together takes
    /// 0.03 s. A ref asked for by name is one read of two commits.
    fn commit_info(&self, hash: &str) -> Option<CommitInfo> {
        if let Some(i) = self.commits.borrow().get(hash) {
            return Some(i.clone());
        }
        if self.frontier.borrow().contains(hash) {
            let k = (self.ahead.get() * 2).min(AHEAD_MOST);
            self.ahead.set(k);
            self.read_ancestry(hash, k);
            if let Some(i) = self.commits.borrow().get(hash) {
                return Some(i.clone());
            }
        }
        let tip = self.tip_at.borrow().get(hash).copied();
        if let Some(at) = tip {
            let k = (self.tips_ahead.get() * 2).min(AHEAD_MOST);
            self.tips_ahead.set(k);
            self.read_tips(at, k);
            if let Some(i) = self.commits.borrow().get(hash) {
                return Some(i.clone());
            }
        }
        self.header_reads.set(self.header_reads.get() + 1);
        let out = self
            .git(&[
                "show",
                "-s",
                "--encoding=UTF-8",
                "--format=%an%x00%ae%x00%at%x00%cn%x00%s%x00%B%x00%T%x00%P%x00%ai",
                hash,
            ])
            .ok()?;
        let info = parse_info(&out)?;
        self.learn(hash, info.clone());
        Some(info)
    }

    /// `hash` and the next `k - 1` of its ancestors, newest first,
    /// in one `rev-list`: the commits a walk from `hash` reads next.
    fn read_ancestry(&self, hash: &str, k: usize) {
        self.header_reads.set(self.header_reads.get() + 1);
        let n = k.to_string();
        let Ok(out) = self.git(&[
            "rev-list",
            "--encoding=UTF-8",
            "-n",
            &n,
            "--format=%an%x00%ae%x00%at%x00%cn%x00%s%x00%B%x00%T%x00%P%x00%ai%x1e",
            hash,
        ]) else {
            return;
        };
        for (h, body) in split_commit_records(&out) {
            if self.commits.borrow().contains_key(h) {
                continue;
            }
            if let Some(info) = parse_info(body) {
                self.learn(h, info);
            }
        }
    }

    /// The listed refs' commits from the one at `at` on, those not
    /// held and not yet asked for, `k` at most, in one
    /// `rev-list --no-walk`: the commits a sweep of the refs reads
    /// next. Each is asked for here once: what git does not answer
    /// (a tag of a tree names no commit) is left to the single read.
    fn read_tips(&self, at: usize, k: usize) {
        let batch: Vec<String> = {
            let tips = self.tips.borrow();
            let commits = self.commits.borrow();
            let mut tip_at = self.tip_at.borrow_mut();
            let mut batch = Vec::new();
            for h in &tips[at..] {
                if batch.len() == k {
                    break;
                }
                if tip_at.remove(h).is_some() && !commits.contains_key(h) {
                    batch.push(h.clone());
                }
            }
            batch
        };
        // one commit alone is the single read's
        if batch.len() < 2 {
            return;
        }
        self.header_reads.set(self.header_reads.get() + 1);
        let mut args = vec![
            "rev-list",
            "--no-walk",
            "--encoding=UTF-8",
            "--format=%an%x00%ae%x00%at%x00%cn%x00%s%x00%B%x00%T%x00%P%x00%ai%x1e",
        ];
        args.extend(batch.iter().map(String::as_str));
        let Ok(out) = self.git(&args) else {
            return;
        };
        for (h, body) in split_commit_records(&out) {
            if self.commits.borrow().contains_key(h) {
                continue;
            }
            if let Some(info) = parse_info(body) {
                self.learn(h, info);
            }
        }
    }

    /// Enumerate every commit reachable from any ref: one
    /// `rev-list --all` with the header format, parsed in bulk.
    /// The first `k` commits of `rev-list --all`, for a step that keeps
    /// a prefix (the pushdown scanning round, 2026-11-06): the walk
    /// stops at k, the nodes keyed by hash so the full enumeration
    /// finds them again; nothing cached as the listing.
    fn commits_prefix(&self, k: usize) -> Vec<NodeId> {
        self.header_reads.set(self.header_reads.get() + 1);
        let n = k.to_string();
        let out = self
            .git(&[
                "rev-list",
                "--encoding=UTF-8",
                "--all",
                "-n",
                &n,
                "--format=%an%x00%ae%x00%at%x00%cn%x00%s%x00%B%x00%T%x00%P%x00%ai%x1e",
            ])
            .unwrap_or_default();
        let mut ids = Vec::new();
        for (hash, body) in split_commit_records(&out) {
            if let Some(info) = parse_info(body) {
                self.learn(hash, info);
            }
            ids.push(self.commit_node(hash));
        }
        ids
    }

    fn enumerate_commits(&self) -> Vec<NodeId> {
        if let Some(c) = self.nodes.borrow()[COMMITS.0 as usize]
            .children
            .borrow()
            .as_ref()
        {
            return c.clone();
        }
        self.header_reads.set(self.header_reads.get() + 1);
        let out = self
            .git(&[
                "rev-list",
                "--encoding=UTF-8",
                "--all",
                "--format=%an%x00%ae%x00%at%x00%cn%x00%s%x00%B%x00%T%x00%P%x00%ai%x1e",
            ])
            .unwrap_or_default();
        let mut ids = Vec::new();
        for (hash, body) in split_commit_records(&out) {
            if let Some(info) = parse_info(body) {
                self.commits.borrow_mut().insert(hash.to_string(), info);
            }
            ids.push(self.commit_node(hash));
        }
        *self.enumerated.borrow_mut() = true;
        // every reachable commit is held: no walk has anywhere to
        // read ahead to
        self.frontier.borrow_mut().clear();
        *self.nodes.borrow()[COMMITS.0 as usize]
            .children
            .borrow_mut() = Some(ids.clone());
        ids
    }

    /// The tag names pointing at `hash` (annotated tags
    /// dereferenced), from one cached `for-each-ref` sweep.
    fn tags_at(&self, hash: &str) -> Vec<String> {
        if self.tag_map.borrow().is_none() {
            let out = self
                .git(&[
                    "for-each-ref",
                    "refs/tags",
                    "--format=%(refname:short)%00%(objectname)%00%(*objectname)",
                ])
                .unwrap_or_default();
            let mut map: HashMap<String, Vec<String>> = HashMap::new();
            for line in out.lines() {
                let mut f = line.split('\u{0}');
                let (Some(name), Some(oid)) = (f.next(), f.next()) else {
                    continue;
                };
                let peeled = f.next().filter(|p| !p.is_empty()).unwrap_or(oid);
                map.entry(peeled.to_string())
                    .or_default()
                    .push(name.to_string());
            }
            *self.tag_map.borrow_mut() = Some(map);
        }
        self.tag_map
            .borrow()
            .as_ref()
            .and_then(|m| m.get(hash).cloned())
            .unwrap_or_default()
    }

    /// The refs under `refs/heads` or `refs/tags` (tags
    /// dereferenced to their commits).
    fn refs(&self, dir: NodeId, prefix: &str) -> Vec<NodeId> {
        if let Some(c) = self.nodes.borrow()[dir.0 as usize]
            .children
            .borrow()
            .as_ref()
        {
            return c.clone();
        }
        let out = self
            .git(&[
                "for-each-ref",
                prefix,
                "--format=%(refname:short)%00%(objectname)%00%(*objectname)",
            ])
            .unwrap_or_default();
        let mut ids = Vec::new();
        for line in out.lines() {
            let mut f = line.split('\u{0}');
            let (Some(name), Some(oid)) = (f.next(), f.next()) else {
                continue;
            };
            let deref = f.next().unwrap_or("");
            let commit = if deref.is_empty() { oid } else { deref };
            self.note_tip(commit);
            ids.push(self.push_node(
                Kind::Ref {
                    name: name.to_string(),
                    commit: commit.to_string(),
                },
                Some(dir),
            ));
        }
        *self.nodes.borrow()[dir.0 as usize].children.borrow_mut() = Some(ids.clone());
        ids
    }

    /// The entries of a tree object, as child nodes of `parent`.
    fn tree_children(&self, parent: NodeId, tree_oid: &str) -> Vec<NodeId> {
        if let Some(c) = self.nodes.borrow()[parent.0 as usize]
            .children
            .borrow()
            .as_ref()
        {
            return c.clone();
        }
        let out = self.git(&["ls-tree", "-z", tree_oid]).unwrap_or_default();
        let mut ids = Vec::new();
        // "<mode> <type> <oid>\t<name>" records, NUL-terminated by
        // `-z` so names arrive raw — never C-quoted the way the
        // newline-delimited default renders non-ASCII paths.
        for entry in out.split('\u{0}') {
            let Some((meta, name)) = entry.split_once('\t') else {
                continue;
            };
            let mut f = meta.split(' ');
            let (Some(mode), Some(entry_type), Some(oid)) = (f.next(), f.next(), f.next()) else {
                continue;
            };
            ids.push(self.push_node(
                Kind::Entry {
                    name: name.to_string(),
                    oid: oid.to_string(),
                    entry_type: entry_type.to_string(),
                    mode: mode.to_string(),
                },
                Some(parent),
            ));
        }
        *self.nodes.borrow()[parent.0 as usize].children.borrow_mut() = Some(ids.clone());
        ids
    }

    /// The paths a commit's diff touches, relative to its first
    /// parent (the whole tree for a root commit), computed once.
    fn changed_paths(&self, hash: &str) -> Vec<String> {
        if let Some(c) = self.changed.borrow().get(hash) {
            return c.clone();
        }
        let out = self
            .git(&[
                "diff-tree",
                "--root",
                "--no-commit-id",
                "--name-only",
                "-z",
                "-r",
                hash,
            ])
            .unwrap_or_default();
        // `-z`: NUL-separated, raw paths (never C-quoted), so they
        // compare equal to the raw names from `ls-tree -z`.
        let paths: Vec<String> = out
            .split('\u{0}')
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect();
        self.changed
            .borrow_mut()
            .insert(hash.to_string(), paths.clone());
        paths
    }

    /// The commit a tree entry belongs to and the entry's path
    /// within it.
    fn entry_context(&self, node: NodeId) -> Option<(String, String)> {
        let nodes = self.nodes.borrow();
        let mut parts = Vec::new();
        let mut cur = Some(node);
        while let Some(n) = cur {
            let nd = &nodes[n.0 as usize];
            match &nd.kind {
                Kind::Entry { name, .. } => parts.push(name.clone()),
                Kind::Commit(h) => {
                    parts.reverse();
                    return Some((h.clone(), parts.join("/")));
                }
                Kind::Ref { commit, .. } => {
                    parts.reverse();
                    return Some((commit.clone(), parts.join("/")));
                }
                _ => return None,
            }
            cur = nd.parent;
        }
        None
    }

    /// The commit hash a node stands for (commits and ref aliases).
    fn commit_of(&self, node: NodeId) -> Option<String> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Commit(h) => Some(h.clone()),
            Kind::Ref { commit, .. } => Some(commit.clone()),
            _ => None,
        }
    }

    /// The nearest commit-backed ancestor, the node itself included:
    /// a tree entry answers through the commit it was reached under.
    fn commit_ancestor(&self, node: NodeId) -> Option<String> {
        let mut cur = Some(node);
        while let Some(n) = cur {
            if let Some(h) = self.commit_of(n) {
                return Some(h);
            }
            cur = self.nodes.borrow()[n.0 as usize].parent;
        }
        None
    }
}

/// Split `rev-list --format=…%x1e` output into `(hash, body)`
/// records. Each commit's format expansion is terminated by the
/// ASCII Record Separator (`%x1e`), so a literal `commit ` line
/// inside a message body (`%s`/`%B`) can never split a record;
/// the leading `commit <hash>` header of each record supplies the
/// hash.
fn split_commit_records(out: &str) -> impl Iterator<Item = (&str, &str)> {
    out.split('\u{1e}').filter_map(|record| {
        let rest = record.trim_start().strip_prefix("commit ")?;
        let (hash, body) = rest.split_once('\n')?;
        Some((hash.trim(), body))
    })
}

fn parse_info(body: &str) -> Option<CommitInfo> {
    let f: Vec<&str> = body.trim_end_matches('\n').split('\u{0}').collect();
    if f.len() < 8 {
        return None;
    }
    Some(CommitInfo {
        author: f[0].to_string(),
        email: f[1].to_string(),
        date: f[2].parse().unwrap_or(0),
        date_offset: f.get(8).and_then(|iso| {
            // `%ai` ends `±HHMM`; the offset rides the instant for
            // display only.
            let tail = iso.trim().rsplit(' ').next()?;
            let sign = match tail.as_bytes().first()? {
                b'+' => 1i16,
                b'-' => -1i16,
                _ => return None,
            };
            let h: i16 = tail.get(1..3)?.parse().ok()?;
            let m: i16 = tail.get(3..5)?.parse().ok()?;
            Some(sign * (h * 60 + m))
        }),
        committer: f[3].to_string(),
        subject: f[4].to_string(),
        message: f[5].trim_end().to_string(),
        tree: f[6].to_string(),
        parents: f[7].split_whitespace().map(str::to_string).collect(),
    })
}

impl ArborAdapter for GitAdapter {
    fn root(&self) -> NodeId {
        ROOT
    }

    fn refresh(&self) {
        GitAdapter::refresh(self);
    }

    /// `/commits/* @| [..k]` before the history is enumerated walks
    /// k commits and no more (the pushdown scanning round,
    /// 2026-11-06).
    fn select(&self, from: NodeId, plan: &quarb::StepPlan<'_>) -> Option<quarb::Selection> {
        let k = plan.limit?;
        if from != COMMITS
            || plan.axis != quarb::PlanAxis::Child
            || plan.name.is_some()
            || !plan.conjuncts.is_empty()
            || !plan.traits.is_empty()
            || *self.enumerated.borrow()
        {
            return None;
        }
        Some(quarb::Selection {
            nodes: self
                .commits_prefix(k)
                .into_iter()
                .map(|id| (id, 1))
                .collect(),
            applied: Vec::new(),
        })
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        let kind = self.nodes.borrow()[node.0 as usize].kind.clone();
        match kind {
            Kind::Root => {
                // branches, tags, commits — plus HEAD as a ref
                // alias, interned once.
                if self.nodes.borrow()[ROOT.0 as usize]
                    .children
                    .borrow()
                    .is_none()
                {
                    let mut ids = vec![BRANCHES, TAGS, COMMITS];
                    if let Ok(h) = self.git(&["rev-parse", "HEAD"]) {
                        ids.push(self.push_node(
                            Kind::Ref {
                                name: "HEAD".to_string(),
                                commit: h.trim().to_string(),
                            },
                            Some(ROOT),
                        ));
                    }
                    *self.nodes.borrow()[ROOT.0 as usize].children.borrow_mut() = Some(ids);
                }
                self.nodes.borrow()[ROOT.0 as usize]
                    .children
                    .borrow()
                    .clone()
                    .unwrap_or_default()
            }
            Kind::Dir("branches") => self.refs(BRANCHES, "refs/heads"),
            Kind::Dir("tags") => self.refs(TAGS, "refs/tags"),
            Kind::Dir(_) => self.enumerate_commits(),
            Kind::Ref { commit, .. } | Kind::Commit(commit) => {
                let Some(info) = self.commit_info(&commit) else {
                    return Vec::new();
                };
                self.tree_children(node, &info.tree)
            }
            Kind::Entry {
                oid, entry_type, ..
            } => {
                if entry_type == "tree" {
                    self.tree_children(node, &oid)
                } else {
                    Vec::new()
                }
            }
        }
    }

    /// Literal names under `/commits` go straight through
    /// `rev-parse` — unique prefixes, `HEAD~2`, `v1.0^{}` — with
    /// no enumeration.
    fn children_named(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        if node == COMMITS {
            // A known full hash answers from the intern map;
            // anything else (prefixes, HEAD~2, tag^{}) goes
            // through rev-parse — enumeration never required.
            if let Some(&id) = self.commit_nodes.borrow().get(name) {
                return vec![id];
            }
            let Ok(out) = self.git(&[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{name}^{{commit}}"),
            ]) else {
                return Vec::new();
            };
            return vec![self.commit_node(out.trim())];
        }
        self.children(node)
            .into_iter()
            .filter(|&c| self.name(c).as_deref() == Some(name))
            .collect()
    }

    fn name(&self, node: NodeId) -> Option<String> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => None,
            Kind::Dir(d) => Some(d.to_string()),
            Kind::Ref { name, .. } => Some(name.clone()),
            Kind::Commit(h) => Some(h.clone()),
            Kind::Entry { name, .. } => Some(name.clone()),
        }
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.nodes.borrow()[node.0 as usize].parent
    }

    /// The branches and the tags are sets under their names, the
    /// commits a set under their hashes, and the entries of a commit's
    /// tree and of a tree in it a set under their names (spec:
    /// Digests, "The chain and the nesting"). The repository's own
    /// node holds this reader's three listings and `HEAD`, and says
    /// nothing.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => None,
            Kind::Dir(_) | Kind::Ref { .. } | Kind::Commit(_) | Kind::Entry { .. } => {
                Some(quarb::adapter::ChildrenStand::Members)
            }
        }
    }

    /// The kind first (spec: Traits): `<repository>` at the root,
    /// `<dir>` for a listing, then `<commit>`, `<branch>`, `<tag>`,
    /// `<tree>`, `<blob>`.
    fn traits(&self, node: NodeId) -> Vec<String> {
        let nodes = self.nodes.borrow();
        let t = match &nodes[node.0 as usize].kind {
            Kind::Root => "repository",
            Kind::Dir(_) => "dir",
            Kind::Commit(_) => "commit",
            Kind::Ref { .. } => match nodes[node.0 as usize].parent {
                Some(TAGS) => "tag",
                Some(BRANCHES) => "branch",
                _ => "commit",
            },
            Kind::Entry {
                name,
                entry_type,
                mode,
                ..
            } => {
                let base = if entry_type == "tree" { "tree" } else { "blob" };
                // (a file as git stores one: a symbolic link, mode
                // 120000, is a blob whose content is where it points,
                // and a submodule's entry is a commit; neither is
                // named by the ruling, and each bears what it bore)
                let blob = entry_type == "blob" && mode != "120000";
                let mut out = vec![base.to_string()];
                // A blob reads as a file of a directory does (the
                // user's ruling of 2026-12-22, IM109: "One surface
                // here too: a blob bears the traits of its name as a
                // file does"): after its kind, the class of its
                // extension, the language and the extension, from the
                // one table a directory's file and an archive's
                // member are read by, and `hidden` on a name that
                // begins with a dot. It bore `blob` alone, so
                // `//*<text>` and `//*<json>` selected nothing in a
                // repository. A tree takes nothing from its name.
                if blob {
                    quarb::adapter::file_name_traits(std::path::Path::new(name), true, &mut out);
                    if name.starts_with('.') {
                        out.push("hidden".to_string());
                    }
                }
                drop(nodes);
                // <changed>: this path is in its commit's diff
                // (blobs by exact path, trees when any descendant
                // changed).
                if let Some((hash, path)) = self.entry_context(node) {
                    let prefix = format!("{path}/");
                    if self
                        .changed_paths(&hash)
                        .iter()
                        .any(|p| *p == path || p.starts_with(&prefix))
                    {
                        out.push("changed".to_string());
                    }
                }
                return out;
            }
        };
        vec![t.to_string()]
    }

    /// Commit header fields (ref aliases answer for their commit).
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        let hash = self.commit_of(node)?;
        let info = self.commit_info(&hash)?;
        Some(match name {
            "author" => Value::Str(info.author),
            "email" => Value::Str(info.email),
            "date" => Value::Instant {
                secs: info.date,
                nanos: 0,
                offset_min: info.date_offset,
                calendar: Default::default(),
            },
            "committer" => Value::Str(info.committer),
            "subject" => Value::Str(info.subject),
            "message" => Value::Str(info.message),
            "tree" => Value::Str(info.tree),
            "hash" => Value::Str(hash),
            "parent" => Value::Str(info.parents.first()?.clone()),
            // The paths this commit's diff touches (vs its first
            // parent) — deletions included, unlike the tree view.
            "changed" => Value::list(
                self.changed_paths(&hash)
                    .into_iter()
                    .map(Value::Str)
                    .collect(),
            ),
            _ => return None,
        })
    }

    /// The names `:props` lists and `| %` reads: a commit's header,
    /// on a commit and on a ref that names one. `parent` is there
    /// where the commit has one. A tree entry, a structural
    /// directory and the root have none: the files under a commit
    /// are its children and no properties of it (the trait's default
    /// listed their names and none of the header's).
    fn property_names(&self, node: NodeId) -> Vec<String> {
        let Some(info) = self.commit_of(node).and_then(|h| self.commit_info(&h)) else {
            return Vec::new();
        };
        let mut names = vec![
            "hash",
            "author",
            "email",
            "date",
            "committer",
            "subject",
            "message",
            "tree",
        ];
        if !info.parents.is_empty() {
            names.push("parent");
        }
        names.push("changed");
        names.into_iter().map(str::to_string).collect()
    }

    /// Data provenance: the nearest commit-backed ancestor's author
    /// date as the instant (a tree entry answers "this repository,
    /// as of that commit", the same instant `::date` mints). The
    /// structural dirs and the root have no commit ancestor and
    /// answer nothing. No dpid: the commit hash stays on `::hash` /
    /// `:::short`.
    ///
    /// No source of its own (the user's ruling of 2026-12-05, D19
    /// and D20): the source is the name of the mount the repository
    /// stands under, none at the apex. Until 0.78 it was the
    /// repository's path as the target wrote it.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        let instant = self
            .commit_ancestor(node)
            .and_then(|h| self.commit_info(&h))
            .map(|info| (info.date, 0, info.date_offset));
        quarb::Provenance {
            instant_from: instant.map(|_| quarb::InstantFrom::Node),
            instant,
            ..quarb::Provenance::default()
        }
    }

    /// A blob's content (text, lossily decoded).
    fn default_value(&self, node: NodeId) -> Option<Value> {
        let (oid, is_blob) = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Entry {
                oid, entry_type, ..
            } => (oid.clone(), entry_type == "blob"),
            _ => return None,
        };
        if !is_blob {
            return None;
        }
        // The blob's bytes under the mount's rule; one that decodes
        // under none has no text (the leaf stays a leaf).
        self.blob_bytes(&oid)
            .ok()
            .and_then(|bytes| self.decoding.decode(&oid, &bytes).ok())
            .map(|d| Value::Str(d.text))
    }

    /// Commits: `:::short`, `:::n-parents`, `:::tags`,
    /// `:::n-tags`. Entries: `:::type`, `:::mode`, `:::size`,
    /// `:::hash`.
    /// Ruling #29: this adapter's property surface is closed — a
    /// commit object cannot grow fields — so its annotations
    /// answer at `::` too. `hash` is in the list on purpose:
    /// commits expose the oid as a property and tree entries as
    /// metadata, but it is one concept — this node's object id —
    /// and aliasing is what makes `::hash` answer everywhere in
    /// the arbor instead of falling silently null on entries.
    fn aliased_metadata(&self, _node: NodeId) -> &'static [&'static str] {
        &[
            "short",
            "hash",
            "n-parents",
            "n-changed",
            "tags",
            "n-tags",
            "type",
            "mode",
            "size",
        ]
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones

    /// a node answers).

    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &[
            "short",
            "n-parents",
            "n-changed",
            "tags",
            "n-tags",
            "type",
            "mode",
            "hash",
            "size",
        ]
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        if let Some(hash) = self.commit_of(node) {
            return match key {
                "short" => Some(Value::Str(hash[..7.min(hash.len())].to_string())),
                "n-parents" => Some(Value::Int(self.commit_info(&hash)?.parents.len() as i64)),
                "n-changed" => Some(Value::Int(self.changed_paths(&hash).len() as i64)),
                "tags" => Some(Value::list(
                    self.tags_at(&hash).into_iter().map(Value::Str).collect(),
                )),
                "n-tags" => Some(Value::Int(self.tags_at(&hash).len() as i64)),
                _ => None,
            };
        }
        let (oid, entry_type, mode) = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Entry {
                oid,
                entry_type,
                mode,
                ..
            } => (oid.clone(), entry_type.clone(), mode.clone()),
            _ => return None,
        };
        match key {
            "type" => Some(Value::Str(entry_type)),
            "mode" => Some(Value::Str(mode)),
            "hash" => Some(Value::Str(oid)),
            "size" => self.blob_size(&oid).map(|n| Value::bytes(n as i64)),
            _ => None,
        }
    }

    /// `::parent-->` — the first parent (the hint is unused: the
    /// target is inherently a commit).
    fn resolve(&self, node: NodeId, property: &str, _hint: Option<&str>) -> Option<NodeId> {
        if property != "parent" {
            return None;
        }
        let hash = self.commit_of(node)?;
        let first = self.commit_info(&hash)?.parents.first()?.clone();
        Some(self.commit_node(&first))
    }

    /// A history is acyclic by its nature: a commit's parents
    /// precede it, so a walk over `parent` never returns (spec:
    /// Model Files, Acyclic links — a source that knows this of its
    /// own links carries the promise without a declaration).
    fn acyclic_link(&self, _node: NodeId, label: &str) -> Option<String> {
        (label == "parent")
            .then(|| "the commit history (a commit's parents precede it)".to_string())
    }

    /// Every parent is an outgoing `parent` edge (merges fan out).
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        let Some(hash) = self.commit_of(node) else {
            return Vec::new();
        };
        let Some(info) = self.commit_info(&hash) else {
            return Vec::new();
        };
        info.parents
            .iter()
            .map(|p| ("parent".to_string(), self.commit_node(p)))
            .collect()
    }

    /// A commit's reference is its parent: the bare arrows
    /// (`/HEAD-->`, `/HEAD<--`) read it.
    fn ref_property(&self, node: NodeId) -> Option<String> {
        self.commit_of(node).map(|_| "parent".to_string())
    }

    /// `<--(::parent)` from the enumeration, with no walk: the
    /// commits whose `parent` resolves here — `::parent-->` follows
    /// the FIRST parent, so a merge counts under its first parent
    /// only. Any other property has no referrers; with no property
    /// named the question stays the engine's.
    fn reverse_resolve(
        &self,
        node: NodeId,
        property: Option<&str>,
        _hint: Option<&str>,
    ) -> Option<Vec<NodeId>> {
        let hash = self.commit_of(node)?;
        // With no property named: the commit's reference property.
        if property.is_some_and(|p| p != "parent") {
            return Some(Vec::new());
        }
        // The index lists every child; `::parent-->` follows the
        // first parent, so keep the children whose first parent is
        // here.
        let children: Vec<String> = self
            .children_of(&hash)
            .into_iter()
            .filter(|h| {
                self.commit_info(h)
                    .is_some_and(|i| i.parents.first() == Some(&hash))
            })
            .collect();
        Some(children.iter().map(|h| self.commit_node(h)).collect())
    }

    /// The commits whose parent is here (the children — served
    /// from the enumeration, so this loads the commit list).
    fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        let Some(hash) = self.commit_of(node) else {
            return Vec::new();
        };
        self.children_of(&hash)
            .into_iter()
            .map(|h| ("parent".to_string(), self.commit_node(&h)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Regression: a commit whose subject and body contain the word
    // "commit " must not corrupt enumeration. Records are delimited
    // by the trailing %x1e sentinel, not by "commit " in the body.
    #[test]
    fn record_split_survives_commit_word_in_body() {
        let out = "commit aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n\
Ann\u{0}ann@example\u{0}1000\u{0}Ann\u{0}\
Revert commit deadbeef\u{0}\
Revert commit deadbeef\n\nThis reverts commit deadbeef.\u{0}\
tttttttttttttttttttttttttttttttttttttttt\u{0}\
pppppppppppppppppppppppppppppppppppppppp\u{0}\
2026-07-15 12:00:00 +0100\u{1e}\n\
commit bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\n\
Bo\u{0}bo@example\u{0}2000\u{0}Bo\u{0}second\u{0}second\u{0}\
tttttttttttttttttttttttttttttttttttttttt\u{0}\u{0}\
2026-07-15 13:00:00 +0100\u{1e}\n";
        let recs: Vec<(&str, &str)> = split_commit_records(out).collect();
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].0, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        let a = parse_info(recs[0].1).expect("first record parses");
        assert_eq!(a.author, "Ann");
        assert_eq!(a.subject, "Revert commit deadbeef");
        assert_eq!(
            a.message,
            "Revert commit deadbeef\n\nThis reverts commit deadbeef."
        );
        assert_eq!(recs[1].0, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
        let b = parse_info(recs[1].1).expect("second record parses");
        assert_eq!(b.subject, "second");
    }
}
