//! A comparison across unlike dimensions is told (spec: Relations;
//! the user's ruling of 2026-11-28, relayed by lang, to keep the
//! answer and end its silence: "Agreed, proceed as recommended"). A
//! quantity is equal, and ordered, only to a quantity of its own
//! dimension: against one of another, or against a bare number, the
//! rule decides the comparison whatever the magnitudes. The answer
//! stays what it was, and the run says so once for a comparison as
//! written, with the count of the pairs judged and the first of them.

use std::path::PathBuf;

/// Three hosts: the draw as unit text, and as a bare number of watts.
fn hosts(tag: &str) -> (PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("quarb-unlike-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("hosts.json");
    std::fs::write(
        &file,
        r#"[{"name": "web-01", "draw": "142.5 W", "watts": 142.5},
            {"name": "web-02", "draw": "138 W", "watts": 138},
            {"name": "db-01", "draw": "290 W", "watts": 290}]"#,
    )
    .unwrap();
    let mount = format!("hosts={}", file.to_str().unwrap());
    (dir, mount)
}

/// The command line of a run. A query that opens with an expression
/// head reads no source, and the tool tells of one named beside it
/// (SOURCE_UNREAD): such a query is run with none, the sources that
/// follow it on the line left out.
fn command_line<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let head = |a: &&str| {
        let a = a.trim_start();
        a.starts_with('=')
            || ((a.starts_with("def ") || a.starts_with("macro ")) && quarb::opens_with_head(a))
    };
    // (an environment is no source: `sh=shell:`, `u=exec:DIR`)
    let environment = |a: &str| a.contains("=shell:") || a.contains("=exec:");
    match args.iter().rposition(head) {
        Some(query) if args[query + 1..].iter().all(|a| !a.starts_with('-')) => {
            let mut line = args[..=query].to_vec();
            line.extend(args[query + 1..].iter().copied().filter(|a| environment(a)));
            line
        }
        _ => args.to_vec(),
    }
}

