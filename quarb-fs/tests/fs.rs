//! End-to-end tests: queries run through the engine against a real
//! temporary directory tree.

use quarb_fs::{FsAdapter, FsOptions};
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

/// Build this tree in a fresh temp dir:
/// ```text
/// root ├ src ├ main.rs
///      │     └ lib.rs
///      ├ docs └ guide.txt
///      └ README.md
/// ```
fn sample_tree() -> TempDir {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    fs::create_dir(p.join("src")).unwrap();
    fs::create_dir(p.join("docs")).unwrap();
    fs::write(p.join("src/main.rs"), "").unwrap();
    fs::write(p.join("src/lib.rs"), "").unwrap();
    fs::write(p.join("docs/guide.txt"), "").unwrap();
    fs::write(p.join("README.md"), "").unwrap();
    dir
}

/// Run a query with explicit options and return the results as
/// filenames relative to root, sorted for stable comparison.
fn names_with(query: &str, dir: &TempDir, opts: FsOptions) -> Vec<String> {
    let adapter = FsAdapter::with_options(dir.path(), opts).unwrap();
    let root = dir.path().canonicalize().unwrap();
    let nodes = match quarb::run(query, &adapter).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns,
        quarb::QueryResult::Values(_) => panic!("expected nodes"),
    };
    let mut got: Vec<String> = nodes
        .into_iter()
        .map(|n| {
            adapter
                .path(n)
                .strip_prefix(&root)
                .unwrap_or(&PathBuf::from(""))
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    got.sort();
    got
}

/// Run a projection query and return the scalar values as strings.
fn values(query: &str, dir: &TempDir) -> Vec<String> {
    let adapter = FsAdapter::new(dir.path()).unwrap();
    match quarb::run(query, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    }
}

/// Run a query with default options (ignore-aware, hidden skipped).
fn names(query: &str, dir: &TempDir) -> Vec<String> {
    names_with(query, dir, FsOptions::default())
}

/// A tree exercising ignore rules:
/// ```text
/// root ├ .gitignore   (ignores target/ and *.tmp)
///      ├ .hidden
///      ├ scratch.tmp
///      ├ src    └ main.rs
///      └ target └ junk.rs
/// ```
fn tree_with_ignore() -> TempDir {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    fs::write(p.join(".gitignore"), "target/\n*.tmp\n").unwrap();
    fs::write(p.join(".hidden"), "").unwrap();
    fs::write(p.join("scratch.tmp"), "").unwrap();
    fs::create_dir(p.join("src")).unwrap();
    fs::write(p.join("src/main.rs"), "").unwrap();
    fs::create_dir(p.join("target")).unwrap();
    fs::write(p.join("target/junk.rs"), "").unwrap();
    dir
}

#[test]
fn descendant_glob_finds_all_rust_files() {
    let dir = sample_tree();
    assert_eq!(names("//*.rs", &dir), vec!["src/lib.rs", "src/main.rs"]);
}

#[test]
fn child_path_navigates_to_one_file() {
    let dir = sample_tree();
    assert_eq!(names("/src/main.rs", &dir), vec!["src/main.rs"]);
}

#[test]
fn child_wildcard_lists_top_level() {
    let dir = sample_tree();
    assert_eq!(names("/*", &dir), vec!["README.md", "docs", "src"]);
}

#[test]
fn descendant_by_name() {
    let dir = sample_tree();
    assert_eq!(names("//guide.txt", &dir), vec!["docs/guide.txt"]);
}

#[test]
fn no_match_is_empty() {
    let dir = sample_tree();
    assert!(names("/nonexistent", &dir).is_empty());
}

#[test]
fn an_unknown_command_is_refused_by_name() {
    let dir = sample_tree();
    let adapter = FsAdapter::new(dir.path()).unwrap();
    // a word that names no command is a parse error that says so
    let err = quarb::run("//file @| bogus", &adapter).unwrap_err();
    assert_eq!(err.kind(), quarb::error::Kind::Parse);
    assert!(
        err.to_string().contains("'bogus' is not a command"),
        "{err}"
    );
}

#[test]
#[cfg(unix)]
fn symlink_crosslinks() {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    fs::write(p.join("real.txt"), "content").unwrap();
    std::os::unix::fs::symlink("real.txt", p.join("link.txt")).unwrap();

    // -> follows the symlink to its target
    assert_eq!(names("//link.txt->target", &dir), vec!["real.txt"]);
    // ->* matches any crosslink label
    assert_eq!(names("//link.txt->*", &dir), vec!["real.txt"]);
    // follow the link, then project the target's content
    assert_eq!(values("//link.txt->target::", &dir), vec!["content"]);
    // <- finds the symlink pointing at real.txt
    assert_eq!(names("//real.txt<-target", &dir), vec!["link.txt"]);
    // the symlink node carries the <symlink> trait
    assert_eq!(names("//*<symlink>", &dir), vec!["link.txt"]);
    // a link axis works as a structural predicate: "has any
    // outgoing crosslink" selects the symlink node
    assert_eq!(names("//*[->*]", &dir), vec!["link.txt"]);
}

/// A file carries its extension as a trait beside its class,
/// lowercased; a compound archive suffix carries the inner `tar`
/// too; a directory carries none (spec: adapter traits).
#[test]
fn a_file_carries_its_extension_as_a_trait() {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    fs::create_dir(p.join("data.d")).unwrap();
    fs::write(p.join("data.d/rows.CSV"), "a,b").unwrap();
    fs::write(p.join("data.d/cfg.json"), "{}").unwrap();
    fs::write(p.join("site.tar.gz"), "").unwrap();
    fs::write(p.join("site.tgz"), "").unwrap();
    fs::write(p.join("README"), "hello").unwrap();
    assert_eq!(names("//*<csv>", &dir), vec!["data.d/rows.CSV"]);
    assert_eq!(names("//*<json><data>", &dir), vec!["data.d/cfg.json"]);
    assert_eq!(
        values("/data.d/rows.CSV:traits", &dir),
        vec!["file, data, csv"]
    );
    assert_eq!(
        values("/site.tar.gz:traits", &dir),
        vec!["file, archive, gz, tar"]
    );
    assert_eq!(values("/site.tgz:traits", &dir), vec!["file, archive, tgz"]);
    assert_eq!(names("//*<tar>", &dir), vec!["site.tar.gz"]);
    assert_eq!(values("/README:traits", &dir), vec!["file"]);
    assert_eq!(values("/data.d:traits", &dir), vec!["dir"]);
}

#[test]
fn pipelines_and_union() {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    fs::create_dir(p.join("src")).unwrap();
    fs::write(p.join("src/a.rs"), "aa").unwrap(); // 2 bytes
    fs::write(p.join("src/b.rs"), "bbbb").unwrap(); // 4 bytes
    fs::write(p.join("notes.md"), "hi").unwrap();

    // count of code files (aggregation via @|)
    assert_eq!(values("//*<code> @| count", &dir), vec!["2"]);
    // total size of code files
    assert_eq!(values("//*<code>:::size @| sum", &dir), vec!["6_B"]);
    // sorted joined names
    assert_eq!(
        values("//*<code>:name @| sort @| join(\", \")", &dir),
        vec!["a.rs, b.rs"]
    );
    // union of code and text files, counted
    assert_eq!(values("//*<code> || //*<text> @| count", &dir), vec!["3"]);
}

#[test]
fn predicates() {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    fs::create_dir(p.join("src")).unwrap();
    fs::write(p.join("src/big.rs"), "x".repeat(2000)).unwrap();
    fs::write(p.join("src/small.rs"), "x").unwrap();
    fs::write(p.join("README.md"), "hello").unwrap();

    // size comparison
    assert_eq!(names("//*[:::size > 1000_B]", &dir), vec!["src/big.rs"]);
    // extension equality (bare-name literal)
    assert_eq!(
        names("//*[:::extension = \"rs\"]", &dir),
        vec!["src/big.rs", "src/small.rs"]
    );
    // regex match on the name
    assert_eq!(
        names("//*[:name == (/^small/)]", &dir),
        vec!["src/small.rs"]
    );
    // structural condition: dirs that contain a big.rs
    assert_eq!(names("/*[/big.rs]", &dir), vec!["src"]);
    // boolean combination
    assert_eq!(
        names("//*[:::is-file && :::size < 10_B]", &dir),
        vec!["README.md", "src/small.rs"]
    );
}

#[test]
fn trait_filters() {
    let dir = sample_tree(); // src/{main.rs,lib.rs}, docs/guide.txt, README.md
    // <code> matches .rs; <dir> matches directories
    assert_eq!(names("//*<code>", &dir), vec!["src/lib.rs", "src/main.rs"]);
    assert_eq!(names("/*<dir>", &dir), vec!["docs", "src"]);
    // <text> matches .md and .txt (OR via alternation too)
    assert_eq!(
        names("//*<text>", &dir),
        vec!["README.md", "docs/guide.txt"]
    );
    assert_eq!(
        names("//*<code || text>", &dir),
        vec!["README.md", "docs/guide.txt", "src/lib.rs", "src/main.rs"]
    );
    // <file> AND <code> — both required
    assert_eq!(
        names("//*<file><code>", &dir),
        vec!["src/lib.rs", "src/main.rs"]
    );
}

#[test]
fn projections_return_scalars() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("hello.txt"), "hi there").unwrap();
    assert_eq!(values("//hello.txt:name", &dir), vec!["hello.txt"]);
    assert_eq!(values("//hello.txt:is-leaf", &dir), vec!["true"]);
    assert_eq!(values("//hello.txt:::size", &dir), vec!["8_B"]);
    assert_eq!(values("//hello.txt:::extension", &dir), vec!["txt"]);
    assert_eq!(values("//hello.txt:::is-file", &dir), vec!["true"]);
    // bare :: is the default projection — file content
    assert_eq!(values("//hello.txt::", &dir), vec!["hi there"]);
}

