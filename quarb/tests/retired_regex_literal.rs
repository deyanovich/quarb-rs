//! The regular expression literal of old, `~(…)`, at the right of a
//! comparison (the user's ruling of 2026-12-22, IM110: "agreed,
//! (a)"). It was retired for `(/…/)` with draft 166, and at the right
//! of a comparison it still parsed, as another query:
//! `[::title == ~(Ham.*)]` read as `[::title == (~Ham.*)]`, the
//! wildcard step over a name, and answered nothing with no word. It
//! is refused there with the pointer.

fn parse(q: &str) -> Result<String, String> {
    quarb::expand(q, &quarb::Defs::default()).map_err(|e| e.to_string())
}

#[test]
fn the_old_literal_is_refused_at_the_right_of_a_comparison() {
    for q in [
        "/books/*[::title == ~(Ham.*)]",
        "/books/*[::title !== ~(Ham.*)]",
        "/books/*[::title = ~(Ham.*)]",
        "/books/* | ::title | [$_ == ~(Ham.*)]",
    ] {
        assert_eq!(
            parse(q),
            Err(
                "parse error: '~(…)' is the regular expression literal of old, which is \
                 retired: a pattern is written with its own parentheses after '==' or '!==', \
                 '== (/…/)'; a path that opens with the wildcard step stands in parentheses \
                 there"
                    .to_string()
            ),
            "{q}"
        );
    }
}

#[test]
fn the_literal_and_the_wildcard_step_read_as_they_did() {
    // the pattern comparison with the literal of today
    assert_eq!(
        parse("/books/*[::title == (/Ham.*/)]"),
        Ok("/books/*[::title == (/Ham.*/)]".to_string())
    );
    // the wildcard step where a path stands, and in parentheses at
    // the right of a comparison
    assert!(parse("/books~title").is_ok(), "{:?}", parse("/books~title"));
    assert!(
        parse("/books/*[::title = (~title::)]").is_ok(),
        "{:?}",
        parse("/books/*[::title = (~title::)]")
    );
}
