//! `@| tree` (spec: The tree): the context drawn as Unix `tree`
//! draws a directory — every context node a starting point, the
//! mount root the top line, a dotted stub for a skipped path, the
//! crosslinks one step deep, and the operands (depth, traits, props,
//! `%`, columns).

use quarb::{ArborAdapter, NodeId, QueryResult, Value};
use std::path::PathBuf;

fn text(q: &str, a: &impl ArborAdapter) -> String {
    match quarb::run(q, a).unwrap() {
        QueryResult::Values(vs) => {
            assert_eq!(vs.len(), 1, "{q}: one text value, got {vs:?}");
            match &vs[0] {
                Value::Str(s) => s.clone(),
                other => panic!("{q}: expected text, got {other:?}"),
            }
        }
        other => panic!("{q}: expected a value, got {other:?}"),
    }
}

fn refused(q: &str, a: &impl ArborAdapter) -> String {
    match quarb::run(q, a) {
        Ok(v) => panic!("{q}: expected a refusal, got {v:?}"),
        Err(e) => e.to_string(),
    }
}

/// A directory shaped like a small group root: two symlinks at the
/// top, a SYNOPSIS directory, and a project directory with two
/// files over a kilobyte.
fn biz() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-tree-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("SYNOPSIS")).unwrap();
    std::fs::create_dir_all(dir.join("litogramma-llc")).unwrap();
    std::fs::write(dir.join("SYNOPSIS/CLAUDE.md"), "x".repeat(548)).unwrap();
    std::fs::write(dir.join("SYNOPSIS/README.md"), "x".repeat(633)).unwrap();
    std::fs::write(
        dir.join("litogramma-llc/operating-agreement.md"),
        "x".repeat(1200),
    )
    .unwrap();
    std::fs::write(dir.join("litogramma-llc/purpose.txt"), "x".repeat(300)).unwrap();
    std::fs::write(
        dir.join("litogramma-llc/s-corp-purpose.txt"),
        "x".repeat(400),
    )
    .unwrap();
    std::fs::write(dir.join("litogramma-llc/strategy.md"), "x".repeat(1100)).unwrap();
    std::os::unix::fs::symlink("SYNOPSIS/CLAUDE.md", dir.join("CLAUDE.md")).unwrap();
    std::os::unix::fs::symlink("SYNOPSIS/README.md", dir.join("README.md")).unwrap();
    dir
}

#[test]
fn every_node_is_unix_tree() {
    let dir = biz();
    let fs = quarb_fs::FsAdapter::new(&dir).unwrap();
    assert_eq!(
        text("//* @| tree", &fs),
        "\
.
├── CLAUDE.md -> SYNOPSIS/CLAUDE.md
├── README.md -> SYNOPSIS/README.md
├── SYNOPSIS
│   ├── CLAUDE.md
│   └── README.md
└── litogramma-llc
    ├── operating-agreement.md
    ├── purpose.txt
    ├── s-corp-purpose.txt
    └── strategy.md"
    );
    // a starting point below the root hangs by the dotted stub of
    // its skipped path, shared with its siblings
    assert_eq!(
        text("//<file>[:::size > 1_kB] @| tree", &fs),
        "\
.
└┄┄ litogramma-llc
    ├── operating-agreement.md
    └── strategy.md"
    );
    // the depth counts below each starting point; the traits follow
    // the name
    assert_eq!(
        text("/SYNOPSIS @| tree(-d=0 -t)", &fs),
        ". <dir>\n└── SYNOPSIS <dir>"
    );
    assert_eq!(
        text("/* @| tree(-d=1)", &fs),
        "\
.
├── CLAUDE.md -> SYNOPSIS/CLAUDE.md
├── README.md -> SYNOPSIS/README.md
├── SYNOPSIS
│   ├── CLAUDE.md
│   └── README.md
└── litogramma-llc
    ├── operating-agreement.md
    ├── purpose.txt
    ├── s-corp-purpose.txt
    └── strategy.md"
    );
    // a column: the expression's value two spaces after the name,
    // nothing where it is null
    let sized = text("/SYNOPSIS/* @| tree(:::size)", &fs);
    let (top, rest) = sized.split_once('\n').unwrap();
    assert!(top.starts_with(".  ") && top.ends_with("_B"), "{top}");
    assert_eq!(
        rest,
        "\
└┄┄ SYNOPSIS
    ├── CLAUDE.md  548_B
    └── README.md  633_B"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"archives":{"gro":{"entries":[
            {"surname":"Ali","given":"Ahmed"},
            {"surname":"Crease","given":"Ernest"}]}}}"#,
    )
    .unwrap()
}