#[test]
fn respects_gitignore_and_hidden_by_default() {
    let dir = tree_with_ignore();
    // target/ is gitignored and dotfiles are hidden, so only the
    // real source file remains.
    assert_eq!(names("//*.rs", &dir), vec!["src/main.rs"]);
    assert_eq!(names("/*", &dir), vec!["src"]);
}

#[test]
fn flags_can_include_ignored_and_hidden() {
    let dir = tree_with_ignore();
    let all = FsOptions {
        hidden: true,
        respect_ignore: false,
    };
    assert_eq!(
        names_with("//*.rs", &dir, all),
        vec!["src/main.rs", "target/junk.rs"]
    );
}

#[test]
fn provenance_is_path_and_mtime() {
    let dir = sample_tree();
    // No source of its own: the source is the name of the mount the
    // directory stands under, none here (null displays empty), and the
    // file is a part of the path (the user's ruling of 2026-12-05;
    // until 0.78 the file was its own source, by its absolute path).
    assert_eq!(values("//guide.txt:source", &dir), vec![""]);
    assert_eq!(values("//guide.txt:path", &dir), vec!["/docs/guide.txt"]);
    // :instant is the mtime — always in agreement with the
    // adapter-metadata spelling.
    assert_eq!(
        values("//guide.txt:instant", &dir),
        values("//guide.txt:::modified", &dir)
    );
    // No dpid: the filesystem assigns none (null displays empty).
    assert_eq!(values("//guide.txt:dpid", &dir), vec![""]);
    // The composite carries the locator and the instant; the kaiv
    // spelling prints the instant to the whole second, with its
    // offset: an mtime is an epoch, so `Z` (ruling 2026-11-10). A
    // digest stands in it only where the run asks for one (the
    // user's rulings of 2026-12-23 on the provenance string), and
    // the one the node answers is 64 characters with no word before
    // them.
    let composite = values("//guide.txt:provenance", &dir);
    let instant = values("//guide.txt:instant", &dir)[0].clone();
    assert!(instant.ends_with('Z'), "{instant}");
    let digest = values("//guide.txt:ancestry-digest", &dir)[0].clone();
    assert!(digest.len() == 64, "{digest}");
    let expected = format!(
        "?/docs/guide.txt@{}Z",
        instant.split('.').next().unwrap().trim_end_matches('Z')
    );
    assert_eq!(composite, vec![expected]);
}

