//! The windowed push (the user's rulings of 2026-11-25), the third
//! scope of the aggregate push: `| .name@{selector}[span][condition](body)`.
//! For each thread the body is fed that thread's neighbours within
//! the span, reads that thread's own capsa, and its answer is filed
//! on that thread alone. The offsets are counted in the context's
//! order, 0 the thread itself, inside the thread's partition where a
//! selector stands; the condition keeps of the neighbours those it
//! holds for, read as a step's predicate is. A single offset feeds
//! the one neighbour as a plain value, an absent one where there is
//! none. No thread is given members and no topic moves.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-windowed-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Hamlet, act 1, scene 1: the first six speeches
    std::fs::write(
        dir.join("h.json"),
        r#"{"title":"Hamlet","speeches":[
            {"who":"BARNARDO","words":2,"line":"Who's there?"},
            {"who":"FRANCISCO","words":7,"line":"Nay, answer me. Stand and unfold yourself."},
            {"who":"BARNARDO","words":4,"line":"Long live the King!"},
            {"who":"FRANCISCO","words":1,"line":"Barnardo?"},
            {"who":"BARNARDO","words":1,"line":"He."},
            {"who":"FRANCISCO","words":7,"line":"You come most carefully upon your hour."}]}"#,
    )
    .unwrap();
    dir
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

fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(command_line(&[args, &["h.json"]].concat()))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// The answers on one line, a space between two.
fn ok(dir: &Path, query: &str) -> String {
    let (out, err, ran) = qua(dir, &[query]);
    assert!(ran, "{query}: {err}");
    assert_eq!(err, "", "{query}");
    out.replace('\n', " ")
}

fn refused(dir: &Path, query: &str) -> String {
    let (out, err, ran) = qua(dir, &[query]);
    assert!(!ran, "{query} ran: {out}");
    err.split(". Spell it another way")
        .next()
        .unwrap()
        .to_string()
}

const FOUR: &str = "= @(2; 7; 4; 1) | ...";

#[test]
fn a_span_feeds_the_neighbours_within_it() {
    let d = fixture("span");
    let q = |rest: &str| ok(&d, &format!("{FOUR} | {rest}"));
    // both ends closed: what exists, at an edge
    assert_eq!(q(".w@[-1..1](sum) | $.w"), "9 13 12 5");
    // an end left open runs to the context's edge
    assert_eq!(q(".w@[..0](sum) | $.w"), "2 9 13 14");
    assert_eq!(q(".w@[0..](count) | $.w"), "4 3 2 1");
    assert_eq!(q(".w@[..](sum) | $.w"), "14 14 14 14");
    // offset 0 is the thread itself: a span without it leaves it out
    assert_eq!(q(".w@[..-1](sum) | $.w"), "null 2 9 13");
    assert_eq!(q(".w@[1..](count) | $.w"), "3 2 1 0");
    // the body's topic is the list of the neighbours' topics
    assert_eq!(q(".w@[-1..0]($_) | $.w"), "@(2) @(2; 7) @(7; 4) @(4; 1)");
    // a span that holds no thread: the empty list, and its count 0
    assert_eq!(q(".w@[..-1]($_) | $.w"), "@() @(2) @(2; 7) @(2; 7; 4)");
    assert_eq!(q(".w@[..-1](count) | $.w"), "0 1 2 3");
    assert_eq!(q(".w@[2..1](count) | $.w"), "0 0 0 0");
    // the threads pass on as they came: the topic, and no members
    assert_eq!(q(".w@[-1..1](sum)"), "2 7 4 1");
    assert_eq!(q(".w@[-1..1](sum) | $.w @| sum"), "39");
}

