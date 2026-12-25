//! The table work of 0.78 (the user's rulings of 2026-12-07, AS148,
//! AS142, AS143, AS144 and AS150): the fold over the rows of a
//! table, `t |{:k} cmd` (spec: The fold over the rows), which
//! collapses the rows of each partition as `@|{.k} cmd` collapses
//! the threads of one; the windowed read, `:c@{:k}[span]` (spec: The
//! windowed read), the column's cells of the row's partition at the
//! span; `rank` on both pipes (spec: Windows); the item a projector's
//! star leaves out, `-:c`; a table's cell that is a list refused; and
//! a null among the records a table is read from, a row of nulls.
//!
//! Every value held here is what the tool printed when the work was
//! built, read against the spec's sections before it was kept.

use std::path::{Path, PathBuf};

const ROWS_JSON: &str = r#"{"row":[
 {"Sex":"male","Class":1,"Age":22,"Fare":7.25},
 {"Sex":"female","Class":1,"Age":38,"Fare":71.5},
 {"Sex":"male","Class":2,"Age":26,"Fare":8.75},
 {"Sex":"female","Class":2,"Age":35,"Fare":53.1},
 {"Sex":"male","Class":1,"Age":null,"Fare":8.05}]}
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-row-fold-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rows.json"), ROWS_JSON).unwrap();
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

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args(command_line(args))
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

/// One run held to what it printed, what it said and how it ended.
fn held(dir: &Path, args: &[&str], out: &str, err: &str, good: bool) {
    assert_eq!(
        qua(dir, args),
        (out.to_string(), err.to_string(), good),
        "{args:?}"
    );
}

/// The key's columns head the answer, a partition a row, in the order
/// the partitions are first met; a record's fields are the columns
/// after the key, and a table answered by the command keeps its rows
/// under the key. A partition whose command answers nothing gives no
/// row.
#[test]
fn the_fold_reduces_each_partition() {
    let d = fixture("the-fold-reduces-each-partition");
    held(
        &d,
        &["/row/* @| # |{:Sex} count", "rows.json"],
        r#"#(@(Sex; count);
  %("male"; 3);
  %("female"; 2))"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # |{:Sex; :Class} mean(--of=:Fare)", "rows.json"],
        r#"#(@(Sex; Class; Fare);
  %("male"; 1; 7.65);
  %("female"; 1; 71.5);
  %("male"; 2; 8.75);
  %("female"; 2; 53.1))"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/row/* @| # |{:Sex} %(n = count; top = max(--of=:Fare); age = mean(--of=:Age))",
            "rows.json",
        ],
        r#"#(@(Sex; n; top; age);
  %("male"; 3; 8.75; 24.0);
  %("female"; 2; 71.5; 36.5))"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # |{:Class} #(:Sex; :Fare)", "rows.json"],
        r#"#(@(Class; Sex; Fare);
  %(1; "male"; 7.25);
  %(1; "female"; 71.5);
  %(1; "male"; 8.05);
  %(2; "male"; 8.75);
  %(2; "female"; 53.1))"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # |{:Sex} $_[:Age > 30]", "rows.json"],
        r#"#(@(Sex; Class; Age; Fare);
  %("female"; 1; 38; 71.5);
  %("female"; 2; 35; 53.1))"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # |{:Sex} count | :count", "rows.json"],
        "%(male = 3; female = 2)",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A reducer of one column answers under the column's name, one of an
/// expression under the command's, an alias under the canonical name,
/// and a column named twice in the selector is the key once.
#[test]
fn the_fold_names_its_columns() {
    let d = fixture("the-fold-names-its-columns");
    held(
        &d,
        &["/row/* @| # |{:Sex} sum(--of=:Age)", "rows.json"],
        r#"#(@(Sex; Age);
  %("male"; 48);
  %("female"; 73))"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # |{:Sex} avg(--of=:Fare)", "rows.json"],
        r#"#(@(Sex; Fare);
  %("male"; 8.016666666666667);
  %("female"; 62.3))"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # |{:Sex} mean(--of=:Fare * 2)", "rows.json"],
        r#"#(@(Sex; mean);
  %("male"; 16.033333333333335);
  %("female"; 124.6))"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # |{:Sex; :Sex} count", "rows.json"],
        r#"#(@(Sex; count);
  %("male"; 3);
  %("female"; 2))"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// An empty table answers the key's columns alone. An answer that names
