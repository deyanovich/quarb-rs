//! Filesystem adapter for Quarb.
//!
//! Maps a directory tree onto the arbor model: the base directory is
//! the root, directory entries are its children, and a node's *name*
//! is its filename.
//!
//! The tree is materialized once, at construction, by walking with
//! [`ignore::WalkBuilder`] — the same machinery ripgrep uses — so the
//! adapter respects `.gitignore`/`.ignore` files and skips hidden
//! entries by default. This is eager: a targeted query still walks
//! the whole tree up front. A lazy traversal with cascading ignore
//! rules is a planned optimization.
//!
//! Projections and traits are live: the default projection (`::`) is
//! a file's text content; `:::key` exposes metadata (`size`,
//! `modified`, `extension`, `is-dir`, `is-file`, and on Unix `mode`
//! and `permissions`); and `<trait>` filters on a structural class
//! (`dir`, `file`, `symlink`) or a file class by extension (`code`,
//! `text`, `image`, `audio`, `video`, `document`, `archive`, `data`).
//! An entry whose name starts with a dot carries `<hidden>`; such
//! entries are in the tree only when the walk includes them.
//!
//! Symlinks are crosslinks: a symlink node carries a `target`
//! crosslink to the node it points at, navigable with `->` (and
//! `<-` for the reverse), and carries the `<symlink>` trait. The
//! walk itself does not follow symlinks.