#[test]
fn a_document_hangs_its_starting_points_by_their_path() {
    let d = doc();
    assert_eq!(
        text("/archives/gro/entries/* @| tree(::surname)", &d),
        "\
/
└┄┄ archives/gro/entries
    ├── 1  Ali
    │   ├── surname
    │   └── given
    └── 2  Crease
        ├── surname
        └── given"
    );
    assert_eq!(
        text("/archives/gro/entries/* @| tree(::given; -d=0)", &d),
        "\
/
└┄┄ archives/gro/entries
    ├── 1  Ahmed
    └── 2  Ernest"
    );
    // props names the properties, % gives them as a record (the
    // root's child `archives` is a node, drawn beneath it, and no
    // property: the user's ruling of 2026-12-22, L103. The root's
    // line named it, `/ ::archives`.)
    assert_eq!(
        text("/archives/gro/entries/1 @| tree(-d=0 --props)", &d),
        "/\n└┄┄ archives/gro/entries\n    └── 1 ::surname ::given"
    );
    assert_eq!(
        text("/archives/gro/entries/2 @| tree(-d=0 -r)", &d),
        "/\n└┄┄ archives/gro/entries\n    └── 2 %(surname = \"Crease\"; given = \"Ernest\")"
    );
    // a parenthesised column is a body on each node, a bare word
    // in it a command
    assert_eq!(
        text("/archives/gro/entries/1 @| tree((count); -d=0)", &d),
        "/  1\n└┄┄ archives/gro/entries\n    └── 1  1"
    );
    // the root itself as a starting point draws the whole document
    assert_eq!(text("^ @| tree(-d=2)", &d), "/\n└── archives\n    └── gro");
    // a value context is refused, and so is a stray word
    let e = refused("/archives/gro/entries/*::surname @| tree", &d);
    assert!(e.contains("tree draws nodes"), "{e}");
    let e = refused("/archives/gro/entries/* @| tree(sizes)", &d);
    assert!(e.contains("tree takes column expressions"), "{e}");
}

/// After a plain pipe `tree` draws each thread's node as its own
/// tree (ruling 2026-11-11): the drawing is the thread's topic, a
/// text, and with one thread it is the text `@| tree` draws.
#[test]
fn the_plain_pipe_draws_each_thread() {
    let d = doc();
    let drawings = |q: &str| match quarb::run(q, &d).unwrap() {
        QueryResult::Values(vs) => vs
            .iter()
            .map(|v| match v {
                Value::Str(s) => s.clone(),
                other => panic!("{q}: expected text, got {other:?}"),
            })
            .collect::<Vec<_>>(),
        other => panic!("{q}: expected values, got {other:?}"),
    };
    // one drawing per thread, each what `@| tree` draws of that node
    let each = drawings("/archives/gro/entries/* | tree(-d=0)");
    assert_eq!(
        each,
        [
            text("/archives/gro/entries/1 @| tree(-d=0)", &d),
            text("/archives/gro/entries/2 @| tree(-d=0)", &d),
        ]
    );
    // the options and the column expressions mean what they mean
    // under `@|`, the expression read on the thread's own node
    assert_eq!(
        drawings("/archives/gro/entries/* | tree(::given; -d=0)"),
        [
            "/\n└┄┄ archives/gro/entries\n    └── 1  Ahmed",
            "/\n└┄┄ archives/gro/entries\n    └── 2  Ernest",
        ]
    );
    // the thread keeps its node: the drawing is pushed and the node
    // read after it
    assert_eq!(
        drawings("/archives/gro/entries/* | tree(-d=0) | .t | $$_::given"),
        ["Ahmed", "Ernest"]
    );
    // a thread whose topic is a value has no node to draw
    let e = refused("/archives/gro/entries/*::surname | tree", &d);
    assert!(
        e.contains("tree draws a node, and the thread holds a value (text)"),
        "{e}"
    );
    // the commands of the whole context stay there, and say where
    for name in ["threads", "collapse"] {
        let e = refused(&format!("/archives/gro/entries/* | {name}"), &d);
        assert!(
            e.contains(&format!(
                "'{name}' takes the whole context: write '@| {name}'"
            )),
            "{e}"
        );
        assert!(!e.contains("not yet supported"), "{e}");
    }
}

