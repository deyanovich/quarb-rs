//! End-to-end tests: queries run through the engine against parsed
//! CSV tables.

use quarb_csv::CsvAdapter;

const DOC: &str = "\
name,dept,age,salary
Ada,eng,36,120000
Bo,sales,17,45000
Cy,eng,64,95000
Dee,\"ops, misc\",41,
";

fn nodes(query: &str) -> Vec<String> {
    let adapter = CsvAdapter::parse(DOC).unwrap();
    match quarb::run(query, &adapter).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| adapter.locator(n)).collect(),
        quarb::QueryResult::Values(_) => panic!("expected nodes"),
    }
}

fn values(query: &str) -> Vec<String> {
    let adapter = CsvAdapter::parse(DOC).unwrap();
    match quarb::run(query, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    }
}

#[test]
fn rows_and_columns() {
    assert_eq!(nodes("/row").len(), 4);
    assert_eq!(values("//row @| count"), vec!["4"]);
    assert_eq!(nodes("/row[2]"), vec!["/row[2]"]);
    assert_eq!(nodes("/row[-1]"), vec!["/row[4]"]);
    assert_eq!(values("/row[1]::name"), vec!["Ada"]);
    // a quoted cell keeps its embedded comma
    assert_eq!(values("/row[4]::dept"), vec!["ops, misc"]);
    // table shape
    assert_eq!(values("^:::n-rows"), vec!["4"]);
    assert_eq!(values("^:::columns"), vec!["name, dept, age, salary"]);
}

