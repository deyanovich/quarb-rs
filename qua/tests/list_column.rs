//! The list column (spec: The Table, "List columns"; the user's
//! rulings of 2026-12-08 and 12-09: AS163 "allowing homogenous lists
//! as a column type", AS220 and AS221 "the sigil is in the column
//! :@marks, no need in the type <int>", IM26 "inferred as well", IM27
//! `explode(:@col)`, IM28 a row whose list is empty or null kept
//! with "null").
//!
//! A column whose every cell that is not null is a list of scalars
//! is a list column. Its read takes the list sigil, `:@marks`, on a
//! table and on a row of it; the header writes it so with the type
//! of its items in the bracket, `:@marks<int>` declared and
//! `:@marks<*; int>` inferred. The plain read of a list column and
//! the list read of a column of single values are refused, each
//! naming the other spelling.
//!
//! The expectations are what the build prints, read against the
//! fourteen sentences of the spec's paragraph (the generator is
//! logs/wip-0790/new-tests/gen_list_column.py).

fn run(args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout)
            .unwrap()
            .trim_end()
            .to_string(),
        String::from_utf8(out.stderr)
            .unwrap()
            .trim_end()
            .to_string(),
    )
}

/// The answer of an expression that reads no file, and what it tells.
fn answer(query: &str) -> String {
    let (success, out, err) = run(&[query]);
    assert!(success, "{query}: {err}");
    match err.is_empty() {
        true => out,
        false => format!("{out}\n{err}"),
    }
}

/// The refusal a query answers.
fn refusal(query: &str) -> String {
    let (success, _, err) = run(&[query]);
    assert!(!success, "{query} was taken");
    err
}

/// The canonical text of a query.
fn canonical(query: &str) -> String {
    let (success, out, err) = run(&["--expand", query]);
    assert!(success, "{query}: {err}");
    out
}

/// Sentences 1, 4: every cell that is not null a list; the items of all cells typed together; all empty is text.
#[test]
fn a_list_column_is_inferred_from_its_cells() {
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869))"#),
        r#"#(@(t; m; y);
  %("a"; @(1; 2); 1851);
  %("b"; @(3); 1869))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | header"#),
        r#"@(:t<*; text>; :@m<*; int>; :y<*; int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | type"#),
        r#"@("text"; "@(int)"; "int")"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m); %("a"; @("1"; 2.5)); %("b"; @())) | header"#),
        r#"@(:t<*; text>; :@m<*; float>)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m); %("a"; @("1"; 2.5)); %("b"; @()))"#),
        r#"#(@(t; m);
  %("a"; @(1.0; 2.5));
  %("b"; @()))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m); %("a"; @()); %("b"; null)) | header"#),
        r#"@(:t<*; text>; :@m<*; text>)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m); %("a"; @(1; null)); %("b"; @(null))) | header"#),
        r#"@(:t<*; text>; :@m<*; int>)"#
    );
    assert_eq!(
        answer(r#"= @(%(t = "a"; m = @(1; 2)); %(t = "b"; m = @(3))) | # | header"#),
        r#"@(:t<*; text>; :@m<*; int>)"#
    );
}

/// Sentence 5, naming the declaration.
#[test]
fn lists_and_single_values_in_one_column_refuse_the_build() {
    assert_eq!(
        refusal(r#"= #(@(t; m); %("a"; @(1; 2)); %("b"; 3))"#),
        r#"error REFUSED (query): refused: column 'm': row 1 holds a list and row 2 a single value (3); a column is of lists or of single values, and the declaration of a list column takes a single value for a list of one, ':@m<type>'"#
    );
    assert_eq!(
        refusal(r#"= @(%(t = "a"; m = @(1; 2)); %(t = "b"; m = 3)) | #"#),
        r#"error REFUSED (query): refused: #: column 'm': row 1 holds a list and row 2 a single value (3); a column is of lists or of single values, and the declaration of a list column takes a single value for a list of one, ':@m<type>'"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m); %("a"; @(1; @(2))))"#),
        r#"error REFUSED (query): refused: row 1, column 2: a table is flat, its cell a scalar, a list of scalars or null, not a list that holds a list"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m); %("a"; @(1; %(k = 2))))"#),
        r#"error REFUSED (query): refused: row 1, column 2: a table is flat, its cell a scalar, a list of scalars or null, not a list that holds a record"#
    );
}

/// Sentences 2, 3: the two reads are never taken for one another.
#[test]
fn the_read_takes_the_list_sigil_on_a_table_and_on_a_row() {
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | :@m"#),
        r#"@(@(1; 2); @(3))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | :m"#),
        r#"error REFUSED (query): refused: ':m' reads a column of single values, and 'm' is a list column: its read takes the list sigil, ':@m'"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | :y"#),
        r#"@(1851; 1869)"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | :@y"#),
        r#"error REFUSED (query): refused: ':@y' reads a list column, and 'y' holds single values: its read is ':y'"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | :@nosuch"#),
        r#"error REFUSED (query): refused: no column 'nosuch' (the columns: t, m, y)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; :@m)"#),
        r#"#(@(t; m);
  %("a"; @(1; 2));
  %("b"; @(3)))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; :m)"#),
        r#"error REFUSED (query): refused: ':m' reads a column of single values, and 'm' is a list column: its read takes the list sigil, ':@m'"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; :@y)"#),
        r#"error REFUSED (query): refused: ':@y' reads a list column, and 'y' holds single values: its read is ':y'"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; n = :@m | count)"#
        ),
        r#"#(@(t; n);
  %("a"; 2);
  %("b"; 1))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869))[:@m >>= 3]"#),
        r#"#(@(t; m; y);
  %("b"; @(3); 1869))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869))[:m >>= 3]"#),
        r#"error REFUSED (query): refused: ':m' reads a column of single values, and 'm' is a list column: its read takes the list sigil, ':@m'"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869))[:@y > 1]"#),
        r#"error REFUSED (query): refused: ':@y' reads a list column, and 'y' holds single values: its read is ':y'"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | sort_by(:@m; -d)"#),
        r#"#(@(t; m; y);
  %("b"; @(3); 1869);
  %("a"; @(1; 2); 1851))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | sort_by(:m)"#),
        r#"error REFUSED (query): refused: ':m' reads a column of single values, and 'm' is a list column: its read takes the list sigil, ':@m'"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | map(count; --to=:@m)"#
        ),
        r#"#(@(t; m; y);
  %("a"; 2; 1851);
  %("b"; 1; 1869))"#
    );
    assert_eq!(
        refusal(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | map(count; --to=:m)"#
        ),
        r#"error REFUSED (query): refused: map: '--to=:m' names a column of single values, and 'm' is a list column: it is written with the list sigil, '--to=:@m'"#
    );
    assert_eq!(
        refusal(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | map($_ + 1; --to=:@y)"#
        ),
        r#"error REFUSED (query): refused: map: '--to=:@y' names a list column, and 'y' holds single values: it is written '--to=:y'"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | map($_ + 1; --to=:y)"#
        ),
        r#"#(@(t; m; y);
  %("a"; @(1; 2); 1852);
  %("b"; @(3); 1870))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | map(<float>; --to=:@m)"#
        ),
        r#"#(@(t; m; y);
  %("a"; @(1.0; 2.0); 1851);
  %("b"; @(3.0); 1869))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | map(<float>; --to=:@m) | header"#
        ),
        r#"@(:t<*; text>; :@m<float>; :y<*; int>)"#
    );
    assert_eq!(
        refusal(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | map(<float>; --to=:m)"#
        ),
        r#"error REFUSED (query): refused: map: '--to=:m' names a column of single values, and 'm' is a list column: it is written with the list sigil, '--to=:@m'"#
    );
    assert_eq!(
        answer(r#"= %(a = 1; tags = @(1; 2)) | map(count; --to=:@tags)"#),
        r#"%(a = 1; tags = 2)"#
    );
    assert_eq!(
        answer(r#"= %(a = 1; tags = @(1; 2)) | map(count; --to=:tags)"#),
        r#"%(a = 1; tags = 2)"#
    );
    assert_eq!(
        refusal(r#"= %(a = 1; tags = @(1; 2)) | map($_ + 1; --to=:@a)"#),
        r#"error REFUSED (query): refused: map: '--to=:@a' names a list, and the field 'a' holds a single value: it is written '--to=:a'"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:*; -c=:@m<float>)"#
        ),
        r#"#(@(t; m; y);
  %("a"; @(1.0; 2.0); 1851);
  %("b"; @(3.0); 1869))"#
    );
}