use ignore::WalkBuilder;
use quarb::{ArborAdapter, NodeId, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Which entries the adapter exposes.
#[derive(Debug, Clone, Copy)]
pub struct FsOptions {
    /// Include hidden entries (names starting with `.`). Default: `false`.
    pub hidden: bool,
    /// Respect `.gitignore` / `.ignore` files. Default: `true`.
    pub respect_ignore: bool,
}

impl Default for FsOptions {
    fn default() -> Self {
        FsOptions {
            hidden: false,
            respect_ignore: true,
        }
    }
}

/// A Quarb adapter over a directory tree rooted at a base path.
pub struct FsAdapter {
    paths: Vec<PathBuf>,
    children: Vec<Vec<NodeId>>,
    parents: Vec<Option<NodeId>>,
    index: HashMap<PathBuf, NodeId>,
    root: NodeId,
    /// The root as the mount wrote it (`east-room`, `../shelf`),
    /// before it was made absolute: what a message names a file by
    /// ([`written_path`](Self::written_path)).
    written: PathBuf,
    /// The mount's rule for the encoding of a file's text
    /// ([`with_decoding`](Self::with_decoding)).
    decoding: quarb::source::SourceDecoding,
}

/// The entries a mount over `root` exposes, in the order the
/// adapter interns them: the root first, then each directory
/// before its contents, siblings by name. Hidden entries and the
/// ones `.gitignore` / `.ignore` files cover are left out unless
/// `opts` says otherwise, whether or not the tree is a git
/// repository; symlinks are not followed. An estimator that prices
/// a directory before it opens walks this, so it counts the files the
/// mount will expose and no others.
pub fn walk(root: &Path, opts: FsOptions) -> ignore::Walk {
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(!opts.hidden)
        .git_ignore(opts.respect_ignore)
        .git_global(opts.respect_ignore)
        .git_exclude(opts.respect_ignore)
        .ignore(opts.respect_ignore)
        .parents(opts.respect_ignore)
        .require_git(false)
        .follow_links(false)
        .sort_by_file_name(|a, b| a.cmp(b));
    builder.build()
}

/// The entries a mount over `mount` lists beneath `at` (the mount's
/// root, or a directory inside it): [`walk`]'s, narrowed by the mount's
/// `?include=PATTERN` where it has one (spec: Mounts; the user's
/// ruling of 2026-11-28, "agreed, ?include= for 0.76"). The directory
/// then lists only the files the pattern names, and a directory left
/// with nothing is dropped from the list.
///
/// The pattern is anchored at the mount's root, `*.txt` the root's
/// files and `letters/*.txt` one directory's, in the dialect of the
/// ignore files: `*`, `?`, `**`, a class; a directory named lists what
/// is beneath it. It narrows what the walk lists and adds nothing
/// to it: a hidden file and one an ignore file covers stay out
/// unless `opts` lets them in. (The walker's own include globs
/// override the ignore files, so the pattern is applied here, after
/// the walk.)
///
/// An estimator that prices a directory before it opens walks this, so
/// it counts the files the mount will list and no others. An empty
/// pattern is refused.
pub fn listing(
    mount: &Path,
    at: &Path,
    opts: FsOptions,
    include: Option<&str>,
) -> std::io::Result<Listing> {
    let include = match include {
        None => None,
        Some(pattern) => {
            let refuse = |why: String| std::io::Error::new(std::io::ErrorKind::InvalidInput, why);
            Some((
                include_globs(mount, pattern).map_err(refuse)?,
                mount.to_path_buf(),
            ))
        }
    };
    Ok(Listing {
        walk: walk(at, opts),
        include,
        pending: Vec::new(),
        ready: std::collections::VecDeque::new(),
    })
}

/// The globs of `?include=PATTERN`, anchored at `mount`, or the
/// refusal's words, which open with the option as written: an empty
/// pattern, and one the ignore files' dialect does not take.
fn include_globs(mount: &Path, pattern: &str) -> Result<ignore::gitignore::Gitignore, String> {
    if pattern.is_empty() {
        return Err(format!(
            "include={pattern}: the option names the files a directory mount lists, as in \
             ?include=*.txt"
        ));
    }
    // anchored at the mount's root: in the ignore files' dialect a
    // pattern with no slash matches at any depth, and one that opens
    // with a slash at the root alone
    let anchored = match pattern.strip_prefix('/') {
        Some(_) => pattern.to_string(),
        None => format!("/{pattern}"),
    };
    let no_pattern = |e: ignore::Error| format!("include={pattern}: no pattern ({e})");
    let mut builder = ignore::gitignore::GitignoreBuilder::new(mount);
    builder.add_line(None, &anchored).map_err(no_pattern)?;
    builder.build().map_err(no_pattern)
}

/// What is the matter with the pattern of `?include=`, where it is no
/// pattern: asked by an opener before any directory is walked, the
/// mount string alone showing it ([`listing`] refuses the same in
/// the same words).
pub fn include_fault(pattern: &str) -> Option<String> {
    include_globs(Path::new("/"), pattern).err()
}

/// A mount's entries in the walk's order ([`listing`]).
pub struct Listing {
    walk: ignore::Walk,
    /// The include pattern and the mount's root it is anchored at.
    include: Option<(ignore::gitignore::Gitignore, PathBuf)>,
    /// The directories met and not yet listed, outermost first: each is
    /// listed when a file beneath it is, and dropped when the walk
    /// leaves it with none.
    pending: Vec<ignore::DirEntry>,
    /// The entries to hand out next: a file's directories before it.
    ready: std::collections::VecDeque<ignore::DirEntry>,
}

impl Iterator for Listing {
    type Item = Result<ignore::DirEntry, ignore::Error>;

    fn next(&mut self) -> Option<Self::Item> {
        let Some((globs, mount)) = &self.include else {
            return self.walk.next();
        };
        loop {
            if let Some(entry) = self.ready.pop_front() {
                return Some(Ok(entry));
            }
            let entry = match self.walk.next()? {
                Ok(entry) => entry,
                Err(e) => return Some(Err(e)),
            };
            let depth = entry.depth();
            // the walk has left every directory at this depth or below
            while self.pending.last().is_some_and(|d| d.depth() >= depth) {
                self.pending.pop();
            }
            // the directory walked from is listed whatever it holds
            if depth == 0 {
                return Some(Ok(entry));
            }
            if entry.file_type().is_some_and(|t| t.is_dir()) {
                self.pending.push(entry);
                continue;
            }
            let named = entry
                .path()
                .strip_prefix(mount)
                .is_ok_and(|rel| globs.matched_path_or_any_parents(rel, false).is_ignore());
            if named {
                self.ready.extend(self.pending.drain(..));
                self.ready.push_back(entry);
            }
        }
    }
}

impl FsAdapter {
    /// The mount's rule for the encoding of a file's text: its
    /// `?encoding=` option and the reporter of a format's own
    /// declaration. With none given a file is a text where it has a
    /// byte order mark or is UTF-8.
    pub fn with_decoding(mut self, decoding: quarb::source::SourceDecoding) -> Self {
        self.decoding = decoding;
        self
    }

    /// Build an adapter rooted at `root` with default options
    /// (ignore-aware, hidden entries skipped).
    pub fn new(root: impl AsRef<Path>) -> std::io::Result<Self> {
        Self::with_options(root, FsOptions::default())
    }

    /// Build an adapter rooted at `root` with explicit options.
    ///
    /// The path is canonicalized, so results are absolute and
    /// symlink-resolved.
    pub fn with_options(root: impl AsRef<Path>, opts: FsOptions) -> std::io::Result<Self> {
        Self::with_include(root, opts, None)
    }

    /// Build an adapter rooted at `root` that lists only the files
    /// `include` names ([`listing`]), every file where it is `None`.
    /// A pattern that names no file is refused: the mount would be
    /// an empty directory.
    pub fn with_include(
        root: impl AsRef<Path>,
        opts: FsOptions,
        include: Option<&str>,
    ) -> std::io::Result<Self> {
        let root_path = root.as_ref().canonicalize()?;

        let mut paths: Vec<PathBuf> = Vec::new();
        let mut children: Vec<Vec<NodeId>> = Vec::new();
        let mut parents: Vec<Option<NodeId>> = Vec::new();
        let mut index: HashMap<PathBuf, usize> = HashMap::new();

        for entry in listing(&root_path, &root_path, opts, include)? {
            let Ok(entry) = entry else { continue };
            let path = entry.path().to_path_buf();

            let id = *index.entry(path.clone()).or_insert_with(|| {
                let id = paths.len();
                paths.push(path.clone());
                children.push(Vec::new());
                parents.push(None);
                id
            });

            // The walk yields a directory before its contents, so a
            // node's parent is always interned first.
            if let Some(parent_path) = path.parent()
                && let Some(&pidx) = index.get(parent_path)
                && pidx != id
            {
                parents[id] = Some(NodeId(pidx as u64));
                children[pidx].push(NodeId(id as u64));
            }
        }

        if let Some(pattern) = include
            && paths.len() <= 1
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "include={pattern} names no file under {} (the pattern is anchored at the \
                     mount's root: '*.txt' the root's files, 'letters/*.txt' one directory's, \
                     '**/*.txt' every directory's)",
                    root.as_ref().display()
                ),
            ));
        }

        let index = index
            .into_iter()
            .map(|(p, i)| (p, NodeId(i as u64)))
            .collect();

        Ok(FsAdapter {
            paths,
            children,
            parents,
            index,
            root: NodeId(0),
            written: root.as_ref().to_path_buf(),
            decoding: Default::default(),
        })
    }

    /// The filesystem path a `NodeId` stands for.
    pub fn path(&self, node: NodeId) -> PathBuf {
        self.paths[node.0 as usize].clone()
    }

    /// The locator a node prints: its path under the mount's root,
    /// `/epic/iliad.txt`, the root itself `/`. It is the path the
    /// node's provenance answers, so the printed locator and the
    /// provenance address are one thing, and nothing of the machine's
    /// directories is in either (the user's ruling of 2026-12-05,
    /// AS110). Until 0.78 a node printed as its absolute path on the
    /// machine.
    pub fn locator(&self, node: NodeId) -> String {
        quarb::locator_path(self, node)
    }

    /// The path of a node as the mount's target wrote it: the root as
    /// it was given, the node's own path under it. A message names a
    /// file by this (`east-room/catalogue.md` for a mount of
    /// `east-room`), where [`path`](Self::path) is absolute and would
    /// print the machine's own directories.
    pub fn written_path(&self, node: NodeId) -> PathBuf {
        let path = &self.paths[node.0 as usize];
        match path.strip_prefix(&self.paths[self.root.0 as usize]) {
            Ok(rest) if rest.as_os_str().is_empty() => self.written.clone(),
            Ok(rest) => self.written.join(rest),
            Err(_) => path.clone(),
        }
    }

    /// If `path` is a symlink, the canonical path it points to.
    fn symlink_target(path: &Path) -> Option<PathBuf> {
        let md = std::fs::symlink_metadata(path).ok()?;
        if !md.file_type().is_symlink() {
            return None;
        }
        let target = std::fs::read_link(path).ok()?;
        let absolute = if target.is_absolute() {
            target
        } else {
            path.parent()?.join(target)
        };
        absolute.canonicalize().ok()
    }
}

