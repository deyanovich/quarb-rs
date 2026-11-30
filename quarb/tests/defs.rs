//! Fragment definitions (`def`) and the unparser: expansion is
//! observable through `expand` (the `qua --expand` engine), and
//! canonical text must round-trip.

use quarb::{Defs, expand, expand_first, parse_defs};

fn exp(q: &str) -> String {
    expand(q, &Defs::default()).unwrap()
}

#[test]
fn expansion() {
    // a query fragment splices its branches
    assert_eq!(
        exp("def &adults: /row[::Age >= 18]; &adults @| count"),
        "/row[::Age >= 18] @| count"
    );
    // a parameter with a lower-case letter in it is open, capitals
    // beside it or not
    for name in ["maxN", "Total", "n", "totals"] {
        assert_eq!(
            exp(&format!("def &f(${name}): /row[::Age >= ${name}]; &f(18)")),
            "/row[::Age >= 18]",
            "{name}"
        );
    }
    // parameters substitute as forms (call-by-name)
    assert_eq!(
        exp("def &above($col, $min): /row[$col >= $min]; &above(::Fare, 500) | ::Name"),
        "/row[::Fare >= 500] | ::Name"
    );
    // a pipeline fragment splices its commands, pipes intact
    assert_eq!(
        exp("def &cols: | .n(::Name) | %.; /row | &cols"),
        "/row | .n(::Name) | %."
    );
    // a def may invoke an earlier def
    assert_eq!(
        exp("def &adults: /row[::Age >= 18]; \
             def &rich: &adults | [::Fare > 200]; &rich @| count"),
        "/row[::Age >= 18] @| [::Fare > 200] @| count"
    );
    // a fragment with a pipeline stands alone as a branch
    assert_eq!(
        exp("def &stats: /row::Age @| mean; &stats"),
        "/row::Age @| mean"
    );
}

#[test]
fn expansion_errors() {
    let err = |q: &str| expand(q, &Defs::default()).unwrap_err().to_string();
    assert!(err("&nope | count").contains("unknown fragment '&nope'"));
    assert!(err("def &a: /x; def &a: /y; /z").contains("already defined"));
    assert!(err("def &a: /x; /row | &a").contains("query fragment"));
    assert!(err("def &p: | upper; &p").contains("pipeline fragment"));
    assert!(err("def &p: | upper; /row @| &p").contains("invoked with '@|'"));
    assert!(err("def &f($x): /row[$x > 1]; &f(1, 2)").contains("takes 1 argument"));
    // a parameter is never written in capitals: after `$` a name in
    // capitals is the language's (ruling 2026-11-21), so a global
    // that comes later breaks no definition
    for name in ["N", "X2", "MAX_N", "ORD", "STEPS"] {
        let e = err(&format!("def &f(${name}): /row[${name} > 1]; &f(1)"));
        assert!(
            e.contains(&format!("parameter name '${name}' is in capitals"))
                && e.contains("the language's ('$THREAD', '$STEPS')"),
            "{name}: {e}"
        );
    }
    // a walk's words are no parameters
    for name in ["iter", "iter2", "steps", "total", "total3"] {
        let e = err(&format!("def &f(${name}): /row[${name} > 1]; &f(1)"));
        assert!(
            e.contains("collides with a capsa-scope operand"),
            "{name}: {e}"
        );
    }
    // nor is a macro's rest parameter the list's word, `@total`
    let e = err("macro &m(@total): /total/*; /row | &m(::a)");
    assert!(
        e.contains("parameter name 'total' collides with a capsa-scope operand"),
        "{e}"
    );
    // `costs` is a name as any other (the list was `$costs` for a
    // morning of 2026-11-21, and is `@total`), and so is a name
    // that goes on after `total` (the unit suffix of the same
    // morning is gone)
    assert_eq!(
        exp("def &f($costs): /row[::n > $costs]; &f(1)"),
        "/row[::n > 1]"
    );
    assert_eq!(
        exp("def &f($total_km): /row[::n > $total_km]; &f(1)"),
        "/row[::n > 1]"
    );
    // recursion is impossible: a def sees only earlier defs
    assert!(err("def &r: &r; /x").contains("unknown fragment '&r'"));
    // params are scoped to their def body
    assert!(err("def &f($x): /row[$x > 1]; /row[$x > 1]").contains("after '$'"));
}