/// Sentence 3, its last clause.
#[test]
fn a_column_with_no_value_answers_either_read() {
    assert_eq!(
        answer(r#"= #(@(t; e); %("a"; null); %("b"; null)) | #(:t; a = :@e; b = :e)"#),
        r#"#(@(t; a; b);
  %("a"; null; null);
  %("b"; null; null))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; e); %("a"; null); %("b"; null)) | :@e"#),
        r#"@(null; null)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; e); %("a"; null); %("b"; null)) | :e"#),
        r#"@(null; null)"#
    );
}

/// Sentence 14; a single value under the sigil is refused (lang, 12-09, for 0.79).
#[test]
fn a_record_reads_its_list_field_under_either_spelling() {
    assert_eq!(
        answer(r#"= %(tags = @(1; 2); y = 5) | :@tags"#),
        r#"@(1; 2)"#
    );
    assert_eq!(
        answer(r#"= %(tags = @(1; 2); y = 5) | :tags"#),
        r#"@(1; 2)"#
    );
    assert_eq!(
        refusal(r#"= %(tags = @(1; 2); y = 5) | :@y"#),
        r#"error REFUSED (query): refused: ':@y' reads a list, and the field 'y' holds a single value: its read is ':y'"#
    );
    assert_eq!(
        answer(r#"= @(%(tags = @(1)); %(tags = @(2; 3))) | :@tags"#),
        r#"@(@(1); @(2; 3))"#
    );
    assert_eq!(
        answer(r#"= %(tags = @(1; 2)) | %(:@tags)"#),
        r#"%(tags = @(1; 2))"#
    );
    assert_eq!(answer(r#"= %("@type" = "Book") | :"@type""#), r#"Book"#);
    assert_eq!(answer(r#"= 1 | :@provenance"#), r#"@()"#);
}

/// Sentence 2: :@marks<int> declared, :@marks<*; int> inferred; sentence 6: declared, a single value is a list of one.
#[test]
fn the_header_writes_the_column_with_its_items_type() {
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; :@m<float>)"#),
        r#"#(@(t; m);
  %("a"; @(1.0; 2.0));
  %("b"; @(3.0)))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; :@m<float>) | header"#
        ),
        r#"@(:t<*; text>; :@m<float>)"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; :@m<*; int>) | header"#
        ),
        r#"@(:t<*; text>; :@m<*; int>)"#
    );
    assert_eq!(
        answer(r#"= @("a"; @(1; 2); "b"; 3) | #(--header=@(:t; :@m<int>))"#),
        r#"#(@(t; m);
  %("a"; @(1; 2));
  %("b"; @(3)))"#
    );
    assert_eq!(
        answer(r#"= @("a"; @(1; 2); "b"; 3) | #(--header=@(:t; :@m<int>)) | header"#),
        r#"@(:t<*; text>; :@m<int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; @m<int>); %("a"; @(1; 2)); %("b"; 3))"#),
        r#"#(@(t; m);
  %("a"; @(1; 2));
  %("b"; @(3)))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; @m<int>); %("a"; @(1; 2)); %("b"; 3)) | header"#),
        r#"@(:t<*; text>; :@m<int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; @m<int>); %("a"; null))"#),
        r#"#(@(t; m);
  %("a"; null))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; @m<int>); %("a"; @(1; "x")))"#),
        r#"error REFUSED (query): refused: column 'm' is declared a list of int, and row 1 holds @(1; "x"), which does not cast to it"#
    );
    assert_eq!(
        answer(
            r#"= @("x"; @(5)) | #(--header=(#(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; :@m) | header))"#
        ),
        r#"#(@(t; m);
  %("x"; @(5)))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | fields"#),
        r#"@(:t; :@m; :y)"#
    );
}

