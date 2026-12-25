//! The expression head: a query may open with `= expr`, one row
//! on a thread that stands on no node (spec: The Expression Head).
//! Until 0.78 it was sugar for `^ | (expr)`, one row from the root
//! anchor. Calculator detection (`is_calculator`) gates
//! the no-target invocation in qua/quai. Ruling #12 rides along:
//! shaped literals type themselves in arithmetic position.

use quarb::Defs;
use quarb::{expand, is_calculator};

fn canon(q: &str) -> String {
    expand(q, &Defs::default()).unwrap()
}

fn refuse(q: &str) -> String {
    expand(q, &Defs::default()).unwrap_err().to_string()
}

#[test]
fn head_and_root_anchor_print_as_written() {
    // The head and the value at the root are two queries, and each
    // prints as it was written: the head's thread stands on no node
    // (the user's ruling of 2026-12-08), the other at the root. They
    // were one tree, printed as the head.
    assert_eq!(canon("= 2 + 2"), "= 2 + 2");
    assert_eq!(canon("^ | (2 + 2)"), "^ | (2 + 2)");
    // Pipe from the head — commands compose.
    canon("= 2 + 2 | %(answer = $_)");
    // Parenthesized sub-expressions stay ordinary operands.
    canon("= (2 + 2) * 3");
    // An aggregate over the one-row stream.
    canon("= 3 @| count");
}

#[test]
fn head_composes_with_fragments() {
    // A command fragment applies to the head's row.
    canon("def &twice: | ($_ * 2); = 21 | &twice");
    // A query fragment may itself be expression-headed.
    canon("def &four: = 2 + 2; &four");
}

#[test]
fn head_stands_alone() {
    assert!(refuse("= 1 || /x").contains("expression head stands alone"));
}

#[test]
fn a_connective_word_stands_where_its_symbol_does() {
    // (the head's look-ahead knew the symbols alone: `= true .and.
    // false` was "unexpected trailing input at '.and.'")
    assert_eq!(canon("= true .and. false"), "= (true && false)");
    assert_eq!(canon("= true .et. false"), "= (true && false)");
    assert_eq!(canon("= true .and. .not. false"), "= (true && !false)");
    assert_eq!(canon("= 1 < 2 .and. 2 < 3"), "= (1 < 2 && 2 < 3)");
    assert_eq!(canon("/x | true .and. false"), "/x | (true && false)");
    assert_eq!(canon("/x | true .or. false"), canon("/x | true || false"));
    // at the head a disjunction's word is the union its symbol is
    assert!(refuse("= false .or. true").contains("expression head stands alone"));
    assert!(refuse("= false || true").contains("expression head stands alone"));
}

#[test]
fn parens_keep_their_navigational_meanings() {
    // Group alternation, quantified walks, mark anchors — all as
    // before the head existed; a leading paren is never a head.
    canon("(/a|/b)");
    canon("(/a/(x.rs|y.txt)|/b/z.rs)");
    // (mark anchors print in double parentheses)
    assert_eq!(canon("/a .m | $$.m/address"), "/a .m | $$.m/address");
    assert!(refuse("(|/a)").contains("at least one step"));
}

#[test]
fn calculator_detection() {
    // Expression heads and the lone root anchor qualify.
    assert!(is_calculator("= 2 + 2"));
    assert!(is_calculator("= 2 + 2 | %(x = $_)"));
    assert!(is_calculator("^ | count"));
    // the root named reads nothing of itself there, and what does
    // needs a source (the backlog's WI24)
    assert!(is_calculator("^ | 1 + 1"));
    assert!(is_calculator(r#"^ | "{}" | graft(json) | /a/*::"#));
    assert!(!is_calculator("^"));
    assert!(!is_calculator("^ | /a"));
    assert!(!is_calculator("^ | ::title"));
    assert!(!is_calculator("^ | %(t = ::title)"));
    assert!(!is_calculator("^ | [::x = 1]"));
    assert!(!is_calculator("^ | (/a @| count)"));
    assert!(is_calculator("def &four: = 2 + 2; &four"));
    // Anything that navigates does not.
    assert!(!is_calculator("/a"));
    assert!(!is_calculator("//x::y"));
    assert!(!is_calculator("= 2 || /x"));
    // A literal opens a head without the sigil (draft 166).
    assert!(is_calculator("1 + 1"));
    // Unparseable text answers false; the run path owns the error.
    assert!(!is_calculator("+ 1"));
}