/// The record convention breaks the call-operand duality — a
/// leading field name would ride as the topic and silently re-key
/// the record — so `rec`/`record` refuse operand position (found
/// porting `aif`: `&f(%(seen = ::Fare))` reflected && ran as
/// `('seen' | %(::Fare))`, keying the record `Fare`).
#[test]
fn rec_refuses_call_operand_position() {
    let err = |q: &str| expand(q, &Defs::default()).unwrap_err().to_string();
    assert!(
        err("/row[rec('seen', ::Fare) = 1]").contains("retired"),
        "rec is retired: the record is %(…)"
    );
    assert!(
        err("macro &f($t): /t | \"| ${::form}\"; /row | &f(rec('seen', ::Fare))")
            .contains("retired"),
        "rec as macro argument must refuse"
    );
    // the explicit spelling still parses and round-trips
    assert_eq!(
        exp("/row | (\"seen\" | %(::Fare))"),
        "/row | (\"seen\" | %(::Fare))"
    );
}

/// Ruling #22: capture must be invited through an argument. A
/// macro-pushed register recalled by the surrounding query is the
/// classic accidental-capture pitfall (LISP's broken `swap`) and
/// refuses; passing the name — or a `$.name` reference — through
/// the parentheses is deliberate anaphora (the `aif` shape) and
/// stays legal. `def` fragments are exempt: their bodies are
/// literal text the author wrote in plain sight.
#[test]
fn invited_capture() {
    let err = |q: &str| expand(q, &Defs::default()).unwrap_err().to_string();
    // The v=9 accident: uninvited push, outside recall — refused.
    assert!(
        err("macro &m($n): //step[1] | \"| .t(9)\"; \
             ^ | .t(1) | &m(/x) | %(v = $.t)")
        .contains("invited through an argument"),
        "uninvited capture must refuse"
    );
    // aif: the caller's branch arrives as an argument carrying
    // `$.it`, so the emitted `.it` push is invited.
    assert_eq!(
        exp(
            "macro &aif($c, $t): /c | \"| .it(${::form}) | ${^/t::form}\"; \
             /row | &aif(::Fare, ($.it))"
        ),
        "/row | .it(::Fare) | $.it"
    );
    // Pivot shape: uninvited pushes swept up by `%.` — no outside
    // recall names them, so the lint stays quiet.
    assert_eq!(
        exp("macro &m($n): //step[1] | \"| .z(1)\"; /row | &m(/x) | %."),
        "/row | .z(1) | %."
    );
    // Inviting by bare name (the explicit-binding escape): the
    // argument hands the register name through the parentheses.
    assert_eq!(
        exp("macro &m($r): //step[1] | \"| .${::matcher}(9)\"; \
             ^ | &m(/t) | %(v = $.t)"),
        "^ | .t(9) | %(v = $.t)"
    );
    // A def doing the same thing stays legal — bodies are literal.
    assert_eq!(
        exp("def &load: | .t(9); ^ | &load | %(v = $.t)"),
        "^ | .t(9) | %(v = $.t)"
    );
}

/// `--expand-1` (macroexpand-1): each directly-invoked macro's
/// generated text, before re-expansion — the `&wrap` chain takes
/// two visible steps where `--expand` shows only the fixed point.
#[test]
fn expand_first_steps() {
    let q = "def &adults: /row[::Age >= 18]; \
             macro &wrap($agg): //step[1] | \"&adults @| ${::matcher}\"; \
             &wrap(/count)";
    assert_eq!(
        expand_first(q, &Defs::default()).unwrap(),
        vec!["&adults @| count".to_string()]
    );
    assert_eq!(exp(q), "/row[::Age >= 18] @| count");
    // No macro invocations: a fragment is spliced in one step, so
    // the one expansion of a query of fragments alone is its
    // canonical text — never an empty answer.
    assert_eq!(
        expand_first("def &a: /x; &a @| count", &Defs::default()).unwrap(),
        vec!["/x @| count".to_string()]
    );
    assert_eq!(
        expand_first(
            "def &novel: [::genre = \"novel\"]; def &novels: /row&novel; \
             &novels::title @| [..2]",
            &Defs::default()
        )
        .unwrap(),
        vec!["/row[::genre = \"novel\"]::title @| [..2]".to_string()]
    );
    // Diagnostics still fire in the -1 lens: the full parse runs.
    assert!(
        expand_first(
            "macro &m($n): //step[1] | \"| .t(9)\"; \
                      ^ | .t(1) | &m(/x) | %(v = $.t)",
            &Defs::default()
        )
        .unwrap_err()
        .to_string()
        .contains("invited through an argument")
    );
}