/// What header and fields answer is applied back to the table that answered it (it read the column by the plain read, and was refused).
#[test]
fn a_held_projector_of_a_list_column_reads_the_list() {
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | .x | $.x | header | .h | $.x:$.h"#
        ),
        r#"@(@("a"; "b"); @(@(1; 2); @(3)); @(1851; 1869))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | .x | $.x | fields | .h | $.x:$.h"#
        ),
        r#"@(@("a"; "b"); @(@(1; 2); @(3)); @(1851; 1869))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | .x | ($.x | fields)[2] | .h | $.x:$.h"#
        ),
        r#"@(@(1; 2); @(3))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; :@m<float>) | .x | ($.x | header)[2] | .h | $.x:$.h"#
        ),
        r#"@(@(1.0; 2.0); @(3.0))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | .x | $.x | header | .h | $.x | #(--header=$.h)"#
        ),
        r#"#(@(t; m; y);
  %("a"; @(1; 2); 1851);
  %("b"; @(3); 1869))"#
    );
}

/// Lang's reading of 12-09: the sigil says that a cell is a list.
#[test]
fn a_header_that_writes_the_sigil_over_single_values_is_refused() {
    assert_eq!(
        refusal(r#"= #(@(t; @m); %("a"; 1); %("b"; 3))"#),
        r#"error REFUSED (query): refused: column 'm': the header writes it as a list column, '@m', and its cells are single values; declared with its items' type, '@m<type>', it takes a single value for a list of one"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; @m<*; int>); %("a"; 1))"#),
        r#"error REFUSED (query): refused: column 'm': the header writes it as a list column, '@m', and its cells are single values; declared with its items' type, '@m<type>', it takes a single value for a list of one"#
    );
    assert_eq!(
        answer(r#"= #(@(t; @m); %("a"; @(1)); %("b"; null))"#),
        r#"#(@(t; m);
  %("a"; @(1));
  %("b"; null))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; @m); %("a"; null))"#),
        r#"#(@(t; m);
  %("a"; null))"#
    );
    assert_eq!(
        refusal(r#"= @("a"; 1; "b"; 3) | #(--header=@(:t; :@m))"#),
        r#"error REFUSED (query): refused: #: #(--header=…): column 'm': the header writes it as a list column, ':@m', and its cells are single values; declared with its items' type, ':@m<type>', it takes a single value for a list of one"#
    );
    assert_eq!(
        answer(r#"= @("a"; @(1); "b"; @(3)) | #(--header=@(:t; :@m))"#),
        r#"#(@(t; m);
  %("a"; @(1));
  %("b"; @(3)))"#
    );
}

/// Sentence 13; a layer's read with no brackets is a value still, in a matrix's first row as before.
#[test]
fn no_list_column_is_named_provenance_or_origin() {
    assert_eq!(
        refusal(r#"= #(@(t; @provenance<int>); %("a"; @(1; 2)))"#),
        r#"error SYNTAX (query): parse error: ':@provenance' reads a value's own provenance, the list of its entries, so no list column is named 'provenance': give the column another name (at character 10)"#
    );
    assert_eq!(
        refusal(r#"= @("a"; @(1; 2)) | #(--header=@(:t; :@origin<int>))"#),
        r#"error SYNTAX (query): parse error: ':@origin' reads a value's own origin, the list of its entries, so no list column is named 'origin': give the column another name (at character 52)"#
    );
    assert_eq!(
        answer(r#"= 5 | #(@($_:@provenance | count; 1); @(2; 3))"#),
        r#"#(@(0; 1);
  @(2; 3))"#
    );
}

/// Sentence 7.
#[test]
fn a_list_column_arises_under_the_fold() {
    assert_eq!(
        answer(
            r#"= #(@(title; tag); %("a"; "x"); %("a"; "y"); %("b"; "z")) |{:title} %(tags = :tag)"#
        ),
        r#"#(@(title; tags);
  %("a"; @("x"; "y"));
  %("b"; @("z")))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(title; tag); %("a"; "x"); %("a"; "y"); %("b"; "z")) |{:title} %(tags = :tag) | header"#
        ),
        r#"@(:title<*; text>; :@tags<*; text>)"#
    );
}

/// Sentence 8; IM28: a row whose list is empty or null is kept with null.
#[test]
fn explode_gives_a_row_for_each_item() {
    assert_eq!(
        answer(r#"= #(@(t; m); %("a"; @(1; 2)); %("b"; null); %("c"; @())) | explode(:@m)"#),
        r#"#(@(t; m);
  %("a"; 1);
  %("a"; 2);
  %("b"; null);
  %("c"; null))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m); %("a"; @(1; 2)); %("b"; null); %("c"; @())) | explode(:@m) | header"#
        ),
        r#"@(:t<*; text>; :m<*; int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; @m<float>); %("a"; @(1; 2))) | explode(:@m) | header"#),
        r#"@(:t<*; text>; :m<float>)"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m); %("a"; @(1; 2)); %("b"; null); %("c"; @())) | #(-i=:t) | explode(:@m) | :::index"#
        ),
        r#"@("a"; "a"; "b"; "c")"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m); %("a"; @(1; 2)); %("b"; null); %("c"; @())) | explode(:m)"#),
        r#"error REFUSED (query): refused: explode: 'm' is a list column, and its projector takes the list sigil: explode(:@m)"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | explode(:@y)"#),
        r#"error REFUSED (query): refused: explode: 'y' holds single values, and explode opens a column of lists"#
    );
    assert_eq!(
        refusal(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | explode(:@nosuch)"#
        ),
        r#"error REFUSED (query): refused: explode: no column 'nosuch' (the columns: t, m, y)"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | explode"#),
        r#"error REFUSED (query): refused: explode: it names one list column by its projector, explode(:@tags)"#
    );
    assert_eq!(
        refusal(r#"= %(a = 1) | explode(:@a)"#),
        r#"error REFUSED (query): refused: explode: it takes a table and gives a row for each item of a list column; the topic is a record"#
    );
}