#[test]
fn several_mounts_are_a_forest() {
    let m = quarb_mount::MountAdapter::new(vec![
        quarb_mount::Mount {
            name: "r".into(),
            target: Some("r.json".into()),
            adapter: Box::new(doc()),
        },
        quarb_mount::Mount {
            name: "s".into(),
            target: Some("s.json".into()),
            adapter: Box::new(doc()),
        },
    ]);
    assert_eq!(
        text("/*/archives/gro/entries/1 @| tree(::surname; -d=0)", &m),
        "\
r
└┄┄ archives/gro/entries
    └── 1  Ali
s
└┄┄ archives/gro/entries
    └── 1  Ali"
    );
}

/// People and companies with crosslinks: `works_at` from a person
/// to a company, `founded_by` back.
struct Firm;

impl ArborAdapter for Firm {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        match node.0 {
            0 => vec![NodeId(1), NodeId(4)],
            1 => vec![NodeId(2), NodeId(3)],
            4 => vec![NodeId(5)],
            _ => Vec::new(),
        }
    }
    fn name(&self, node: NodeId) -> Option<String> {
        Some(
            match node.0 {
                1 => "people",
                2 => "ada",
                3 => "charles",
                4 => "companies",
                5 => "analytical",
                _ => return None,
            }
            .to_string(),
        )
    }
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        match node.0 {
            1 | 4 => Some(NodeId(0)),
            2 | 3 => Some(NodeId(1)),
            5 => Some(NodeId(4)),
            _ => None,
        }
    }
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        match node.0 {
            2 | 3 => vec![("works_at".to_string(), NodeId(5))],
            5 => vec![("founded_by".to_string(), NodeId(3))],
            _ => Vec::new(),
        }
    }
}

#[test]
fn crosslinks_are_listed_one_step_deep() {
    // a target in the context not drawn yet is drawn under its
    // crosslink line; a target of that target shows its path alone,
    // `-> ...` marking its onward links; a node is drawn once
    assert_eq!(
        text("//* @| tree", &Firm),
        "\
/
├── people
│   ├── ada
│   │   ->works_at /companies/analytical
│   │       ->founded_by /people/charles -> ...
│   └── charles
│       ->works_at /companies/analytical
└── companies"
    );
    // only the context's nodes are targets: the companies out of
    // the context, no arrow points at them
    assert_eq!(
        text("/people/* @| tree", &Firm),
        "/\n└┄┄ people\n    ├── ada\n    └── charles"
    );
}