/// Path-position splicing: invocations are legal
/// mid-path, in groups, and as predicate operands; trailing
/// refinement group-wraps.
#[test]
fn path_splice() {
    // mid-path: the walk continues through the fragment
    assert_eq!(
        exp("def &card: //div[::kind = \"card\"]; //section&card/h3::"),
        "//section//div[::kind = \"card\"]/h3::"
    );
    // the article-17 guard: a group body under a written quantifier
    assert_eq!(
        exp("def &clean: (<-cookie->ip<-ip->cookie); /cookies/C&clean+ @| count"),
        "/cookies/C(<-cookie->ip<-ip->cookie)+ @| count"
    );
    // trailing predicate group-wraps (conditional predicates only)
    assert_eq!(exp("def &a: /row; &a[::x > 1]"), "(/row)[::x > 1]");
    // trailing projection: the body ends the branch
    assert_eq!(exp("def &a: /row; &a::name"), "/row::name");
    // a projected body ends the branch where it stands
    assert_eq!(
        exp("def &price: /span[::kind = \"p\"]::; //div&price @| max"),
        "//div/span[::kind = \"p\"]:: @| max"
    );
    // quantifier + reach on a plain body wrap it as a group
    assert_eq!(
        exp("def &down: /wrap; /root&down{2;3}?/leaf::"),
        "/root(/wrap){2;3}?/leaf::"
    );
    // two fragments splice in sequence
    assert_eq!(
        exp("def &a: /x; def &b: /y[1]; /root&a&b::"),
        "/root/x/y[1]::"
    );
}

#[test]
fn union_body_as_group() {
    // a union body mid-path becomes a path-pattern group
    assert_eq!(exp("def &either: /a || /b; /x&either/c::"), "/x(/a|/b)/c::");
    // ... adopting a written quantifier directly
    assert_eq!(exp("def &either: /a || /b; /x&either{2}"), "/x(/a|/b){2}");
    // at branch head a bare union splices whole (the historical
    // behavior) — the group form appears only under refinement
    assert_eq!(
        exp("def &either: /a || /b; &either @| count"),
        "/a || /b @| count"
    );
    assert_eq!(
        exp("def &either: /a || /b; &either+ @| count"),
        "(/a|/b)+ @| count"
    );
    // a projected union splices whole at head, as before
    assert_eq!(
        exp("def &two: /a::x || /b::y; &two @| count"),
        "/a::x || /b::y @| count"
    );
}

#[test]
fn group_splice() {
    // an invocation inside a group alternative
    assert_eq!(
        exp("def &step: <-cookie; /x(&step|->ip)+ @| count"),
        "/x(<-cookie|->ip)+ @| count"
    );
    // a group-bodied fragment nests
    assert_eq!(
        exp("def &pair: (/a/b); /x(&pair|/c){1;2}"),
        "/x((/a/b)|/c){1;2}"
    );
}

/// Predicate fragments (`def &vis: [cond];`) and operand splices.
#[test]
fn predicate_splice() {
    // a guard refines the step before it
    assert_eq!(
        exp("def &vis: [::style !== (/none/)]; //div&vis/h3::"),
        "//div[::style !== (/none/)]/h3::"
    );
    // bracket predicates after a guard join the same predicate run
    assert_eq!(
        exp("def &vis: [::s]; //span&vis[::k = \"p\"]::"),
        "//span[::s][::k = \"p\"]::"
    );
    // ... and a group's match set
    assert_eq!(
        exp("def &deep: [::d > 2]; /x(/wrap)+&deep"),
        "/x(/wrap)+[::d > 2]"
    );
    // ... and rides the plain pipe as a per-thread filter
    assert_eq!(
        exp("def &vis: [::style !== (/none/)]; //div | &vis | ::id"),
        "//div @| [::style !== (/none/)] | ::id"
    );
    // as an operand it reads as a boolean
    assert_eq!(
        exp("def &vis: [::x > 1]; //div[&vis && ::y = 2]::"),
        "//div[(::x > 1) && ::y = 2]::"
    );
    // a bare navigation body in a predicate is an existence test
    assert_eq!(exp("def &guard: /flag; //row[&guard]::"), "//row[/flag]::");
    // a projected body compares by value
    assert_eq!(
        exp("def &price: /span::; //div[&price > 10]::"),
        "//div[/span:: > 10]::"
    );
    // an anchored body is the `^`-operand pattern
    assert_eq!(
        exp("def &top: ^/set/*::x; /row[::x = &top]::"),
        "/row[::x = ^/set/*::x]::"
    );
    // parameters substitute inside a guard
    assert_eq!(
        exp("def &min($n): [::price > $n]; //div&min(10)::"),
        "//div[::price > 10]::"
    );
}