#[test]
fn filtering_and_arithmetic() {
    assert_eq!(values("/row[::age > 35]::name"), vec!["Ada", "Cy", "Dee"]);
    assert_eq!(
        values(r#"/row[::dept = "eng" && ::age < 40]::name"#),
        vec!["Ada"]
    );
    // computed comparison over cells
    assert_eq!(values("/row[::salary div ::age > 3000]::name"), vec!["Ada"]);
    // computed column, aggregated
    assert_eq!(
        values("/row[::dept = \"eng\"] | .(::salary + 0) | $. @| sum"),
        vec!["215000"]
    );
}

#[test]
fn missing_values() {
    // Dee's salary cell is empty: the property is null
    assert_eq!(values("/row[::name = \"Dee\"]::salary"), vec![""]);
    // ... which numeric aggregates skip (pandas' NaN behavior)
    assert_eq!(values("/row::salary @| mean"), vec!["86666.66666666667"]);
    assert_eq!(values("/row::salary @| count"), vec!["4"]);
    // ... and truthiness filters (dropna)
    assert_eq!(values("/row[::salary]::name @| count"), vec!["3"]);
    // ... and null propagates through arithmetic
    assert_eq!(values("/row[::name = \"Dee\"] | ::salary * 2"), vec![""]);
    // default(v) fills the hole (pandas fillna); non-nulls pass
    assert_eq!(
        values("/row[::name = \"Dee\"] | ::salary | default(0)"),
        vec!["0"]
    );
    assert_eq!(values("/row[1] | ::salary | default(0)"), vec!["120000"]);
}

#[test]
fn aggregation() {
    assert_eq!(values("/row::age @| median"), vec!["38.5"]);
    assert_eq!(values("/row::age @| max"), vec!["64"]);
    assert_eq!(values("/row::name @| sort @| first"), vec!["Ada"]);
    assert_eq!(values("/row[::dept = \"eng\"]::age @| mean"), vec!["50.0"]);
}

/// Keyed aggregates over rows: node-preserving, with missing keys
/// not competing. A CSV cell is a text, and a keyed command takes a
/// text as a text (the user's ruling of 2026-11-29): the keys are
/// read as numbers by the type on the read, `::salary<int>`.
#[test]
fn keyed_aggregates() {
    assert_eq!(
        values("/row @| max_by(::salary<int>) | ::name"),
        vec!["Ada"]
    );
    // Dee's missing salary does not compete for the minimum
    assert_eq!(values("/row @| min_by(::salary<int>) | ::name"), vec!["Bo"]);
    assert_eq!(
        values("/row @| top(2, ::age<int>) | ::name"),
        vec!["Cy", "Dee"]
    );
    assert_eq!(values("/row @| bottom(1, ::age<int>) | ::name"), vec!["Bo"]);
    // sort_by sends missing keys last
    assert_eq!(
        values("/row @| sort_by(::salary<int>) | ::name"),
        vec!["Bo", "Cy", "Ada", "Dee"]
    );
    assert_eq!(
        values("/row @| unique_by(::dept) | ::dept"),
        vec!["eng", "sales", "ops, misc"]
    );
    // keyed commands compose with selection by ordinal and projection
    assert_eq!(
        values("/row @| sort_by(::age<int>) @| [..2] | ::name"),
        vec!["Bo", "Ada"]
    );
    // ... and preserve node identity: a node result stays one
    assert_eq!(nodes("/row @| max_by(::age<int>)"), vec!["/row[3]"]);
}

/// record(...) builds a record per row; records display as strict
/// JSON, so a stream of them is JSONL.
#[test]
fn records_and_json() {
    // auto-named projections plus a named computed field
    assert_eq!(
        values(r#"/row[::dept = "eng"] | %(::name; monthly = ::salary div 12)"#),
        vec![
            "%(name = \"Ada\"; monthly = 10000.0)",
            "%(name = \"Cy\"; monthly = 7916.666666666667)"
        ]
    );
    // | json serializes any topic: strings quote, null is literal
    assert_eq!(values("/row[1]::name | json"), vec![r#""Ada""#]);
    assert_eq!(values("/row[-1]::salary | json"), vec!["null"]);
    // composes with keyed aggregates: top earner as a record
    assert_eq!(
        values("/row @| max_by(::salary<int>) | %(::name; ::salary)"),
        vec!["%(name = \"Ada\"; salary = \"120000\")"]
    );
}

/// Value-keyed grouping: list topics, keys as recallable regs,
/// reductions as separate per-thread commands.
#[test]
fn grouping() {
    // value_counts
    assert_eq!(
        values("/row | .dept(::dept) @|{.dept} count | %($.dept; n = $_)"),
        vec![
            "%(dept = \"eng\"; n = 2)",
            "%(dept = \"sales\"; n = 1)",
            "%(dept = \"ops, misc\"; n = 1)"
        ]
    );
    // groupby().mean() — and groups sort by their aggregate (the
    // null mean, per the missing-key rule, sorts last)
    assert_eq!(
        values(
            "/row::salary | .dept(::dept) @|{.dept} mean | .m | %($.dept; mean = $.m) \
             @| sort_by($.m)"
        ),
        vec![
            "%(dept = \"sales\"; mean = 45000.0)",
            "%(dept = \"eng\"; mean = 107500.0)",
            "%(dept = \"ops, misc\"; mean = null)"
        ]
    );
    // computed group keys, record-convention named
    assert_eq!(
        values("/row | .senior(::age idiv 40) @|{.senior} count | %($.senior; n = $_)"),
        vec!["%(senior = 0; n = 2)", "%(senior = 1; n = 2)"]
    );
    // a null key is a partition of its own (the fold, 2026-11-04;
    // the retired group dropped it): Dee's empty salary
    assert_eq!(
        values("/row | .salary(::salary) @|{.salary} count @| count"),
        vec!["4"]
    );
}

/// The fold by a regula runs a keyed aggregate per partition: the
/// surviving threads stand on their nodes with the key on top of
/// each thread (no ungroup; `group` retired 2026-11-04).
#[test]
fn group_members() {
    // per-group top-1 by salary; a missing key does not compete,
    // so Dee's partition (salary null) yields no thread
    assert_eq!(
        values(
            "/row | .dept(::dept) @|{.dept} top(1, ::salary<int>) \
             | %($.dept; ::name; ::salary)"
        ),
        vec![
            "%(dept = \"eng\"; name = \"Ada\"; salary = \"120000\")",
            "%(dept = \"sales\"; name = \"Bo\"; salary = \"45000\")"
        ]
    );
    // the surviving thread carries its value on, so a reduction
    // after the keyed command sees the trimmed partition
    assert_eq!(
        values(
            "/row | ::salary<int> | .dept(::dept) @|{.dept} top(1, $_) | sum \
             | %($.dept; max = $_)"
        ),
        vec![
            "%(dept = \"eng\"; max = 120000)",
            "%(dept = \"sales\"; max = 45000)"
        ]
    );
    // the fold keeps the context's typing: an unprojected one comes
    // back as nodes
    assert_eq!(
        nodes("/row | .dept(::dept) @|{.dept} top(1, ::age<int>)"),
        vec!["/row[3]", "/row[2]", "/row[4]"]
    );
    // ... and a projected one as its values
    assert_eq!(
        values("/row::name | .dept(::dept) @|{.dept} top(1, ::age<int>)"),
        vec!["Cy", "Bo", "Dee"]
    );
    // a keyed command on the plain pipe with no group before it is
    // refused with a pointer (2026-08-27): it would rank each
    // thread's single value against itself and pass everything
    // through, silently.
    let adapter = CsvAdapter::parse(DOC).unwrap();
    let e = quarb::run("/row | top(1, ::age<int>) @| count", &adapter).unwrap_err();
    assert!(e.to_string().contains("ranks a context"), "{e}");
}

/// `$THREAD` — the thread's 1-based ordinal in the context:
/// ephemeral order, unlike the tree fact `:index`. A record names
/// the field by the word.
#[test]
fn ordinal() {
    // a computed rank column after a sort
    assert_eq!(
        values("/row @| sort_by(::age<int>) | %($THREAD; ::name)"),
        vec![
            "%(THREAD = 1; name = \"Bo\")",
            "%(THREAD = 2; name = \"Ada\")",
            "%(THREAD = 3; name = \"Dee\")",
            "%(THREAD = 4; name = \"Cy\")"
        ]
    );
    // positional sampling in a per-thread filter
    assert_eq!(
        values("/row | [$THREAD mod 2 = 1] | ::name"),
        vec!["Ada", "Cy"]
    );
    // the ordinal is the position in the context at that command:
    // after a filter, survivors renumber
    assert_eq!(
        values("/row | [::dept = \"eng\"] | $THREAD + 0"),
        vec!["1", "2"]
    );
    // at a step the thread is the one taking it: the query's one
    // thread takes this step, so every row holds or none does
    assert_eq!(values("/row[$THREAD = 1] @| count"), vec!["4"]);
    assert_eq!(values("/row[$THREAD = 2] @| count"), vec!["0"]);
    // a row's own number among the step's nodes is the local ordinal
    assert_eq!(values("/row[$ord mod 2 = 1]::name"), vec!["Ada", "Cy"]);
}

/// `@| window(span[, key])` is retired (0.75, the user's ruling of
/// 2026-11-29): the windowed push reads each thread's neighbours at
/// ordinal offsets within the span, partial near the edges, and
/// files its body's answer under a name. Ages in context order: 36,
/// 17, 64, 41. (The push has its own tests in qua's
/// windowed_push.rs; these are the window's old cases, each as the
/// push that answers it.)
#[test]
fn windows() {
    let adapter = CsvAdapter::parse(DOC).unwrap();
    let retired = |q: &str| quarb::run(q, &adapter).unwrap_err().to_string();
    for q in [
        "/row | ::age @| window(-1..0) | sum",
        "/row | ::age @| window(2) | sum",
        "/row | ::age | window(-1..0)",
        "/row @| window(2..1)",
    ] {
        let e = retired(q);
        assert!(
            e.contains(
                "'@| window' is retired: the windowed push reads a thread's neighbours, \
                 '| .name@[span](body)'"
            ),
            "{q}: {e}"
        );
    }
    let e = retired("/row | ::age @| window(2) @| ungroup");
    assert!(e.contains("'@| window' is retired"), "{e}");
    let e = retired("/row @| ungroup");
    assert!(
        e.contains("'@| ungroup' is retired: it handed a window's members back"),
        "{e}"
    );
    // rolling sum of 2 (self + predecessor); partial at row 1
    assert_eq!(
        values("/row | ::age | .w@[-1..0](sum) | $.w"),
        vec!["36", "53", "81", "105"]
    );
    // expanding window: cumulative sum
    assert_eq!(
        values("/row | ::age | .w@[..0](sum) | $.w"),
        vec!["36", "53", "117", "158"]
    );
    // centered window: partial at both edges
    assert_eq!(
        values("/row | ::age | .w@[-1..1](count) | $.w"),
        vec!["2", "3", "3", "2"]
    );
    // leading window
    assert_eq!(
        values("/row | ::age | .w@[0..1](max) | $.w"),
        vec!["36", "64", "64", "41"]
    );
    // a span past the edge leaves an empty window
    assert_eq!(
        values("/row | ::age | .w@[..-1](count) | $.w"),
        vec!["0", "1", "2", "3"]
    );
    // keyed: neighbors are the nearest same-key threads, original
    // order preserved (eng, sales, eng, ops)
    assert_eq!(
        values("/row | ::age | .k(::dept) | .w@{.k}[-1..0](sum) | $.w"),
        vec!["36", "17", "100", "41"]
    );
    // the thread keeps its own topic and its registers
    assert_eq!(
        values("/row | ::age | .a | .w@[-1..0](sum) | $.w - $.a"),
        vec!["0", "36", "17", "64"]
    );
}

/// `@| shift(n[, key])` is retired at 0.76 and refused with the push
/// that replaces it. A single offset of the windowed push reads the
/// neighbour it read: the thread `n` places back in its partition
/// (a positive offset looks forward, null past the edge), filed
/// under a name, the thread keeping its own topic.
#[test]
fn the_push_reads_the_neighbour_shift_read() {
    let adapter = CsvAdapter::parse(DOC).unwrap();
    let refused = quarb::run("/row | ::age @| shift(1)", &adapter)
        .unwrap_err()
        .to_string();
    assert!(refused.contains("'@| shift' is retired"), "{refused}");
    assert_eq!(
        values("/row | ::age | .p@[-1]($_) | $.p"),
        vec!["", "36", "17", "64"]
    );
    assert_eq!(
        values("/row | ::age | .p@[1]($_) | $.p"),
        vec!["17", "64", "41", ""]
    );
    // the diff idiom: row-over-row delta (null at the edge)
    assert_eq!(
        values("/row | ::age | .p@[-1]($_) | $_ - $.p"),
        vec!["", "-19", "47", "-23"]
    );
    // keyed: the previous same-key thread (eng, sales, eng, ops)
    assert_eq!(
        values("/row | ::age | .k(::dept) | .p@{.k}[-1]($_) | $.p"),
        vec!["", "", "36", ""]
    );
}

/// `"text ${expr} text"` — interpolated strings: holes evaluate in
/// the current scope and splice as text; null splices as empty; a
/// hole-free double-quoted string stays a plain literal.
#[test]
fn interpolation() {
    assert_eq!(
        values(r#"/row[..2] | "${::name} is ${::age}""#),
        vec!["Ada is 36", "Bo is 17"]
    );
    // full expressions in holes; register recall; \$ escapes
    assert_eq!(
        values(r#"/row[1] | ::salary | .s | "\$${$.s}, monthly \$${$_ idiv 12}""#),
        vec!["$120000, monthly $10000"]
    );
    // null splices as empty (Dee's salary is missing)
    assert_eq!(values(r#"/row[-1] | "[${::salary}]""#), vec!["[]"]);
    // a hole-free double-quoted string is an ordinary literal
    assert_eq!(values(r#"/row[::dept = "eng"] @| count"#), vec!["2"]);
    // interpolations work as function arguments
    assert_eq!(
        values(r#"/row[1] | %(who = "${::name}/${::dept}")"#),
        vec!["%(who = \"Ada/eng\")"]
    );
}

/// The `^` anchor is semantic: inside a subcontext body it reaches
/// back to the arbor root, so a per-thread computation can consult
/// the whole table (a share-of-total column).
#[test]
fn root_anchor_in_subcontexts() {
    assert_eq!(
        values(
            "/row | .dept(::dept) @|{.dept} count | .n | .t(^/row @| count) | $.n * 100 idiv $.t"
        ),
        vec!["50", "25", "25"]
    );
    // at the top level the anchor is inert (root is already the
    // start), and it round-trips through the unparser
    assert_eq!(values("^/row @| count"), vec!["4"]);
}

/// Procedural macros end to end: the body computes over argument
/// forms at expansion time, and the spliced text runs against the
/// table.
#[test]
fn macros_end_to_end() {
    // describe: one stanza per column argument, auto-joined
    assert_eq!(
        values(
            r#"macro &describe(@cols):
                 /cols/* | .k(/projection::key)
                         | "| .${$.k}-mean(/row${::form} @| mean)";
               ^ | &describe(::age, ::salary) | %."#
        ),
        vec!["%(age-mean = 39.5; salary-mean = 86666.66666666667)"]
    );
    // a computed splice parameterizes a filter at expansion time
    assert_eq!(
        values(r#"macro &odd($n): ^ | "| [\$THREAD mod ${$n} = 1]"; /row | &odd(2) | ::name"#),
        vec!["Ada", "Cy"]
    );
}

/// Data-aware macros (`&name!`): the body reads the dataset —
/// mounted as `/data` — at expansion time. Outside a hole a
/// parameter is the argument form (`| $col` projects the data by
/// it); inside a hole it splices as text.
#[test]
fn data_aware_macros() {
    // the pivot: distinct key values, read from the data, become
    // one generated count column each
    assert_eq!(
        values(
            r#"macro &pivot!($col):
                 /data/row[::age < 40] | $col @| unique
                   | "| .n-${$_}(/row[${$col} = \"${$_}\"] @| count)";
               ^ | &pivot!(::dept) | %."#
        ),
        vec!["%(n-eng = 2; n-sales = 1)"]
    );
    // the form binding also filters the data at expansion time
    assert_eq!(
        values(
            r#"macro &max!($col):
                 /data/row | $col @| max | "| \"${$_}\"";
               ^ | &max!(::age)"#
        ),
        vec!["64"]
    );
}

/// The shapes of `shift` and of the commands that take a range.
#[test]
fn window_shapes() {
    let err = |q: &str| {
        let adapter = CsvAdapter::parse(DOC).unwrap();
        quarb::run(q, &adapter).unwrap_err().to_string()
    };
    // `| shift(n)` stands on a value (a list, a record, an indexed
    // table move their values, draft 166); a number has none to move
    assert!(
        err("/row | ::age | shift(1)")
            .contains("shift moves the values of a list, a record or a table")
    );
    // after the aggregation pipe it is retired, whatever its operands
    assert!(err("/row @| shift()").contains("'@| shift' is retired"));
    // a range argument is `substr`'s span or a rank band on the
    // commands that select by rank; a reduction takes none
    assert!(err("/row @| sum(1..2)").contains("no range operand"));
    let adapter = CsvAdapter::parse(DOC).unwrap();
    assert!(quarb::run("/row @| top(1..2; ::age<int>)", &adapter).is_ok());
}

/// `%.` — the register as a record: the named view, one field per
/// name in first-push order, latest value per name; unnamed regs
/// are invisible to it.
#[test]
fn the_fields_push_takes_a_record() {
    let adapter = CsvAdapter::parse(DOC).unwrap();
    let err = quarb::run("/row | ::age | .% | %.", &adapter)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("the fields push '| .%' takes a record topic, not text"),
        "{err}"
    );
    let err = quarb::run("/row | .% | %.", &adapter)
        .unwrap_err()
        .to_string();
    assert!(err.contains("not a node with no topic"), "{err}");
}

#[test]
fn register_record_view() {
    // multi-column output: pushes become fields
    assert_eq!(
        values("/row[::age > 35] | .name(::name) | .age(::age) | %."),
        vec![
            "%(name = \"Ada\"; age = \"36\")",
            "%(name = \"Cy\"; age = \"64\")",
            "%(name = \"Dee\"; age = \"41\")"
        ]
    );
    // a group's key regs are already named: %. after a reduction
    // labels the row without %()
    assert_eq!(
        values("/row | .dept(::dept) @|{.dept} count | .n | %."),
        vec![
            "%(dept = \"eng\"; n = 2)",
            "%(dept = \"sales\"; n = 1)",
            "%(dept = \"ops, misc\"; n = 1)"
        ]
    );
    // unnamed regs are skipped; a repointed name keeps its place
    // and carries the latest value
    assert_eq!(
        values("/row[1] | .a(::name) | ::dept | . | .b(::age) | .a(::salary) | %."),
        vec!["%(a = \"120000\"; b = \"36\")"]
    );
    // an empty register is an empty record
    assert_eq!(values("/row[1] | %."), vec!["%()"]);
}

/// Fragment definitions expand at parse time: query fragments,
/// parameterized fragments, pipeline fragments, and defs files.
#[test]
fn fragments() {
    assert_eq!(
        values("def &grown: /row[::age >= 18]; &grown @| count"),
        vec!["3"]
    );
    assert_eq!(
        values("def &above($col, $min): /row[$col >= $min]; &above(::salary, 100000) | ::name"),
        vec!["Ada"]
    );
    assert_eq!(
        values(
            "def &cols: | .name(::name) | .dept(::dept) | %.; \
             /row @| top(1, ::salary<int>) | &cols"
        ),
        vec!["%(name = \"Ada\"; dept = \"eng\")"]
    );
    // a def building on an earlier def
    assert_eq!(
        values(
            "def &grown: /row[::age >= 18]; \
             def &grown-eng: &grown | [::dept = \"eng\"]; \
             &grown-eng | ::name"
        ),
        vec!["Ada", "Cy"]
    );
    // arguments are forms, evaluated per thread at the splice site
    assert_eq!(
        values("def &col($c): | .v($c) | $.v; /row | &col(::age * 2) @| max"),
        vec!["128"]
    );
    // a preloaded defs table (the --defs path)
    let defs = quarb::parse_defs("def &grown: /row[::age >= 18];").unwrap();
    let adapter = CsvAdapter::parse(DOC).unwrap();
    match quarb::run_with_defs("&grown @| count", &defs, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => assert_eq!(vs[0].to_string(), "3"),
        _ => panic!("expected values"),
    }
}

/// `$1` … `$9` — regex captures: a successful `=~` in a filter
/// command binds its groups for the rest of the pipeline.
#[test]
fn captures() {
    // extract, then use as fields (Perl's match-then-harvest)
    assert_eq!(
        values(r#"/row | [::dept == (/^(\w+)s$/)] | %(stem = $1; ::name)"#),
        vec!["%(stem = \"sale\"; name = \"Bo\")"]
    );
    // captures reach pushes, %., and later filters
    assert_eq!(
        values(r#"/row | [::name == (/^(\w)/)] | .initial($1) | .age(::age) | %. @| [1..2]"#),
        vec![
            "%(initial = \"A\"; age = \"36\")",
            "%(initial = \"B\"; age = \"17\")"
        ]
    );
    // ... and group keys
    assert_eq!(
        values(r#"/row | [::dept == (/^(\w)/)] | .initial($1) @|{.initial} count | .n | %."#),
        vec![
            "%(initial = \"e\"; n = 2)",
            "%(initial = \"s\"; n = 1)",
            "%(initial = \"o\"; n = 1)"
        ]
    );
    // a later filter without == keeps earlier captures; an
    // unreferenced group index is null
    assert_eq!(
        values(r#"/row | [::name == (/^(\w+)$/)] | [::age > 30] | %(who = $1; g2 = $2)"#),
        vec![
            "%(who = \"Ada\"; g2 = null)",
            "%(who = \"Cy\"; g2 = null)",
            "%(who = \"Dee\"; g2 = null)"
        ]
    );
    // outside any match, captures are null (and falsy)
    assert_eq!(values("/row[1] | %(c = $1)"), vec!["%(c = null)"]);
}

/// Regression: a property projection evaluated at the arbor root
/// (NodeId 0) must not underflow the 1-based cell index. The root
/// has no cells, so the property is simply null.
#[test]
fn property_at_root_is_null() {
    use quarb::{AstAdapter, NodeId};
    let adapter = CsvAdapter::parse(DOC).unwrap();
    // Used to panic with 'attempt to subtract with overflow'
    // (debug) / silently wrap (release) in CsvAdapter::cell.
    assert!(adapter.property(NodeId(0), "age").is_none());
}

#[test]
fn tsv_and_errors() {
    let tsv = "a\tb\n1\t2\n";
    let adapter = CsvAdapter::parse_with_delimiter(tsv, b'\t').unwrap();
    match quarb::run("/row::b", &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => assert_eq!(vs.len(), 1),
        _ => panic!("expected values"),
    }
    // a ragged record reads (ruling 2026-11-06): a long row drops the
    // fields past the header, a short one fills its tail with null
    let ragged = CsvAdapter::parse("a,b\n1,2,3\n4\n").unwrap();
    match quarb::run("/row | ::b", &ragged).unwrap() {
        // the short row's b is null, the long row's extra field gone
        quarb::QueryResult::Values(vs) => {
            assert_eq!(vs.len(), 2);
            assert_eq!(vs[0].to_string(), "2");
            assert!(matches!(vs[1], quarb::Value::Null));
        }
        _ => panic!("expected values"),
    }
    match quarb::run("/row | :::n-fields", &ragged).unwrap() {
        quarb::QueryResult::Values(vs) => {
            assert_eq!(
                vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
                vec!["3", "1"]
            )
        }
        _ => panic!("expected values"),
    }
}

/// Correlated subqueries: `$$` steps a thread-scope operand out to
/// the invoking thread, so a subcontext body can mention "this
/// row's" values — the wide crosstab, groupwise transforms, and
/// share-of-group columns.
#[test]
fn correlated_subqueries() {
    // wide crosstab: one row per dept, one generated cell per
    // condition, each cell counting with THIS group's key
    assert_eq!(
        values(
            "/row | .dept(::dept) @|{.dept} first \
             | .adults(^/row[::dept = $.dept][::age >= 18] @| count) | %."
        ),
        vec![
            "%(dept = \"eng\"; adults = 2)",
            "%(dept = \"sales\"; adults = 0)",
            "%(dept = \"ops, misc\"; adults = 1)"
        ]
    );
    // groupwise transform: each row paired with its group's mean
    assert_eq!(
        values(
            "/row @| [..2] | .d(::dept) \
             | .m(^/row[::dept = $.d]::salary @| mean) | $.m"
        ),
        vec!["107500.0", "45000.0"]
    );
    // `_` is the served node inside the body — its core metadata too
    assert_eq!(
        values("/row @| [..2] | ::age | .t(^/row[:index = $$__:index]::name) | $.t"),
        vec!["Ada", "Bo"]
    );
    // a recall of a name no push made is refused at parse
    // (2026-11-04), at any level
    let e = quarb::run("/row[1] | $.x", &CsvAdapter::parse(DOC).unwrap()).unwrap_err();
    assert!(e.to_string().contains("no push '.x'"), "{e}");
    // the capsa is shared through nested bodies: `$.a` two bodies
    // down is the push the top-level pipeline made
    assert_eq!(
        values(
            "/row[1] | .a(::age) | .x(^/row[1] | .b(::dept) | .y(^/row[::age = $.a] @| count) | $.y) | $.x"
        ),
        vec!["1"]
    );
}

// A table of text defines no references: both arrows are refused
// with the value match as the remedy, never answered with nothing.
#[test]
fn arrows_are_refused_where_nothing_refers() {
    let adapter = CsvAdapter::parse(DOC).unwrap();
    for q in ["/*[1]::dept-->", "/*[1]<--(/*::dept)", "/*[1]<--"] {
        let err = quarb::run(q, &adapter).unwrap_err().to_string();
        assert!(err.contains("defines none"), "{q}: {err}");
    }
    // the value match is the working spelling
    assert_eq!(values("/*[1]::dept=>(/*::dept)::name"), ["Ada", "Cy"]);
}

/// A header that names one column twice, or leaves a name empty
/// (rulings of 2026-11-23: "rename by place with a warning", and of
/// the collision, "yes, that works"). The first column of a name
/// keeps it; each later one, and an empty name, reads as `cN`, N its
/// place counted from one, and `cN_` where the file itself has a
/// `cN`; each renamed column raises COLUMN_RENAMED at the mount. The
/// second column of a name read the first one's cell, and an empty
/// name read as the name "".
#[test]
fn a_header_that_names_a_column_twice() {
    let records = |text: &str| -> (Vec<String>, Vec<String>) {
        let _ = quarb::take_at_mount();
        let adapter = CsvAdapter::parse(text).unwrap();
        let raised: Vec<String> = quarb::take_at_mount()
            .into_iter()
            .map(|d| {
                assert_eq!(d.code, quarb::diagnostic::COLUMN_RENAMED);
                assert_eq!(d.site, "mount");
                d.message
            })
            .collect();
        let rows = match quarb::run("/row | %", &adapter).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
            quarb::QueryResult::Nodes(_) => panic!("expected values"),
        };
        (rows, raised)
    };
    // every column reads its own cell
    let (rows, raised) = records("title,author,title\nIliad,Homer,Ilias\n");
    assert_eq!(
        rows,
        [r#"%(title = "Iliad"; author = "Homer"; c3 = "Ilias")"#]
    );
    assert_eq!(
        raised,
        ["column 3 is named 'title' in the header, as column 1 is, and reads as 'c3'"]
    );
    // the file's own names win
    let (rows, raised) = records("x,x,c2\n1,2,3\n");
    assert_eq!(rows, [r#"%(x = "1"; c2_ = "2"; c2 = "3")"#]);
    assert_eq!(
        raised,
        ["column 2 is named 'x' in the header, as column 1 is, and reads as 'c2_'"]
    );
    let (rows, _) = records("c3,x,x\n1,2,3\n");
    assert_eq!(rows, [r#"%(c3 = "1"; x = "2"; c3_ = "3")"#]);
    // an empty name
    let (rows, raised) = records("title,,year\nIliad,Homer,-750\n");
    assert_eq!(rows, [r#"%(title = "Iliad"; c2 = "Homer"; year = "-750")"#]);
    assert_eq!(
        raised,
        ["column 2 has no name in the header and reads as 'c2'"]
    );
    // a header that repeats nothing says nothing
    let (_, raised) = records("title,author\nIliad,Homer\n");
    assert!(raised.is_empty(), "{raised:?}");
}