#[test]
fn the_display_words_are_switches_and_the_old_spellings_point_at_them() {
    let d = quarb_json::JsonAdapter::parse(r#"{"a":{"x":1}}"#).unwrap();
    for (q, hint) in [
        (
            "/a @| tree(traits)",
            "'traits' is a string here: write --traits or -t",
        ),
        (
            "/a @| tree(kind)",
            "'kind' is a string here: write --kind or -k",
        ),
        (
            "/a @| tree(props)",
            "'props' is a string here: write --props or -p",
        ),
        (
            "/a @| tree(%)",
            "'%' is retired as tree's operand: write --record or -r",
        ),
    ] {
        let e = quarb::run(q, &d).unwrap_err().to_string();
        assert!(e.contains(hint), "{q}: {e}");
    }
    // the switches mix with the positional depth and columns
    // (the switches stand last, after the depth and the columns, as
    // the one option rule has it)
    for q in [
        "/a @| tree(-d=1 -t)",
        "/a @| tree(::x; -d=0 -r)",
        "/a @| tree(-d=0 --traits --props)",
        "/a @| tree(-p)",
    ] {
        quarb::run(q, &d).unwrap_or_else(|e| panic!("{q}: {e}"));
    }
}

#[test]
fn short_switches_bundle_as_in_the_shell() {
    let d = quarb_json::JsonAdapter::parse(r#"{"a":{"x":1}}"#).unwrap();
    let text = |q: &str| match quarb::run(q, &d).unwrap_or_else(|e| panic!("{q}: {e}")) {
        quarb::QueryResult::Values(vs) => vs
            .iter()
            .map(|v| v.display_form())
            .collect::<Vec<_>>()
            .join("\n"),
        other => panic!("{q}: {other:?}"),
    };
    assert_eq!(text("/a @| tree(-d=1 -tp)"), text("/a @| tree(-d=1 -t -p)"));
    // --kind prints the first trait alone, where -t prints them all;
    // an object carries no trait and has no word beside it (it
    // carried `object` until 0.80)
    assert_eq!(text("/a @| tree(-d=1 -k)"), "/\n└── a\n    └── x <number>");
    assert_eq!(
        text("/a @| tree(-d=1 -kt)"),
        text("/a @| tree(-d=1 --kind --traits)")
    );
    assert_eq!(text("/a @| tree(-d=1 -pt)"), text("/a @| tree(-d=1 -p -t)"));
    assert_eq!(
        text("/a @| tree(::x; -d=0 -rt)"),
        text("/a @| tree(::x; -d=0 -r -t)")
    );
    // the unparse prints them singly, by their long names (a short
    // letter is a spelling of its long name, draft 203)
    assert_eq!(
        quarb::Query::parse("/a @| tree(-d=1 -tp)", &d)
            .unwrap()
            .canonical(),
        "/a @| tree(--depth=1 --traits --props)"
    );
    // an unknown letter names itself and the command's short switches
    let e = quarb::run("/a @| tree(-d=1 -tx)", &d)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("'-x' in '-tx' is no switch of 'tree' (its short switches: -d -k -t -p -r -s)"),
        "{e}"
    );
    // the last letter keeps its value: `-to=…` on a reducer
    assert_eq!(text("/a | ::x @| sum(-o=$_ * 2)"), "2");
    // long options never bundle
    let e = quarb::run("/a @| tree(-d=1 --tp)", &d)
        .unwrap_err()
        .to_string();
    assert!(e.contains("no option '--tp'"), "{e}");
}

/// Runs of same-named sibling leaves collapse into one line with
/// their count when the lines would read alike; `--sample=n` draws
/// the first n children of a node that has more and one line "… and
/// N more"; `-r` prints the scalar properties alone, none when none,
/// six then an ellipsis.
#[test]
fn leaf_runs_collapse_sampling_and_the_record_part() {
    let d = quarb_json::JsonAdapter::parse(
        r#"{"rows":[{"k":1},{"k":1},{"k":2}],"flat":["a","a","a","b"],
            "o":{"x":1,"y":"two","z":[1,2],"w":{"k":1},"b":true,"c":null,"d":3,"e":4,"f":5,"g":6}}"#,
    )
    .unwrap();
    let text = |q: &str| match quarb::run(q, &d).unwrap_or_else(|e| panic!("{q}: {e}")) {
        quarb::QueryResult::Values(vs) => vs
            .iter()
            .map(|v| v.display_form())
            .collect::<Vec<_>>()
            .join("\n"),
        other => panic!("{q}: {other:?}"),
    };
    // leaves named by ordinal differ, and do not collapse; rows
    // with children are not leaves: they are nodes that draw alike
    // at this depth, the first drawn and the rest its count
    assert_eq!(
        text("/flat @| tree(-d=1)"),
        "/\n└── flat\n    ├── 1\n    ├── 2\n    ├── 3\n    └── 4"
    );
    assert_eq!(
        text("/rows @| tree(-d=1)"),
        "/\n└── rows\n    ├── 1\n    └── … ×2"
    );
    // same-named leaves whose lines read alike collapse; a column
    // that differs keeps them apart
    assert_eq!(
        text("/rows/*/k @| tree(-d=0)"),
        "/\n└── rows\n    ├┄┄ 1\n    │   └── k\n    ├┄┄ 2\n    │   └── k\n    └┄┄ 3\n        └── k"
    );
    assert_eq!(
        text("/flat/* @| tree(-d=0 -k)"),
        "/\n└┄┄ flat\n    ├── 1 <string>\n    ├── 2 <string>\n    ├── 3 <string>\n    └── 4 <string>"
    );
    // --sample=n: the first n, then the more line
    assert_eq!(
        text("/flat @| tree(-d=1 -s=2)"),
        "/\n└── flat\n    ├── 1\n    ├── 2\n    └── … and 2 more"
    );
    assert_eq!(
        text("/o @| tree(-d=1 --sample=3)"),
        "/\n└── o\n    ├── x\n    ├── y\n    ├── z\n    └── … and 7 more"
    );
    // -r: the scalar properties, six then an ellipsis; a child with
    // children (z, w) and a null member are no fields; none → nothing
    assert_eq!(
        text("/o @| tree(-d=0 -r)"),
        "/\n└── o %(x = 1; y = \"two\"; b = true; d = 3; e = 4; f = 5; …)"
    );
    assert_eq!(
        text("/o/w @| tree(-d=0 -r)"),
        "/\n└┄┄ o\n    └── w %(k = 1)"
    );
    assert_eq!(text("/o/x @| tree(-d=0 -r)"), "/\n└┄┄ o\n    └── x");
}