/// a key column, a column the table lacks, a bracket or a pipe after the
/// selector, a regula in the selector and a topic that is no table are
/// refused, each naming the form that is meant.
#[test]
fn the_fold_refuses_what_it_cannot_partition() {
    let d = fixture("the-fold-refuses-what-it-cannot-partition");
    held(
        &d,
        &["/row/* @| # | $_[:Age > 100] |{:Sex} count", "rows.json"],
        "#(@(Sex))",
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # |{:Sex} %(Sex = count)", "rows.json"],
        "",
        "error REFUSED (query): refused: the result of '%(Sex = count)' has a column 'Sex', the name of a column of the fold's key: the key heads the result, and the partition holds no such column",
        false,
    );
    held(
        &d,
        &["/row/* @| # |{:Nope} count", "rows.json"],
        "",
        "error REFUSED (query): refused: no column 'Nope' (the columns: Sex, Class, Age, Fare)",
        false,
    );
    held(
        &d,
        &["/row/* @| # |{:Sex}[1] count", "rows.json"],
        "",
        "error SYNTAX (query): parse error: after the selector of the fold over the rows stands the command that runs over each partition: 't |{:Sex} count' (at character 20)",
        false,
    );
    held(
        &d,
        &["/row/* @| # |{:Sex} @| count", "rows.json"],
        "",
        "error SYNTAX (query): parse error: after the selector of the fold over the rows stands the command that runs over each partition: 't |{:Sex} count' (at character 21)",
        false,
    );
    held(
        &d,
        &["/row/* @| # |{.g} count", "rows.json"],
        "",
        "error SYNTAX (query): parse error: '.g' is a regula, and a regula partitions the threads of the context: '@|{.g}' (the plain pipe's braces partition the rows of a table by a column, '|{:k}') (at character 14)",
        false,
    );
    held(
        &d,
        &["/row/* | % |{:Sex} count", "rows.json"],
        "",
        "error REFUSED (query): refused: the fold over the rows partitions the rows of a table by a column, and the topic is a record: '| #' reads a table",
        false,
    );
    held(
        &d,
        &["= 1 |{:Sex} count", "rows.json"],
        "",
        "error REFUSED (query): refused: the fold over the rows partitions the rows of a table by a column, and the topic is a number: '| #' reads a table",
        false,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `:c@{:k}[-1]` is the cell of the row before in the row's partition,
/// null at its edge; a range is the list of the cells, and no span the
/// whole partition; with no selector the window runs over the table.
/// It stands in a projector's expression item, in a bracket's condition
/// and in the body of `map`.
#[test]
fn the_windowed_read_reads_the_partitions_cells() {
    let d = fixture("the-windowed-read-reads-the-partitions-cells");
    held(
        &d,
        &[
            "/row/* @| # | #(:Sex; :Fare; prev = :Fare@{:Sex}[-1]; run = (:Fare@{:Sex}[..0] | sum))",
            "rows.json",
        ],
        r#"#(@(Sex; Fare; prev; run);
  %("male"; 7.25; null; 7.25);
  %("female"; 71.5; null; 71.5);
  %("male"; 8.75; 7.25; 16.0);
  %("female"; 53.1; 71.5; 124.6);
  %("male"; 8.05; 8.75; 24.05))"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/row/* @| # | #(:Sex; :Fare; all = (:Fare@{:Sex} | mean); w = (:Fare@[-1..1] | count))",
            "rows.json",
        ],
        r#"#(@(Sex; Fare; all; w);
  %("male"; 7.25; 8.016666666666667; 2);
  %("female"; 71.5; 62.3; 3);
  %("male"; 8.75; 8.016666666666667; 3);
  %("female"; 53.1; 62.3; 3);
  %("male"; 8.05; 8.016666666666667; 2))"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # | $_[:Fare > :Fare@{:Sex}[-1]]", "rows.json"],
        r#"#(@(Sex; Class; Age; Fare);
  %("male"; 2; 26; 8.75))"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/row/* @| # | map(:Fare - (:Fare@{:Sex}[-1] ?? 0); --to=:rise) | #(:Sex; :rise)",
            "rows.json",
        ],
        r#"#(@(Sex; rise);
  %("male"; 7.25);
  %("female"; 71.5);
  %("male"; 1.5);
  %("female"; -18.4);
  %("male"; -0.6999999999999993))"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A regula in the selector is the windowed push's, a column the table
