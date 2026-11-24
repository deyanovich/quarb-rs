//! The statistics round (lang/TODO.md): standard scores, the sample
//! dispersion, the elementary and keyness scalars, the diversity
//! aggregates, and the association aggregates — each in the query,
//! not only in the stdlib's arithmetic.

use quarb::{QueryResult, Value};

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"n":[2,4,6],
            "p":[{"x":1,"y":2},{"x":2,"y":4},{"x":3,"y":6}],
            "g":[{"k":"a","x":1,"y":2},{"k":"a","x":2,"y":4},
                 {"k":"b","x":1,"y":5},{"k":"b","x":2,"y":3}],
            "c":[1,1],
            "w":["a","a","b","b","c","c"],
            "parts":[{"n":4,"size":10},{"n":0,"size":10}],
            "z":[{"t":1.0,"c":0.0},{"t":0.0,"c":2.0}],
            "gold":[{"g":"per","p":"per","hit":true,"found":true},
                    {"g":"per","p":"loc","hit":true,"found":false},
                    {"g":"loc","p":"loc","hit":false,"found":true},
                    {"g":"loc","p":"loc","hit":false,"found":false}]}"#,
    )
    .unwrap()
}

fn values(q: &str) -> Vec<String> {
    match quarb::run(q, &doc()).unwrap() {
        QueryResult::Values(vs) => vs.iter().map(Value::to_string).collect(),
        _ => panic!("expected values"),
    }
}

fn floats(q: &str) -> Vec<f64> {
    values(q)
        .iter()
        .map(|s| {
            s.parse::<f64>()
                .unwrap_or_else(|_| panic!("not a number: {s}"))
        })
        .collect()
}

fn close(a: &[f64], b: &[f64]) {
    assert_eq!(a.len(), b.len(), "{a:?} vs {b:?}");
    for (x, y) in a.iter().zip(b) {
        assert!((x - y).abs() < 1e-9, "{a:?} vs {b:?}");
    }
}

#[test]
fn zscore_standardizes_the_context() {
    // 2, 4, 6: sample sd 2 → −1, 0, 1; population scores sum to 0
    // and agree with the arithmetic spelled out.
    close(&floats("/n/* | :: @| zscore(--sample)"), &[-1.0, 0.0, 1.0]);
    let pop = floats("/n/* | :: @| zscore");
    assert!(pop.iter().sum::<f64>().abs() < 1e-12);
    let sd = (8.0f64 / 3.0).sqrt();
    close(&pop, &[-2.0 / sd, 0.0, 2.0 / sd]);
    // A partition key standardizes within each key.
    close(
        &floats("/g/* | ::x @| zscore(::k)"),
        &[-1.0, 1.0, -1.0, 1.0],
    );
    close(
        &floats("/g/* | ::x @| zscore(::k; --sample)"),
        &[
            -1.0 / 2f64.sqrt(),
            1.0 / 2f64.sqrt(),
            -1.0 / 2f64.sqrt(),
            1.0 / 2f64.sqrt(),
        ],
    );
    // No spread: null (printed empty) throughout.
    assert_eq!(values("/c/* | :: @| zscore"), ["", ""]);
    // It rides `@|` only.
    let e = quarb::run("/n/* | :: | zscore", &doc()).unwrap_err();
    assert!(
        e.to_string()
            .contains("'zscore' takes the whole context: write '@| zscore'"),
        "{e}"
    );
    let e = quarb::run("/n/* | :: @| zscore(2)", &doc()).unwrap_err();
    assert!(e.to_string().contains("sample"), "{e}");
}

#[test]
fn sample_dispersion() {
    close(&floats("/n/* | :: @| stddev(--sample)"), &[2.0]);
    close(&floats("/n/* | :: @| stddev"), &[(8.0f64 / 3.0).sqrt()]);
    close(&floats("/n/* | :: @| variance(--sample)"), &[4.0]);
    // Per group of records, with the group projection.
    assert_eq!(
        values("/g/* | %(k = ::k; x = ::x) | .k($_:k) @|{.k} variance(--sample --of=:x)"),
        ["0.5", "0.5"]
    );
    let e = quarb::run("/n/* | :: @| stddev(2)", &doc()).unwrap_err();
    assert!(e.to_string().contains("sample"), "{e}");
}