#[test]
fn path_splice_errors() {
    let err = |q: &str| expand(q, &Defs::default()).unwrap_err().to_string();
    // a pipeline-carrying body cannot enter a walk
    assert!(err("def &s: /row | upper; /x&s").contains("carries a pipeline"));
    // ... nor a correlation
    assert!(err("def &j: /a <=> /b[::x = $$0::x]; /x&j").contains("carries a correlation"));
    // ... nor a re-anchoring body
    assert!(err("def &t: ^/a; /x&t").contains("re-anchors"));
    // a projected body cannot continue the walk
    assert!(err("def &p: /a::x; /root&p/child").contains("cannot continue past it"));
    // ... nor stand in a group alternative
    assert!(err("def &p: /a::x; /root(&p|/b)").contains("group alternative walks on"));
    // positional refinement keeps the group teaching error
    assert!(err("def &a: /row; &a[2]").contains("conditional predicates only"));
    // the trait refusal is unchanged (a step carries traits; a
    // splice has no single step)
    assert!(err("def &a: /row; &a<block>").contains("trailing trait selector"));
    // a guard needs something to refine
    assert!(err("def &vis: [::x]; &vis").contains("nothing precedes"));
    // reverse resolution stays out of predicates, spliced or not
    assert!(err("def &back: <--(::id); /row[&back]::").contains("reverse resolution"));
    // trailing-refinement refusals survive for pipeline-carrying
    // bodies, where refine-through-the-pipe is still the truth
    assert!(
        err("def &s: /row | upper; &s[::x > 1]")
            .contains("refine it with the thread filter: '&name @| [cond]'")
    );
    assert!(err("def &s: /row | upper; &s::name").contains("through the pipe"));
}