/// lacks is named with the columns there are, and a windowed read
/// outside a read of the row's cell is refused with its three places.
#[test]
fn the_windowed_read_refuses_what_it_cannot_read() {
    let d = fixture("the-windowed-read-refuses-what-it-cannot-read");
    held(
        &d,
        &["/row/* @| # | #(:Sex; x = :Fare@{.g}[-1])", "rows.json"],
        "",
        "error SYNTAX (query): parse error: '.g' is a regula, and a regula partitions the threads of the context, in a windowed push ('.n@{.g}(body)'): a windowed read partitions the rows of its table by a column, ':c@{:k}' (at character 33)",
        false,
    );
    held(
        &d,
        &["/row/* @| # | #(:Sex; x = :Nope@{:Sex}[-1])", "rows.json"],
        "",
        "error REFUSED (query): refused: no column 'Nope' (the columns: Sex, Class, Age, Fare)",
        false,
    );
    held(
        &d,
        &["/row/* @| # | :Fare@{:Sex}[-1]", "rows.json"],
        "",
        "error REFUSED (query): refused: a windowed read stands on a read of the row's cell: in an expression item of a table's projector ('t:#(:*; prev = :Fare@[-1])'), in the condition of a table's bracket ('t[:Fare > :Fare@[-1]]') and in the body of 'map' over a table: ':Fare@{:Sex}[-1]' is read where no row of a table is",
        false,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `v | rank` ranks the values of a list among the list's own, one more
/// than the number of the lesser, equal values sharing a rank and a
/// null answering null; `--desc` counts the greater. `x | rank(v)` is
/// the rank of the topic in a list, of a value the list does not hold
/// the rank it would have there and of a list topic item by item; over
/// the distinct values it is the dense rank. With the windowed read it
/// is the rank in the column and in the row's partition, and `@| rank`
/// ranks the topics of the context.
#[test]
fn rank_on_both_pipes() {
    let d = fixture("rank-on-both-pipes");
    held(&d, &["= @(7; 8; 8; 9) | rank"], "@(1; 2; 2; 4)", "", true);
    held(
        &d,
        &["= @(7; 8; 8; 9) | rank(--desc)"],
        "@(4; 2; 2; 1)",
        "",
        true,
    );
    held(
        &d,
        &["= @(30; 10; 30; null; 20) | rank"],
        "@(3; 1; 3; null; 2)",
        "",
        true,
    );
    held(
        &d,
        &["= @(30; 10; 30; null; 20) | rank(-d)"],
        "@(1; 4; 1; null; 3)",
        "",
        true,
    );
    held(&d, &["= 30 | rank(@(10; 30; 50))"], "2", "", true);
    held(&d, &["= 30 | rank(@(10; 30; 50); --desc)"], "2", "", true);
    held(
        &d,
        &["= @(20; 60; null) | rank(@(10; 30; 50))"],
        "@(2; 4; null)",
        "",
        true,
    );
    held(&d, &["= 8 | rank(@(7; 8; 8; 9) | unique)"], "2", "", true);
    held(&d, &["= null | rank"], "null", "", true);
    held(
        &d,
        &[
            "/row/* @| # | #(:Fare; all = (:Fare | rank(:Fare@[..])))",
            "rows.json",
        ],
        r#"#(@(Fare; all);
  %(7.25; 1);
  %(71.5; 5);
  %(8.75; 3);
  %(53.1; 4);
  %(8.05; 2))"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/row/* @| # | #(:Sex; :Fare; r = (:Fare | rank(:Fare@{:Sex}; -d)))",
            "rows.json",
        ],
        r#"#(@(Sex; Fare; r);
  %("male"; 7.25; 3);
  %("female"; 71.5; 1);
  %("male"; 8.75; 1);
  %("female"; 53.1; 2);
  %("male"; 8.05; 2))"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* | ::Fare @| rank", "rows.json"],
        r#"1
5
3
4
2"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* | ::Fare @| rank(-d)", "rows.json"],
        r#"5