#[test]
fn a_single_offset_feeds_one_neighbour_as_a_value() {
    let d = fixture("one");
    let q = |rest: &str| ok(&d, &format!("{FOUR} | {rest}"));
    // its topic the body's topic; null where the context has none
    assert_eq!(q(".p@[-1]($_) | $.p"), "null 2 7 4");
    assert_eq!(q(".p@[1]($_) | $.p"), "7 4 1 null");
    assert_eq!(q(".p@[0]($_) | $.p"), "2 7 4 1");
    // the body runs at the edge too
    assert_eq!(q(".p@[-1]($_ ?? 0) | $.p"), "0 2 7 4");
    assert_eq!(q(".d@[-1]($_ ?? 0) | $_ - $.d"), "2 5 -3 -3");
    // one item in a range is a list of one, as `v[1..1]` is
    assert_eq!(q(".p@[-1..-1]($_) | $.p"), "@() @(2) @(7) @(4)");
    // its node the body's node, and every read of an absent
    // neighbour null: a property, a core field, the reference, a
    // path, a pipeline on a read
    assert_eq!(
        ok(
            &d,
            "/speeches/*[..3] | .b@[-1](::who) | .a@[1](::who ?? \"end\") | @(::who; $.b; $.a)"
        ),
        "@(\"BARNARDO\"; null; \"FRANCISCO\") @(\"FRANCISCO\"; \"BARNARDO\"; \"BARNARDO\") \
         @(\"BARNARDO\"; \"FRANCISCO\"; \"end\")"
    );
    assert_eq!(
        ok(
            &d,
            "/speeches/*[..2] | .p@[-1](%(n = :name; w = ::who; r = $$_; c = (::line | wc); k = (/who::))) | $.p"
        ),
        "%(n = null; w = null; r = null; c = null; k = null) \
         %(n = \"1\"; w = \"BARNARDO\"; r = /speeches/1; c = 2; k = \"BARNARDO\")"
    );
}

#[test]
fn the_body_reads_the_threads_own_capsa() {
    let d = fixture("capsa");
    // outside `--of` a recall is the thread's own
    assert_eq!(
        ok(
            &d,
            &format!("{FOUR} | .me($_) | .d@[-1..1](sum - $.me) | $.d")
        ),
        "7 6 8 4"
    );
    // a reducer's `--of` reads each neighbour with its own capsa, as
    // in every aggregate body
    assert_eq!(
        ok(
            &d,
            "/speeches/* | .w(::words) | .s@[-1..1](sum(--of=$.w) - $.w) | $.s"
        ),
        "7 6 8 5 8 1"
    );
    assert_eq!(
        ok(
            &d,
            "/speeches/* | .s@[-1..1](sum(--of=(::line | wc))) | $.s"
        ),
        "9 13 12 6 9 8"
    );
    // a call that an operator follows heads an expression, as in
    // every aggregate body
    assert_eq!(
        ok(
            &d,
            "= @(1; 2; 3) | ... | .s@[..0](sum(--of=$_ * 2) - 1) | $.s"
        ),
        "1 5 11"
    );
    // a regula the thread lacks is the thread's refusal, in the
    // words of a plain read: no reduction made the body's thread
    assert_eq!(
        refused(&d, &format!("{FOUR} | .w@[-1..1]($.k) | .k(1)")),
        "error UNBOUND_REGULA ($.k): refused: the thread holds no regula '.k' where '$.k' is \
         read; it holds none"
    );
}

#[test]
fn a_selector_counts_the_offsets_inside_the_partition() {
    let d = fixture("partition");
    assert_eq!(
        ok(
            &d,
            &format!("{FOUR} | .k($_ mod 2) | .s@{{.k}}[..0](sum) | @($_; $.k; $.s)")
        ),
        "@(2; 0; 2) @(7; 1; 7) @(4; 0; 6) @(1; 1; 8)"
    );
    // each speaker's running count, and the words of their speech
    // before this one
    assert_eq!(
        ok(
            &d,
            "/speeches/* | .who(::who) | .n@{.who}[..0](count) | .p@{.who}[-1](::words) | @($.n; $.p)"
        ),
        "@(1; null) @(1; null) @(2; 2) @(2; 7) @(3; 4) @(3; 1)"
    );
}

