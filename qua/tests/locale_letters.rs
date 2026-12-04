//! A locale's own letters have their places under `sort(LOCALE)`.
//! The collation data of colligo 0.2.0 had lost every tailored
//! letter that CLDR writes decomposed in its rules, and a Danish å
//! beside its `aa`: Spanish ñ sorted as n with a mark ("ña" before
//! "nube"), Czech č as c, Turkish ç as c, Swedish ü as u, and
//! Danish å stood at a. It read Turkish I as the capital of i,
//! knew one of the three spellings of Uzbek oʻ, gave Canadian
//! French the accent order of French, and sorted Hawaiian by the
//! root's alphabet. colligo 0.3.0 has each as ICU has it (found by
//! lang on 0.76.0, 2026-12-02; the user's words of 2026-12-03:
//! "fix colligo, ship fix with 0.77", then "Please fix all issues
//! in colligo").

use quarb::{QueryResult, Value};

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(r#"{"w": [1]}"#).unwrap()
}

fn one(q: &str) -> String {
    match quarb::run(q, &doc()).unwrap_or_else(|e| panic!("{q}: {e}")) {
        QueryResult::Values(vs) => {
            assert_eq!(vs.len(), 1, "{q}");
            vs[0].to_quarb()
        }
        other => panic!("{q}: expected values, got {other:?}"),
    }
}

/// `words`, given in reverse, sorted under `locale`.
fn sorted(locale: &str, words: &[&str]) -> String {
    let list: Vec<String> = words.iter().rev().map(|w| format!("{w:?}")).collect();
    one(&format!(r#"= @({}) | sort("{locale}")"#, list.join("; ")))
}

#[test]
fn spanish_and_galician_have_their_enye() {
    assert_eq!(
        sorted("es", &["nube", "nz", "ña", "ñu", "oa"]),
        r#"@("nube"; "nz"; "ña"; "ñu"; "oa")"#
    );
    assert_eq!(sorted("gl", &["nz", "ña", "oa"]), r#"@("nz"; "ña"; "oa")"#);
}

/// The three letters after z, å the last of them, and ü a variant
/// of y. Swedish has its own order of the three. Norwegian as it
/// is written, nb and nn, has the rules CLDR keeps under `no`:
/// colligo 0.2.0 answered both with the root order.
#[test]
fn the_nordic_letters_follow_z() {
    for locale in ["da", "no", "nb", "nn", "nb-NO"] {
        assert_eq!(
            sorted(locale, &["aa", "va", "ya", "üa", "zz", "æa", "øa", "åa"]),
            r#"@("aa"; "va"; "ya"; "üa"; "zz"; "æa"; "øa"; "åa")"#,
            "{locale}"
        );
    }
    assert_eq!(
        sorted("sv", &["va", "ya", "üa", "zz", "åa", "äa", "öa"]),
        r#"@("va"; "ya"; "üa"; "zz"; "åa"; "äa"; "öa")"#
    );
}

#[test]
fn czech_slovak_turkish_and_maltese_letters() {
    assert_eq!(
        sorted(
            "cs",
            &["cz", "ča", "da", "ha", "ch", "ia", "rz", "řa", "sz", "ša"]
        ),
        r#"@("cz"; "ča"; "da"; "ha"; "ch"; "ia"; "rz"; "řa"; "sz"; "ša")"#
    );
    assert_eq!(
        sorted("sk", &["cz", "ča", "da", "oz", "ôa", "pa"]),
        r#"@("cz"; "ča"; "da"; "oz"; "ôa"; "pa")"#
    );
    assert_eq!(
        sorted(
            "tr",
            &["cz", "ça", "da", "gz", "ğa", "ha", "sz", "şa", "ta"]
        ),
        r#"@("cz"; "ça"; "da"; "gz"; "ğa"; "ha"; "sz"; "şa"; "ta")"#
    );
    // Maltese puts each dotted letter before the plain one
    assert_eq!(
        sorted("mt", &["fz", "ġa", "ga", "xz", "ża", "za"]),
        r#"@("fz"; "ġa"; "ga"; "xz"; "ża"; "za")"#
    );
}

/// Canadian French compares accents from the end of the word
/// (CLDR's `[backwards 2]`): the last accent decides. French
/// compares them from the start.
#[test]
fn canadian_french_reads_accents_from_the_end() {
    assert_eq!(
        sorted("fr-CA", &["cote", "côte", "coté", "côté"]),
        r#"@("cote"; "côte"; "coté"; "côté")"#
    );
    assert_eq!(
        sorted("fr", &["cote", "coté", "côte", "côté"]),
        r#"@("cote"; "coté"; "côte"; "côté")"#
    );
}

/// Turkish I is the capital of ı, and İ that of i.
#[test]
fn turkish_capitals_go_with_their_letters() {
    for locale in ["tr", "az"] {
        assert_eq!(
            sorted(locale, &["hz", "ıa", "Ib", "ıc", "ia", "İb", "ic", "ja"]),
            r#"@("hz"; "ıa"; "Ib"; "ıc"; "ia"; "İb"; "ic"; "ja")"#,
            "{locale}"
        );
    }
}

/// Uzbek oʻ and gʻ follow z, in each of the spellings CLDR equates
/// (the turned comma, the left quotation mark, the apostrophe).
/// Hawaiian has its vowels before its consonants and the ʻokina
/// last.
#[test]
fn uzbek_and_hawaiian_follow_their_rules() {
    assert_eq!(
        sorted("uz", &["zo", "oʻn", "o‘p", "o'q", "gʻa", "sha", "cha"]),
        r#"@("zo"; "oʻn"; "o‘p"; "o'q"; "gʻa"; "sha"; "cha")"#
    );
    assert_eq!(
        sorted("haw", &["a", "e", "i", "o", "u", "h", "k", "w", "ʻ"]),
        r#"@("a"; "e"; "i"; "o"; "u"; "h"; "k"; "w"; "ʻ")"#
    );
}