#[test]
fn diverging_paths_share_their_prefix_as_solid_nodes() {
    let d = quarb_json::JsonAdapter::parse(
        r#"{"archives":{"gro":{"entries":[{"s":"Ali"},{"s":"Crease"}],"index":{"a":1}},"pro":{"x":1}}}"#,
    )
    .unwrap();
    let text = |q: &str| match quarb::run(q, &d).unwrap() {
        quarb::QueryResult::Values(vs) => vs
            .iter()
            .map(|v| v.display_form())
            .collect::<Vec<_>>()
            .join("\n"),
        other => panic!("{q}: {other:?}"),
    };
    // one skipped path: one stub, as before
    assert_eq!(
        text("/archives/gro/entries/* @| tree(::s; -d=0)"),
        "/\n└┄┄ archives/gro/entries\n    ├── 1  Ali\n    └── 2  Crease"
    );
    // the paths diverge under gro: archives and gro drawn once, solid,
    // the stubs hanging from the divergence
    assert_eq!(
        text("/archives/gro/*/* @| tree(-d=0)"),
        "\
/
└── archives
    └── gro
        ├┄┄ entries
        │   ├── 1
        │   └── 2
        └┄┄ index
            └── a"
    );
    // a divergence right below the top
    assert_eq!(
        text("/archives/*/* @| tree(-d=0)"),
        "\
/
└── archives
    ├┄┄ gro
    │   ├── entries
    │   └── index
    └┄┄ pro
        └── x"
    );
    // a starting point beside a divergence hangs from the shared node
    assert_eq!(
        text("/archives/gro//*[::s || :name = \"index\"] @| tree(-d=0)"),
        "\
/
└── archives
    └── gro
        ├┄┄ entries
        │   ├── 1
        │   └── 2
        └── index"
    );
    // the column prints on every solid line, the top's included
    assert_eq!(
        text("/archives/gro/*/* @| tree((/* @| count); -d=0)"),
        "\
/  1
└── archives  2
    └── gro  2
        ├┄┄ entries
        │   ├── 1  1
        │   └── 2  1
        └┄┄ index
            └── a  0"
    );
}