#[test]
fn a_condition_keeps_the_neighbours_it_holds_for() {
    let d = fixture("condition");
    // `$_` in it is the neighbour's, a recall the thread's own
    assert_eq!(
        ok(
            &d,
            &format!("{FOUR} | .me($_) | .n@[..][$_ > $.me](count) | @($_; $.n)")
        ),
        "@(2; 2) @(7; 0) @(4; 1) @(1; 3)"
    );
    // a node read in it is the neighbour's: the speeches before
    // this one by the same speaker
    assert_eq!(
        ok(
            &d,
            "/speeches/* | .who(::who) | .n@[..-1][::who = $.who](count) | $.n"
        ),
        "0 0 1 1 2 2"
    );
    // the thread itself, where the span holds it, is kept or left
    // out as any neighbour is
    assert_eq!(
        ok(&d, &format!("{FOUR} | .n@[..][$_ > 3](count) | $.n")),
        "2 2 2 2"
    );
    assert_eq!(
        ok(&d, &format!("{FOUR} | .n@[0..0][$_ > 3]($_) | $.n")),
        "@() @(7) @(4) @()"
    );
    // a single offset whose neighbour it leaves out feeds an absent
    // neighbour, as at the edge
    assert_eq!(
        ok(
            &d,
            "/speeches/*[..4] | .n@[-1][::who = \"BARNARDO\"](::who) | $.n"
        ),
        "null BARNARDO null BARNARDO"
    );
    // under a selector: the partition, the offsets, then the
    // condition
    assert_eq!(
        ok(
            &d,
            "/speeches/* | .who(::who) | .n@{.who}[..-1][::words > 1](count) | $.n"
        ),
        "0 0 1 1 2 1"
    );
}

#[test]
fn the_rounded_spellings_are_the_same_push() {
    let d = fixture("rounded");
    let q = |rest: &str| ok(&d, &format!("{FOUR} | {rest}"));
    assert_eq!(q(".w*(?-1..1)(sum) | $.w"), "9 13 12 5");
    assert_eq!(q(".p*(?-1)($_) | $.p"), "null 2 7 4");
    assert_eq!(q(".k($_ mod 2) | .s*(.k)(?..0)(sum) | $.s"), "2 7 6 8");
    assert_eq!(q(".me($_) | .n*(?..)(?$_ > $.me)(count) | $.n"), "2 0 1 3");
}

#[test]
fn it_is_printed_as_it_was_written() {
    let d = fixture("printed");
    for q in [
        "= @(2; 7; 4; 1) | ... | .w@[-1..1](sum)",
        "= @(2; 7; 4; 1) | ... | .w@[..0](sum)",
        "= @(2; 7; 4; 1) | ... | .w@[0..](sum)",
        "= @(2; 7; 4; 1) | ... | .w@[..](sum)",
        "= @(2; 7; 4; 1) | ... | .w@[-1]($_ ?? 0)",
        "= @(2; 7; 4; 1) | ... | .k($_ mod 2) | .s@{.k}[-1..0][$_ > 1](sum)",
    ] {
        let (out, err, ran) = qua(&d, &["--expand", q]);
        assert!(ran, "{q}: {err}");
        assert_eq!(out, q);
    }
    // the rounded spellings print in the canonical one
    let (out, _, _) = qua(
        &d,
        &[
            "--expand",
            "= @(2; 7) | ... | .k(1) | .s*(.k)(?-1..0)(?$_ > 1)(sum)",
        ],
    );
    assert_eq!(out, "= @(2; 7) | ... | .k(1) | .s@{.k}[-1..0][$_ > 1](sum)");
    // in a quarq, and with a private name
    assert_eq!(
        ok(&d, "= q(.&t@[..0](sum) | $.&t)"),
        "q(.&t@[..0](sum) | $.&t)"
    );
    assert_eq!(
        ok(&d, &format!("{FOUR} | .f(q(.&t@[..0](sum) | $.&t)) | &$.f")),
        "2 9 13 14"
    );
}

#[test]
fn what_is_no_window_is_refused() {
    let d = fixture("refusals");
    let told = |rest: &str, why: &str| {
        let e = refused(&d, &format!("{FOUR} | {rest}"));
        assert!(e.contains(why), "{rest}: {e}");
    };
    told(
        ".w@[a..b](sum)",
        "parse error: '[a..b]' is no span: a windowed push takes the neighbours' offsets from the \
         thread, one ('[-1]') or a range with either end open ('[-1..1]', '[..0]', '[0..]', \
         '[..]'); 0 is the thread itself",
    );
    // a condition stands after a span: for the whole context the
    // span is `[..]`
    told(".n@[$_ > 3](count)", "parse error: '[$_ > 3]' is no span");
    // positions after the span are the span's to give
    told(
        ".n@[..][2](count)",
        "parse error: '[2]' after a windowed push's span is its condition, which keeps of the \
         neighbours those it holds for: '.n@[-10..-1][::lemma = $.who](count)'; the offsets are \
         the span's",
    );
    // the selector stands before the span
    told(
        ".k(1) | .n@[..0]{.k}(count)",
        "lex error: a windowed push's selector stands before its span: write '@{.k}[..0]', the \
         partition first and the offsets counted inside it",
    );
    // the body
    told(
        ".n@[..0]",
        "parse error: the aggregate push takes a body: '| .name@(body)' pushes the body's value \
         over the whole context into every thread's capsa, '| .name@{.x}(body)' per partition of \
         the regula .x, '| .name@[-1..1](body)' over each thread's neighbours within the span \
         into that thread's",
    );
}