/// Sentence 9.
#[test]
fn the_containment_family_reads_a_cell_as_the_list_it_is() {
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869))[:@m >>= 3] | :t"#),
        r#"@("b")"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869))[:@m ><= @(2; 9)] | :t"#
        ),
        r#"@("a")"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869))[:@m !><= @(2; 9)] | :t"#
        ),
        r#"@("b")"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869))[:@m <<= @(1; 2; 3)] | :t"#
        ),
        r#"@("a"; "b")"#
    );
}

/// Sentence 10.
#[test]
fn arithmetic_is_item_by_item_and_a_reducer_takes_a_cell() {
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; d = :@m * 2)"#
        ),
        r#"#(@(t; d);
  %("a"; @(2; 4));
  %("b"; @(6)))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; d = :@m + :y)"#
        ),
        r#"#(@(t; d);
  %("a"; @(1852; 1853));
  %("b"; @(1872)))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; total = :@m | sum)"#
        ),
        r#"#(@(t; total);
  %("a"; 3);
  %("b"; 3))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | :@m | sum"#),
        r#"error REFUSED (query): refused: sum: the list holds lists, not numbers — '$| sum' reduces each list, '| flatten | sum' reduces all their items"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | :@m @| sum"#),
        r#"error REFUSED (query): refused: sum: the input holds lists, not numbers — '| sum' reduces each list, '| ... @| sum' reduces all their items"#
    );
}

/// Sentence 11.
#[test]
fn the_column_orders_and_keys_by_the_whole_list_and_is_no_index() {
    assert_eq!(
        answer(r#"= #(@(t; m); %("a"; @(2)); %("b"; @(1; 9)); %("c"; @(1))) | sort_by(:@m) | :t"#),
        r#"@("c"; "b"; "a")"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m); %("a"; @(1)); %("b"; @(1)); %("c"; @(2))) | unique_by(:@m) | :t"#),
        r#"@("a"; "c")"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m); %("a"; @(1)); %("b"; @(1)); %("c"; @(2))) |{:@m} %(n = :t | count)"#
        ),
        r#"#(@(m; n);
  %(@(1); 2);
  %(@(2); 1))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m); %("a"; @(1)); %("b"; @(1)); %("c"; @(2))) |{:m} count"#),
        r#"error REFUSED (query): refused: ':m' reads a column of single values, and 'm' is a list column: its read takes the list sigil, ':@m'"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m); %("a"; @(1)); %("b"; @(1)); %("c"; @(2))) |{:@t} count"#),
        r#"error REFUSED (query): refused: ':@t' reads a list column, and 't' holds single values: its read is ':t'"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(-i=:m)"#),
        r#"error REFUSED (query): refused: #: --index names column 'm', a list column, and a list column is no index: a row's label is one value (explode(:@m) gives a row for each item)"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(-i=:@m)"#),
        r#"error REFUSED (query): refused: #: --index names column 'm', a list column, and a list column is no index: a row's label is one value (explode(:@m) gives a row for each item)"#
    );
}

/// The paragraph's sentence on names, which it gained after these
/// were numbered: "Wherever a projector names the column the sigil
/// goes with it, and the spelling of the other kind is refused there
/// as the read is ... and in an option that names a column". The
/// grouping option and `pivot` held no such rule (the review of
/// 2026-12-17, commands B5): `count(--by=:marks)` grouped by the
/// list column under the spelling of a column of single values,
/// `count(--by=:@marks)` read the first row's list for the name of
/// a column (`--by names column '3, 5'`), and `pivot` refused the
/// sigil as no field name. A name in quotes is no projector, and
/// names the column of either kind.
#[test]
fn an_option_and_an_operand_name_the_column_by_its_projector() {
    const T: &str = r#"#(@(title; g; @marks<int>); %("Iliad"; "a"; @(3; 5)); %("Odyssey"; "a"; @()); %("Aeneid"; "b"; null))"#;
    let groups = r#"#(@(marks; count);
  %(@(3; 5); 1);
  %(@(); 1);
  %(null; 1))"#;
    assert_eq!(answer(&format!("= {T} | count(--by=:@marks)")), groups);
    assert_eq!(answer(&format!("= {T} | count(-b=:@marks)")), groups);
    assert_eq!(answer(&format!(r#"= {T} | count(--by="marks")"#)), groups);
    assert_eq!(
        answer(&format!("= {T} | count(--by=(:g; :@marks))")),
        r#"#(@(g; marks; count);
  %("a"; @(3; 5); 1);
  %("a"; @(); 1);
  %("b"; null; 1))"#
    );
    for by in ["--by=:marks", "--by=(:g; :marks)"] {
        assert_eq!(
            refusal(&format!("= {T} | count({by})")),
            "error REFUSED (query): refused: count: '--by=:marks' names a column of single values, and 'marks' is a list column: it is written with the list sigil, '--by=:@marks'",
            "{by}"
        );
    }
    assert_eq!(
        refusal(&format!("= {T} | count(--by=:@g)")),
        "error REFUSED (query): refused: count: '--by=:@g' names a list column, and 'g' holds single values: it is written '--by=:g'"
    );
    // the option's twin under `map` says the same sentence
    assert_eq!(
        refusal(&format!("= {T} | map(count; --to=:marks)")),
        "error REFUSED (query): refused: map: '--to=:marks' names a column of single values, and 'marks' is a list column: it is written with the list sigil, '--to=:@marks'"
    );
    assert_eq!(
        refusal(&format!("= {T} | map(upper; --to=:@g)")),
        "error REFUSED (query): refused: map: '--to=:@g' names a list column, and 'g' holds single values: it is written '--to=:g'"
    );

    let wide = r#"#(@(title; a; b);
  %("Iliad"; @(3; 5); null);
  %("Odyssey"; @(); null);
  %("Aeneid"; null; null))"#;
    assert_eq!(answer(&format!("= {T} | pivot(:title; :g; :@marks)")), wide);
    assert_eq!(
        answer(&format!(r#"= {T} | pivot("title"; "g"; "marks")"#)),
        wide
    );
    assert_eq!(
        refusal(&format!("= {T} | pivot(:title; :g; :marks)")),
        "error REFUSED (query): refused: pivot: ':marks' names a column of single values, and 'marks' is a list column: it is written with the list sigil, ':@marks'"
    );
    assert_eq!(
        refusal(&format!("= {T} | pivot(:@title; :g; :@marks)")),
        "error REFUSED (query): refused: pivot: ':@title' names a list column, and 'title' holds single values: it is written ':title'"
    );
    assert_eq!(
        refusal(&format!("= {T} | pivot((:title; :@g); :g; :@marks)")),
        "error REFUSED (query): refused: pivot: ':@g' names a list column, and 'g' holds single values: it is written ':g'"
    );
    // a record's field that holds a list is named under either
    // spelling, as it is read
    assert_eq!(
        answer(
            r#"= @(%(t = "Iliad"; g = "a"; m = @(3; 5)); %(t = "Odyssey"; g = "b"; m = @(1))) $| pivot(:t; :g; :@m)"#
        ),
        r#"@(#(@(t; a); %("Iliad"; @(3; 5))); #(@(t; b); %("Odyssey"; @(1))))"#
    );
}

/// Sentence 12, its last clause: a list column "is refused by name
/// by a consumer that needs scalars". `stack` gathers the columns
/// into one, and `header-to-row` puts each column's name into it:
/// both coerced a list column to text, a list to its items in a row
/// (`"3, 5"`, and the empty text for the empty list), in silence
/// (the review of 2026-12-17, commands B6). They refuse it by its
/// name as `transpose` and `melt` do. Columns of lists alone are
/// gathered into a list column.
#[test]
fn a_reshape_of_single_values_refuses_the_column_by_name() {
    const T: &str = r#"#(@(title; g; @marks<int>); %("Iliad"; "a"; @(3; 5)); %("Odyssey"; "a"; @()); %("Aeneid"; "b"; null))"#;
    assert_eq!(
        refusal(&format!("= {T} | #(-i=:title) | stack")),
        "error REFUSED (query): refused: stack: column 'marks' is a list column, and the columns gathered beside it hold single values: explode(:@marks) gives a row for each item, and a projector leaves the column out"
    );
    assert_eq!(
        answer(&format!(
            "= {T} | #(:title; :@marks) | #(-i=:title) | stack"
        )),
        r#"#(@(title; variable; value);
  %("Iliad"; "marks"; @(3; 5));
  %("Odyssey"; "marks"; @());
  %("Aeneid"; "marks"; null))"#
    );
    assert_eq!(
        refusal(&format!("= {T} | header-to-row")),
        "error REFUSED (query): refused: header-to-row: column 'marks' is a list column, and its name goes into the column as a single value: explode(:@marks) gives a row for each item, and a projector leaves the column out"
    );
    assert_eq!(
        answer(&format!("= {T} | #(:title; :g) | header-to-row")),
        r#"#(@("title"; "g");
  @("Iliad"; "a");
  @("Odyssey"; "a");
  @("Aeneid"; "b"))"#
    );
    assert_eq!(
        refusal(&format!("= {T} | transpose")),
        "error REFUSED (query): refused: transpose: column 'marks' is a list column, and a transpose's cells are single values: explode(:@marks) gives a row for each item, and a projector leaves the column out"
    );
}