#[test]
fn dot_names_carry_the_hidden_trait() {
    let dir = tree_with_ignore();
    let shown = FsOptions {
        hidden: true,
        respect_ignore: true,
    };
    assert_eq!(
        names_with("//*<hidden>", &dir, shown),
        vec![".gitignore", ".hidden"]
    );
    assert_eq!(names_with("/*<!hidden>", &dir, shown), vec!["src"]);
    // Without the flag the walk never meets them.
    assert!(names("//*<hidden>", &dir).is_empty());
}

#[test]
#[cfg(unix)]
fn a_directory_link_is_transparent_to_a_child_step() {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    fs::create_dir(p.join("drafts")).unwrap();
    fs::write(p.join("drafts/a.md"), "alpha").unwrap();
    fs::write(p.join("drafts/b.md"), "beta").unwrap();
    std::os::unix::fs::symlink("drafts", p.join("latest")).unwrap();
    std::os::unix::fs::symlink("nowhere", p.join("broken")).unwrap();
    // Two links in opposite directions: a cycle on disk.
    fs::create_dir(p.join("x")).unwrap();
    fs::create_dir(p.join("y")).unwrap();
    std::os::unix::fs::symlink("../y", p.join("x/to-y")).unwrap();
    std::os::unix::fs::symlink("../x", p.join("y/to-x")).unwrap();

    // The explicit step reads the target's children: the same
    // nodes, under their own path.
    assert_eq!(names("/latest/*", &dir), vec!["drafts/a.md", "drafts/b.md"]);
    assert_eq!(names("/latest/a.md", &dir), vec!["drafts/a.md"]);
    assert_eq!(values("/latest/a.md::", &dir), vec!["alpha"]);
    assert_eq!(names("/latest/a.md\\", &dir), vec!["drafts"]);
    // The crosslink says the same thing.
    assert_eq!(names("/latest->*/*", &dir), names("/latest/*", &dir));
    // The descendant walk does not go through a link: each file
    // once, and the cycle is no trap.
    assert_eq!(names("//*.md", &dir), vec!["drafts/a.md", "drafts/b.md"]);
    assert_eq!(names("/latest//*.md", &dir), Vec::<String>::new());
    assert_eq!(names("/x/to-y/to-x/to-y", &dir), vec!["x/to-y"]);
    // A broken link stays a leaf.
    assert_eq!(names("/broken/*", &dir), Vec::<String>::new());
}