#[test]
fn elementary_and_keyness_scalars() {
    assert_eq!(values("/n/* | :: | pow(2)"), ["4", "16", "36"]);
    close(&floats("/n/* | :: | log(2)"), &[1.0, 2.0, 6f64.log2()]);
    close(&floats("/n/* | :: | sqrt | round(3)"), &[1.414, 2.0, 2.449]);
    assert_eq!(
        values("/n/* | %(e = (:: | exp | log | round(6)))")[0],
        "%(e = 2.0)"
    );
    // The expression form takes the base as the topic.
    assert_eq!(
        values("/n/* | %(p = pow(::; 2))"),
        ["%(p = 4)", "%(p = 16)", "%(p = 36)"]
    );
    // 10 of 1000 against 2 of 1000.
    assert_eq!(
        values("/n/*[:: = 2] | %(g = ((:: * 5) | loglik(1000; 2; 1000) | round(3)))"),
        ["%(g = 5.822)"]
    );
    // Over a record topic, the arguments are the record's fields —
    // the call form reads the enclosing thread, not the piped value.
    assert_eq!(
        values(
            "/n/*[:: = 2] | %(a = :: * 5; na = 1000; b = 2; nb = 1000) \
             | %(g = (loglik(:a; :na; :b; :nb) | round(3)))"
        ),
        ["%(g = 5.822)"]
    );
    assert_eq!(
        values(r#"/p/* | %(s = "kitten"; t = "sitting") | %(d = levenshtein(:s; :t))"#)[0],
        "%(d = 3)"
    );
    assert_eq!(
        values("/n/*[:: = 2] | %(g = (loglik(:: * 5; 1000; 2; 1000) | round(3)))"),
        ["%(g = 5.822)"]
    );
    assert_eq!(
        values("/n/*[:: = 2] | %(x = ((:: * 5) | chi2(1000; 2; 1000) | round(2)))"),
        ["%(x = 5.37)"]
    );
}

#[test]
fn diversity_aggregates() {
    close(&floats("/c/* | :: @| entropy"), &[1.0]);
    close(&floats("/c/* | :: @| yule_k"), &[0.0]);
    close(&floats("/w/* | :: @| mtld(0.5)"), &[2.0]);
    // Over a grouped count table: counts are the group sizes.
    close(
        &floats("/w/* | :: | .w($_) @|{.w} count @| entropy"),
        &[3f64.log2()],
    );
}

#[test]
fn association_aggregates() {
    close(&floats("/p/* @| corr(::x; ::y)"), &[1.0]);
    close(
        &floats("/p/* | %(x = ::x; y = ::y) @| corr(:x; :y)"),
        &[1.0],
    );
    close(&floats("/p/* @| spearman(::x; ::y)"), &[1.0]);
    close(&floats("/p/* @| cosine(::x; ::y)"), &[1.0]);
    // Per group on the plain pipe: a rises, b falls.
    close(
        &floats("/g/* | .k(::k) @|{.k} corr(::x; ::y)"),
        &[1.0, -1.0],
    );
    close(
        &floats("/g/* | %(k = ::k; x = ::x; y = ::y) | .k($_:k) @|{.k} corr(:x; :y)"),
        &[1.0, -1.0],
    );
    let e = quarb::run("/p/* @| corr(::x)", &doc()).unwrap_err();
    assert!(e.to_string().contains("two"), "{e}");
}

#[test]
fn collocation_scalars() {
    // A pair of twenty in a million tokens, words of a hundred and
    // two hundred: MI = log2(1000); the pipe form takes the pair's
    // count as the value, the expression form all four.
    close(
        &floats("/n/*[:: = 2] | :: * 10 | mi(100; 200; 1000000)"),
        &[1000f64.log2()],
    );
    close(
        &floats("/n/*[:: = 2] | %(m = mi(:: * 10; 100; 200; 1000000)) | :m"),
        &[1000f64.log2()],
    );
    close(
        &floats("/n/*[:: = 2] | :: * 10 | t_score(100; 200; 1000000)"),
        &[(20.0 - 0.02) / 20f64.sqrt()],
    );
    close(&floats("/n/*[:: = 2] | :: | log_dice(2; 2)"), &[14.0]);
    assert_eq!(values("/n/*[:: = 2] | :: | mi(0; 200; 1000000)"), [""]);
}

#[test]
fn distance_dispersion_and_agreement() {
    close(&floats("/z/* @| delta(::t; ::c)"), &[1.5]);
    close(&floats("/parts/* @| dp(::n; ::size)"), &[0.5]);
    // κ over labels, precision and recall over truthiness, and the
    // per-group form on the plain pipe.
    close(&floats("/gold/* @| kappa(::g; ::p)"), &[0.5]);
    close(&floats("/gold/* @| precision(::hit; ::found)"), &[0.5]);
    close(&floats("/gold/* @| recall(::hit; ::found)"), &[0.5]);
    close(&floats("/gold/* @| f1(::hit; ::found)"), &[0.5]);
    // The "per" group agrees on half its pairs with a chance
    // agreement of a half: κ = 0; the "loc" group names one category
    // on both sides: null.
    assert_eq!(
        values("/gold/* | .g(::g) @|{.g} kappa(::g; ::p)"),
        ["0.0", ""]
    );
}

/// A bare association in a body reads the body's context, as `count`
/// does there (ruling 2026-11-22: "(a) as you recommend, in 0.73"):
/// both operands are its keys, as the inventory writes it,
/// `corr{stream}(a; b)`. Until 0.73 the call form took the first key
/// for a topic to ride, the command was left one key, and the field
/// answered null without a word, through a spelling the parser
/// refuses when it is written out.
#[test]
fn a_bare_association_in_a_body_reads_its_context() {
    // a record's field after the aggregation pipe, the piped
    // spelling beside it
    close(&floats("/p/* @| %(r = corr(::x; ::y)) | :r"), &[1.0]);
    close(&floats("/p/* @| %(r = ($_ | corr(::x; ::y))) | :r"), &[1.0]);
    close(
        &floats("/p/* @| %(r = spearman(::x; ::y); n = count) | :r"),
        &[1.0],
    );
    close(&floats("/p/* @| (corr(::x; ::y))"), &[1.0]);
    // per partition under a fold: a rises, b falls
    close(
        &floats("/g/* | .k(::k) @|{.k} %(r = corr(::x; ::y)) | :r"),
        &[1.0, -1.0],
    );
    // an aggregate push's body, and records with their fields as keys
    close(&floats("/p/* | .r@(corr(::x; ::y)) @| $.r"), &[1.0]);
    close(
        &floats("/p/* | %(x = ::x; y = ::y) @| %(r = cosine(:x; :y)) | :r"),
        &[1.0],
    );
    // it is the piped form, and prints as it
    assert_eq!(
        quarb::expand("/p/* @| %(r = corr(::x; ::y))", &quarb::Defs::default()).unwrap(),
        "/p/* @| %(r = ($_ | corr(::x; ::y)))"
    );
    // the keys are held to what the piped command takes
    let e = quarb::run("/p/* @| %(r = corr(::x))", &doc()).unwrap_err();
    assert!(
        e.to_string()
            .contains("corr needs two value-expression keys"),
        "{e}"
    );
    // on one thread it pairs one read with one read, which is no
    // association: null, as `| corr(::x; ::y)` is there
    assert_eq!(
        values("/p/* | %(r = corr(::x; ::y)) @| [1]"),
        ["%(r = null)"]
    );
}

/// An association after the aggregation pipe that pairs nothing
/// because its reads are lists says so, as the numeric reducers do
/// over a stream of lists (ruling 2026-11-22: "1. refuse, as you
/// recommend"): at the top level over list values, and in a body fed
/// its context, where the one thread reads its members' list. There
/// the pairing took each key's first member's value, one pair for the
/// whole partition, and answered null without a word. What pairs a
/// number keeps its answer; texts and a single pair stay null.
#[test]
fn an_association_whose_reads_are_lists_says_so() {
    let refused = |q: &str| quarb::run(q, &doc()).unwrap_err().to_string();
    // list values at the top level
    let e =
        refused("= @(%(a = @(1; 2); b = @(3; 4)); %(a = @(5); b = @(6))) | ... @| corr(:a; :b)");
    assert!(
        e.contains("corr: the reads are lists, not numbers")
            && e.contains(
                "a thread that holds two lists pairs their items as a table's columns, \
                 '| %(a = :a; b = :b) | # | corr(:a; :b)'"
            ),
        "{e}"
    );
    // a body fed its context, under a fold and without one
    let e = refused("/g/* | .k(::k) @|{.k} %(r = ($_ @| corr(::x; ::y)))");
    assert!(e.contains("corr: the reads are lists, not numbers"), "{e}");
    let e = refused("/p/* @| %(r = ($_ @| spearman(::x; ::y)))");
    assert!(
        e.contains("spearman: the reads are lists, not numbers"),
        "{e}"
    );
    // the two spellings it points at
    close(
        &floats("/g/* | .k(::k) @|{.k} %(r = ($_ | corr(::x; ::y))) | :r"),
        &[1.0, -1.0],
    );
    close(&floats("/p/* @| (@@_ | ... @| corr(::x; ::y))"), &[1.0]);
    // a thread whose read is a list is skipped beside threads that
    // read numbers
    close(
        &floats(
            "= @(%(a = @(1; 2); b = @(3; 4)); %(a = 5; b = 6); %(a = 6; b = 8); %(a = 7; b = 9)) \
             | ... @| corr(:a; :b)",
        ),
        &[0.9819805060619659],
    );
    // no list, no refusal: a text, or one pair, is null as before
    let null = |q: &str| match quarb::run(q, &doc()).unwrap() {
        QueryResult::Values(vs) => vs.len() == 1 && matches!(vs[0], Value::Null),
        _ => false,
    };
    assert!(null(r#"/p/* | %(x = ::x; y = "t") @| corr(:x; :y)"#));
    assert!(null("/p/*[1] @| corr(::x; ::y)"));
}