1
3
2
4"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A topic that is neither a list nor null with no operand, an operand
/// that is no list, a null among them, an operand after the aggregation
/// pipe, and two operands over the one it takes. (One over is the nested
/// form since 0.79, the first operand the input: the count rule, held in
/// structured_command.rs.)
#[test]
fn rank_refuses_what_has_no_list() {
    let d = fixture("rank-refuses-what-has-no-list");
    held(
        &d,
        &[r#"= "x" | rank"#],
        "",
        "error REFUSED (query): refused: rank ranks the values of a list ('v | rank'), the topics of the context ('@| rank') or the topic in a list ('x | rank(v)'), and the topic is text with no list to be ranked in",
        false,
    );
    held(
        &d,
        &["= 3 | rank(null)"],
        "",
        "error REFUSED (query): refused: rank's operand is the list the topic is ranked in, and it is null: 'x | rank(v)'",
        false,
    );
    held(
        &d,
        &["= 3 | rank(7)"],
        "",
        "error REFUSED (query): refused: rank's operand is the list the topic is ranked in, and it is a number: 'x | rank(v)'",
        false,
    );
    held(
        &d,
        &["/row/* | ::Fare @| rank(@(1))", "rows.json"],
        "",
        "error REFUSED (query): refused: after '@|' rank ranks each thread's topic among the context's and takes no operand: the rank of the topic in a list is the plain pipe's, '| rank(v)'",
        false,
    );
    held(
        &d,
        &["= 3 | rank(@(1); @(2); @(3))"],
        "",
        "error SYNTAX (query): parse error: 'rank' takes 1 operand at most, 3 given; the signature: rank{value}(list?; -d|--desc --average) / rank{stream}(-d|--desc --average) (at character 28)",
        false,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `-:c` beside `:*` in a table's shape and in a record's projector
/// leaves the column or the field out of the star. A column the table
/// lacks is refused, a field the record lacks is told as a missing
/// field is, and the item is refused where no star stands, naming the
/// reverse arrow it was read as until 0.78.
#[test]
fn the_minus_item_leaves_a_column_or_a_field_out() {
    let d = fixture("the-minus-item-leaves-a-column-or-a-field-out");
    held(
        &d,
        &["/row/* @| # | #(:*; -:Age)", "rows.json"],
        r#"#(@(Sex; Class; Fare);
  %("male"; 1; 7.25);
  %("female"; 1; 71.5);
  %("male"; 2; 8.75);
  %("female"; 2; 53.1);
  %("male"; 1; 8.05))"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/row/* @| # | #(:*; -:Age; -:Fare; f2 = :Fare * 2)",
            "rows.json",
        ],
        r#"#(@(Sex; Class; f2);
  %("male"; 1; 14.5);
  %("female"; 1; 143.0);
  %("male"; 2; 17.5);
  %("female"; 2; 106.2);
  %("male"; 1; 16.1))"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # | #(:*; -:Nope)", "rows.json"],
        "",
        "error REFUSED (query): refused: no column 'Nope' (the columns: Sex, Class, Age, Fare)",
        false,
    );
    held(
        &d,
        &["/row/* @| # | #(:Sex; -:Age)", "rows.json"],
        "",
        "error SYNTAX (query): parse error: '-:Age' leaves a column out of ':*', and this table shape has no ':*': t:#(:*; -:Age) (at character 28)",
        false,
    );
    held(
        &d,
        &["= %(a = 1; b = 2; c = 3) | %(:*; -:b)"],
        "%(a = 1; c = 3)",
        "",
        true,
    );
    held(
        &d,
        &["= %(a = 1; b = 2; c = 3):%(:*; -:b; d = :a + 1)"],
        "%(a = 1; c = 3; d = 2)",
        "",
        true,
    );
    held(
        &d,
        &["/row/*[1] | % | %(:*; -:Nope)", "rows.json"],
        r#"%(Sex = "male"; Class = 1; Age = 22; Fare = 7.25)"#,
        "warning UNKNOWN_FIELD (:Nope): no record read here has the field 'Nope'; the fields there: Sex, Class, Age, Fare",
        true,
    );
    held(
        &d,
        &["= %(a = 1; b = 2) | %(:a; -:b)"],
        "",
        "error SYNTAX (query): parse error: '-:b' leaves a field out of ':*', and this record has no ':*' (r:%(:*; -:b)); the reverse arrow as an item is written '<-b' (at character 30)",
        false,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A cell that is a record, or a list that holds a structure, is
/// refused with its row and its column, wherever a table is built: in
/// a literal, in an item of the shape, under `map`. Until 0.78 the
/// builder wrote such a cell as a text. A list of scalars is a list
/// column's cell from 0.79 (spec: The Table, "List columns"; it was
/// refused with the rest), its items typed together, and a column of
/// lists and single values is refused, where a default fills a null
/// with a list. A null among the records a table is read from is a row
/// of nulls.
#[test]
fn a_table_is_flat_and_a_null_is_a_row_of_nulls() {
    let d = fixture("a-table-is-flat-and-a-null-is-a-row-of-nulls");
    held(
        &d,
        &["= #(%(a = 1; b = @(1; 2)))"],
        r#"#(@(a; b);
  %(1; @(1; 2)))"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # | #(:Sex; l = @(:Class; :Fare))", "rows.json"],
        r#"#(@(Sex; l);
  %("male"; @(1.0; 7.25));
  %("female"; @(1.0; 71.5));
  %("male"; @(2.0; 8.75));
  %("female"; @(2.0; 53.1));
  %("male"; @(1.0; 8.05)))"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/row/* @| # | #(:Sex; l = @(:Class; @(:Fare)))",
            "rows.json",
        ],
        "",
        "error REFUSED (query): refused: row 1, column 'l': a table is flat, its cell a scalar, a list of scalars or null, not a list that holds a list",
        false,
    );
    held(
        &d,
        &["/row/* @| # | #(:Sex; r = %(c = :Class))", "rows.json"],
        "",
        "error REFUSED (query): refused: row 1, column 'r': a table is flat, its cell a scalar, a list of scalars or null, not a record",
        false,
    );
    held(
        &d,
        &[
            r#"/row/* @| # | #(:Sex; who = (:Sex | split("a")))"#,
            "rows.json",
        ],
        r#"#(@(Sex; who);
  %("male"; @("m"; "le"));
  %("female"; @("fem"; "le"));
  %("male"; @("m"; "le"));
  %("female"; @("fem"; "le"));
  %("male"; @("m"; "le")))"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # | #(:Sex; a = :Age ?? @(0; 0))", "rows.json"],
        "",
        "error REFUSED (query): refused: column 'a': row 5 holds a list and row 1 a single value (22); a column is of lists or of single values, and the declaration of a list column takes a single value for a list of one, ':@a<type>'",
        false,
    );
    held(
        &d,
        &[
            "/row/* @| # | map(@(:Class; :Fare); --to=:pair)",
            "rows.json",
        ],
        r#"#(@(Sex; Class; Age; Fare; pair);
  %("male"; 1; 22; 7.25; @(1.0; 7.25));
  %("female"; 1; 38; 71.5; @(1.0; 71.5));
  %("male"; 2; 26; 8.75; @(2.0; 8.75));
  %("female"; 2; 35; 53.1; @(2.0; 53.1));
  %("male"; 1; null; 8.05; @(1.0; 8.05)))"#,
        "",
        true,
    );
    held(
        &d,
        &["= @(%(a = 1; b = 2); null; %(a = 3; b = 4)) | #"],
        r#"#(@(a; b);
  %(1; 2);
  %(null; null);
  %(3; 4))"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The one exception to the flat table is declared: a column the header