/// A count after a lead `//` step ends over a link to an ancestor,
/// and counts what the walk finds. (The streamed forms asked a
/// link's host at every node of their descendant walk, against the
/// trait's own word, "a cycle of links cannot trap it": `//*/x.txt
/// @| count` went round without end, a named lead step too. The
/// review of 2026-12-17, graph B6.)
#[test]
#[cfg(unix)]
fn a_streamed_count_ends_over_a_link_to_an_ancestor() {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    fs::create_dir(p.join("a")).unwrap();
    fs::write(p.join("a/x.txt"), "x").unwrap();
    std::os::unix::fs::symlink("..", p.join("a/up")).unwrap();
    // the walk, and the count that streams
    assert_eq!(values("//*/x.txt | 1 @| count", &dir), vec!["1"]);
    assert_eq!(values("//*/x.txt @| count", &dir), vec!["1"]);
    assert_eq!(values("//a/x.txt @| count", &dir), vec!["1"]);
    assert_eq!(values("//* @| count", &dir), vec!["3"]);
    // a descendant step does not go through a link, streamed or
    // walked: what stands under the link's target is not under it
    assert_eq!(names("/a/up//x.txt", &dir), Vec::<String>::new());
    assert_eq!(values("/a/up//x.txt @| count", &dir), vec!["0"]);
    // a child step does
    assert_eq!(values("/a/up/a/x.txt @| count", &dir), vec!["1"]);
}

