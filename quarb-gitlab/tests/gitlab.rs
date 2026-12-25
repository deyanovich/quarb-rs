//! End-to-end tests against a mock GitLab: `QUARB_GLAB` points
//! at a generated shell script serving the canned JSON in
//! `tests/fixtures/` (path `groups/tesslab/projects` →
//! `groups_tesslab_projects.json`; the adapter's pagination
//! suffix is stripped, other query strings are part of the
//! name), so the whole adapter — deep group addressing, mixed
//! group children, sections, member edge data, fork backlinks —
//! runs its real subprocess transport offline.
//!
//! One test function: the env var is process-global.

use quarb_gitlab::GitlabAdapter;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;

#[test]
fn mock_gitlab() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("glab");
    let fixtures = format!("{}/tests/fixtures", env!("CARGO_MANIFEST_DIR"));
    let mut f = std::fs::File::create(&script).unwrap();
    write!(
        f,
        "#!/bin/sh\n\
         [ \"$1\" = api ] || exit 2\n\
         p=$(printf %s \"$2\" | sed 's/[?&]per_page=100&page=[0-9]*$//' | tr '?&=' '___')\n\
         f=\"{fixtures}/$(printf %s \"$p\" | tr / _).json\"\n\
         [ -f \"$f\" ] || {{ echo \"404 Not Found: $p\" >&2; exit 1; }}\n\
         cat \"$f\"\n"
    )
    .unwrap();
    drop(f);
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    // SAFETY: single-threaded test binary (one #[test]).
    unsafe { std::env::set_var("QUARB_GLAB", &script) };

    let a = GitlabAdapter::connect("gitlab:").unwrap();
    let v = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    };

    // Deep addressing: group / subgroup / project, one GET per
    // segment; a group's children mix subgroups and projects.
    assert_eq!(v("/tesslab/instruments/gauge::name"), ["gauge"]);
    assert_eq!(v("/tesslab/*"), ["/tesslab/instruments", "/tesslab/kettle"]);
    assert_eq!(v("/tesslab//*<project>::name @| sort"), ["gauge", "kettle"]);
    // <repo> is the forge-neutral alias for <project>.
    assert_eq!(v("/tesslab//*<repo>::name @| sort"), ["gauge", "kettle"]);
    assert_eq!(v("/tesslab/kettle::stars"), ["128"]);
    assert_eq!(
        v("/tesslab/kettle<topic:thermo>::description"),
        ["Boils anything. Library."]
    );

    // Issues: the open listing, labels as traits in the label
    // namespace (a scoped label's `::` is the segment colon),
    // closed by direct address.
    assert_eq!(v("/tesslab/kettle/issues/* @| count"), ["2"]);
    assert_eq!(
        v("/tesslab/kettle/issues/*<label:bug>::title"),
        ["Whistle never stops"]
    );
    assert_eq!(v("/tesslab/kettle/issues/*<bug> @| count"), ["0"]);
    assert_eq!(
        v("/tesslab/kettle/issues/*<label:temp:high>::author"),
        ["grace"]
    );
    assert_eq!(
        v("/tesslab/kettle/issues/*<label:temp:.>::author"),
        ["grace"]
    );
    assert_eq!(v("/tesslab/kettle/issues/*<label:*> @| count"), ["2"]);
    assert_eq!(v("/tesslab/kettle/issues/2::state"), ["closed"]);
    assert_eq!(
        v("/tesslab/kettle/issues/4::"),
        ["Steam escapes the schedule."]
    );

    // Merge requests and releases.
    assert_eq!(
        v("/tesslab/kettle/mrs/5<draft>::title"),
        ["Add pressure valve"]
    );
    assert_eq!(v("/tesslab/kettle/mrs/5->reviewer::username"), ["grace"]);
    assert_eq!(v("/tesslab/kettle/mrs/5::source-branch"), ["valve"]);
    assert_eq!(v("/tesslab/kettle/releases/*::tag"), ["v1.0"]);

    // Pipelines and their jobs, statuses as traits.
    assert_eq!(v("/tesslab/kettle/pipelines/* @| count"), ["2"]);
    assert_eq!(
        v("/tesslab/kettle/pipelines/*<failed>/*<failed>::name"),
        ["test"]
    );
    assert_eq!(v("/tesslab/kettle/pipelines/902::ref"), ["valve"]);

    // The file tree; content is the value.
    assert_eq!(
        v("/tesslab/kettle/files/src/main.rs:path"),
        ["/tesslab/kettle/files/src/main.rs"]
    );
    assert_eq!(
        v("/tesslab/kettle/files/README.md::"),
        ["# kettle\n\nBoils anything. Library.\n"]
    );

    // Member edges carry access as edge data.
    assert_eq!(
        v("/tesslab/kettle(->member[$-::role = 'developer'])::username"),
        ["grace"]
    );
    assert_eq!(v("/tesslab(->member[$-::access >= 50])::username"), ["ada"]);

    // Forks: parent property, reference, and backlinks.
    assert_eq!(v("/ada/*<fork>::parent"), ["tesslab/kettle"]);
    assert_eq!(v("/ada/kettle::parent-->::stars"), ["128"]);
    assert_eq!(v("/tesslab/kettle<-parent"), ["/ada/kettle"]);

    // What the service itself calls a datum: a group and a project
    // by their full paths, an issue and a merge request by the
    // reference the service writes for each. (No test held a store's
    // identifier. The review of 2026-12-17.) Each is one step, whole,
    // written as a step writes a name: in quotes for its slash and
    // its mark, where a group at the top stands bare (the user's
    // ruling of 2026-12-23, L123: "one that a source keeps as a
    // single text is one step"). Until 0.80 these read
    // `tesslab/instruments`, `tesslab/kettle`, `tesslab/kettle#2`
    // and `tesslab/kettle!5`. A release is the project's path and
    // its tag, one step; a pipeline and a job, which the service
    // gives no reference, are the project's path, the word and the
    // number, a step each.
    assert_eq!(v("/tesslab | :dpid"), ["tesslab"]);
    assert_eq!(
        v("/tesslab/instruments | :dpid"),
        [r#""tesslab/instruments""#]
    );
    assert_eq!(v("/tesslab/kettle | :dpid"), [r#""tesslab/kettle""#]);
    assert_eq!(
        v("/tesslab/kettle/issues/2 | :dpid"),
        [r#""tesslab/kettle#2""#]
    );
    assert_eq!(
        v("/tesslab/kettle/mrs/5 | :dpid"),
        [r#""tesslab/kettle!5""#]
    );
    assert_eq!(
        v("/tesslab/kettle/releases/* | :dpid"),
        [r#""tesslab/kettle@v1.0""#]
    );
    assert_eq!(
        v("/tesslab/kettle/pipelines/902 | :dpid"),
        [r#""tesslab/kettle"/pipelines/902"#]
    );
    assert_eq!(
        v("/tesslab/kettle/pipelines/902/* | :dpid"),
        [
            r#""tesslab/kettle"/jobs/9021"#,
            r#""tesslab/kettle"/jobs/9022"#
        ]
    );

    // Instants.
    assert_eq!(
        v("/tesslab/kettle/issues/*[::created > 2026-06-01] @| count"),
        ["1"]
    );

    // An anchored target roots its entity.
    let b = GitlabAdapter::connect("gitlab:tesslab/instruments").unwrap();
    let vb = |q: &str| match quarb::run(q, &b).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| b.locator(n)).collect(),
    };
    assert_eq!(vb("/*/*::name"), ["gauge"]);
    // and the entity answers by its own name there, as what `/*`
    // lists (a name at the root was a group's or a user's alone, and
    // `/kettle` under a project's anchor answered nothing)
    assert_eq!(vb("/instruments/*::name"), ["gauge"]);
    let c = GitlabAdapter::connect("gitlab:tesslab/kettle").unwrap();
    let vc = |q: &str| match quarb::run(q, &c).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| c.locator(n)).collect(),
    };
    assert_eq!(vc("/*::stars"), ["128"]);
    assert_eq!(vc("/kettle::stars"), ["128"]);
    assert_eq!(vc("/kettle/releases/*::tag"), ["v1.0"]);
    // How the nodes hold their children (spec: Digests, "The chain
    // and the nesting"): a section's items are a set under their
    // names, an issue under its number and a release under its tag.
    // So are the pipelines, each under the number the server gives
    // it, a group's projects, a project's sections and the forge's
    // own children.
    use quarb::ArborAdapter;
    use quarb::adapter::ChildrenStand::Members;
    let stand = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Nodes(ns) => {
            ns.iter().map(|&n| a.children_stand(n)).collect::<Vec<_>>()
        }
        quarb::QueryResult::Values(_) => Vec::new(),
    };
    assert_eq!(stand("/tesslab/kettle/issues"), [Some(Members)]);
    assert_eq!(stand("/tesslab/kettle/mrs"), [Some(Members)]);
    assert_eq!(stand("/tesslab/kettle/releases"), [Some(Members)]);
    assert_eq!(stand("/tesslab/kettle/files"), [Some(Members)]);
    assert_eq!(stand("/tesslab/kettle/pipelines"), [Some(Members)]);
    assert_eq!(stand("/tesslab/kettle"), [Some(Members)]);
    assert_eq!(stand("/tesslab"), [Some(Members)]);
    assert_eq!(a.children_stand(a.root()), Some(Members));
    // an item holds nothing, and says nothing
    assert_eq!(stand("/tesslab/kettle/issues/2"), [None]);
}
