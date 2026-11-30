//! The thread tree (spec: The Pipeline, `@| threads`): the lineage
//! the run records when the query asks for it, drawn as text — every
//! step of the expanded query a level, a thread's line its cursor
//! after the step (the position relative to the line above: `…`
//! unchanged, `…` the position above with the step's literal part and
//! then what the wildcards matched, whole otherwise), the forks
//! children, each aggregation a paragraph.

use quarb::{QueryResult, Value};

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"books":[
            {"title":"Pride and Prejudice","year":1813,"tags":["love","wit"]},
            {"title":"Hamlet","year":1603,"tags":["ghost"]},
            {"title":"Tom Sawyer","year":1876,"tags":[]}]}"#,
    )
    .unwrap()
}

fn text(q: &str) -> String {
    let run = quarb::Run::ambient();
    let out = quarb::Query::parse(q, &doc())
        .unwrap_or_else(|e| panic!("{q}: {e}"))
        .run(&doc(), &run)
        .unwrap_or_else(|e| panic!("{q}: {e}"));
    match out.result {
        QueryResult::Values(vs) => match vs.as_slice() {
            [Value::Str(s)] => s.clone(),
            other => panic!("{q}: {other:?}"),
        },
        QueryResult::Nodes(ns) => panic!("{q}: nodes {ns:?}"),
    }
}

/// The page's example: a fork, a projection, a predicate that ends
/// one thread, a push, then a fold as a paragraph of its own.
#[test]
fn every_step_is_a_level_and_a_fold_a_paragraph() {
    assert_eq!(
        text("/books/* | ::year | [$_ > 1800] | .y @|{.y} count @| threads"),
        "\
root  (/; ∅)
└─ /books/*
   ├─ (…/1; ∅)
   │  └─ ::year  (…; 1813)
   │     └─ [$_ > 1800]  (…; 1813)
   │        └─ .y  (…; 1813)
   ├─ (…/2; ∅)
   │  └─ ::year  (…; 1603)
   └─ (…/3; ∅)
      └─ ::year  (…; 1876)
         └─ [$_ > 1800]  (…; 1876)
            └─ .y  (…; 1876)
@|{.y} count
├─ .y = 1813  (∅; 1)
└─ .y = 1876  (∅; 1)"
    );
}

/// A step inside a branch is a level of its own, and so is a mark on
/// the walk; a thread exhausted at a step has no line under its last
/// level.
#[test]
fn steps_within_a_branch_and_an_exhausted_thread() {
    assert_eq!(
        text("/books/* .b /tags/* @| threads"),
        "\
root  (/; ∅)
└─ /books/*
   ├─ (…/1; ∅)
   │  └─ .b  (…; ∅)
   │     └─ /tags/*
   │        ├─ (…/1; ∅)
   │        └─ (…/2; ∅)
   ├─ (…/2; ∅)
   │  └─ .b  (…; ∅)
   │     └─ /tags/*
   │        └─ (…/1; ∅)
   └─ (…/3; ∅)
      └─ .b  (…; ∅)"
    );
}

/// A reduction is a paragraph with one answer standing nowhere; the
/// steps after it nest under the answer.
#[test]
fn a_reduction_is_a_paragraph_with_one_answer() {
    assert_eq!(
        text("/books/* | ::year @| sum | .s @| threads"),
        "\
root  (/; ∅)
└─ /books/*
   ├─ (…/1; ∅)
   │  └─ ::year  (…; 1813)
   ├─ (…/2; ∅)
   │  └─ ::year  (…; 1603)
   └─ (…/3; ∅)
      └─ ::year  (…; 1876)
@| sum
└─ (∅; 5292)
   └─ .s  (∅; 5292)"
    );
}

/// Alike threads merging at a step (the parent of both tags is the
/// one tags node): the first continues with the count, the others
/// end with the mark. A branch's elements are one step level.
#[test]
fn alike_threads_merge_at_a_step() {
    assert_eq!(
        text("/books/1/tags/* | \\ @| threads"),
        "\
root  (/; ∅)
└─ /books/1/tags/*
   ├─ (…/1; ∅)
   │  └─ \\
   │     └─ (/books/1/tags; ∅)  (2 merged)
   └─ (…/2; ∅)
      └─ \\
         └─ (/books/1/tags; ∅)  ⤴ merged"
    );
}

/// `-d` counts the steps within a paragraph; `-c` adds the capsa.
#[test]
fn depth_and_capsa_options() {
    assert_eq!(
        text("/books/* | ::year | .y @| threads(-d=1)"),
        "\
root  (/; ∅)
└─ /books/*
   ├─ (…/1; ∅)
   ├─ (…/2; ∅)
   └─ (…/3; ∅)"
    );
    assert_eq!(
        text("/books/1 | .t(::title) | ::year @| threads(-c)"),
        "\
root  (/; ∅)
└─ /books/1
   └─ (…; ∅)
      └─ .t(::title)  (…; ∅)
         └─ ::year  (…; 1813)  [.t = \"Pride and Prejudice\"]"
    );
}

/// A projection glued to the head's path is a level of its own, as
/// it is after a pipe (spec: threads, "a glued projection a level of
/// its own"). A navigation command recorded it and the head's path
/// did not: the tree drew no `::title` level and an empty topic at
/// its leaves (lang's finding of 2026-11-28).
#[test]
fn a_projection_glued_to_the_heads_path_is_a_level() {
    let glued = text("/books/*[::year > 1700]::title @| threads");
    assert_eq!(
        glued,
        "\
root  (/; ∅)
└─ /books/*[::year > 1700]
   ├─ (…/1; ∅)
   │  └─ ::title  (…; Pride and Prejudice)
   └─ (…/3; ∅)
      └─ ::title  (…; Tom Sawyer)"
    );
    // character for character the piped form's tree
    assert_eq!(glued, text("/books/*[::year > 1700] | ::title @| threads"));
    // and before a reduction, its members' lines
    assert_eq!(
        text("/books/*::year @| sum @| threads"),
        "\
root  (/; ∅)
└─ /books/*
   ├─ (…/1; ∅)
   │  └─ ::year  (…; 1813)
   ├─ (…/2; ∅)
   │  └─ ::year  (…; 1603)
   └─ (…/3; ∅)
      └─ ::year  (…; 1876)
@| sum
└─ (∅; 5292)"
    );
}