/// A shelf for the include pattern:
/// ```text
/// root ├ .gitignore   (ignores draft.txt)
///      ├ .hidden.txt
///      ├ README.md
///      ├ draft.txt
///      ├ karenina.txt
///      ├ war.txt
///      ├ empty
///      ├ letters ├ kitty.txt
///      │         └ notes.md
///      └ scripts └ run.sh
/// ```
fn shelf() -> TempDir {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    fs::write(p.join(".gitignore"), "draft.txt\n").unwrap();
    fs::write(p.join(".hidden.txt"), "").unwrap();
    fs::write(p.join("README.md"), "").unwrap();
    fs::write(p.join("draft.txt"), "").unwrap();
    fs::write(p.join("karenina.txt"), "").unwrap();
    fs::write(p.join("war.txt"), "").unwrap();
    fs::create_dir(p.join("empty")).unwrap();
    fs::create_dir(p.join("letters")).unwrap();
    fs::write(p.join("letters/kitty.txt"), "").unwrap();
    fs::write(p.join("letters/notes.md"), "").unwrap();
    fs::create_dir(p.join("scripts")).unwrap();
    fs::write(p.join("scripts/run.sh"), "").unwrap();
    dir
}

/// Everything a mount of `dir` lists under `include`, relative to
/// the root and sorted.
fn listed(dir: &TempDir, opts: FsOptions, include: &str) -> Vec<String> {
    let adapter = FsAdapter::with_include(dir.path(), opts, Some(include)).unwrap();
    let root = dir.path().canonicalize().unwrap();
    let nodes = match quarb::run("//*", &adapter).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns,
        quarb::QueryResult::Values(_) => panic!("expected nodes"),
    };
    let mut got: Vec<String> = nodes
        .into_iter()
        .map(|n| {
            adapter
                .path(n)
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    got.sort();
    got
}

#[test]
fn an_include_pattern_names_the_files_listed() {
    let dir = shelf();
    let plain = FsOptions::default();
    // anchored at the mount's root: the root's files alone
    assert_eq!(listed(&dir, plain, "*.txt"), ["karenina.txt", "war.txt"]);
    // one directory's files, the directory listed with them
    assert_eq!(
        listed(&dir, plain, "letters/*.txt"),
        ["letters", "letters/kitty.txt"]
    );
    // every directory's
    assert_eq!(
        listed(&dir, plain, "**/*.txt"),
        ["karenina.txt", "letters", "letters/kitty.txt", "war.txt"]
    );
    // a directory named lists what is beneath it
    assert_eq!(
        listed(&dir, plain, "letters"),
        ["letters", "letters/kitty.txt", "letters/notes.md"]
    );
    // the one-character wildcard and a class
    assert_eq!(listed(&dir, plain, "?ar.txt"), ["war.txt"]);
    assert_eq!(listed(&dir, plain, "[a-m]*.txt"), ["karenina.txt"]);
    // a leading slash is the anchor written out
    assert_eq!(listed(&dir, plain, "/*.txt"), ["karenina.txt", "war.txt"]);
    // a directory left with nothing is dropped from the list, `empty`
    // and `scripts` under every pattern above; without a pattern
    // both are listed
    let all = names("/*", &dir);
    assert!(all.contains(&"empty".to_string()) && all.contains(&"scripts".to_string()));
}

#[test]
fn an_include_pattern_adds_nothing_to_the_walk() {
    let dir = shelf();
    // a hidden file and one an ignore file covers stay out though
    // the pattern names them
    assert_eq!(
        listed(&dir, FsOptions::default(), "*.txt"),
        ["karenina.txt", "war.txt"]
    );
    // and come in where the walk lets them in
    let all = FsOptions {
        hidden: true,
        respect_ignore: false,
    };
    assert_eq!(
        listed(&dir, all, "*.txt"),
        [".hidden.txt", "draft.txt", "karenina.txt", "war.txt"]
    );
}

#[test]
fn an_include_pattern_that_names_no_file_is_refused() {
    let dir = shelf();
    let refused = |include: &str| {
        FsAdapter::with_include(dir.path(), FsOptions::default(), Some(include))
            .err()
            .unwrap_or_else(|| panic!("include={include} opened"))
            .to_string()
    };
    let e = refused("*.pdf");
    assert!(e.starts_with("include=*.pdf names no file under "), "{e}");
    // a directory alone is no file
    let e = refused("empty");
    assert!(e.starts_with("include=empty names no file under "), "{e}");
    // an empty pattern; a class left open is read as its own
    // characters, as the ignore files read it, and names no file
    let e = refused("");
    assert!(e.starts_with("include=: the option names the files"), "{e}");
    let e = refused("[a-");
    assert!(e.starts_with("include=[a- names no file under "), "{e}");
    // no pattern at all lists the whole directory, as before
    assert!(FsAdapter::with_include(dir.path(), FsOptions::default(), None).is_ok());
}

#[test]
fn a_listing_under_a_directory_keeps_the_mount_s_anchor() {
    // what an estimator walks for a query scoped to one directory of
    // the mount: the pattern stays anchored at the mount's root
    let dir = shelf();
    let root = dir.path().canonicalize().unwrap();
    let under = |include: &str| -> Vec<String> {
        quarb_fs::listing(
            &root,
            &root.join("letters"),
            FsOptions::default(),
            Some(include),
        )
        .unwrap()
        .flatten()
        .filter(|e| e.depth() > 0)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
    };
    assert_eq!(under("letters/*.txt"), ["kitty.txt"]);
    assert_eq!(under("**/*.md"), ["notes.md"]);
    // the root's files are not this directory's
    assert!(under("*.txt").is_empty());
}

/// A link beside the directory it names lends that directory's
/// children, and a node is one node however many of the frontier
/// hold it: `//*/x.txt @| count` counted the file once for the
/// directory and once for the link, 2 where the collected form
/// answers one thread (the review of 2026-12-17, graph B14). The
/// streamed count kept the nodes it visited only where its last step
/// was no child step, "a child has one parent".
#[test]
#[cfg(unix)]
fn a_link_beside_its_directory_counts_a_child_once() {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    fs::create_dir_all(p.join("d")).unwrap();
    fs::create_dir_all(p.join("e")).unwrap();
    fs::write(p.join("d/x.txt"), "x").unwrap();
    std::os::unix::fs::symlink("../d", p.join("e/ln")).unwrap();
    assert_eq!(values("//*/x.txt | 1 @| count", &dir), vec!["1"]);
    assert_eq!(values("//*/x.txt @| count", &dir), vec!["1"]);
    assert_eq!(values("//*/x.txt:path", &dir), vec!["/d/x.txt"]);
    // the link's own step still reaches the file
    assert_eq!(values("/e/ln/x.txt @| count", &dir), vec!["1"]);
    assert_eq!(
        values("//* @| count", &dir),
        values("//* | 1 @| count", &dir)
    );
}

/// A file's text is read under the mount's rule
/// (`FsAdapter::with_decoding`): its option, a byte order mark, then
/// UTF-8; a file none of them makes a text is its bytes.
#[test]
fn a_files_text_is_read_under_the_mounts_rule() {
    let dir = TempDir::new().unwrap();
    let mut marked = vec![0xFF, 0xFE];
    marked.extend("Sing".encode_utf16().flat_map(u16::to_le_bytes));
    fs::write(dir.path().join("marked.txt"), &marked).unwrap();
    fs::write(dir.path().join("latin1.txt"), [b'c', b'a', b'f', 0xE9]).unwrap();
    fs::write(dir.path().join("plain.txt"), "Sing, goddess").unwrap();
    let read = |adapter: &FsAdapter| -> Vec<String> {
        match quarb::run("/* | %(:name; kind = (:: | type); t = ::)", adapter).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
            quarb::QueryResult::Nodes(_) => panic!("nodes"),
        }
    };
    let plain = FsAdapter::new(dir.path()).unwrap();
    assert_eq!(
        read(&plain),
        [
            r#"%(name = "latin1.txt"; kind = "bytes"; t = [bin 4_B])"#,
            r#"%(name = "marked.txt"; kind = "text"; t = "Sing")"#,
            r#"%(name = "plain.txt"; kind = "text"; t = "Sing, goddess")"#,
        ]
    );
    let decoding = quarb::source::SourceDecoding::default()
        .with_option(Some("windows-1252"))
        .unwrap();
    let told = FsAdapter::new(dir.path()).unwrap().with_decoding(decoding);
    assert_eq!(
        read(&told)[0],
        r#"%(name = "latin1.txt"; kind = "text"; t = "café")"#
    );
}