#[test]
fn the_depth_is_an_option() {
    // draft 203: a bare number was the depth; it points at the option.
    let d = quarb_json::JsonAdapter::parse(r#"{"a":{"b":1}}"#).unwrap();
    let e = quarb::run("/a @| tree(2)", &d).unwrap_err().to_string();
    assert!(
        e.contains("tree's depth is an option: write tree(-d=2)"),
        "{e}"
    );
    let e = quarb::run("/a @| tree(-d=x)", &d).unwrap_err().to_string();
    assert!(e.contains("tree's depth is a count"), "{e}");
    let e = quarb::run("/a @| tree(::x; 1)", &d)
        .unwrap_err()
        .to_string();
    assert!(e.contains("depth is an option"), "{e}");
}

/// A run of sibling nodes whose subtrees draw alike is the first
/// drawn whole and one line with the count of the rest (the user's
/// ruling of 2026-11-26: the items of an array of like objects drew
/// a line each, 200,002 lines for the first look at a file). Alike
/// is what was drawn, to the depth drawn, with what the switches
/// add; the labels are one name or successive ordinals, so no name
/// is hidden.
#[test]
fn alike_subtrees_are_the_first_and_a_count() {
    let d = quarb_json::JsonAdapter::parse(
        r#"{"books":[{"title":"Anna Karenina","pages":474,"tags":["a","b"]},
                     {"title":"Resurrection","pages":249,"tags":["a"]},
                     {"title":"Ivanhoe","pages":552,"tags":["b","c","a"]},
                     {"title":"Kim","pages":400,"tags":["z","y","x"]}],
            "env":{"dev":{"host":"a"},"prod":{"host":"b"}},
            "pair":[{"k":1},{"k":2}],
            "triple":[{"k":1},{"k":2},{"k":3}]}"#,
    )
    .unwrap();
    let text = |q: &str| text(q, &d);
    // the first look: the items of the array are one line and a count
    assert_eq!(
        text("/books @| tree(-d=1)"),
        "/\n└── books\n    ├── 1\n    └── … ×3"
    );
    // drawn whole, each run is of the subtrees that draw alike: the
    // third and the fourth have three tags each, and a rest of one
    // is drawn as itself
    assert_eq!(
        text("/books @| tree"),
        "/\n└── books\n    ├── 1\n    │   ├── title\n    │   ├── pages\n    │   └── tags\n    \
         │       ├── 1\n    │       └── 2\n    ├── 2\n    │   ├── title\n    │   ├── pages\n    \
         │   └── tags\n    │       └── 1\n    ├── 3\n    │   ├── title\n    │   ├── pages\n    \
         │   └── tags\n    │       ├── 1\n    │       ├── 2\n    │       └── 3\n    └── 4\n        \
         ├── title\n        ├── pages\n        └── tags\n            ├── 1\n            ├── 2\n            \
         └── 3"
    );
    // a switch that reads alike on every item keeps the run, one
    // that differs from item to item keeps the lines apart
    assert_eq!(
        text("/books @| tree(-k -d=1)"),
        "/\n└── books <list>\n    ├── 1\n    └── … ×3"
    );
    assert_eq!(
        text("/books @| tree(-r -d=1)"),
        "/\n└── books\n    ├── 1 %(title = \"Anna Karenina\"; pages = 474)\n    \
         ├── 2 %(title = \"Resurrection\"; pages = 249)\n    \
         ├── 3 %(title = \"Ivanhoe\"; pages = 552)\n    └── 4 %(title = \"Kim\"; pages = 400)"
    );
    // names are never a run: two fields that draw alike are two
    assert_eq!(
        text("/env @| tree"),
        "/\n└── env\n    ├── dev\n    │   └── host\n    └── prod\n        └── host"
    );
    // a rest of one is drawn as itself, whatever lies under it: two
    // alike siblings are a pair, and the count line earns its place
    // from a rest of two
    assert_eq!(
        text("/pair @| tree(-d=1)"),
        "/\n└── pair\n    ├── 1\n    └── 2"
    );
    assert_eq!(
        text("/pair @| tree"),
        "/\n└── pair\n    ├── 1\n    │   └── k\n    └── 2\n        └── k"
    );
    assert_eq!(
        text("/triple @| tree"),
        "/\n└── triple\n    ├── 1\n    │   └── k\n    └── … ×2"
    );
    // under a sample, the run is of what was drawn
    assert_eq!(
        text("/books @| tree(-d=1 --sample=3)"),
        "/\n└── books\n    ├── 1\n    ├── … ×2\n    └── … and 1 more"
    );
}