/// Why a symbolic link has no content to read: it leads to nothing,
/// and this is what it points at, as the link holds it (the file it
/// names is not there, at the first step or at the end of a chain of
/// links); or the system refuses it another way, a loop, in the
/// system's words.
enum DeadLink {
    ToNothing(String),
    Refused(std::io::Error),
}

/// A symbolic link whose content cannot be read. `None` for a path
/// that is no link and for a link that leads somewhere (a
/// directory).
fn dead_link(path: &Path) -> Option<DeadLink> {
    let md = std::fs::symlink_metadata(path).ok()?;
    if !md.file_type().is_symlink() {
        return None;
    }
    match std::fs::metadata(path) {
        Ok(_) => None,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(DeadLink::ToNothing(
            std::fs::read_link(path).ok()?.display().to_string(),
        )),
        Err(e) => Some(DeadLink::Refused(e)),
    }
}

impl ArborAdapter for FsAdapter {
    /// The walked tree knows how many entries a step reaches;
    /// nothing is stat'ed again (the directory's catalog, before
    /// the walk, is where sizes are priced).
    fn estimate(&self, scope: &[&str], plan: &quarb::StepPlan<'_>) -> Option<quarb::Estimate> {
        quarb::adapter::arena_estimate(self, scope, plan, quarb::Latency::Memory, None)
    }

