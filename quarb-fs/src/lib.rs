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
use quarb::{AstAdapter, NodeId, Value};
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
            let refuse = |why: String| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("include={pattern}: {why}"),
                )
            };
            if pattern.is_empty() {
                return Err(refuse(
                    "the option names the files a directory mount lists, as in ?include=*.txt"
                        .to_string(),
                ));
            }
            // anchored at the mount's root: in the ignore files'
            // dialect a pattern with no slash matches at any depth,
            // and one that opens with a slash at the root alone
            let anchored = match pattern.strip_prefix('/') {
                Some(_) => pattern.to_string(),
                None => format!("/{pattern}"),
            };
            let mut builder = ignore::gitignore::GitignoreBuilder::new(mount);
            builder
                .add_line(None, &anchored)
                .map_err(|e| refuse(format!("no pattern ({e})")))?;
            let globs = builder
                .build()
                .map_err(|e| refuse(format!("no pattern ({e})")))?;
            Some((globs, mount.to_path_buf()))
        }
    };
    Ok(Listing {
        walk: walk(at, opts),
        include,
        pending: Vec::new(),
        ready: std::collections::VecDeque::new(),
    })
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

/// Map a lowercased file extension to a file-class trait.
fn file_class(ext: &str) -> Option<&'static str> {
    let class = match ext {
        "rs" | "py" | "c" | "cpp" | "cc" | "h" | "hpp" | "js" | "mjs" | "cjs" | "jsx" | "ts"
        | "go" | "java" | "rb" | "php" | "sh" | "swift" | "kt" | "lua" | "pl" | "scala" | "clj"
        | "ex" | "hs" => "code",
        "txt" | "md" | "rst" | "adoc" | "org" | "tex" => "text",
        "pdf" | "doc" | "docx" | "odt" | "rtf" | "ps" | "epub" => "document",
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "bmp" | "tiff" | "ico" => "image",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => "audio",
        "mp4" | "mkv" | "webm" | "mov" | "avi" => "video",
        "zip" | "tar" | "gz" | "bz2" | "xz" | "7z" | "rar" | "zst" | "tgz" | "tbz2" | "txz"
        | "tzst" => "archive",
        "json" | "yaml" | "yml" | "toml" | "xml" | "csv" | "ini" => "data",
        _ => return None,
    };
    Some(class)
}

/// The language trait for source files the code level lowers —
/// named exactly as the code level's `:::lang` answers, so
/// `//*<javascript>` covers the whole extension family where
/// `*.js` names one spelling. Grows with the grammar set.
fn source_language(ext: &str) -> Option<&'static str> {
    match ext {
        "rs" => Some("rust"),
        "py" => Some("python"),
        "js" | "mjs" | "cjs" | "jsx" => Some("javascript"),
        "c" | "h" => Some("c"),
        _ => None,
    }
}

impl AstAdapter for FsAdapter {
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
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            let ext = ext.to_ascii_lowercase();
            if let Some(class) = file_class(&ext) {
                out.push(class.into());
            }
            if let Some(lang) = source_language(&ext) {
                out.push(lang.into());
            }
            if is_file {
                out.push(ext.clone());
                // The compound archive suffix: `.tar.gz`, `.tar.xz`
                // and kin carry the inner `tar` too.
                let inner = path
                    .file_stem()
                    .map(std::path::Path::new)
                    .and_then(|s| s.extension())
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase);
                if inner.as_deref() == Some("tar") && ext != "tar" {
                    out.push("tar".into());
                }
            }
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
    /// where the file is UTF-8, and its bytes where it is not (spec:
    /// Bytes; until 0.76.0 such a file answered nothing). A
    /// directory has none.
    fn default_value(&self, node: NodeId) -> Option<Value> {
        let path = &self.paths[node.0 as usize];
        if !path.is_file() {
            return None;
        }
        let octets = std::fs::read(path).ok()?;
        Some(match String::from_utf8(octets) {
            Ok(text) => Value::Str(text),
            Err(no_text) => Value::bin(no_text.into_bytes()),
        })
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