/// A run's answer and what it was told beside it, as a host tells
/// it: what waits from the reads outside a run, then the run's own.
#[cfg(unix)]
fn told(query: &str, adapter: &FsAdapter) -> (Vec<String>, Vec<String>) {
    let (result, diagnostics) =
        quarb::run_told_with_defs(query, &quarb::Defs::default(), adapter).unwrap();
    let values = match result {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    };
    let lines = quarb::take_at_mount()
        .iter()
        .chain(diagnostics.iter())
        .map(|d| d.line())
        .collect();
    (values, lines)
}

/// The value of a file that is there and cannot be read, for want of
/// a permission, is null, and READING, the warning, names the file
/// with the reason (the user's ruling of 2026-12-21, lang's L28). It
/// answered null with nothing said. Once a file in a run, however
/// many times its value is asked; a file that reads is not told of.
/// A symbolic link whose content cannot be read is told the same
/// way: one that leads to nothing in words of its own, one that
/// loops in the system's (lang's readings of 2026-12-23).
#[test]
#[cfg(unix)]
fn a_file_that_cannot_be_read_answers_null_and_is_told_of() {
    use quarb::ArborAdapter;
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    fs::write(p.join("notes.json"), r#"{"keeper": "Aristarchus"}"#).unwrap();
    fs::write(
        p.join("iliad.txt"),
        "Sing, O goddess, the anger of Achilles",
    )
    .unwrap();
    std::os::unix::fs::symlink("gone.txt", p.join("lost.txt")).unwrap();
    std::os::unix::fs::symlink("ring-b.txt", p.join("ring-a.txt")).unwrap();
    std::os::unix::fs::symlink("ring-a.txt", p.join("ring-b.txt")).unwrap();
    let locked = p.join("notes.json");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    // (a run as root reads it all the same: nothing to hold then)
    if fs::read(&locked).is_ok() {
        return;
    }
    let adapter = FsAdapter::new(p).unwrap();
    let _ = quarb::take_at_mount();
    // the file is named as the mount's target wrote it
    let line = format!(
        "warning READING (/notes.json): '{}' could not be read: Permission denied (os error \
         13); its value is null. Repair or unpack it: qua man READING",
        locked.display()
    );
    // outside a run (a host that reads the value to print it) the
    // warning waits with what the mounts raised, once
    let node = adapter
        .children(adapter.root())
        .into_iter()
        .find(|&n| adapter.name(n).as_deref() == Some("notes.json"))
        .unwrap();
    assert_eq!(adapter.default_value(node), None);
    assert_eq!(adapter.default_value(node), None);
    let waiting: Vec<String> = quarb::take_at_mount().iter().map(|d| d.line()).collect();
    assert_eq!(waiting, [line.clone()]);
    // in a run it is the run's own, once however often the value is
    // read, and every run that asks the value is told
    let (values, lines) = told("/notes.json | %(a = ::; b = ::)", &adapter);
    assert_eq!(values, ["%(a = null; b = null)"]);
    assert_eq!(lines, [line.clone()]);
    let (values, lines) = told("/notes.json::", &adapter);
    assert_eq!(values, ["null"]);
    assert_eq!(lines, [line.clone()]);
    // a file that reads, and a symbolic link to nothing
    let (values, lines) = told("/iliad.txt::", &adapter);
    assert_eq!(values, [r#""Sing, O goddess, the anger of Achilles""#]);
    assert_eq!(lines, [] as [&str; 0]);
    // (the link's value is null, and READING says so in the link's
    // own words: lang's reading of the ruling, 2026-12-23, "where a
    // path enters it and where its value is asked". It read null
    // with no word. No UNKNOWN_PROPERTY stands beside it.)
    let lost = format!(
        "warning READING (/lost.txt): '{}' is a symbolic link to nothing (it points at \
         'gone.txt'); its value is null. Repair or unpack it: qua man READING",
        p.join("lost.txt").display()
    );
    let (values, lines) = told("/lost.txt::", &adapter);
    assert_eq!(values, ["null"]);
    assert_eq!(lines, [lost.clone()]);
    // a link that loops is refused by the system, and the line has
    // the system's words as a file's has ("whatever the system
    // refuses when a file's content is read for its value is the
    // reason")
    let ring = |name: &str| {
        format!(
            "warning READING (/{name}): '{}' could not be read: Too many levels of symbolic \
             links (os error 40); its value is null. Repair or unpack it: qua man READING",
            p.join(name).display()
        )
    };
    let (values, lines) = told("/ring-a.txt::", &adapter);
    assert_eq!(values, ["null"]);
    assert_eq!(lines, [ring("ring-a.txt")]);
    // in a walk each is named, as the file that cannot be read is
    let (_, lines) = told("/*::", &adapter);
    assert_eq!(
        lines,
        [lost, line.clone(), ring("ring-a.txt"), ring("ring-b.txt")]
    );
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
}

/// A file that is a text under the mount's rule answers the encoding
/// that was decided and the count of what was replaced, as a member
/// of an archive does. It answered null to both unless it was
/// grafted, and a malformed sequence was replaced and counted
/// nowhere. A file that is no text under the rule answers neither.
#[test]
fn a_files_text_answers_its_encoding_and_what_was_replaced() {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    fs::write(p.join("plain.txt"), "Sing, goddess.\n").unwrap();
    // a byte order mark decides UTF-8, and one byte is no UTF-8
    fs::write(p.join("marked.txt"), b"\xEF\xBB\xBFSing\xFF, goddess\n").unwrap();
    // no mark and no UTF-8: bytes under the rule
    fs::write(p.join("latin.bin"), b"caf\xE9\n").unwrap();
    assert_eq!(
        values("/* | %(:name; :::encoding; :::replaced)", &dir),
        [
            r#"%(name = "latin.bin"; encoding = null; replaced = null)"#,
            r#"%(name = "marked.txt"; encoding = "UTF-8"; replaced = 1)"#,
            r#"%(name = "plain.txt"; encoding = "UTF-8"; replaced = 0)"#
        ]
    );
    assert_eq!(
        values("/marked.txt | :meta", &dir),
        ["size, is-dir, is-file, modified, extension, mode, permissions, fspath, encoding"]
    );
}