/// declares as a tuple holds lists of that arity and those types, in a
/// literal as under a shape, and sorts as a tuple. A list of another
/// arity or another type does not cast. A list of scalars under a
/// column that declares none is a list column's cell from 0.79, and a
/// list that holds a structure is refused there as before. (The
/// literal refused the declared column too, 0.77.0 included.)
#[test]
fn a_declared_tuple_column_holds_lists() {
    let d = fixture("a-declared-tuple-column-holds-lists");
    held(
        &d,
        &[r#"= #(@(key<(int; text)>; v); %(@(2; "y"); 3); %(@(1; "x"); 2))"#],
        r#"#(@(key; v);
  %(@(2; "y"); 3);
  %(@(1; "x"); 2))"#,
        "",
        true,
    );
    held(
        &d,
        &[r#"= #(@(key<(int; text)>; v); %(@(2; "y"); 3); %(@(1; "x"); 2)) | header"#],
        "@(:key<(int; text)>; :v<*; int>)",
        "",
        true,
    );
    held(
        &d,
        &[r#"= #(@(key<(int; text)>; v); %(@(2; "y"); 3); %(@(1; "x"); 2)) | sort_by(:key) | :v"#],
        "@(2; 3)",
        "",
        true,
    );
    held(
        &d,
        &[r#"= @(%(key = @(1; "x"); v = 2)) | #(:key<(int; text)>; :v)"#],
        r#"#(@(key; v);
  %(@(1; "x"); 2))"#,
        "",
        true,
    );
    held(
        &d,
        &[r#"= #(@(key<(int; text)>; v); %(@(1; "x"; 3); 2))"#],
        "",
        r#"error REFUSED (query): refused: column 'key' is declared (int; text), and row 1 holds @(1; "x"; 3), which does not cast to it"#,
        false,
    );
    held(
        &d,
        &[r#"= #(@(key<(int; text)>; v); %(@("a"; "x"); 2))"#],
        "",
        r#"error REFUSED (query): refused: column 'key' is declared (int; text), and row 1 holds @("a"; "x"), which does not cast to it"#,
        false,
    );
    held(
        &d,
        &[r#"= #(@(key<(int; text)>; v); %(@(1; "x"); @(2; 3)))"#],
        r#"#(@(key; v);
  %(@(1; "x"); @(2; 3)))"#,
        "",
        true,
    );
    held(
        &d,
        &[r#"= #(@(key<(int; text)>; v); %(@(1; "x"); @(2; 3))) | header"#],
        "@(:key<(int; text)>; :@v<*; int>)",
        "",
        true,
    );
    held(
        &d,
        &[r#"= #(@(key<(int; text)>; v); %(@(1; "x"); @(2; @(3))))"#],
        "",
        "error REFUSED (query): refused: row 1, column 2: a table is flat, its cell a scalar, a list of scalars or null, not a list that holds a list",
        false,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A named item of a table's shape is read as a record's field is: a
/// comparison, a logical operator and a pipe stand in it without
/// parentheses, and the printed query reads back the same.
#[test]
fn a_named_item_of_the_shape_is_an_expression() {
    let d = fixture("a-named-item-of-the-shape-is-an-expression");
    held(
        &d,
        &["/row/* @| # | #(:Sex; big = :Fare > 50)", "rows.json"],
        r#"#(@(Sex; big);
  %("male"; false);
  %("female"; true);
  %("male"; false);
  %("female"; true);
  %("male"; false))"#,
        "",
        true,
    );
    held(
        &d,
        &[
            r#"/row/* @| # | #(:Sex; f = :Fare * 2 + 1; old = :Age >= 30 && :Sex == "female")"#,
            "rows.json",
        ],
        r#"#(@(Sex; f; old);
  %("male"; 15.5; false);
  %("female"; 144.0; true);
  %("male"; 18.5; false);
  %("female"; 107.2; true);
  %("male"; 17.1; false))"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # | #(:Sex; n = :Sex | upper)", "rows.json"],
        r#"#(@(Sex; n);
  %("male"; "MALE");
  %("female"; "FEMALE");
  %("male"; "MALE");
  %("female"; "FEMALE");
  %("male"; "MALE"))"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--expand",
            r#"/row/* @| # | #(:Sex; big = :Fare > 50; old = :Age >= 30 && :Sex == "female"; n = :Sex | upper)"#,
        ],
        r#"/row/* @| # | $_:#(:Sex; big = ( :Fare > 50); old = ( :Age >= 30 && :Sex == "female"); n = (:Sex | upper))"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--expand",
            "/row/* @| # |{:Sex; :Class} %(n = count) | #(:*; -:n; r = (:n | rank(:n@{:Sex}; -d)); p = :n@[-1])",
        ],
        r#"/row/* @| # |{:Sex; :Class} %(n = count) | $_:#(:"*"; -:n; r = (:n | rank(:n@{:Sex}; --desc)); p = :n@[-1])"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/row/* @| # |{:Sex; :Class} %(n = count) | #(:*; -:n; r = (:n | rank(:n@{:Sex}; -d)); p = :n@[-1])",
            "rows.json",
        ],
        r#"#(@(Sex; Class; r; p);
  %("male"; 1; 1; null);
  %("female"; 1; 1; 2);
  %("male"; 2; 2; 1);
  %("female"; 2; 1; 1))"#,
        "",
        true,
    );
    held(
        &d,
        &[
            r#"/row/* @| # |{:Sex; :Class} %(n = count) | $_:#(:"*"; -:n; r = (:n | rank(:n@{:Sex}; --desc)); p = :n@[-1])"#,
            "rows.json",
        ],
        r#"#(@(Sex; Class; r; p);
  %("male"; 1; 1; null);
  %("female"; 1; 1; 2);
  %("male"; 2; 2; 1);
  %("female"; 2; 1; 1))"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}
