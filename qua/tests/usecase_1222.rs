//! Defects that the first use case of an application met (lang's
//! runs of 2026-12-22 on the pin dev-45ea5529; an audit of access
//! rights over a workbook, a JSON export, a database and Word
//! files), each held here by its probe.
//!
//! Every text held here is what the tool printed when the mend was
//! built.

use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-usecase-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("sp.json"),
        r#"{"people": [{"full name": "Homer", "id": 1}, {"full name": "Hesiod", "id": 2}], "orders": [{"who": "Homer"}, {"who": "Hesiod"}, {"who": "Homer"}]}"#,
    )
    .unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// The answer of a run that said nothing.
fn quiet(dir: &Path, args: &[&str]) -> String {
    let (out, err, good) = qua(dir, args);
    assert!(good, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

/// The table sigil in a model's definition is no comment. `def &t:
/// /people/* | # | :::nrows;` was cut at the `#` and refused,
/// "expected a command name after '|'"; where the sigil ended a
/// definition the semicolon went with it, and the next statement
/// was read into the body; `#(…)` after a space was cut as well. A
/// comment after a statement and a comment line are comments still.
#[test]
fn the_table_sigil_in_a_models_definition_is_no_comment() {
    let d = scratch("sigil");
    std::fs::write(
        d.join("sigil.model"),
        "# the people, as a table\n\
         def &t: /people/* @| # | :::nrows;   # one row a node\n\
         def &all: /people/* @| #;\n\
         def &n: /people/* @| count;  # counted\n\
         def &v: = @(%(a = 1); %(a = 2)) | # | :::nrows;\n\
         def &lit: = #(@(a; b); %(1; 2)) | :::nrows;\n\
         def &piped: /people/* @|\n\
           # the pipe above takes the next line\n\
           count;\n",
    )
    .unwrap();
    let model = |q: &str, source: &[&str]| {
        let mut args = vec!["--model", "sigil.model", q];
        args.extend(source);
        quiet(&d, &args)
    };
    // after the aggregation pipe, with a comment at the line's end
    assert_eq!(model("&t", &["sp.json"]), "2");
    // at a definition's end, the next statement its own
    assert_eq!(model("&all | :::nrows", &["sp.json"]), "2");
    assert_eq!(model("&n", &["sp.json"]), "2");
    // after the plain pipe, and where it opens a constructor
    assert_eq!(model("&v", &[]), "2");
    assert_eq!(model("&lit", &[]), "1");
    // a comment line after a line that ends in a pipe
    assert_eq!(model("&piped", &["sp.json"]), "2");

    // The constructor and the context's table at a line's start are
    // no comment either, in a model and in a definitions file: the
    // line was blanked, and the next statement read into the body.
    let text = "def &u: /people/* @|\n\
                #(--locale=\"hr\") | :::nrows;\n\
                def &w: /people/* @|\n  \
                  #(--locale=\"hr\")\n  \
                  | :::nrows;\n\
                # a comment between two definitions\n\
                def &y: /people/* @| count;\n";
    std::fs::write(d.join("start.model"), text).unwrap();
    std::fs::write(d.join("start.defs"), text).unwrap();
    for (flag, file) in [("--model", "start.model"), ("--defs", "start.defs")] {
        for q in ["&u", "&w", "&y"] {
            assert_eq!(quiet(&d, &[flag, file, q, "sp.json"]), "2", "{flag} {q}");
        }
    }
}

/// The table's `#` written alone at a line's start is a comment, as
/// every `#` that opens a line is, and the definition is then
/// refused in the parser's words for a pipe with no command. The
/// refusal names the line and says where the sigil is written. A
/// text that parses is told nothing: a comment line between a pipe
/// and its command is a comment (the test above).
#[test]
fn a_hash_line_after_a_pipe_is_named_in_the_refusal() {
    let d = scratch("hashline");
    let text = "def &tab: /people/* @|\n  #;\ndef &n: /people/* @| count;\n";
    std::fs::write(d.join("alone.model"), text).unwrap();
    std::fs::write(d.join("alone.defs"), text).unwrap();
    for (flag, file) in [("--model", "alone.model"), ("--defs", "alone.defs")] {
        let (out, err, good) = qua(&d, &[flag, file, "&n", "sp.json"]);
        assert!(!good, "{flag}");
        assert_eq!(out, "", "{flag}");
        assert_eq!(
            err,
            format!(
                "error SYNTAX (query): parsing definitions in {file}: parse error: in fragment \
                 '&tab' body: parse error: 'def' is not a command ('qua man' lists the \
                 commands) (a pipeline fragment's body starts with its pipe: 'def &tab: | \
                 ...'); line 2 opens with '#', which starts a comment there: the '#' that makes \
                 a table of a stream is written on its pipe's line ('… @| #')"
            ),
            "{flag}"
        );
    }
}

/// A locale's tag reads bare in the table constructor's option, as
/// it does in a command's: the line that tells of a table's texts
/// advises `#(--locale=…)`, and the bare tag was refused there,
/// "'hr' is not a command".
#[test]
fn a_locale_reads_bare_in_the_table_constructor() {
    let d = scratch("locale");
    std::fs::write(d.join("de.csv"), "a,b\n\"1.234,50\",x\n\"2,5\",y\n").unwrap();
    let quoted = quiet(&d, &[r#"/row @| #(--locale="de") | :a | sum"#, "de.csv"]);
    let bare = quiet(&d, &["/row @| #(--locale=de) | :a | sum", "de.csv"]);
    assert_eq!(bare, quoted);
    assert_eq!(bare, "1237.0");
}

/// UNKNOWN_LABEL is told under a model that declares no link. A
/// model of mounts, units and definitions lost the warning for
/// every source it stood over. Under a model that declares a link
/// the list of labels is open, and nothing is told, as before.
#[test]
fn an_unknown_label_is_told_under_a_model_that_declares_no_link() {
    let d = scratch("label");
    let db = rusqlite::Connection::open(d.join("fk.db")).unwrap();
    db.execute_batch(
        "create table author (id integer primary key, name text);
         create table book (id integer primary key, title text,
                            author_id integer references author(id));
         insert into author values (1, 'Homer');
         insert into book values (1, 'Iliad', 1);",
    )
    .unwrap();
    drop(db);
    std::fs::write(d.join("defs.model"), "def &x: /book/*;\n").unwrap();
    std::fs::write(
        d.join("link.model"),
        "ref /book/*::title --> /author/*[::name = $];\n",
    )
    .unwrap();
    let plain = qua(&d, &["/book/*->writer::name", "fk.db"]);
    assert!(
        plain.1.starts_with(
            "warning UNKNOWN_LABEL (/book): no edge of /book is labelled 'writer'; the labels \
             there: ->author"
        ),
        "{}",
        plain.1
    );
    let under = qua(
        &d,
        &["--model", "defs.model", "/book/*->writer::name", "fk.db"],
    );
    assert_eq!(under, plain);
    // the label that is there walks under the model as without it
    assert_eq!(
        quiet(
            &d,
            &["--model", "defs.model", "/book/*->author::name", "fk.db"]
        ),
        "Homer"
    );
    let linked = qua(
        &d,
        &["--model", "link.model", "/book/*->writer::name", "fk.db"],
    );
    assert_eq!(linked, (String::new(), String::new(), true));
}

/// The list of a container's labels is open where a link of the
/// model touches the container, and the source's own everywhere
/// else: a reference over one source leaves a database beside it
/// its UNKNOWN_LABEL.
#[test]
fn an_unknown_label_is_told_of_a_container_no_link_touches() {
    let d = scratch("scope");
    let db = rusqlite::Connection::open(d.join("fk.db")).unwrap();
    db.execute_batch(
        "create table author (id integer primary key, name text);
         create table book (id integer primary key, title text,
                            author_id integer references author(id));
         insert into author values (1, 'Homer');
         insert into book values (1, 'Iliad', 1);",
    )
    .unwrap();
    drop(db);
    std::fs::write(
        d.join("scope.model"),
        "mount lib=fk.db;\n\
         mount sp=sp.json;\n\
         ref /sp/orders/*::who --> /sp/people/*[::\"full name\" = $];\n",
    )
    .unwrap();
    let model = |q: &str| qua(&d, &["--model", "scope.model", q]);
    // the database, which the reference does not touch
    assert_eq!(
        model("/lib/book/*->writer::name"),
        (
            String::new(),
            "warning UNKNOWN_LABEL (/lib/book): no edge of /lib/book is labelled 'writer'; the \
             labels there: ->author"
                .into(),
            true
        )
    );
    assert_eq!(
        model("/lib/book/*->author::name"),
        ("Homer".into(), String::new(), true)
    );
    // the reference's own containers: the list is open
    assert_eq!(
        model("/sp/orders/*->nosuch::id"),
        (String::new(), String::new(), true)
    );
    assert_eq!(
        model("/sp/orders/*[2]::who-->::id"),
        ("2".into(), String::new(), true)
    );
}

/// A reference takes a name that needs quotes on either side. On
/// the target side the quotes were kept in the key, so the
/// reference resolved nowhere and nothing was told; on the source
/// side the statement was refused, "ref/edge field is not a bare
/// property".
#[test]
fn a_reference_is_keyed_on_a_name_that_needs_quotes() {
    let d = scratch("quoted");
    std::fs::write(
        d.join("target.model"),
        "ref /orders/*::who --> /people/*[::\"full name\" = $] as \"placed by\";\n",
    )
    .unwrap();
    std::fs::write(
        d.join("source.model"),
        "ref /people/*::\"full name\" --> /orders/*[::who = $];\n",
    )
    .unwrap();
    assert_eq!(
        quiet(
            &d,
            &[
                "--model",
                "target.model",
                "/orders/*::who-->::id",
                "sp.json"
            ]
        ),
        "1\n2\n1"
    );
    assert_eq!(
        quiet(
            &d,
            &[
                "--model",
                "target.model",
                r#"/people/*[1]<-"placed by" @| count"#,
                "sp.json"
            ]
        ),
        "2"
    );
    // the first order of the name, the reference landing on one node
    assert_eq!(
        quiet(
            &d,
            &[
                "--model",
                "source.model",
                r#"/people/*::"full name"-->::who"#,
                "sp.json"
            ]
        ),
        "Homer\nHesiod"
    );
    // a target that names nothing quotes the statement as written
    std::fs::write(
        d.join("miss.model"),
        "ref /people/*::\"full name\" --> /absent;\n",
    )
    .unwrap();
    let (_, err, good) = qua(&d, &["--model", "miss.model", "/people/*", "sp.json"]);
    assert!(!good);
    assert_eq!(
        err,
        "error UNKNOWN_TARGET (ref): reading the model: ref target 'absent' names nothing: no 'node \
         /absent/…' statement declares that container and the source has no root-level 'absent' \
         (ref /people/*::\"full name\" --> /absent). Name what is there: qua man UNKNOWN_TARGET"
    );
}

/// A reference on a property that the model declares resolves, a
/// declared list one node an item. The source alone was asked for
/// the reference's property, so such a reference was taken and
/// resolved nowhere, in silence, also under `--info`. (A directory
/// export as CSV writes a user's groups in one cell: the declared
/// list is the only way to the membership's walk.)
#[test]
fn a_reference_on_a_declared_property_resolves() {
    let d = scratch("declared");
    std::fs::write(
        d.join("users.csv"),
        "SamAccountName,MemberOf\nachilles,Myrmidons;Achaeans\nhector,Trojans\nthersites,\n",
    )
    .unwrap();
    std::fs::write(
        d.join("groups.csv"),
        "SamAccountName,MemberOf\nMyrmidons,Achaeans\nAchaeans,\nTrojans,\n",
    )
    .unwrap();
    std::fs::write(
        d.join("one.model"),
        "mount users=users.csv;\nmount groups=groups.csv;\n\
         property /users/row::first = (::MemberOf | split(\";\")[1]);\n\
         ref /users/row::first --> /groups/row[::SamAccountName = $];\n",
    )
    .unwrap();
    std::fs::write(
        d.join("list.model"),
        "mount users=users.csv;\nmount groups=groups.csv;\n\
         property /users/row::groups = @(::MemberOf | split(\";\"));\n\
         property /groups/row::groups = @(::MemberOf | split(\";\"));\n\
         ref /users/row::groups --> /groups/row[::SamAccountName = $] as member;\n\
         ref /groups/row::groups --> /groups/row[::SamAccountName = $] as member;\n",
    )
    .unwrap();
    let run = |model: &str, q: &str| quiet(&d, &["--model", model, q]);
    assert_eq!(
        run(
            "one.model",
            "/users/row | %(::SamAccountName; ::first; via = (::first-->::MemberOf))"
        ),
        "%(SamAccountName = \"achilles\"; first = \"Myrmidons\"; via = \"Achaeans\")\n\
         %(SamAccountName = \"hector\"; first = \"Trojans\"; via = null)\n\
         %(SamAccountName = \"thersites\"; first = null; via = null)"
    );
    assert_eq!(
        run(
            "list.model",
            "/users/row | %(::SamAccountName; in = @(->member::SamAccountName))"
        ),
        "%(SamAccountName = \"achilles\"; in = @(\"Myrmidons\"; \"Achaeans\"))\n\
         %(SamAccountName = \"hector\"; in = @(\"Trojans\"))\n\
         %(SamAccountName = \"thersites\"; in = @())"
    );
    // the walk through nested groups, and the way back
    assert_eq!(
        run(
            "list.model",
            r#"/users/row[->member(->member)*[::SamAccountName = "Achaeans"]]::SamAccountName"#
        ),
        "achilles"
    );
    assert_eq!(
        run("list.model", "/groups/row[2]<-member::SamAccountName"),
        "achilles\nMyrmidons"
    );
    // a key that is a declared property of the target
    std::fs::write(
        d.join("key.model"),
        "property /people/*::key = (::\"full name\" | lower);\n\
         property /orders/*::key = (::who | lower);\n\
         ref /orders/*::key --> /people/*[::key = $] as buyer;\n",
    )
    .unwrap();
    assert_eq!(
        quiet(
            &d,
            &["--model", "key.model", "/orders/*->buyer::id", "sp.json"]
        ),
        "1\n2\n1"
    );
    // a declared property that walks a link of the model cannot be
    // one a reference reads: refused in words
    std::fs::write(
        d.join("loop.model"),
        "property /orders/*::via = ::who-->::id;\n\
         ref /orders/*::who --> /people/*[::\"full name\" = $];\n\
         ref /orders/*::via --> /people/*[::id = $] as second;\n",
    )
    .unwrap();
    let (out, err, good) = qua(
        &d,
        &["--model", "loop.model", "/orders/*->second::id", "sp.json"],
    );
    assert!(!good);
    assert_eq!(out, "");
    assert_eq!(
        err,
        "error REFUSED (property): reading the model: refused: ref /orders/*::via --> /people/*: \
         a property that a reference reads is declared by an expression that walks a link of \
         the model; the links are drawn from the references, so such a property is declared \
         from the source's data alone"
    );
}

/// A `property` statement takes a name in quotes, typed in place
/// and declared: a column whose header needs quotes is a property as
/// any other. It was refused, "is no property name".
#[test]
fn a_property_statement_takes_a_name_in_quotes() {
    let d = scratch("property");
    std::fs::write(
        d.join("hr.csv"),
        "Ime,Datum zaposlenja,Broj dana\nAchilles,2024-03-01,12\nHector,2023-11-15,7\n",
    )
    .unwrap();
    std::fs::write(
        d.join("q.model"),
        "property /row::\"Datum zaposlenja\"<period>;\n\
         property /row::\"Broj dana\"<int>;\n\
         property /row::\"puno ime\" = (::Ime | upper);\n",
    )
    .unwrap();
    assert_eq!(
        quiet(
            &d,
            &[
                "--model",
                "q.model",
                r#"/row | %(d = ::"Datum zaposlenja"; t = (::"Datum zaposlenja" | type); n = ::"Broj dana" + 1; p = ::"puno ime")"#,
                "hr.csv"
            ]
        ),
        "%(d = 2024-03-01; t = \"period\"; n = 13; p = \"ACHILLES\")\n\
         %(d = 2023-11-15; t = \"period\"; n = 8; p = \"HECTOR\")"
    );
    assert_eq!(
        quiet(&d, &["--model", "q.model", "/row[1] | %", "hr.csv"]),
        "%(Ime = \"Achilles\"; \"Datum zaposlenja\" = 2024-03-01; \"Broj dana\" = 12; \"puno ime\" = \
         \"ACHILLES\")"
    );
    // what follows the closing quote is a trait or nothing
    std::fs::write(d.join("bad.model"), "property /row::\"Broj dana\"x<int>;\n").unwrap();
    let (_, err, good) = qua(&d, &["--model", "bad.model", "/row", "hr.csv"]);
    assert!(!good);
    assert_eq!(
        err,
        "error MODEL_SYNTAX (property): parsing model bad.model: property: 'x<int>' follows the \
         name in quotes, where a trait ('<int>') or nothing stands: 'property /row::\"Broj \
         dana\"x<int>'. Correct the statement: qua man MODEL_SYNTAX"
    );
}

/// One column's name reads bare in the table constructor's index
/// option, `#(--index=k)`, as it reads in quotes. It was refused,
/// "'k' is not a command; a bare word in a body names one".
#[test]
fn an_index_column_reads_bare_in_the_table_constructor() {
    let d = scratch("index");
    let table = r#"= #(@(k; f; v); %("a"; "x"; 1); %("b"; "y"; 2))"#;
    let quoted = quiet(&d, &[&format!(r#"{table} | #(--index="k") | unstack"#)]);
    let bare = quiet(&d, &[&format!("{table} | #(--index=k) | unstack")]);
    assert_eq!(bare, quoted);
    assert_eq!(bare, "#(@(f:a; f:b; v:a; v:b);\n  %(\"x\"; \"y\"; 1; 2))");
    // a number is the column's place, as it was
    assert_eq!(
        quiet(&d, &[&format!("{table} | #(--index=1) | unstack")]),
        quoted
    );
}