/// Two runs of alike siblings under one parent are each the first
/// and a count. (The second run's first node was taken to stand
/// where it was drawn, before the line that closed the first run
/// went in ahead of it: its own line counted among the lines below
/// it, so no sibling after it read alike, and the second run was
/// drawn whole. Found while mending the review's graph B15.)
#[test]
fn a_second_run_of_alike_siblings_collapses_too() {
    let item = "<x/><y><z/></y>";
    let d = quarb_xml::XmlAdapter::parse(&format!(
        "<r><a>{item}</a><a>{item}</a><a>{item}</a>\
         <b>{item}</b><b>{item}</b><b>{item}</b></r>"
    ))
    .unwrap();
    assert_eq!(
        text("^ | tree", &d),
        "/\n└── r\n    ├── a\n    │   ├── x\n    │   └── y\n    │       └── z\n    \
         ├── … ×2\n    ├── b\n    │   ├── x\n    │   └── y\n    │       └── z\n    \
         └── … ×2"
    );
    // a run, a node unlike it, and a run again
    let d = quarb_xml::XmlAdapter::parse(&format!(
        "<r><a>{item}</a><a>{item}</a><a>{item}</a><c><x/></c>\
         <a>{item}</a><a>{item}</a><a>{item}</a></r>"
    ))
    .unwrap();
    assert_eq!(
        text("^ | tree(-d=2)", &d),
        "/\n└── r\n    ├── a\n    ├── … ×2\n    ├── c\n    ├── a\n    └── … ×2"
    );
}

/// A source nested thousands of levels deep is drawn: a level of
/// the drawing is a level of recursion, and each asks for its
/// stack. (`^ | tree` over an XML nested 6,000 deep ended the
/// process on a stack overflow, and one nested 3,000 deep gave no
/// answer in ten seconds: the review of 2026-12-17, graph B15.
/// A test's thread has a quarter of the main thread's stack.)
#[test]
fn a_deep_source_is_drawn() {
    let depth = 3000;
    let xml = format!("{}{}", "<n>".repeat(depth), "</n>".repeat(depth));
    let d = quarb_xml::XmlAdapter::parse(&xml).unwrap();
    let started = std::time::Instant::now();
    let drawn = text("^ | tree", &d);
    assert_eq!(drawn.lines().count(), depth + 1);
    assert!(
        drawn
            .lines()
            .last()
            .unwrap()
            .trim_start()
            .ends_with("└── n")
    );
    // (the drawing is as long as the square of the depth, and is
    // made in that time: seconds would be the copies come back)
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}