/// Sentence 12.
#[test]
fn it_prints_in_the_quarb_form_and_writes_to_the_formats() {
    assert_eq!(
        answer(r#"= #(@(t; m); %("a"; @(1; 2)); %("b"; null); %("c"; @())) | json"#),
        r#"[{"t": "a", "m": [1, 2]}, {"t": "b", "m": null}, {"t": "c", "m": []}]"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m); %("a"; @(1; 2)); %("b"; null); %("c"; @())) | csv"#),
        r#"t,m
a,@(1; 2)
b,
c,@()"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m); %("a"; @(1; 2)); %("b"; null); %("c"; @())) | markdown"#),
        r#"| t | m |
|---|---|
| a | @(1; 2) |
| b |  |
| c | @() |"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | flatten"#),
        r#"@("a"; 1; 2; 1851; "b"; 3; 1869)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | flatten(1)"#),
        r#"@("a"; @(1; 2); 1851; "b"; @(3); 1869)"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | transpose"#),
        r#"error REFUSED (query): refused: transpose: column 'm' is a list column, and a transpose's cells are single values: explode(:@m) gives a row for each item, and a projector leaves the column out"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | explode(:@m) | transpose"#
        ),
        r#"#(@(column; "1"; "2"; "3");
  %("t"; "a"; "a"; "b");
  %("m"; "1"; "2"; "3");
  %("y"; "1851"; "1851"; "1869"))"#
    );
}

