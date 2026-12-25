//! The mount line (ruling 2026-11-12): `mount NAME=?options`
//! re-reads a source already mounted under the options a mount
//! writes after `?`. A line of the session, and a model cell of a
//! notebook, in every host; the browser's session, which cannot
//! write the options on a target, has no other door to them.
use std::io::Write;
use std::process::{Command, Stdio};

fn dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quai-mount-line-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("grain.csv"),
        "port,tons\nPiraeus,NA\nKoper,\"1,5\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("ports.json"), r#"{"n": 2}"#).unwrap();
    dir
}

fn quai(dir: &std::path::Path, args: &[&str], lines: &str) -> (String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_quai"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("QUARB_LOCALE", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(lines.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// A notebook: the cell re-reads the source, takes its ordinal and
/// prints nothing; the cells after it read the source as it now is.
#[test]
fn a_notebook_cell_re_reads_a_source_under_options() {
    let d = dir("nb");
    std::fs::write(
        d.join("nb.quai"),
        "    mount grain=grain.csv;\n\n    /grain/row | ::tons\n\n    mount grain=?null=NA&decimal=comma;\n\n    \
         /grain/row | ::tons\n\n    mount ?;\n\n    /grain/row[1] | ::tons\n\n    mount grain=?nulls=NA;\n\n    \
         /grain/row[1] | ::tons\n\n    mount wheat=?null=NA;\n",
    )
    .unwrap();
    let (out, err) = quai(&d, &["--run", "nb.quai"], "");
    let want = "&1  mount grain=grain.csv;\n\n\
                &2  /grain/row | ::tons\n    NA\n    1,5\n\n\
                &3  mount grain=?null=NA&decimal=comma;\n\n\
                &4  /grain/row | ::tons\n    null\n    1.5\n\n\
                &5  mount ?;\n\n\
                &6  /grain/row[1] | ::tons\n    NA\n\n\
                &7  mount grain=?nulls=NA;\n";
    assert!(out.starts_with(want), "{out}\n{err}");
    // the refused re-read names what the source takes, and the
    // source is as it was; a name that mounts nothing is told
    assert!(out.contains("unknown option 'nulls='"), "{out}");
    assert!(
        out.contains("&8  /grain/row[1] | ::tons\n    NA\n"),
        "{out}"
    );
    assert!(
        out.contains("&9  mount wheat=?null=NA;\n    error: no source is mounted as 'wheat'; the sources: grain"),
        "{out}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A mount name is an identifier, and an identifier admits a dot:
/// a notebook's `mount ports.json=…` and a `--model` file's are
/// mounted under the name as written, as the browser's session
/// mounts them. They were read back by the command line's narrower
/// `NAME=TARGET` rule and taken for a file name.
#[test]
fn a_stated_mount_keeps_a_name_with_a_dot() {
    let d = dir("dotted");
    std::fs::write(
        d.join("nb.quai"),
        "    mount ports.json=ports.json;\n    mount grain-2.0=grain.csv;\n\n    /ports.json/n::\n\n    \
         /grain-2.0/row[1]::port\n\n    mount ports.json=?;\n\n    /* | :name\n",
    )
    .unwrap();
    let (out, err) = quai(&d, &["--run", "nb.quai"], "");
    let want = "&1  mount ports.json=ports.json;\n    mount grain-2.0=grain.csv;\n\n\
                &2  /ports.json/n::\n    2\n\n\
                &3  /grain-2.0/row[1]::port\n    Piraeus\n\n\
                &4  mount ports.json=?;\n\n\
                &5  /* | :name\n    ports.json\n    grain-2.0\n";
    assert!(out.starts_with(want), "{out}\n{err}");
    // the same statements in a model file
    std::fs::write(
        d.join("ports.model"),
        "mount ports.json=ports.json;\nmount grain-2.0=grain.csv;\n",
    )
    .unwrap();
    let (out, err) = quai(
        &d,
        &["--model", "ports.model"],
        "/ports.json/n::\n/grain-2.0/row[2]::port\n",
    );
    assert!(out.contains("2\n"), "{out}\n{err}");
    assert!(out.contains("Koper"), "{out}\n{err}");
    assert!(!err.contains("No such file"), "{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A line of the interactive session: the same statement, with or
/// without its semicolon; it takes its ordinal, and a refused one
/// takes none.
#[test]
fn a_line_of_the_session_re_reads_a_source() {
    let d = dir("line");
    let lines = "/row | ::tons\n\
                 mount ?null=NA&decimal=comma\n\
                 /row | ::tons\n\
                 &1\n\
                 mount grain=?nulls=NA\n\
                 /row @| count\n\
                 :history\n";
    let (out, err) = quai(&d, &["grain.csv"], lines);
    assert!(out.contains("NA\n1,5\n"), "{out}\n{err}");
    // after the re-read, the new reading and the earlier line again
    assert_eq!(out.matches("null\n1.5\n").count(), 2, "{out}\n{err}");
    assert!(err.contains("unknown option 'nulls='"), "{err}");
    // the history: the mount line took &2 (it is no fragment, so
    // no def stands for it), the refused one nothing
    assert!(out.contains("def &3: /row | ::tons ;"), "{out}");
    assert!(!out.contains("def &2:"), "{out}");
    assert!(out.contains("def &5: /row @| count ;"), "{out}");
    // several sources: the name is asked for, and it is honoured
    let (out, err) = quai(
        &d,
        &["grain.csv", "ports.json"],
        "mount ?null=NA\nmount grain=?null=NA\n/grain/row[1] | ::tons\n",
    );
    assert!(
        err.contains(
            "name the source to re-read, 'mount NAME=?null=NA'; the sources: grain, ports"
        ),
        "{err}"
    );
    assert!(out.contains("null"), "{out}\n{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A mount line says where the sources stand. A source
/// alone with no name is the root, an apex mount (the line said
/// "mounted: /grain" of it, a path that answers nothing there); a
/// source mounted under a written name is a named mount even alone.
#[test]
fn a_mount_says_where_the_sources_stand() {
    let d = dir("where");
    let (out, err) = quai(&d, &[], "mount grain.csv\n/row @| count\n");
    assert!(
        out.contains("mounted: / (an apex mount: the one source is the root)\n2\n"),
        "{out}\n{err}"
    );
    let (out, err) = quai(&d, &[], "mount g=grain.csv\n/g/row @| count\n");
    assert!(out.contains("mounted: /g\n2\n"), "{out}\n{err}");
    // the statement is the same act, with several strings in one
    let (out, err) = quai(
        &d,
        &[],
        "mount g=grain.csv ports.json;\n/g/row @| count\n/ports/n::\n",
    );
    assert!(out.contains("mounted: /g, /ports\n2\n2\n"), "{out}\n{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A mount over an apex mount drops it (the user's rulings of
/// 2026-12-01: "any mount after an apex mount drops the apex with a
/// warning"): the source leaves the session, what the new mount gives
/// stands, and the warning spells the line that mounts both. (The
/// first source was moved under its file's name behind every path
/// the session had written.)
#[test]
fn a_mount_over_an_apex_mount_drops_it() {
    let d = dir("apex");
    let (out, err) = quai(
        &d,
        &["grain.csv"],
        "/row @| count\nmount ports.json\n/n::\n/grain/row @| count\n",
    );
    assert!(
        out.contains(
            "2\nmounted: / (an apex mount: the one source is the root)\n\
             warning APEX_DROPPED (ports.json): 'grain.csv' stood at the root with no name, an \
             apex mount, and left the session: an apex mount stands alone, and 'ports.json' was \
             mounted over it; to have both, 'mount grain=grain.csv ports=ports.json'. Mount \
             both under names: man APEX_DROPPED\n2\n0\n"
        ),
        "{out}\n{err}"
    );
    // the line the warning spells: the source is back under its
    // name, and the warning says where it stands
    let (out, err) = quai(
        &d,
        &["grain.csv"],
        "mount grain=grain.csv ports=ports.json\n/grain/row @| count\n/ports/n::\n",
    );
    assert!(
        out.contains(
            "mounted: /grain, /ports\n\
             warning APEX_DROPPED (grain=grain.csv): 'grain.csv' stood at the root with no \
             name, an apex mount, and an apex mount stands alone: it is mounted as /grain now, \
             and the paths that opened at its root open at /grain. Mount both under names: man \
             APEX_DROPPED\n2\n2\n"
        ),
        "{out}\n{err}"
    );
    // the apex mount's own source mounted again is read again: no
    // drop, nothing said
    let (out, err) = quai(&d, &["grain.csv"], "mount grain.csv\n/row @| count\n");
    assert!(
        out.contains("mounted: / (an apex mount: the one source is the root)\n2\n"),
        "{out}\n{err}"
    );
    assert!(!out.contains("APEX_DROPPED"), "{out}");
    // the statement in a notebook's cell follows the same rule
    std::fs::write(
        d.join("nb.quai"),
        "    mount grain.csv;\n\n    /row @| count\n\n    mount more=ports.json;\n\n    \
         /more/n::\n",
    )
    .unwrap();
    let (out, err) = quai(&d, &["--run", "nb.quai"], "");
    assert!(
        out.contains(
            "&3  mount more=ports.json;\n    warning APEX_DROPPED (more=ports.json): \
             'grain.csv' stood at the root"
        ),
        "{out}\n{err}"
    );
    assert!(out.contains("&4  /more/n::\n    2\n"), "{out}\n{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// Named mounts add up, a source with no name beside them takes its
/// file's name, and a mount under a name that stands takes that
/// mount's place and says so; one that leaves its target out is the
/// source that stands, read again under the options, and says where
/// the sources stand as any mount line does (it said nothing, and the
/// others were read again with it all the same).
#[test]
fn named_mounts_add_up_and_a_standing_name_is_replaced() {
    let d = dir("named");
    let (out, err) = quai(
        &d,
        &[],
        "mount g=grain.csv\nmount ports.json\n/g/row @| count\nmount g=ports.json\n/g/n::\n\
         mount g=?\n/* | :name\n",
    );
    assert!(
        out.contains(
            "mounted: /g\nmounted: /g, /ports (read again: /g)\n2\n\
             mounted: /g, /ports (read again: /ports)\n\
             warning MOUNT_REPLACED (g=ports.json): /g was 'grain.csv' and is 'ports.json' now: \
             a mount under a name that stands takes that mount's place; under another name both \
             stand. Take another name: man MOUNT_REPLACED\n2\n\
             mounted: /g, /ports (read again: /ports)\ng\nports\n"
        ),
        "{out}\n{err}"
    );
    assert_eq!(out.matches("warning ").count(), 1, "{out}");
    // what stood and stays is read again with the line (the user's
    // ruling of 2026-12-01): the session's own line says so, and at
    // the info level a diagnostic does; sources one statement mounts
    // together are not said to be read again, and `remount` says
    // nothing of it, that being its work
    let (out, err) = quai(
        &d,
        &["g=grain.csv"],
        "= 1 | session(--diagnostics=info)\nmount ports.json\nmount g=?null=NA\nremount\n",
    );
    assert!(
        out.contains(
            "mounted: /g, /ports (read again: /g)\n\
             info SOURCES_REMOUNTED (ports.json): /g read again: a line that changes the \
             sources reads every source that stands\n\
             mounted: /g, /ports (read again: /ports)\n\
             info SOURCES_REMOUNTED (g=?null=NA): /ports read again: a line that changes the \
             sources reads every source that stands\nremounted: /g, /ports\n"
        ),
        "{out}\n{err}"
    );
    let (out, err) = quai(&d, &[], "mount g=grain.csv ports.json\n");
    assert!(out.contains("mounted: /g, /ports\n"), "{out}\n{err}");
    assert!(!out.contains("read again"), "{out}");
    // a refused line leaves the session as it was
    let (out, err) = quai(
        &d,
        &["g=grain.csv"],
        "mount ports=nosuch.json\n/* | :name\n",
    );
    assert!(err.contains("nosuch.json"), "{err}");
    assert!(out.trim_end().ends_with("\ng"), "{out}\n{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// `remount`, a line of its own: every source read again as it was
/// mounted. The session's memory and its history stay; it takes no
/// operand.
#[test]
fn remount_reads_every_source_again() {
    let d = dir("remount");
    let (out, err) = quai(
        &d,
        &["grain.csv"],
        "= 5 | ,x\nremount\n= $,x\n/row @| count\nremount now\n",
    );
    assert!(
        out.contains("remounted: / (an apex mount: the one source is the root)\n5\n2\n"),
        "{out}\n{err}"
    );
    assert!(
        err.contains(
            "'remount' reads every source again and takes no operand: 'now' was given; to read \
             one source under other options, 'mount NAME=?options'"
        ),
        "{err}"
    );
    let (out, err) = quai(
        &d,
        &["grain.csv", "ports.json"],
        "mount grain=?null=NA\nremount\n/grain/row[1] | ::tons\n",
    );
    // the options a source was read again under are the mount's now
    assert!(
        out.contains("remounted: /grain, /ports\nnull\n"),
        "{out}\n{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A node reference in the session memory belongs to the reading of
/// the sources it was taken from (the user's ruling of 2026-12-01):
/// read after the sources were mounted or read again it is refused by
/// name, "push it again". (It answered, quietly, whatever node bore
/// the same number in the arbor that stood: another team's name.) A
/// value that holds no node stays through every change.
#[test]
fn a_node_reference_does_not_outlive_its_reading() {
    let d = dir("stale");
    std::fs::write(
        d.join("live.json"),
        r#"{"teams": [{"name": "core"}, {"name": "ops"}]}"#,
    )
    .unwrap();
    let refused = "error REFUSED (query): refused: ',c' holds a reference to a node (/teams/2) of \
                   the sources as they were read before: the session's sources were mounted or \
                   read again since, and a node belongs to the reading it was taken from; push \
                   it again";
    let (out, err) = quai(
        &d,
        &["live.json"],
        "/teams/*[2] | .t | $.t | ,c\n= 5 | ,k\n= $,c | ::name\nremount\n= $,c | ::name\n= %,\n\
         = $,k\n/teams/*[1] | .t | $.t | ,c\n= $,c | ::name\n",
    );
    assert!(
        out.contains("ops\nremounted: / (an apex mount: the one source is the root)\n5\ncore\n"),
        "{out}\n{err}"
    );
    // the read by name and the read of the whole memory, each once
    assert_eq!(err.matches(refused).count(), 2, "{err}");
    // a mount, and a re-read under options, are changes of the
    // sources too
    let (out, err) = quai(
        &d,
        &["live.json"],
        "/teams/*[2] | .t | $.t | ,c\nmount ?\n= $,c | ::name\nmount ports.json\n= $,c\n",
    );
    assert_eq!(err.matches(refused).count(), 2, "{out}\n{err}");
    // a line read anew (`&N!`) reads an arbor of its own
    let (_, err) = quai(
        &d,
        &["live.json"],
        "/teams/*[2] | .t | $.t | ,c\n= $,c | ::name\n&2!\n",
    );
    assert_eq!(err.matches(refused).count(), 1, "{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// `unmount NAME …` (the user's ruling of 2026-12-01): the named
/// mounts leave the session, several in a line; a name that mounts
/// nothing refuses the line and nothing leaves; an apex mount has no
/// name and is not unmounted. The last one away leaves a session with
/// no source, as one started with none, from which a source with no
/// name is an apex mount again: the way back from named mounts.
#[test]
fn unmount_takes_named_mounts_away() {
    let d = dir("unmount");
    let (out, err) = quai(
        &d,
        &["g=grain.csv", "ports.json"],
        "= 5 | ,k\nunmount g wheat\n/* | :name\nunmount g\n/* | :name\nunmount ports;\n= $,k + 1\n\
         /nosuch @| count\nmount grain.csv\n/row @| count\nunmount grain\nunmount\n",
    );
    assert!(
        out.contains(
            "g\nports\nunmounted: /g; mounted: /ports (read again: /ports)\nports\n\
             unmounted: /ports; nothing is mounted\n6\n0\n\
             mounted: / (an apex mount: the one source is the root)\n2\n"
        ),
        "{out}\n{err}"
    );
    assert!(
        err.contains("error: no source is mounted as 'wheat'; the sources: g, ports"),
        "{err}"
    );
    assert_eq!(
        err.matches(
            "error: the session's source is an apex mount and has no name; a mount over it \
             takes its place ('mount NAME=TARGET')"
        )
        .count(),
        2,
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `:mount` is retired in 0.76 (the user's ruling of 2026-12-01: the
/// mount statement is a line of the session): the command is refused
/// with the line that does its work, and the session is as it was.
#[test]
fn the_colon_mount_command_is_retired() {
    let d = dir("colon");
    let (out, err) = quai(
        &d,
        &["grain.csv"],
        ":mount ports=ports.json\n/row @| count\n:mount\n",
    );
    assert!(
        err.contains(
            "error: ':mount' is retired in 0.76: the mount statement is a line of the session, \
             'mount ports=ports.json'"
        ),
        "{err}"
    );
    assert!(err.contains("'mount NAME=TARGET'"), "{err}");
    assert!(!out.contains("mounted:"), "{out}");
    assert!(out.trim_end().ends_with("2"), "{out}\n{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// The colon statement of 0.75 is refused at the prompt with the line
/// that replaces it, and `:follow` over an apex mount says that it
/// follows nothing from one.
#[test]
fn the_retired_statement_and_follow_over_an_apex() {
    let d = dir("retired");
    let (out, err) = quai(
        &d,
        &["grain.csv"],
        "mount grain: grain.csv\nmount: ?null=NA\n:follow on\n",
    );
    assert!(
        err.contains(
            "error MODEL_SYNTAX (mount): the mount statement takes mount strings since 0.76, a \
             name and its target joined by '=': write 'mount grain=grain.csv;' (it was 'mount \
             grain: grain.csv;'). Correct the statement: man MODEL_SYNTAX"
        ),
        "{err}"
    );
    assert_eq!(
        err.matches("error MODEL_SYNTAX (mount)").count(),
        2,
        "{err}"
    );
    assert!(
        out.contains(
            "note: the session's source is an apex mount, and nothing is followed from one: a \
             followed page is a named mount; give the source a name first ('mount NAME=TARGET')"
        ),
        "{out}\n{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A file a mount's option names (`sentences=`, `conllu=`, `cast=`,
/// `places=`, `desm=`) is found where the mount's own target is:
/// beside the notebook. It was read against the working directory,
/// so a notebook run from elsewhere failed its mount and the cells
/// after it answered nothing.
#[test]
fn an_options_file_is_found_beside_the_notebook() {
    let d = dir("optfile");
    let nb = d.join("book");
    std::fs::create_dir_all(&nb).unwrap();
    std::fs::write(
        nb.join("play.md"),
        "# The Play\n\nA word here. Another\none!\n\n## Act Two\n\nLast words.\n",
    )
    .unwrap();
    std::fs::write(
        nb.join("play.sentences"),
        "The Play\nA word here. Another one!\n\nAct Two\nLast words.\n",
    )
    .unwrap();
    std::fs::write(
        nb.join("nb.quai"),
        "    mount play=corpus:play.md?sentences=play.sentences;\n\n    \
         /play//sentence @| count\n\n    mount play=?sentences=play.sentences&notes=omit;\n\n    \
         /play//sentence[:::n = 2] | ::\n",
    )
    .unwrap();
    // run from the parent directory: neither file is in it
    let (out, err) = quai(&d, &["--run", "book/nb.quai"], "");
    let want = "&1  mount play=corpus:play.md?sentences=play.sentences;\n\n\
                &2  /play//sentence @| count\n    4\n\n\
                &3  mount play=?sentences=play.sentences&notes=omit;\n\n\
                &4  /play//sentence[:::n = 2] | ::\n    A word here. Another one!\n";
    assert!(out.starts_with(want), "{out}\n{err}");
    // and from the notebook's own directory, as before
    let (out, err) = quai(&nb, &["--run", "nb.quai"], "");
    assert!(out.starts_with(want), "{out}\n{err}");
}

/// A line that reads the sources again says what becomes of the
/// values the session filed with their origins (the user's ruling of
/// 2026-12-08, AS159): they answer none after it, the nodes those
/// origins name being gone with the reading. One clause in the info
/// SOURCES_REMOUNTED, where the memory holds such a value of the
/// reading that stood and nowhere else: the line after says its own
/// alone, the values of an earlier reading having none left to lose.
/// (The `remount` that ends the session here finds no such value
/// left and says nothing: its own line is the next test's.)
///
/// A push asks for nothing (the user's ruling of 2026-12-08, AS178),
/// so each line that files here asks for the origins itself, with the
/// key it reads after the push.
#[test]
fn the_info_says_what_becomes_of_the_origins() {
    let d = dir("origins");
    let (out, err) = quai(
        &d,
        &["g=grain.csv"],
        "= 1 | session(--diagnostics=info)\nmount ports.json\n\
         /g/row[1]::port | ,p | :%origin:command\n\
         = $,p | :%origin:command\nmount g=?null=NA\n= $,p | :%origin:command\nmount g=?\n\
         /g/row[2]::port | ,q | :%origin:command\nunmount ports\nremount\n",
    );
    assert!(
        out.contains(
            "mounted: /g, /ports (read again: /g)\n\
             info SOURCES_REMOUNTED (ports.json): /g read again: a line that changes the \
             sources reads every source that stands\n\
             0\n\
             0\n\
             mounted: /g, /ports (read again: /ports)\n\
             info SOURCES_REMOUNTED (g=?null=NA): /ports read again: a line that changes the \
             sources reads every source that stands, and the values in the session's memory \
             answer no origins after it\n\
             null\n\
             mounted: /g, /ports (read again: /ports)\n\
             info SOURCES_REMOUNTED (g=?): /ports read again: a line that changes the sources \
             reads every source that stands\n\
             0\n\
             unmounted: /ports; mounted: /g (read again: /g)\n\
             info SOURCES_REMOUNTED (unmount): /g read again: a line that changes the sources \
             reads every source that stands, and the values in the session's memory answer no \
             origins after it\n\
             remounted: /g\n"
        ),
        "{out}\n{err}"
    );
}

/// `remount` says what becomes of the origins too (the user's ruling
/// of 2026-12-19, AS170: "(a) as recommended"): the read is the
/// line's own work and is told by no info, and where the memory
/// holds a value filed with origins of the reading that goes, the
/// line says that the values answer none after it, under
/// SOURCES_REMOUNTED with the line as its site. Where the memory
/// holds no such value it says nothing, as before: the second
/// `remount` here, the value's origins being gone with the first.
#[test]
fn remount_says_what_becomes_of_the_origins() {
    let d = dir("remount-origins");
    let (out, err) = quai(
        &d,
        &["g=grain.csv"],
        "= 1 | session(--diagnostics=info)\n\
         /g/row[1]::port | ,p | :%origin:command\nremount\n\
         = $,p | :%origin:command\nremount\n= 2\n",
    );
    assert!(
        out.contains(
            "0\n\
             remounted: /g\n\
             info SOURCES_REMOUNTED (remount): the values in the session's memory answer no \
             origins after the sources are read again\n\
             null\n\
             remounted: /g\n\
             2\n"
        ),
        "{out}\n{err}"
    );
    // at the session's own level, warnings, the info is not shown
    let (out, err) = quai(
        &d,
        &["g=grain.csv"],
        "/g/row[1]::port | ,p | :%origin:command\nremount\n= 2\n",
    );
    assert!(out.contains("0\nremounted: /g\n2\n"), "{out}\n{err}");
    // a notebook's cell is told under the cell, and the second
    // `remount` there says nothing
    std::fs::write(
        d.join("again.quai"),
        "    mount g=grain.csv;\n\n    = 1 | session(--diagnostics=info)\n\n    \
         /g/row[1]::port | ,p | :%origin:command\n\n    remount\n\n    \
         = $,p | :%origin:command\n\n    remount\n",
    )
    .unwrap();
    let (out, err) = quai(&d, &["--run", "again.quai"], "");
    assert!(
        out.contains(
            "&3  /g/row[1]::port | ,p | :%origin:command\n    0\n\n\
             &4  remount\n    \
             info SOURCES_REMOUNTED (remount): the values in the session's memory answer no \
             origins after the sources are read again\n\n\
             &5  = $,p | :%origin:command\n    null\n\n\
             &6  remount\n\n"
        ),
        "{out}\n{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A source that cannot be opened is told under its code, as `qua`
/// tells it (the user's ruling of 2026-12-22, L110: "agreed, (a)"):
/// `error SOURCE_NOT_OPENED (mount): …`, the mount named as it is
/// written, with the reader's own words. At the start no session
/// begins; on a mount line the session stands as it was. It printed
/// "Error: opening workbook nosuch.xlsx" with the library's line
/// under "Caused by:", and on a line "error: opening workbook …".
#[test]
fn a_source_that_cannot_be_opened_is_told_under_its_code() {
    // the reader's words, and the door to the code's page, which is
    // a line of the session here
    const SAID: &str = "opening workbook nosuch.xlsx: xlsx: Xlsx error: I/O error: No such file \
                        or directory (os error 2). Check the source: man SOURCE_NOT_OPENED";
    let d = dir("absent");
    let (out, err) = quai(&d, &["nosuch.xlsx"], "/* @| count\n");
    assert_eq!(out, "", "{err}");
    assert_eq!(
        err.trim_end(),
        format!("error SOURCE_NOT_OPENED (mount): mount 'nosuch.xlsx': {SAID}")
    );
    // under a name, beside a source that opens
    let named = format!("error SOURCE_NOT_OPENED (mount): mount 'lib=nosuch.xlsx': {SAID}");
    let (out, err) = quai(&d, &["grain.csv", "lib=nosuch.xlsx"], "/* @| count\n");
    assert_eq!(out, "", "{err}");
    assert_eq!(err.trim_end(), named);
    // a mount line: refused, and the session is as it was
    let (out, err) = quai(&d, &["grain.csv"], "mount lib=nosuch.xlsx\n/row @| count\n");
    assert_eq!(err.trim_end(), named);
    // (the session's first line stands above its answers)
    assert!(out.trim_end().ends_with("\n2"), "{out}\n{err}");
    // an option that a mount string does not have is the mount
    // string's fault, at the start as on a line
    let (out, err) = quai(&d, &["grain.csv?header=2"], "/* @| count\n");
    assert_eq!(out, "", "{err}");
    assert_eq!(
        err.trim_end(),
        "error SYNTAX (mount): parse error: unknown option 'header=' on grain.csv — a file or \
         directory takes encoding=, format=, graft=, crosslinks=, schema=, delimiter=, \
         decimal=, null=, headerrow=, and a directory graft and include="
    );
    let _ = std::fs::remove_dir_all(&d);
}
