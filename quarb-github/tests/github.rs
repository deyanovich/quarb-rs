//! End-to-end tests against a mock GitHub: `QUARB_GH` points at
//! a generated shell script serving the canned JSON in
//! `tests/fixtures/` (path `/users/ada/repos` →
//! `_users_ada_repos.json`, query strings stripped), so the
//! whole adapter — direct addressing, sections, the edge fabric
//! in both directions, edge data — runs its real subprocess
//! transport offline.
//!
//! One test function: the env var is process-global.

use quarb_github::GithubAdapter;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;

#[test]
fn mock_github() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("gh");
    let fixtures = format!("{}/tests/fixtures", env!("CARGO_MANIFEST_DIR"));
    let mut f = std::fs::File::create(&script).unwrap();
    write!(
        f,
        "#!/bin/sh\n\
         [ \"$1\" = api ] || exit 2\n\
         p=\"${{2%%\\?*}}\"\n\
         f=\"{fixtures}/$(printf %s \"$p\" | tr / _).json\"\n\
         [ -f \"$f\" ] || f=\"{fixtures}/$(printf %s \"$p\" | tr / _ | tr A-Z a-z).json\"\n\
         [ -f \"$f\" ] || {{ echo \"HTTP 404: no fixture for $p\" >&2; exit 1; }}\n\
         cat \"$f\"\n"
    )
    .unwrap();
    drop(f);
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    // SAFETY: single-threaded test binary (one #[test]).
    unsafe { std::env::set_var("QUARB_GH", &script) };

    let a = GithubAdapter::connect("github:").unwrap();
    let v = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    };

    // Addressing: users by login, repos beneath them; the tree
    // mirrors github.com URLs.
    assert_eq!(v("/ada::name"), ["Ada Lovelace"]);
    assert_eq!(v("/ada/*::name @| sort"), ["boiler", "fork-of-kettle"]);
    assert_eq!(v("/ada/boiler::stars"), ["42"]);
    assert_eq!(v("/ada/boiler::license"), ["MIT"]);

    // Topics and flags are traits; topics in their own namespace,
    // swept by the segment wildcard.
    assert_eq!(v("/ada/*<topic:cli>::name"), ["boiler"]);
    assert_eq!(v("/ada/*<topic:*>::name"), ["boiler"]);
    assert_eq!(v("/ada/*<topic:.>::name"), ["boiler"]);
    assert_eq!(v("/ada/*<cli> @| count"), ["0"]);
    assert_eq!(v("/ada/*<fork>::name"), ["fork-of-kettle"]);

    // Sections: the issues listing keeps PRs out; labels are
    // traits; closed issues answer by direct address.
    assert_eq!(v("/ada/boiler/issues/* @| count"), ["1"]);
    assert_eq!(v("/ada/boiler/issues/*<label:bug>::title"), ["Steam leak"]);
    assert_eq!(v("/ada/boiler/issues/*<label:*>::title"), ["Steam leak"]);
    assert_eq!(v("/ada/boiler/issues/3::state"), ["closed"]);
    assert_eq!(v("/ada/boiler/pulls/2::head"), ["valve"]);
    assert_eq!(v("/ada/boiler/releases/*::tag"), ["v1.0"]);

    // The file tree; content is the value.
    assert_eq!(v("/ada/boiler/files/*<dir>"), ["/ada/boiler/files/src"]);
    assert_eq!(v("/ada/boiler/files/README.md::"), ["boil the ocean\n"]);
    assert_eq!(v("/ada/boiler/files/src/main.rs::size"), ["20_B"]);

    // The social fabric, both directions.
    assert_eq!(v("/ada->follows::login"), ["grace"]);
    assert_eq!(v("/grace<-follows::login"), ["ada"]);
    assert_eq!(v("/ada->org::login"), ["tesslab"]);
    assert_eq!(v("/tesslab<-org::login"), ["ada"]);
    // An org answers the <org> shorthand and the forge-neutral
    // <group> alias too.
    assert_eq!(v("/tesslab<org>::name"), ["Tesla Lab"]);
    assert_eq!(v("/tesslab<group>::name"), ["Tesla Lab"]);
    assert_eq!(v("/ada->starred::name"), ["kettle"]);
    assert_eq!(
        v("/tesslab/kettle<-parent::full-name"),
        ["ada/fork-of-kettle"]
    );

    // A fork's upstream resolves (the listing object lacks
    // `parent`; the adapter refetches the full repo) — as a
    // property and as a reference.
    assert_eq!(v("/ada/*<fork>::parent"), ["tesslab/kettle"]);
    assert_eq!(v("/ada/fork-of-kettle::parent-->::owner"), ["tesslab"]);

    // The contributor edge carries data.
    assert_eq!(
        v("/ada/boiler(->contributor[$-::contributions > 100])::login"),
        ["ada"]
    );

    // Issue references: author and assignee edges.
    assert_eq!(v("/ada/boiler/issues/1->author::login"), ["grace"]);
    assert_eq!(v("/ada/boiler/issues/1->assignee::login"), ["ada"]);
    assert_eq!(
        v("/ada/boiler/issues/1::author-->::bio"),
        ["compiler pioneer"]
    );

    // Instants and bodies.
    assert_eq!(v("/ada/*[::created > 2015-01-01] @| count"), ["2"]);
    assert_eq!(v("/ada/boiler/issues/1::"), ["It hisses."]);

    // An anchored target roots its entity.
    let b = GithubAdapter::connect("github:ada/boiler").unwrap();
    let vb = |q: &str| match quarb::run(q, &b).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| b.locator(n)).collect(),
    };
    assert_eq!(vb("/*::stars"), ["42"]);

    // An anchored target: the root lists its one entity, and that
    // entity's name reaches it (a name at the root was always read
    // as a login, so `/boiler` answered nothing).
    let b = GithubAdapter::connect("github:ada/boiler").unwrap();
    let vb = |q: &str| match quarb::run(q, &b).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| b.locator(n)).collect(),
    };
    assert_eq!(vb("/* | :name"), ["boiler"]);
    assert_eq!(vb("/boiler::stars"), ["42"]);
    assert_eq!(vb("/boiler/issues/* @| count"), ["1"]);
    assert_eq!(vb("/boiler/files/README.md::"), ["boil the ocean\n"]);
    // a login still answers by direct address
    assert_eq!(vb("/ada/boiler::stars"), ["42"]);
    let u = GithubAdapter::connect("github:ada").unwrap();
    let vu = |q: &str| match quarb::run(q, &u).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| u.locator(n)).collect(),
    };
    assert_eq!(vu("/* | :name"), ["ada"]);
    assert_eq!(vu("/ada/boiler::stars"), ["42"]);

    // A name typed in another case is the user and the repository
    // the service finds by it, under the names the service says: one
    // node, one identifier (the mock answers a name it has no file
    // for by the file of the name in lower case, as the service
    // finds a login whatever its case).
    let c = GithubAdapter::connect("github:").unwrap();
    let vc = |q: &str| match quarb::run(q, &c).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| c.locator(n)).collect(),
    };
    // (the identifier is what the service calls the datum, one step,
    // whole, written as a step writes a name: in quotes for its slash
    // and its mark, where a login stands bare. The user's ruling of
    // 2026-12-23, L123: "one that a source keeps as a single text is
    // one step". Until 0.80 these read `ada/boiler`, `ada/boiler#3`
    // and `ada/boiler@v1.0`.)
    assert_eq!(vc("/Ada/Boiler | :dpid"), [r#""ada/boiler""#]);
    assert_eq!(vc("/Ada/Boiler"), ["/ada/boiler"]);
    assert_eq!(vc("/Ada | :id"), vc("/ada | :id"));
    assert_eq!(vc("/Ada/Boiler | :id"), vc("/ada/boiler | :id"));
    assert_eq!(vc("/ADA/BOILER/issues/3 | :dpid"), [r#""ada/boiler#3""#]);
    assert_eq!(vc("/ada/boiler/pulls/2 | :dpid"), [r#""ada/boiler#2""#]);
    assert_eq!(
        vc("/ada/boiler/releases/* | :dpid"),
        [r#""ada/boiler@v1.0""#]
    );
    assert_eq!(vc("/Ada | :dpid"), ["ada"]);
    let m = GithubAdapter::connect("github:Ada/Boiler").unwrap();
    let vm = |q: &str| match quarb::run(q, &m).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| m.locator(n)).collect(),
    };
    assert_eq!(vm("/* | :dpid"), [r#""ada/boiler""#]);
    // How the nodes hold their children (spec: Digests, "The chain
    // and the nesting"): a section's items are a set under their
    // names, an issue under its number and a release under its tag.
    // So are a user's repositories, a repository's sections and the
    // forge's own children.
    use quarb::ArborAdapter;
    use quarb::adapter::ChildrenStand::Members;
    let stand = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Nodes(ns) => {
            ns.iter().map(|&n| a.children_stand(n)).collect::<Vec<_>>()
        }
        quarb::QueryResult::Values(_) => Vec::new(),
    };
    assert_eq!(stand("/ada/boiler/issues"), [Some(Members)]);
    assert_eq!(stand("/ada/boiler/pulls"), [Some(Members)]);
    assert_eq!(stand("/ada/boiler/releases"), [Some(Members)]);
    assert_eq!(stand("/ada/boiler/files"), [Some(Members)]);
    assert_eq!(stand("/ada/boiler"), [Some(Members)]);
    assert_eq!(stand("/ada"), [Some(Members)]);
    assert_eq!(a.children_stand(a.root()), Some(Members));
    // an item holds nothing, and says nothing
    assert_eq!(stand("/ada/boiler/issues/3"), [None]);
}