fn run(query: &str, mount: &str, flags: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(flags)
        .args(command_line(&[query, mount]))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

/// The answer's lines and what was told beside it.
fn told(query: &str, mount: &str) -> (Vec<String>, Vec<String>) {
    let out = run(query, mount, &[]);
    assert!(
        out.status.success(),
        "{query}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines = |bytes: &[u8]| -> Vec<String> {
        String::from_utf8_lossy(bytes)
            .lines()
            .map(str::to_string)
            .collect()
    };
    (lines(&out.stdout), lines(&out.stderr))
}

/// A line: the comparison as written its site, what was met, and
/// the door.
fn line(site: &str, met: &str) -> String {
    format!(
        "warning UNLIKE_DIMENSIONS ({site}): {met}; no such pair is equal or ordered. Spell \
         it another way: qua man UNLIKE_DIMENSIONS"
    )
}

#[test]
fn a_comparison_in_value_position_is_told() {
    let (_dir, m) = hosts("value");
    for (query, answer, site, met) in [
        (
            "= 450_W = 5_km",
            "false",
            "450_W = 5_km",
            "1 pair compared quantities of unlike dimensions (450_W against 5_km, m^2*kg/s^3 \
             and m)",
        ),
        // the answer is the rule's, true here, and told all the same
        (
            "= 450_W != 5_km",
            "true",
            "450_W != 5_km",
            "1 pair compared quantities of unlike dimensions (450_W against 5_km, m^2*kg/s^3 \
             and m)",
        ),
        // a bare number carries no dimension
        (
            "= 450_W > 5",
            "false",
            "450_W > 5",
            "1 pair compared quantities of unlike dimensions (450_W against 5, m^2*kg/s^3 \
             and a bare number)",
        ),
        // a ratio never equals a bare number
        (
            "= 12_% = 0.12",
            "false",
            "12_% = 0.12",
            "1 pair compared quantities of unlike dimensions (12_% against 0.12, 1 and a \
             bare number)",
        ),
        // text that reads as a number, or as a quantity, is decided
        // and told as that number or quantity is
        (
            "= 450_W > \"200\"",
            "false",
            "450_W > \"200\"",
            "1 pair compared quantities of unlike dimensions (450_W against \"200\", \
             m^2*kg/s^3 and a bare number)",
        ),
        (
            "= 450_W > \"5 km\"",
            "false",
            "450_W > \"5 km\"",
            "1 pair compared quantities of unlike dimensions (450_W against \"5 km\", \
             m^2*kg/s^3 and m)",
        ),
        // a list distributes: the pair of the one item that differs
        (
            "= @(1_W; 2_km) > 1_W",
            "@(false; false)",
            "@(1_W; 2_km) > 1_W",
            "1 pair compared quantities of unlike dimensions (2_km against 1_W, m and \
             m^2*kg/s^3)",
        ),
    ] {
        let (rows, lines) = told(query, &m);
        assert_eq!(rows, [answer], "{query}");
        assert_eq!(lines, [line(site, met)], "{query}");
    }
}

#[test]
fn what_the_magnitudes_decide_stays_quiet() {
    let (_dir, m) = hosts("quiet");
    for (query, answer) in [
        // one dimension under two units
        ("= 450_W > 0.2_kW", "true"),
        ("= 1_km = 1000_m", "true"),
        // a ratio and a bare number do order
        ("= 12_% > 0.1", "true"),
        ("= 12_% > \"0.1\"", "true"),
        // another kind beside a quantity is no pair of dimensions
        ("= 450_W = \"abc\"", "false"),
        ("= 450_W = null", "false"),
        // containment asks another question
        ("= 5_km <<= @(1_W; 2_W)", "false"),
        // and no quantity at all
        ("= 5 > 3", "true"),
    ] {
        let (rows, lines) = told(query, &m);
        assert_eq!(rows, [answer], "{query}");
        assert_eq!(lines, [""; 0], "{query}");
    }
}

#[test]
fn a_predicate_is_told_once_with_the_pairs_it_judged() {
    let (_dir, m) = hosts("predicate");
    // the unit of the dimension: the answer, and nothing told
    let (rows, lines) = told("/hosts/*[::draw > 0.2_kW]::name", &m);
    assert_eq!(rows, ["db-01"]);
    assert_eq!(lines, [""; 0]);
    // energy where power was meant: nothing answers, and it is said
    let (rows, lines) = told("/hosts/*[::draw > 0.2_kWh]::name", &m);
    assert_eq!(rows, [""; 0]);
    assert_eq!(
        lines,
        [line(
            "::draw > 0.2_kWh",
            "3 pairs compared quantities of unlike dimensions (the first: \"142.5 W\" against \
             0.2_kWh, m^2*kg/s^3 and m^2*kg/s^2)"
        )]
    );
    // a bare column against a quantity
    let (rows, lines) = told("/hosts/*[::watts > 0.2_kW]::name", &m);
    assert_eq!(rows, [""; 0]);
    let bare = line(
        "::watts > 0.2_kW",
        "3 pairs compared quantities of unlike dimensions (the first: 142.5 against 0.2_kW, a \
         bare number and m^2*kg/s^3)",
    );
    assert_eq!(lines, [bare.clone()]);
    // negated, every host answers, by the same rule and with the
    // same line
    let (rows, lines) = told("/hosts/*[!(::watts > 0.2_kW)]::name", &m);
    assert_eq!(rows, ["web-01", "web-02", "db-01"]);
    assert_eq!(lines, [bare.clone()]);
    // after a pipe, on the stream and on a topic alike
    for query in [
        "/hosts/* | [::watts > 0.2_kW] | ::name",
        "/hosts/* @| [::watts > 0.2_kW] | ::name",
    ] {
        let (rows, lines) = told(query, &m);
        assert_eq!(rows, [""; 0], "{query}");
        assert_eq!(lines, [bare.clone()], "{query}");
    }
    // a chain is told of the pair that is unlike, as that pair is
    // written
    let (rows, lines) = told("/hosts/*[1_W < ::draw < 1_kWh]::name", &m);
    assert_eq!(rows, [""; 0]);
    assert_eq!(
        lines,
        [line(
            "::draw < 1_kWh",
            "3 pairs compared quantities of unlike dimensions (the first: \"142.5 W\" against \
             1_kWh, m^2*kg/s^3 and m^2*kg/s^2)"
        )]
    );
}

#[test]
fn a_correlations_equality_is_told_of_the_pairs_it_judged() {
    let (_dir, m) = hosts("join");
    // a typed side against a bare number: the equality pairs
    // nothing. A quantity has no key in the correlation's index, so
    // every candidate is judged for every driver, plain and starred.
    for form in ["<=>", "<=>*"] {
        let (rows, lines) = told(
            &format!("/hosts/* | .d(::watts * 1_W) {form} /hosts/*[::watts = $.d] | ::name"),
            &m,
        );
        assert_eq!(rows, [""; 0], "{form}");
        assert_eq!(
            lines,
            [line(
                "::watts = $.d",
                "9 pairs compared quantities of unlike dimensions (the first: 142.5 against \
                 142.5_W, a bare number and m^2*kg/s^3)"
            )],
            "{form}"
        );
    }
    // the unit said on the other side too: the pairs are found
    let (rows, lines) = told(
        "/hosts/* | .d(::watts * 1_W) <=> /hosts/*[::watts * 1_W = $.d] | ::name",
        &m,
    );
    assert_eq!(rows, ["web-01", "web-02", "db-01"]);
    assert_eq!(lines, [""; 0]);
}

#[test]
fn the_warning_fails_a_run_that_asks_for_that_and_has_its_page() {
    let (_dir, m) = hosts("exit");
    let out = run(
        "/hosts/*[::watts > 0.2_kW]::name",
        &m,
        &["--fail-on-warning"],
    );
    assert_eq!(out.status.code(), Some(3));
    let page = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(["man", "UNLIKE_DIMENSIONS"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(page.status.success());
    let page = String::from_utf8_lossy(&page.stdout).to_string();
    assert!(
        page.starts_with("UNLIKE_DIMENSIONS — warning, spec"),
        "{page}"
    );
    assert!(page.contains("`::draw > 0.2_kW`"), "{page}");
}

/// The keys of `correlate` that matched nothing because no label is
/// of their dimension are told too (the user's ruling of 2026-11-28,
/// relayed by lang: "agreed"): every such row answered null, exit 0,
/// and the summary said only "unmatched".
#[test]
fn the_keys_of_correlate_that_no_label_could_match_are_told() {
    let (_dir, m) = hosts("correlate");
    let keys = |met: &str| {
        format!(
            "warning UNLIKE_DIMENSIONS (correlate(--on=:w)): {met}; no such pair is equal. \
             Spell it another way: qua man UNLIKE_DIMENSIONS"
        )
    };
    let correlated = |left: &str, labels: &str, options: &str| {
        format!(
            "= #(@(w; item); {left}) \
             | correlate((#(@(w; rate); {labels}) | #(-i=:w)); --on=:w{options})"
        )
    };
    let kg = r#"%(5_kg; "flour"); %(1_kg; "sugar")"#;
    let no_rate = [
        "#(@(w; item; rate);",
        r#"  %(5_kg; "flour"; null);"#,
        r#"  %(1_kg; "sugar"; null))"#,
    ];
    // kilograms beside bare numbers: no key can match, whatever the
    // magnitudes
    let (rows, lines) = told(&correlated(kg, "%(5; 12); %(1; 3)", ""), &m);
    assert_eq!(rows, no_rate);
    assert_eq!(
        lines,
        [keys(
            "2 keys found no label of their dimension (the first: 5_kg beside 5, kg and a bare \
             number)"
        )]
    );
    // beside another dimension
    let (rows, lines) = told(&correlated(kg, "%(5_km; 12); %(1_km; 3)", ""), &m);
    assert_eq!(rows, no_rate);
    assert_eq!(
        lines,
        [keys(
            "2 keys found no label of their dimension (the first: 5_kg beside 5_km, kg and m)"
        )]
    );
    // bare numbers beside quantities
    let (rows, lines) = told(
        &correlated(
            r#"%(5; "flour"); %(1; "sugar")"#,
            "%(5_kg; 12); %(1_kg; 3)",
            "",
        ),
        &m,
    );
    assert_eq!(
        rows,
        [
            "#(@(w; item; rate);",
            r#"  %(5; "flour"; null);"#,
            r#"  %(1; "sugar"; null))"#,
        ]
    );
    assert_eq!(
        lines,
        [keys(
            "2 keys found no label of their dimension (the first: 5 beside 5_kg, a bare number \
             and kg)"
        )]
    );
    // labels of the keys' dimension: they match, and a key that
    // finds no equal one among them is the data's, and quiet
    let (rows, lines) = told(&correlated(kg, "%(5_kg; 12); %(1_kg; 3)", ""), &m);
    assert_eq!(
        rows,
        [
            "#(@(w; item; rate);",
            r#"  %(5_kg; "flour"; 12);"#,
            r#"  %(1_kg; "sugar"; 3))"#,
        ]
    );
    assert_eq!(lines, [""; 0]);
    let (rows, lines) = told(
        &correlated(
            r#"%(5_kg; "flour"); %(2_kg; "sugar")"#,
            "%(5_kg; 12); %(1_kg; 3)",
            "",
        ),
        &m,
    );
    assert_eq!(
        rows,
        [
            "#(@(w; item; rate);",
            r#"  %(5_kg; "flour"; 12);"#,
            r#"  %(2_kg; "sugar"; null))"#,
        ]
    );
    assert_eq!(lines, [""; 0]);
    // under `--inner` the rows are left out, and the one key is told
    let (rows, lines) = told(
        &correlated(r#"%(5_kg; "flour")"#, "%(5; 12); %(1; 3)", " --inner"),
        &m,
    );
    assert_eq!(rows, ["#(@(w; item; rate))"]);
    assert_eq!(
        lines,
        [keys(
            "1 key found no label of its dimension (5_kg beside 5, kg and a bare number)"
        )]
    );
    // and a run that asks for it fails on the warning
    let out = run(
        &correlated(kg, "%(5; 12); %(1; 3)", ""),
        &m,
        &["--fail-on-warning"],
    );
    assert_eq!(out.status.code(), Some(3));
}

/// A comparison is told by its place, and a copy of it keeps the
/// place: `map` evaluates a copy of its body, and the count was kept
/// under the comparison's address, so the second `map` of a query,
/// whose copy stood where the first one's had, was counted as the
/// first. Two comparisons were told as one line of six pairs, and a
/// comparison lost its warning whole to the looks another had spent
/// at that address. (The review of 2026-12-17, values B3.)
#[test]
fn a_comparison_is_told_by_its_place_and_not_by_where_a_copy_stood() {
    let (_dir, m) = hosts("place");
    // two comparisons, each in a `map`: a line each, three pairs each
    let (rows, lines) = told(
        "= @(5_km; 6_km; 7_km) | %(a = map(> 1_s); b = map(> 2_kg))",
        &m,
    );
    assert_eq!(
        rows,
        ["%(a = @(false; false; false); b = @(false; false; false))"]
    );
    assert_eq!(
        lines,
        [
            line(
                "$_ > 1_s",
                "3 pairs compared quantities of unlike dimensions (the first: 5_km against \
                 1_s, m and s)"
            ),
            line(
                "$_ > 2_kg",
                "3 pairs compared quantities of unlike dimensions (the first: 5_km against \
                 2_kg, m and kg)"
            ),
        ]
    );
    // the same of texts that write numbers
    let texts = |site: &str, met: &str| {
        format!(
            "warning NUMBERS_AS_TEXT ({site}): {met}: a comparison of two texts is made on \
             the texts; read them as numbers with the type on a read, '::x<int>' or \
             '<float>'; a value the query writes is written bare. Spell it another way: qua \
             man NUMBERS_AS_TEXT"
        )
    };
    let (rows, lines) = told(
        r#"= @("10"; "9"; "8") | %(a = map(< "5"); b = map(> "7"))"#,
        &m,
    );
    assert_eq!(
        rows,
        ["%(a = @(true; false; false); b = @(false; true; true))"]
    );
    assert_eq!(
        lines,
        [
            texts(
                r#"$_ < "5""#,
                r#"3 pairs of texts that write numbers were ordered as texts (the first: "10" and "5")"#
            ),
            texts(
                r#"$_ > "7""#,
                r#"3 pairs of texts that write numbers were ordered as texts (the first: "10" and "7")"#
            ),
        ]
    );
    // a comparison that read 1,200 pairs to no purpose spends its
    // own looks, and the one after it is told
    let (rows, lines) = told(
        r#"= @(1..1200) | map("${$_}") | %(a = map(= "0"); b = map(< "5")) | :b | count"#,
        &m,
    );
    assert_eq!(rows, ["1200"]);
    assert_eq!(
        lines,
        [texts(
            r#"$_ < "5""#,
            r#"1199 pairs of texts that write numbers were ordered as texts (the first: "1" and "5")"#
        )]
    );
    // written without `map` the two were told apart already
    let (_, lines) = told(
        "= @(5_km; 6_km; 7_km) $| %(a = ($_ > 1_s); b = ($_ > 2_kg))",
        &m,
    );
    assert_eq!(lines.len(), 2);
}