/// Reflection: the selector is the push's `group`; its span is a
/// `span` child, the kind a window's range is, and a single offset a
/// span of the kind `offset`; the condition is a `filter` child
/// before the body.
#[test]
fn it_reflects_its_span_and_its_condition() {
    let d = fixture("reflection");
    std::fs::write(
        d.join("q.quarb"),
        "/row | .g(::a) | .k@{.g}[-1..1][::a > $.g](count) | .p*(?-1)($_)\n",
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .current_dir(&d)
        .args([
            "//agg-push | %(n = ::name; g = ::group; kids = (/* | :name @| join(\" \")); span = (/span | %(::form; ::kind; ::from; ::to)))",
            "q.quarb",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "%(n = \"k\"; g = \".g\"; kids = \"span filter piped\"; \
         span = %(form = \"[-1..1]\"; kind = \"range\"; from = -1; to = 1))\n\
         %(n = \"p\"; g = null; kids = \"span topic\"; \
         span = %(form = \"[-1]\"; kind = \"offset\"; from = -1; to = -1))",
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The differential net of the kernels (pipeline/window.rs): for the
/// five reducers a kernel answers for, over every shape of span, the
/// push must file what the body files. The second spelling carries a
/// condition every neighbour meets, which no kernel takes: the body
/// is run on every thread.
#[test]
fn a_kernel_files_what_the_body_files() {
    let d = fixture("net");
    // a small generator, the same numbers at every run
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let whole: Vec<String> = (0..37)
        .map(|_| ((next() % 201) as i64 - 100).to_string())
        .collect();
    let tenths: Vec<String> = (0..37)
        .map(|_| format!("{:.1}", ((next() % 2001) as f64 - 1000.0) / 10.0))
        .collect();
    let mixed: Vec<String> = (0..37)
        .map(|i| {
            if i % 3 == 0 {
                format!("{:.2}", ((next() % 901) as f64 - 450.0) / 100.0)
            } else {
                ((next() % 9) as i64 - 4).to_string()
            }
        })
        .collect();
    // ties, a whole number and a float that compare equal, both signs
    // of zero
    let ties = "1; 1.0; 2; 2.0; 1; 0; -0.0; 0.0; 2; 1.0; 1; 2.0; 2".to_string();
    // tenths, where the careful sum's correction shows
    let tenths_again = "0.1; 0.2; 0.3; 0.1; 0.2; 0.3; 0.1; 1e100; 1; -1e100".to_string();
    // what no kernel takes is the body's either way: text that reads
    // as a number, a null among the numbers, quantities, a float
    // past the largest, whole numbers whose partial sums overflow
    let lists = [
        whole.join("; "),
        tenths.join("; "),
        mixed.join("; "),
        ties,
        tenths_again,
        "3; \"4\"; 5; \"x\"; 7".to_string(),
        "3; null; 5; null; null; 7".to_string(),
        "2_km; 3_km; 500_m; 1_km".to_string(),
        "1; (1e308 * 10); 2; (-1e308 * 10); 3".to_string(),
        "9223372036854775807; 1; -5; 9223372036854775807; -9223372036854775807; 2".to_string(),
        "7".to_string(),
    ];
    let spans = [
        "..0", "..-1", "..2", "..", "0..", "1..", "-2..", "-1..1", "-3..0", "0..0", "0..4", "2..5",
        "-5..-2", "3..1", "-40..40",
    ];
    let reducers = ["count", "sum", "mean", "avg", "min", "max"];
    // every reducer over the span, alone and under a partition (the
    // kernel runs once a list), filed and read back as one record
    let query = |list: &str, span: &str, cond: &str| {
        let mut q = format!("= @({list}) | ... | .k($THREAD mod 3)");
        let mut fields = Vec::new();
        for r in reducers {
            for (tag, sel) in [("w", ""), ("p", "{.k}")] {
                q.push_str(&format!(" | .{r}_{tag}@{sel}[{span}]{cond}({r})"));
                fields.push(format!("{r}_{tag} = $.{r}_{tag}"));
            }
        }
        format!("{q} | %({})", fields.join("; "))
    };
    let mut compared = 0;
    for list in &lists {
        for span in spans {
            let fast = qua(&d, &[&query(list, span, "")]);
            let slow = qua(&d, &[&query(list, span, "[1 = 1]")]);
            assert!(fast.2, "{list} [{span}]: {}", fast.1);
            assert_eq!(fast, slow, "@({list}) over [{span}]");
            compared += 1;
        }
    }
    assert_eq!(compared, lists.len() * spans.len());
}

/// `@| window` is retired (0.75, the user's ruling of 2026-11-29,
/// relayed by lang: "Let's retire window and ungroup in 0.75"), and
/// `@| ungroup` with it: each is refused at the parse with the push
/// that replaces the window. `@| shift` is retired at 0.76 (his
/// rulings of 2026-11-25 and of 2026-12-01: "`| shift(n)` on a value
/// stays, and `@| shift` leaves in 0.76 as planned"; it answered
/// through 0.75 with a warning that said so), refused with the push
/// that reads the same neighbour; a list is still shifted.
#[test]
fn window_and_shift_are_retired() {
    let d = fixture("deprecated");
    const WINDOW: &str = "'@| window' is retired: the windowed push reads a thread's neighbours, \
         '| .name@[span](body)', its body fed their topics and its result pushed under the name \
         into each thread's capsa; by a key, '| .k(key) | .name@{.k}[span](body)'";
    for (query, at) in [
        ("/speeches/* | ::words @| window(-1..1) | sum", 32),
        ("/speeches/* | ::words @| window(3) | sum @| last", 32),
        (
            "/speeches/* | ::words @| window(..0; ::who) | sum @| last",
            32,
        ),
        ("/speeches/* | ::words | window(2)", 31),
    ] {
        assert_eq!(
            refused(&d, query),
            format!("error SYNTAX (query): parse error: {WINDOW} (at character {at})"),
            "{query}"
        );
    }
    assert_eq!(
        refused(&d, "/speeches/* @| ungroup"),
        "error SYNTAX (query): parse error: '@| ungroup' is retired: it handed a window's \
         members back as the context, and '@| window' is retired with it; the windowed push, \
         '| .name@[span](body)', keeps every thread where it is, and nothing is left to \
         ungroup (at character 16)"
    );
    // the pushes that answer what the three windows answered: the
    // span as it was, a count as the trailing span, a key as the
    // selector
    assert_eq!(
        ok(&d, "/speeches/* | ::words | .name@[-1..1](sum) | $.name"),
        "9 13 12 6 9 8"
    );
    assert_eq!(
        ok(
            &d,
            "/speeches/* | ::words | .name@[-2..0](sum) | $.name @| last"
        ),
        "9"
    );
    assert_eq!(
        ok(
            &d,
            "/speeches/* | ::words | .k(::who) | .name@{.k}[..0](sum) | $.name @| last"
        ),
        "15"
    );
    // `@| shift(n)` read the thread n places back: the offset -n of
    // the push that replaces it
    const SHIFT: &str = "'@| shift' is retired: the windowed push with a single offset reads a \
         thread's neighbour, '| .name@[-1]($_)' for the thread before, and pushes its topic \
         under the name into each thread's capsa, null at the edge; by a key, '| .k(key) | \
         .name@{.k}[-1]($_)'. A list is shifted by '| shift(n)'";
    for (query, at) in [
        ("/speeches/* | ::words @| shift(1)", 0),
        ("/speeches/* | ::words @| shift(1; ::who)", 0),
        ("/speeches/* | (::words @| shift(1) @| last)", 0),
    ] {
        let said = refused(&d, query);
        assert!(
            said.starts_with(&format!(
                "error SYNTAX (query): parse error: {SHIFT} (at character "
            )) && at == 0,
            "{query}: {said}"
        );
    }
    assert_eq!(
        ok(&d, "/speeches/* | ::words | .name@[-1]($_) | $.name"),
        "null 2 7 4 1 1"
    );
    // a list is shifted as before
    assert_eq!(ok(&d, "= @(1; 2; 3) | shift(1)"), "@(null; 1; 2)");
}