#[test]
fn macro_path_splice() {
    // a macro expansion splices mid-path (the brace quantifier's
    // canonical form is the explicit group)
    assert_eq!(
        exp(r#"macro &step($n): ^ | "/w{${$n}}"; /x&step(2)/leaf::"#),
        "/x(/w){2}/leaf::"
    );
    // ... and under a written quantifier
    assert_eq!(
        exp(r#"macro &pair: ^ | "(/a/b)"; /x&pair+ @| count"#),
        "/x(/a/b)+ @| count"
    );
    // ... and as an operand
    assert_eq!(
        exp(r#"macro &lim: ^ | "10"; //div[::price > &lim]::"#),
        "//div[::price > 10]::"
    );
    // a pipeline expansion refuses at path position
    assert!(
        expand(r#"macro &m: ^ | "| upper"; /x&m"#, &Defs::default())
            .unwrap_err()
            .to_string()
            .contains("at path position it must expand to navigation steps")
    );
    // several branch-shaped values would silently concatenate into
    // one path; the expansion lint refuses instead
    assert!(
        expand(
            r#"macro &m(@xs): /xs/* | "//div[::k = ${::form}]"; &m(1, 2) @| count"#,
            &Defs::default()
        )
        .unwrap_err()
        .to_string()
        .contains("branch-shaped values")
    );
    // the ledger holds at the new sites: generated text sees only
    // earlier definitions
    assert!(
        expand(r#"macro &r: ^ | "/x&r"; /a&r"#, &Defs::default())
            .unwrap_err()
            .to_string()
            .contains("unknown fragment '&r'")
    );
}

/// Procedural macros: the body is a query evaluated at expansion
/// time against the invocation's expansion arbor; its text results,
/// joined, are reparsed as the expansion.
#[test]
fn macros() {
    // a computed splice: the hole's arithmetic runs at expansion
    assert_eq!(
        exp(
            r#"macro &sample($pct): ^ | "| [\$THREAD mod ${100 idiv $pct} = 1]";
             /row | &sample(25) @| count"#
        ),
        "/row @| [$THREAD mod 4 = 1] @| count"
    );
    // literal args bind by value; form args splice as their text
    assert_eq!(
        exp(r#"macro &above($col, $min): ^ | "/row[${$col} > ${$min}]";
             &above(::fare, 500) | ::name"#),
        "/row[::fare > 500] | ::name"
    );
    // a rest parameter (@cols) iterates: one stanza per argument,
    // auto-joined; ::form is each argument's unparsed text
    assert_eq!(
        exp(r#"macro &describe(@cols):
               /cols/* | .k(/projection::key)
                       | "| .${$.k}-mean(/row${::form} @| mean)";
             ^ | &describe(::fare, ::age) | %."#),
        "^ | .fare-mean(/row::fare @| mean) | .age-mean(/row::age @| mean) | %."
    );
    // the body reads the argument's *structure* through the locked
    // reflection vocabulary (projections inside predicates included)
    assert_eq!(
        exp(
            r#"macro &cols($q): /q//projection::key | "| .${$_}(::${$_})";
             /row | &cols(/row[::age > 30][::fare < 10]::name) | %."#
        ),
        "/row | .age(::age) | .fare(::fare) | .name(::name) | %."
    );
    // generated text may invoke earlier fragments
    assert_eq!(
        exp(r#"def &adults: /row[::age >= 18];
             macro &counted: ^ | "&adults @| count";
             &counted"#),
        "/row[::age >= 18] @| count"
    );
}

#[test]
fn macro_errors() {
    let err = |q: &str| expand(q, &Defs::default()).unwrap_err().to_string();
    // category mismatches, both directions
    assert!(err(r#"macro &m: ^ | "| upper"; &m"#).contains("expanded to a pipeline fragment"));
    assert!(err(r#"macro &m: ^ | "/row"; /x | &m"#).contains("expanded to a query fragment"));
    // arity (a rest parameter makes it a minimum)
    assert!(err(r#"macro &m($a, @r): ^ | "/x"; &m()"#).contains("takes 1+ argument(s)"));
    // an empty expansion is an error, not a silent no-op
    assert!(err(r#"macro &m: /nope | "| x"; &m"#).contains("expanded to nothing"));
    // the expansion is reparsed: bad generated text names the macro
    assert!(err(r#"macro &m: ^ | "/row[oops"; &m"#).contains("in expansion of '&m'"));
    // a macro body is a query; a bare pipeline body gets the hint
    assert!(err(r#"macro &m: | upper; &m"#).contains("anchor a non-navigating body"));
    // macros see only earlier definitions: recursion is impossible
    assert!(err(r#"macro &r: ^ | "&r"; &r"#).contains("unknown fragment '&r'"));
    // one namespace: a macro cannot shadow a def
    assert!(err(r#"def &a: /x; macro &a: ^ | "/y"; /z"#).contains("already defined"));
}

/// Data-aware macros (`&name!`): the `!` is enforced both ways, and
/// pure expansion (no dataset) refuses them outright.
#[test]
fn data_aware_errors() {
    let err = |q: &str| expand(q, &Defs::default()).unwrap_err().to_string();
    // a data-aware macro must be invoked with the bang
    assert!(
        err(r#"macro &p!($c): /data/row | $c @| unique | "| x"; ^ | &p(::k)"#)
            .contains("invoke it as '&p!(...)'")
    );
    // ... and nothing else may carry it
    assert!(err(r#"def &a: /x; &a! @| count"#).contains("'&a' is pure"));
    assert!(err(r#"macro &m: ^ | "/y"; &m! @| count"#).contains("'&m' is pure"));
    // pure expansion has no dataset to read
    assert!(
        err(r#"macro &p!($c): /data/row | $c @| unique | "| x"; ^ | &p!(::k)"#)
            .contains("needs an input")
    );
    // `/data` is the dataset's mount: not a parameter name
    assert!(err(r#"macro &p!($data): ^ | "/x"; ^ | &p!(::k)"#).contains("'/data'"));
}

#[test]
fn defs_files() {
    let defs = parse_defs(
        "def &adults: /row[::Age >= 18];\n\
         def &fare-stats: | .name(::Name) | .fare(::Fare) | %.;\n",
    )
    .unwrap();
    assert_eq!(
        expand("&adults | &fare-stats", &defs).unwrap(),
        "/row[::Age >= 18] | .name(::Name) | .fare(::Fare) | %."
    );
    // a defs file holds only definitions
    assert!(parse_defs("def &a: /x; /row").is_err());
}

/// A defs file is a library, and a library wants a header: lines
/// whose first non-blank character is `#` are comments.
#[test]
fn defs_file_comments() {
    let defs = parse_defs(
        "# birth-record fragments\n\
         #   (verified against titanic-births.json)\n\
         def &adults: /row[::Age >= 18];\n\
         \n\
         # Julian to Gregorian, 1900-1917\n\
         def &gregorian: | tp(\"%Y-%m-%d\") | ($_ + 12d);\n",
    )
    .unwrap();
    assert_eq!(expand("&adults", &defs).unwrap(), "/row[::Age >= 18]");
    // (the alias `tp` expands canonical: `strptime`; `12d` is the
    // glued literal, a span, and prints as it was written, where it
    // was a text and printed quoted)
    assert_eq!(
        expand("/x | &gregorian", &defs).unwrap(),
        "/x | strptime(\"%Y-%m-%d\") | $_ + 12d"
    );
    // only a line-leading `#` comments; `#` has no meaning inside a
    // definition body, so a mid-line `#` still errors as query text
    assert!(parse_defs("def &a: /x # trailing;\n").is_err());
}

/// Unparsing is a fixpoint: parse → unparse → parse → unparse is
/// stable, across the syntax surface.
#[test]
fn unparse_fixpoint() {
    let queries = [
        "/row[::Age >= 18] @| count",
        "//book[::pages > 200]:::ident",
        "//*<block>[:index = 2][1..3]",
        "/items/*[/price:: * /qty:: > 15]/name::",
        "/a || /b::x | upper @| join(\", \")",
        "/row | .Pclass(::Pclass) @|{.Pclass} top(2, ::Fare) | %($.Pclass; ::Name)",
        "/row | .who | [$THREAD mod 2 = 1] | $.who",
        "/row | .a(::x) | %. @| [2..-1]",
        "/row | .(::x) | .b(::y) | %%.",
        "/users/* | .total(/orders/*/amt:: @| sum) | $.total",
        "//user <=> //order[::uid = $$0::id && ::amt > $$0::limit]",
        "//p[!(::a = 1 || ::b = 2)]",
        "/x | s/foo/bar/g | trim",
        "/x | (:index + 1) * 3",
        "/x[- :index = -2]",
        ":::n-rows",
        "//(/^ch[0-9]+$/)/*.rs",
        "/row | [::name == (/^(\\w+), (\\w+)/)] | %(surname = $1; title = $2)",
        "/row | ::fare | .m@[-2..0](mean) | $.m",
        "/row | ::fare | .k(::class) | .s@{.k}[..0](sum) | $.s",
        "/row | ::fare | .now @| shift(1, ::class) | $.now - $_",
        "/row | ::fare | .p@[-1]($_ ?? 0) | $_ - $.p",
        "/row | \"${::name} (${::age})\" @| join(\", \")",
        "/row | ::fare | .f | \"fare \\$${$.f}, doubled ${$_ * 2}\"",
        "//h2>>p:: @| join(\" \")",
        "//aside<<?*:::tag || //a[1]>>!p",
        "/row | .d(::dept) | .m(^/row[::dept = $.d]::pay @| mean) | $.m - $$__",
        "/users/* <=> /orders/*[/uid:: = $$0/id::] | %(::name; amt = $$1/amt::)",
        "/tracks/* | %(::title; artist = ::album_id-->::artist_id-->::name)",
        "/invoices/* | ::qty * ::track_id-->::price | .customer(::customer) @|{.customer} sum",
        // Round-trip regressions (2026-07-21 review): constant and
        // operand commands keep their parens; a quoted dot-leading
        // string stays a constant topic; quoted trait names reprint
        // quoted; `<-` keeps its axis before a digit-led matcher; a
        // dash-led name after the sibling step `<` reprints quoted
        // (spaced, `<` would be the comparison).
        "/a | (3)",
        "/a | (now())",
        "/a | (- 3)",
        "/a | (@_)",
        "/files | \".gitignore\"",
        "//x<\"my trait\">",
        "//a <- 3",
        "//a<\"-x\"",
        "//a<-3",
        // Path-position splices: the expansions must
        // themselves round-trip.
        "def &clean: (<-a->b); /x&clean+ @| count",
        "def &g: /a || /b; /x&g{2}",
        "def &p: /price::; //row[&p > 10]::name",
        "def &vis: [::style !== (/none/)]; //div&vis/h3::",
        // a negation written bare before a comparison takes its
        // atom, and prints as it was written
        "def &vis: [!::hidden = 1]; //div&vis/h3::",
        "def &vis: [!(::hidden = 1)]; //div&vis/h3::",
    ];
    for q in queries {
        let once = exp(q);
        let twice = exp(&once);
        assert_eq!(once, twice, "not a fixpoint for {q}");
    }
}

#[test]
fn rounded_fragment_and_parameter_spellings() {
    // `(=name)` calls a fragment, `(=name!)` a macro, `_col` reads a
    // definition's parameter (draft 166) — each canonicalizing to the
    // sigil.
    assert_eq!(exp("def &load: | ::a; /* | (=load)"), "/* | ::a");
    assert_eq!(exp("def &f($c): | _c; /* | (=f)(::a)"), "/* | ::a");
    assert_eq!(exp("def &f(_c): | $c; /* | &f(::a)"), "/* | ::a");
}

#[test]
fn rounded_hole_with_a_parameter() {
    // `"(_(_c))"` is `"${$c}"` — the hole's dollar and the parameter's,
    // both in their value-side digraph.
    assert_eq!(
        exp(r#"def &f($c): | "x=${$c}"; /* | &f(::a)"#),
        exp(r#"def (=f)(_c): | "x=(_(_c))"; /* | (=f)(::a)"#)
    );
}

/// A form parameter stands where the form it binds would stand
/// (spec: Fragments, call by name): as a literal count, as a slice
/// bound, as a group's key and as a bare record field — each read at
/// the invocation as if written there.
#[test]
fn a_parameter_stands_where_the_form_it_binds_stands() {
    let err = |q: &str| expand(q, &Defs::default()).unwrap_err().to_string();
    // a literal count
    assert_eq!(
        exp("def &top($n): @| first($n); /row @| &top(3)"),
        "/row @| first(3)"
    );
    // a slice bound, either side, both sides, in a step's predicate
    assert_eq!(exp("def &f($n): @| [..$n]; /row @| &f(2)"), "/row @| [..2]");
    assert_eq!(
        exp("def &f($n): @| [1..$n]; /row @| &f(2)"),
        "/row @| [1..2]"
    );
    assert_eq!(exp("def &f($n): @| [$n..]; /row @| &f(2)"), "/row @| [2..]");
    assert_eq!(
        exp("def &f($a, $b): @| [$a..$b]; /row @| &f(2, 3)"),
        "/row @| [2..3]"
    );
    assert_eq!(
        exp("def &g($n): /row[..$n]; &g(2) | ::title"),
        "/row[..2] | ::title"
    );
    assert!(
        err("def &f($n): @| [..$n]; /row @| &f(::x)").contains("slice bound"),
        "{}",
        err("def &f($n): @| [..$n]; /row @| &f(::x)")
    );
    // a group's key and a bare record field, named by the bound form
    assert_eq!(
        exp("def &per($key): | .k($key) @|{.k} count; /row | &per(::genre)"),
        "/row | .k(::genre) @|{.k} count"
    );
    assert_eq!(
        exp("def &card($extra): | %(::title; $extra); /row | &card(::year)"),
        "/row | %(::title; ::year)"
    );
    // the convention holds at the invocation: a collision, a value
    // with no name
    assert!(
        err("def &card($extra): | %(::title; $extra); /row | &card(::title)").contains("twice")
    );
    assert!(
        err("def &card($extra): | %(::title; $extra); /row | &card(::year + 1)")
            .contains("needs a name")
    );
}

/// A predicate fragment after a pipe expands to its brackets written
/// there (ruling 2026-11-22), and a bracket whose parameter is bound
/// to a position is that position.
#[test]
fn a_predicate_fragment_after_a_pipe_expands_to_its_brackets() {
    let err = |q: &str| expand(q, &Defs::default()).unwrap_err().to_string();
    assert_eq!(
        exp("def &vis: [::x > 1]; /row @| &vis | ::id"),
        "/row @| [::x > 1] | ::id"
    );
    assert_eq!(
        exp("def &two: [::x > 1][::y < 5]; /row @| &two"),
        "/row @| [::x > 1 && ::y < 5]"
    );
    assert_eq!(
        exp("def &two: [::x > 1][::y < 5]; /row | &two"),
        "/row @| [::x > 1 && ::y < 5]"
    );
    assert_eq!(
        exp("def &min($n): [::price > $n]; /row @| &min(10)"),
        "/row @| [::price > 10]"
    );
    assert_eq!(exp("def &first: [1]; /row @| &first"), "/row @| [1]");
    assert_eq!(
        exp("def &upto($n): [..$n]; /row @| &upto(2)"),
        "/row @| [..2]"
    );
    assert_eq!(exp("def &nth($n): [$n]; /row @| &nth(2)"), "/row @| [2]");
    assert_eq!(exp("def &nth($n): [$n]; /row&nth(2)::"), "/row[2]::");
    assert_eq!(
        exp("macro &big($col): q([$col > 400]); /row @| &big(::pages)"),
        "/row @| [::pages > 400]"
    );
    let e = err("def &first: [1]; /row | &first");
    assert!(
        e.contains("is an ordinal predicate ('[1]'), and after '|' a bracket is a condition"),
        "{e}"
    );
    let e = err("def &mix: [::x > 1][2]; /row @| &mix");
    assert!(
        e.contains("each selection is written after its own pipe, '@| [cond] @| [n]'"),
        "{e}"
    );
}

/// A predicate fragment whose bracket holds a short comparison is
/// read where it stands (the review of 2026-11-23; ruling
/// 2026-11-22: "@| &pred should work exactly like pred's actual
/// expansion in that position"). After a pipe and in a value's
/// bracket the subject is the topic; at a step it is a node, and the
/// step's refusal names the fragment. The definition itself was
/// refused, by the step's rule.
#[test]
fn a_short_comparison_in_a_predicate_fragment_is_read_where_it_stands() {
    assert_eq!(
        exp(r#"def &p: [> "p"]; /* | ::tags @| &p"#),
        exp(r#"/* | ::tags @| [> "p"]"#)
    );
    assert_eq!(
        exp(r#"def &p: [> "p"]; /* | ::tags @| &p"#),
        r#"/* | ::tags @| [$_ > "p"]"#
    );
    assert_eq!(
        exp(r#"def &p: [> "p"]; /* | ::tags | &p"#),
        r#"/* | ::tags @| [$_ > "p"]"#
    );
    assert_eq!(exp("def &p($m): [> $m]; = 5 @| &p(3)"), "= 5 @| [$_ > 3]");
    assert_eq!(
        exp("def &p: [> 1][< 9]; = 5 @| &p"),
        "= 5 @| [$_ > 1 && $_ < 9]"
    );
    assert_eq!(
        exp("def &p: [> 1]; = 5 @| [&p && < 9]"),
        "= 5 @| [($_ > 1) && $_ < 9]"
    );
    for q in [r#"def &p: [> "p"]; /*&p"#, r#"def &p: [> "p"]; /*[&p]"#] {
        let e = expand(q, &Defs::default()).unwrap_err().to_string();
        assert!(
            e.contains(r#"'&p': '[> "p"]' at a step: the short comparison compares a value"#),
            "{q}: {e}"
        );
    }
    // a fragment that names its subject is as it was, at both sites
    assert_eq!(exp("def &p: [::n > 1]; /*&p"), "/*[::n > 1]");
    assert_eq!(exp("def &p: [::n > 1]; /* @| &p"), "/* @| [::n > 1]");
}

/// The short comparison's refusal at a step quotes the bracket as it
/// was written: the print is canonical, and `[*= "x"]` was told as
/// '[== *"x"*]', which nobody wrote.
#[test]
fn the_short_comparisons_refusal_quotes_what_was_written() {
    let refused = |q: &str| expand(q, &Defs::default()).unwrap_err().to_string();
    let e = refused(r#"/a[*= "x"]"#);
    assert!(
        e.contains(r#"'[*= "x"]' at a step"#) && e.contains(r#"'[:: *= "x"]'"#),
        "{e}"
    );
    let e = refused(r#"/a[!*= "x"]"#);
    assert!(e.contains(r#"'[!*= "x"]' at a step"#), "{e}");
    let e = refused("/a[> 3]");
    assert!(
        e.contains("'[> 3]' at a step") && e.contains("'[:: > 3]'"),
        "{e}"
    );
}

/// A thread filter right after a written list is refused in both
/// its spellings (ruling 2026-11-24: the plain `| [cond]` gets the
/// guard of its canonical twin `@| [cond]`), the plain one named as
/// it was written; so no expansion prints one. A head the data
/// decides prints the canonical form. (The plain spelling answered,
/// and printed with its plain pipe since the canonical one did not
/// read back.)
#[test]
fn a_filter_after_a_written_list_is_refused_in_both_spellings() {
    let refused = |q: &str| expand(q, &Defs::default()).unwrap_err().to_string();
    let e = refused("= (@(1;2;3) | [> 1])");
    assert!(
        e.contains(
            "'(@(1; …) | [$_ > 1])': a list written there is one thread, and a bracket after \
             a pipe selects among threads; the bracket on the list reads it, \
             '@(1; …)[$_ > 1]', and '| ... @| [$_ > 1]' opens it into threads first"
        ),
        "{e}"
    );
    for q in ["= (@(1;2;3) @| [> 1])", "= (@_ | [> 1])"] {
        let e = refused(q);
        assert!(e.contains("a list written there is one thread"), "{q}: {e}");
    }
    assert_eq!(
        exp("/* | (::tags | [count > 2])"),
        "/* | (::tags @| [(count) > 2])"
    );
}