/// After the sigil a name of letters, digits, `_` and `-` stands bare, an ordinal included, and any other is quoted (they had no read: the sigil was taken before a letter alone).
#[test]
fn a_list_column_is_read_whatever_its_name() {
    assert_eq!(
        answer(r#"= #(%("a"; @(1; 2)); %("b"; @(3))) | fields"#),
        r#"@(:1; :@2)"#
    );
    assert_eq!(
        answer(r#"= #(%("a"; @(1; 2)); %("b"; @(3))) | :@2"#),
        r#"@(@(1; 2); @(3))"#
    );
    assert_eq!(
        refusal(r#"= #(%("a"; @(1; 2)); %("b"; @(3))) | :2"#),
        r#"error REFUSED (query): refused: ':2' reads a column of single values, and '2' is a list column: its read takes the list sigil, ':@2'"#
    );
    assert_eq!(
        answer(r#"= #(%("a"; @(1; 2)); %("b"; @(3))) | explode(:@2)"#),
        r#"#(@("a"; 1);
  @("a"; 2);
  @("b"; 3))"#
    );
    assert_eq!(
        answer(r#"= #(%("a"; @(1; 2)); %("b"; @(3))) | #(:1; :@2<float>)"#),
        r#"#(@("1"; "2");
  %("a"; @(1.0; 2.0));
  %("b"; @(3.0)))"#
    );
    assert_eq!(
        refusal(r#"= #(%("a"; @(1; 2)); %("b"; @(3))) | #(:@1)"#),
        r#"error REFUSED (query): refused: ':@1' reads a list column, and '1' holds single values: its read is ':1'"#
    );
    assert_eq!(
        answer(r#"= #(%("a"; @(1; 2)); %("b"; @(3))) | #(:*; -:@2)"#),
        r#"#(@("1");
  %("a");
  %("b"))"#
    );
    assert_eq!(
        answer(r#"= #(%("a"; @(1; 2)); %("b"; @(3))) |{:@2} count"#),
        r#"#(@("2"; count);
  %(@(1; 2); 1);
  %(@(3); 1))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | header"#),
        r#"@(:t<*; text>; :@'my tags'<*; int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | fields"#),
        r#"@(:t; :@'my tags')"#
    );
    assert_eq!(
        answer(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | :@"my tags""#),
        r#"@(@(1; 2); @(3))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | :@'my tags'"#),
        r#"@(@(1; 2); @(3))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | :"my tags""#),
        r#"error REFUSED (query): refused: ':"my tags"' reads a column of single values, and 'my tags' is a list column: its read takes the list sigil, ':@"my tags"'"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | #(:t; :@"my tags"<float>)"#
        ),
        r#"#(@(t; "my tags");
  %("a"; @(1.0; 2.0));
  %("b"; @(3.0)))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | explode(:@"my tags")"#),
        r#"#(@(t; "my tags");
  %("a"; 1);
  %("a"; 2);
  %("b"; 3))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) |{:@"my tags"} %(n = :t | count)"#
        ),
        r#"#(@("my tags"; n);
  %(@(1; 2); 1);
  %(@(3); 1))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | rename(tags = :@"my tags") | header"#
        ),
        r#"@(:t<*; text>; :@tags<*; int>)"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | map(<float>; --to=:@"my tags") | header"#
        ),
        r#"@(:t<*; text>; :@'my tags'<float>)"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | .x | $.x | fields | .h | $.x:$.h"#
        ),
        r#"@(@("a"; "b"); @(@(1; 2); @(3)))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; @"my tags"<int>); %("a"; @(1; 2)); %("b"; 3))"#),
        r#"#(@(t; "my tags");
  %("a"; @(1; 2));
  %("b"; @(3)))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; "_x"); %("a"; @(1; 2))) | :@_x"#),
        r#"@(@(1; 2))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; "2020"); %("a"; @(1; 2))) | :@2020"#),
        r#"@(@(1; 2))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; a.b); %("a"; @(1; 2))) | :@"a.b""#),
        r#"@(@(1; 2))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; a.b); %("a"; @(1; 2))) | :a.b"#),
        r#"error REFUSED (query): refused: ':a.b' reads a column of single values, and 'a.b' is a list column: its read takes the list sigil, ':@"a.b"'"#
    );
    assert_eq!(
        answer(r#"= #(@(t; a.b); %("a"; @(1; 2))) | fields"#),
        r#"@(:t; :@'a.b')"#
    );
    assert_eq!(
        answer(r#"= %("@type" = "x"; tags = @(1; 2)) | :"@type""#),
        r#"x"#
    );
}

/// The user's ruling AS234 of 2026-12-10: the header of a literal is a list of names, a list column's among them with its sigil and its trait; its projector is refused there with the pointer, and is what --header= takes and header prints.
#[test]
fn a_literals_header_writes_the_name_behind_the_sigil() {
    assert_eq!(
        answer(r#"= #(@(title; @marks<int>); %("Iliad"; @(3; 5)); %("Emma"; 4))"#),
        r#"#(@(title; marks);
  %("Iliad"; @(3; 5));
  %("Emma"; @(4)))"#
    );
    assert_eq!(
        answer(r#"= #(@(title; @marks<int>); %("Iliad"; @(3; 5))) | header"#),
        r#"@(:title<*; text>; :@marks<int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(title; @marks); %("Iliad"; @(3; 5)))"#),
        r#"#(@(title; marks);
  %("Iliad"; @(3; 5)))"#
    );
    assert_eq!(
        refusal(r#"= #(@(title; @marks); %("Iliad"; 3))"#),
        r#"error REFUSED (query): refused: column 'marks': the header writes it as a list column, '@marks', and its cells are single values; declared with its items' type, '@marks<type>', it takes a single value for a list of one"#
    );
    assert_eq!(
        answer(r#"= #(@(title; @"my tags"<text>); %("Iliad"; @("epic")))"#),
        r#"#(@(title; "my tags");
  %("Iliad"; @("epic")))"#
    );
    assert_eq!(
        refusal(r#"= #(@(title; :@marks<int>); %("Iliad"; @(3; 5)))"#),
        r#"error SYNTAX (query): parse error: ':@marks' is a list column's projector, and the header of a table literal is a list of names: the column is written there as its name behind the sigil, '@marks', its items declared on the name, '@marks<int>' (at character 14)"#
    );
    assert_eq!(
        refusal(r#"= #(@(title; :@marks); %("Iliad"; @(3; 5)))"#),
        r#"error SYNTAX (query): parse error: ':@marks' is a list column's projector, and the header of a table literal is a list of names: the column is written there as its name behind the sigil, '@marks', its items declared on the name, '@marks<int>' (at character 14)"#
    );
    assert_eq!(
        refusal(r#"= #(@(title; :@"my tags"<text>); %("Iliad"; @("epic")))"#),
        r#"error SYNTAX (query): parse error: ':@"my tags"' is a list column's projector, and the header of a table literal is a list of names: the column is written there as its name behind the sigil, '@"my tags"', its items declared on the name, '@"my tags"<int>' (at character 14)"#
    );
    assert_eq!(
        refusal(r#"= #(@(title; @provenance<int>); %("Iliad"; @(3)))"#),
        r#"error SYNTAX (query): parse error: ':@provenance' reads a value's own provenance, the list of its entries, so no list column is named 'provenance': give the column another name (at character 14)"#
    );
    assert_eq!(
        answer(r#"= @("Iliad"; @(3; 5)) | #(--header=@(:title; :@marks<int>))"#),
        r#"#(@(title; marks);
  %("Iliad"; @(3; 5)))"#
    );
    assert_eq!(
        refusal(r#"= @("Iliad"; 3) | #(--header=@(:title; :@marks))"#),
        r#"error REFUSED (query): refused: #: #(--header=…): column 'marks': the header writes it as a list column, ':@marks', and its cells are single values; declared with its items' type, ':@marks<type>', it takes a single value for a list of one"#
    );
    assert_eq!(
        refusal(r#"= %(tags = @(1; 2); k = "tags") | .k(:k) | :@"${.k}""#),
        r#"error SYNTAX (query): lex error: a list column is named by a plain text after its sigil, ':@"my tags"': an interpolated name is no column's"#
    );
}

/// A name made of digits is a column's name like any other under a trait or behind the list sigil (spec: List columns, the name after the sigil is written as every name is; no value is written so), and a plain number beside such a name is a name too; a list of plain numbers and words alone is read as it was. The header's reader stopped at the first number, and what took the list next read the item as a value (lang's lines of 2026-12-10 06:24).
#[test]
fn a_literals_header_takes_a_name_that_is_a_number() {
    assert_eq!(
        answer(r#"= #(@(t; 2); %("a"; 1)) | header"#),
        r#"@(:t<*; text>; :2<*; int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; "2"); %("a"; 1)) | header"#),
        r#"@(:t<*; text>; :2<*; int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; 2<int>); %("a"; 1)) | header"#),
        r#"@(:t<*; text>; :2<int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; "2"<int>); %("a"; 1)) | header"#),
        r#"@(:t<*; text>; :2<int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(t; "my tags"<int>); %("a"; 1)) | header"#),
        r#"@(:t<*; text>; :'my tags'<int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(title; @2<int>); %("Iliad"; @(3; 5)); %("Emma"; 4))"#),
        r#"#(@(title; "2");
  %("Iliad"; @(3; 5));
  %("Emma"; @(4)))"#
    );
    assert_eq!(
        answer(r#"= #(@(title; @2<int>); %("Iliad"; @(3; 5))) | header"#),
        r#"@(:title<*; text>; :@2<int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(title; @"2"<int>); %("Iliad"; @(3; 5))) | header"#),
        r#"@(:title<*; text>; :@2<int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(title; @2); %("Iliad"; @(3; 5))) | header"#),
        r#"@(:title<*; text>; :@2<*; int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(title; @2<int>); %("Iliad"; @(3; 5))) | :@2"#),
        r#"@(@(3; 5))"#
    );
    assert_eq!(
        answer(r#"= #(@(name; 2019<int>; 2020); %("Iliad"; 3; 4)) | header"#),
        r#"@(:name<*; text>; :2019<int>; :2020<*; int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(name; 2019; 2020<int>); %("Iliad"; 3; 4)) | header"#),
        r#"@(:name<*; text>; :2019<*; int>; :2020<int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(2019<int>; 2020<int>); %(3; 4)) | :2019"#),
        r#"@(3)"#
    );
    assert_eq!(
        answer(r#"= #(@(1; @m<int>); %("a"; @(1))) | header"#),
        r#"@(:1<*; text>; :@m<int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(t<int>; 2); %(1; 2)) | header"#),
        r#"@(:t<int>; :2<*; int>)"#
    );
    assert_eq!(
        refusal(r#"= #(@(name; 2019<int>); %("Iliad"; "x"))"#),
        r#"error REFUSED (query): refused: column '2019' is declared int, and row 1 holds "x", which does not cast to it"#
    );
    assert_eq!(
        answer(r#"= #(@(1; 2); @(3; 4))"#),
        r#"#(@(1; 2);
  @(3; 4))"#
    );
    assert_eq!(
        answer(r#"= #(@(1; 2); %(3; 4)) | header"#),
        r#"@(:1<*; int>; :2<*; int>)"#
    );
    assert_eq!(
        refusal(r#"= #(@(2<3; 5); @(1; 2))"#),
        r#"error SYNTAX (query): parse error: a list literal separates its items with ';': @(a; b) (at character 8)"#
    );
}

/// The item names its column as the column's projector does, and each spelling of the other kind is refused naming the right one (lang's reading of 2026-12-09: one rule for every place a projector names a column); a record's field that holds a list is left out under either.
#[test]
fn the_star_leaves_a_list_column_out_by_its_projector() {
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:*; -:@m)"#),
        r#"#(@(t; y);
  %("a"; 1851);
  %("b"; 1869))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:*; -:m)"#),
        r#"error REFUSED (query): refused: '-:m' leaves out a column of single values, and 'm' is a list column: it is written with the list sigil, '-:@m'"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:*; -:@y)"#),
        r#"error REFUSED (query): refused: '-:@y' leaves out a list column, and 'y' holds single values: it is written '-:y'"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:*; -:y)"#),
        r#"#(@(t; m);
  %("a"; @(1; 2));
  %("b"; @(3)))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:*; -:@m; -:y)"#),
        r#"#(@(t);
  %("a");
  %("b"))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | #(:*; -:@"my tags")"#),
        r#"#(@(t);
  %("a");
  %("b"))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | #(:*; -:"my tags")"#),
        r#"error REFUSED (query): refused: '-:"my tags"' leaves out a column of single values, and 'my tags' is a list column: it is written with the list sigil, '-:@"my tags"'"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:*; -:@z)"#),
        r#"error REFUSED (query): refused: no column 'z' (the columns: t, m, y)"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; -:@m)"#),
        r#"error SYNTAX (query): parse error: '-:@m' leaves a column out of ':*', and this table shape has no ':*': t:#(:*; -:@m) (at character 72)"#
    );
    assert_eq!(
        answer(r#"= %(a = 1; tags = @(1; 2)) | %(:*; -:@tags)"#),
        r#"%(a = 1)"#
    );
    assert_eq!(
        answer(r#"= %(a = 1; tags = @(1; 2)) | %(:*; -:tags)"#),
        r#"%(a = 1)"#
    );
    assert_eq!(
        refusal(r#"= %(a = 1; tags = @(1; 2)) | %(:*; -:@a)"#),
        r#"error REFUSED (query): refused: '-:@a' leaves out a list, and the field 'a' holds a single value: it is written '-:a'"#
    );
    assert_eq!(
        refusal(r#"= %(a = 1; tags = @(1; 2)) | %(-:@a)"#),
        r#"error SYNTAX (query): parse error: '-:@a' leaves a field out of ':*', and this record has no ':*' (r:%(:*; -:@a)); the reverse arrow as an item is written '<-a' (at character 36)"#
    );
}

/// The canonical text writes the read and the header as they are
/// written, and is its own canonical text.
#[test]
fn the_canonical_text_keeps_the_sigil() {
    assert_eq!(
        canonical(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:t; :@m<float>)"#
        ),
        r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | $_:#(:t; :@m<float>)"#
    );
    assert_eq!(
        canonical(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | $_:#(:t; :@m<float>)"#
        ),
        r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | $_:#(:t; :@m<float>)"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; @m<int>); %("a"; @(1; 2)))"#),
        r#"= #(@(t; @m<int>); %("a"; @(1; 2)))"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; @m<int>); %("a"; @(1; 2)))"#),
        r#"= #(@(t; @m<int>); %("a"; @(1; 2)))"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; @m); %("a"; @(1; 2)))"#),
        r#"= #(@(t; @m); %("a"; @(1; 2)))"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; @m); %("a"; @(1; 2)))"#),
        r#"= #(@(t; @m); %("a"; @(1; 2)))"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869))[:@m >>= 3]"#),
        r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869))[:@m >>= 3]"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869))[:@m >>= 3]"#),
        r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869))[:@m >>= 3]"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | explode(:@m)"#),
        r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | explode(:@m)"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | explode(:@m)"#),
        r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | explode(:@m)"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) |{:@m} count"#),
        r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) |{:@m} count"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) |{:@m} count"#),
        r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) |{:@m} count"#
    );
    assert_eq!(
        canonical(r#"= %(a = :t; b = :@m<int>)"#),
        r#"= ($_ | %(a = :t; b = :@m<int>))"#
    );
    assert_eq!(
        canonical(r#"= ($_ | %(a = :t; b = :@m<int>))"#),
        r#"= ($_ | %(a = :t; b = :@m<int>))"#
    );
    assert_eq!(
        canonical(r#"= %(tags = @(1; 2)) | $_:@tags"#),
        r#"= ($_ | %(tags = @(1; 2))) | :@tags"#
    );
    assert_eq!(
        canonical(r#"= ($_ | %(tags = @(1; 2))) | :@tags"#),
        r#"= ($_ | %(tags = @(1; 2))) | :@tags"#
    );
    assert_eq!(
        canonical(r#"= 1 | $_:@provenance"#),
        r#"= 1 | $_:@provenance"#
    );
    assert_eq!(
        canonical(r#"= 1 | $_:@provenance"#),
        r#"= 1 | $_:@provenance"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | :@"my tags""#),
        r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | :@"my tags""#
    );
    assert_eq!(
        canonical(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | :@"my tags""#),
        r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | :@"my tags""#
    );
    assert_eq!(
        canonical(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | :@'my tags'"#),
        r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | :@"my tags""#
    );
    assert_eq!(
        canonical(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | :@"my tags""#),
        r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | :@"my tags""#
    );
    assert_eq!(
        canonical(
            r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | #(:t; :@"my tags"<float>)"#
        ),
        r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | $_:#(:t; :@"my tags"<float>)"#
    );
    assert_eq!(
        canonical(
            r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | $_:#(:t; :@"my tags"<float>)"#
        ),
        r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | $_:#(:t; :@"my tags"<float>)"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) |{:@"my tags"} count"#),
        r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) |{:@"my tags"} count"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) |{:@"my tags"} count"#),
        r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) |{:@"my tags"} count"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | explode(:@"my tags")"#),
        r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | explode(:@"my tags")"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | explode(:@"my tags")"#),
        r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | explode(:@"my tags")"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; @"my tags"<int>); %("a"; @(1; 2)))"#),
        r#"= #(@(t; @"my tags"<int>); %("a"; @(1; 2)))"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; @"my tags"<int>); %("a"; @(1; 2)))"#),
        r#"= #(@(t; @"my tags"<int>); %("a"; @(1; 2)))"#
    );
    assert_eq!(
        canonical(r#"= #(%("a"; @(1; 2))) | :@2"#),
        r#"= #(%("a"; @(1; 2))) | :@2"#
    );
    assert_eq!(
        canonical(r#"= #(%("a"; @(1; 2))) | :@2"#),
        r#"= #(%("a"; @(1; 2))) | :@2"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; a.b); %("a"; @(1; 2))) | :@"a.b""#),
        r#"= #(@(t; "a.b"); %("a"; @(1; 2))) | :@"a.b""#
    );
    assert_eq!(
        canonical(r#"= #(@(t; "a.b"); %("a"; @(1; 2))) | :@"a.b""#),
        r#"= #(@(t; "a.b"); %("a"; @(1; 2))) | :@"a.b""#
    );
    assert_eq!(
        canonical(r#"= %("@type" = "x") | :"@type""#),
        r#"= ($_ | %("@type" = "x")) | :"@type""#
    );
    assert_eq!(
        canonical(r#"= ($_ | %("@type" = "x")) | :"@type""#),
        r#"= ($_ | %("@type" = "x")) | :"@type""#
    );
    assert_eq!(
        canonical(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:*; -:@m)"#),
        r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | $_:#(:"*"; -:@m)"#
    );
    assert_eq!(
        canonical(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | $_:#(:"*"; -:@m)"#
        ),
        r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | $_:#(:"*"; -:@m)"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | #(:*; -:@"my tags")"#),
        r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | $_:#(:"*"; -:@"my tags")"#
    );
    assert_eq!(
        canonical(
            r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | $_:#(:"*"; -:@"my tags")"#
        ),
        r#"= #(@(t; "my tags"); %("a"; @(1; 2)); %("b"; @(3))) | $_:#(:"*"; -:@"my tags")"#
    );
    assert_eq!(
        canonical(r#"= %(a = 1; tags = @(1; 2)) | %(:*; -:@tags)"#),
        r#"= ($_ | %(a = 1; tags = @(1; 2))) | %(:"*"; -:@tags)"#
    );
    assert_eq!(
        canonical(r#"= ($_ | %(a = 1; tags = @(1; 2))) | %(:"*"; -:@tags)"#),
        r#"= ($_ | %(a = 1; tags = @(1; 2))) | %(:"*"; -:@tags)"#
    );
}