    /// This source defines no references to resolve.
    fn resolves_references(&self) -> bool {
        false
    }

    /// The directory is a tree other trees refer to by path: its
    /// own absolute path, a base over its files (`b.html` beside
    /// `a.html` resolves to the sibling file).
    fn tree_identities(&self) -> Vec<(String, NodeId)> {
        let root = self.root();
        let path = self.paths[root.0 as usize].to_string_lossy();
        let mut identity = quarb::canonical_identity(&path);
        if !identity.ends_with('/') {
            identity.push('/');
        }
        vec![(identity, root)]
    }

    fn root(&self) -> NodeId {
        self.root
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.children[node.0 as usize].clone()
    }

    /// A directory's entries are a set under their file names (spec:
    /// Digests, "The chain and the nesting"): the file system gives
    /// them no order, and the order a listing came in is no part of
    /// the data. A node that has children here is a directory.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        (!self.children[node.0 as usize].is_empty())
            .then_some(quarb::adapter::ChildrenStand::Members)
    }

    /// A symlink to a directory of the tree lends that directory's
    /// children to an explicit child step, as the file system
    /// does: `/latest/a.md` is the node `/drafts/a.md` when
    /// `latest -> drafts`. A broken link, a link to a file, and a
    /// link whose target lies outside the tree host nothing new.
    fn child_host(&self, node: NodeId) -> NodeId {
        let i = node.0 as usize;
        // Only a childless node can be a link; this keeps the
        // lookup off every ordinary directory.
        if !self.children[i].is_empty() {
            return node;
        }
        match Self::symlink_target(&self.paths[i]).and_then(|t| self.index.get(&t)) {
            Some(&target) => target,
            None => node,
        }
    }

    fn name(&self, node: NodeId) -> Option<String> {
        if node == self.root {
            return None;
        }
        self.paths[node.0 as usize]
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.parents[node.0 as usize]
    }

    /// Traits of a filesystem node: a structural trait (`dir`,
    /// `file`, or `symlink`), for files a class derived from the
    /// extension (`code`, `text`, `image`, …) with the language for
    /// source the code level lowers, the extension itself lowercased
    /// (`json`, `csv`, `tgz`; a `.tar.gz` carries `gz` and `tar`) so
    /// the file says what it is as the leaf of the file system and
    /// as the root of a grafted document alike (spec: adapter
    /// traits), and `hidden` for an entry whose name starts with a
    /// dot.
    fn traits(&self, node: NodeId) -> Vec<String> {
        let path = &self.paths[node.0 as usize];
        // The kind first (spec: Traits): the file type; a fifo, a
        // socket or a device is `special`, an entry whose metadata
        // cannot be read `entry`.
        let mut out = Vec::new();
        let mut is_file = false;
        if let Ok(md) = std::fs::symlink_metadata(path) {
            let ft = md.file_type();
            if ft.is_symlink() {
                out.push("symlink".into());
            } else if ft.is_dir() {
                out.push("dir".into());
            } else if ft.is_file() {
                out.push("file".into());
                is_file = true;
            } else {
                out.push("special".into());
            }
        } else {
            out.push("entry".into());
        }
        // (the class, the language, the extension: one table with
        // an archive's members, which bear what a file bears. A
        // directory's name gives it nothing, the class and the ending
        // being a file's: a directory named by a host,
        // `www.example.org`, bore `text`, `.org` being Org's ending,
        // and `//*<text>` gathered it among the text files.)
        if out.first().map(String::as_str) != Some("dir") {
            quarb::adapter::file_name_traits(path, is_file, &mut out);
        }
        // A dot-name is hidden, as `ls` has it. The mount root is
        // the tree's own name and never is.
        if node != self.root
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('.'))
        {
            out.push("hidden".into());
        }
        out
    }

    /// The default projection of a file is its content: a text
    /// where the file is one under the mount's rule, and its bytes
    /// where it is not (spec: Bytes; until 0.76.0 such a file
    /// answered nothing). A directory has none.
    ///
    /// The rule is the source boundary's, the one that decodes "every
    /// byte sequence an adapter receives as text, whatever its
    /// container" (Readings, Source Encoding): the mount's
    /// `?encoding=`, a byte order mark, the format's own declaration,
    /// UTF-8. A file that none of them makes a text may be binary as
    /// well as mis-encoded, and stays its bytes. (A directory asked
    /// UTF-8 alone: a UTF-16 file with its mark was `[bin 10_B]`
    /// where the same file in an archive or mounted alone read
    /// `Sing`, and `?encoding=windows-1252` changed nothing. The
    /// review of 2026-12-17, adapters B2.)
    fn default_value(&self, node: NodeId) -> Option<Value> {
        let path = &self.paths[node.0 as usize];
        if !path.is_file() {
            // A symbolic link whose content cannot be read has the
            // value null, and READING says so, as it does of a file
            // that is there and cannot be read: a link that leads to
            // nothing in words of its own, as the composing layer has
            // them where a path enters it, and a link that the system
            // refuses another way, a loop, in the system's words
            // (lang's readings of the ruling of READING, 2026-12-23:
            // "where a path enters it and where its value is asked";
            // "whatever the system refuses when a file's content is
            // read for its value is the reason"). Each read null with
            // no word, and a walk that read its siblings' texts
            // passed it over.
            let said = match dead_link(path) {
                Some(DeadLink::ToNothing(points_at)) => Some(format!(
                    "is a symbolic link to nothing (it points at '{points_at}'); its value is \
                     null"
                )),
                Some(DeadLink::Refused(e)) => {
                    Some(format!("could not be read: {e}; its value is null"))
                }
                None => None,
            };
            if let Some(said) = said {
                quarb::warn_once_from_source(
                    quarb::diagnostic::READING,
                    &quarb::name_path(self, node),
                    &format!("'{}' ", self.written_path(node).display()),
                    &said,
                );
            }
            return None;
        }
        // A file that is there and whose content cannot be read, for
        // want of a permission, has the value null, and READING, the
        // warning, names it with the reason (the user's ruling of
        // 2026-12-21, lang's L28). It answered null with nothing
        // said. Once a file: the message opens with the file's name
        // as the composing layer's does of a file it could not open
        // under its notation, so a run that asks the value and enters
        // the file is told one of the two. (A symbolic link to nothing
        // is no file, and is told above.)
        let octets = match std::fs::read(path) {
            Ok(octets) => octets,
            Err(e) => {
                quarb::warn_once_from_source(
                    quarb::diagnostic::READING,
                    &quarb::name_path(self, node),
                    &format!("'{}' ", self.written_path(node).display()),
                    &format!("could not be read: {e}; its value is null"),
                );
                return None;
            }
        };
        let name = path.file_name().map(|n| n.to_string_lossy());
        Some(
            match self
                .decoding
                .decode(name.as_deref().unwrap_or_default(), &octets)
            {
                Ok(read) => Value::Str(read.text),
                Err(_) => Value::bin(octets),
            },
        )
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones
    /// a node answers).
    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &[
            "size",
            "is-dir",
            "is-file",
            "modified",
            "extension",
            "mode",
            "permissions",
            "fspath",
            "encoding",
        ]
    }

    /// Filesystem metadata (`:::key`): `size`, `modified`,
    /// `extension`, `is-dir`, `is-file`, (on Unix) `mode` and
    /// `permissions`, and `fspath`.
    ///
    /// `:::fspath` is the node's path on the disk as the mount's
    /// target wrote it (the user's rulings of 2026-12-07, AS112 and
    /// AS126): `east-room/catalogue.md` for a mount of `east-room`,
    /// `./src/main.rs` for a mount of `.`, absolute only where the
    /// target was written absolute. A directory answers its own.
    /// Since 0.78 a node prints, and its provenance answers, its path
    /// under the mount alone, and this is the one key that says where
    /// the file is. (The key was `:::file` for a day: a directory is
    /// no file in the engine's own words, `:::is-file`, `<file>`.)
    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        let path = &self.paths[node.0 as usize];
        if key == "fspath" {
            return Some(Value::Str(self.written_path(node).display().to_string()));
        }
        // A file that is there and whose content cannot be read, for
        // want of a permission: the open that its value's read begins
        // with is refused. Such a node has no digest
        // ([`quarb::adapter::CONTENT_UNREAD`]). A symbolic link that
        // leads to nothing, or round to itself, is no file and has no
        // content to read.
        if key == quarb::adapter::CONTENT_UNREAD {
            return (path.is_file() && std::fs::File::open(path).is_err())
                .then_some(Value::Bool(true));
        }
        // The decoding record of a file that is a text under the
        // mount's rule: the encoding that was decided and the count
        // of what was replaced, as a member of an archive answers
        // them (a member reads as a file does, and a file as a
        // member). The file answered null to both unless it was
        // grafted, and a malformed sequence in it was replaced and
        // counted nowhere (lang's finding on the pin dev-45ea5529).
        // The fact reads the file, as a member's does. A file that is
        // no text under the rule answers neither, and one that cannot
        // be read is told of where its value is asked.
        if matches!(key, "encoding" | "replaced") {
            if !path.is_file() {
                return None;
            }
            let octets = std::fs::read(path).ok()?;
            let name = path.file_name().map(|n| n.to_string_lossy());
            let read = self
                .decoding
                .decode(name.as_deref().unwrap_or_default(), &octets)
                .ok()?;
            return Some(match key {
                "encoding" => Value::Str(read.encoding),
                _ => Value::Int(read.replaced as i64),
            });
        }
        let md = std::fs::metadata(path).ok()?;
        match key {
            "size" => Some(Value::bytes(md.len() as i64)),
            "is-dir" => Some(Value::Bool(md.is_dir())),
            "is-file" => Some(Value::Bool(md.is_file())),
            "modified" => md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                // a file's time is an epoch, a point of the timeline
                .map(|d| Value::Instant {
                    secs: d.as_secs() as i64,
                    nanos: d.subsec_nanos(),
                    offset_min: Some(0),
                    calendar: Default::default(),
                }),
            "extension" => path
                .extension()
                .map(|e| Value::Str(e.to_string_lossy().into_owned())),
            #[cfg(unix)]
            "mode" => {
                use std::os::unix::fs::MetadataExt;
                Some(Value::Int(md.mode() as i64))
            }
            #[cfg(unix)]
            "permissions" => {
                use std::os::unix::fs::PermissionsExt;
                Some(Value::Str(format!(
                    "{:o}",
                    md.permissions().mode() & 0o7777
                )))
            }
            _ => None,
        }
    }

    /// Data provenance: the entry's canonical absolute path as the
    /// source, its mtime as the instant (the same derivation as
    /// `:::modified`, so the two always agree). No dpid — the
    /// filesystem assigns none.
    /// Ruling #29: a file cannot grow properties — the surface is
    /// closed — so the filesystem annotations answer at `::` too:
    /// `::size`, `::modified`, `::extension` read as `:::size`,
    /// `:::modified`, `:::extension` (and `:::is-dir`,
    /// `:::is-file`, `:::mode`, `:::permissions`). Data would win
    /// if a file had such a property; none does.
    fn aliased_metadata(&self, _node: NodeId) -> &'static [&'static str] {
        &[
            "size",
            "modified",
            "extension",
            "is-dir",
            "is-file",
            "mode",
            "permissions",
        ]
    }

    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        let path = &self.paths[node.0 as usize];
        // The file's mtime is the SOURCE's modification time, for
        // the file's own node as for every node a graft reads inside
        // it (the user's rulings of 2026-12-08, AS160 and AS161):
        // it is the disk's word, which varies with the machine, and
        // a reproducible run holds it back. Until 0.78 the file's
        // node answered it as its own timestamp, the rung a commit's
        // date and a record's `@ts` stand on, and a graft re-labelled
        // it. An epoch, so `Z` (ruling 2026-11-10), as `:::modified`
        // spells it.
        //
        // The file answers no source and no path of its own (the
        // user's ruling of 2026-12-05, D19 and D20): the source is
        // the name of the mount the directory stands under, none at the
        // apex, and the file is a part of the path, which the layer
        // above fills, `/epic/iliad.txt`. Until 0.78 the file was its
        // own source, by its path on this machine as the walk met it,
        // and the root of itself.
        //
        // The root of a document of its own it still is, and says so
        // apart from the path (`Provenance::document`): a reference
        // written in a file is relative to that file, whatever directory
        // of the mount it lies in.
        let instant = std::fs::metadata(path)
            .ok()
            .and_then(|md| md.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| (d.as_secs() as i64, d.subsec_nanos(), Some(0)));
        quarb::Provenance {
            instant_from: instant.map(|_| quarb::InstantFrom::Source),
            instant,
            document: true,
            ..quarb::Provenance::default()
        }
    }

    /// A symlink node has one outgoing crosslink, labelled `target`,
    /// to the node it points at (when that node is within the tree).
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        let path = &self.paths[node.0 as usize];
        match Self::symlink_target(path).and_then(|t| self.index.get(&t)) {
            Some(&target) => vec![("target".to_string(), target)],
            None => Vec::new(),
        }
    }

    /// Incoming crosslinks: the symlinks in the tree that point at
    /// `node`. Requires scanning every node.
    fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        let target = &self.paths[node.0 as usize];
        self.paths
            .iter()
            .enumerate()
            .filter(|(_, p)| Self::symlink_target(p).as_ref() == Some(target))
            .map(|(i, _)| ("target".to_string(), NodeId(i as u64)))
            .collect()
    }
}
