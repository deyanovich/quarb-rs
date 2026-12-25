//! The mount string, `[NAME=][READING:]TARGET[?OPTIONS]`, read by
//! its text alone (the user's rulings of 2026-12-01: the term; quotes
//! take a target whole; an unknown word and a colon is refused, never
//! a file; the look at the disk goes; the first `?` outside quotes
//! opens the options).

use quarb::{MountString, read_mount_string, split_mount_strings, target_and_options};

/// A host that opens `kafka:` and `git:` beyond the readings.
fn read(text: &str) -> Result<MountString, String> {
    read_mount_string(text, &|word| matches!(word, "kafka" | "git")).map_err(|e| e.to_string())
}

fn parts(text: &str) -> (Option<String>, String) {
    let m = read(text).unwrap_or_else(|e| panic!("{text}: {e}"));
    (m.name, m.target.into_raw())
}

fn bare(target: &str) -> (Option<String>, String) {
    (None, target.to_string())
}

fn named(name: &str, target: &str) -> (Option<String>, String) {
    (Some(name.to_string()), target.to_string())
}

#[test]
fn a_name_in_front_is_what_a_bare_step_spells() {
    assert_eq!(parts("shelf.json"), bare("shelf.json"));
    assert_eq!(parts("lib=shelf.json"), named("lib", "shelf.json"));
    assert_eq!(
        parts("books.csv=books.csv"),
        named("books.csv", "books.csv")
    );
    assert_eq!(parts("2024=x.csv"), named("2024", "x.csv"));
    assert_eq!(
        parts("толстой=corpus:anna.atd"),
        named("толстой", "corpus:anna.atd")
    );
    // only the first `=` is asked
    assert_eq!(
        parts("data=year=2024/fleet.json"),
        named("data", "year=2024/fleet.json")
    );
    // the same text reads one way wherever it stands: no look at
    // the disk
    assert_eq!(
        parts("year=2024/fleet.json"),
        named("year", "2024/fleet.json")
    );
    assert_eq!(
        parts("./year=2024/fleet.json"),
        bare("./year=2024/fleet.json")
    );
    // what is no name leaves the string whole
    assert_eq!(parts("a/b=x.json"), bare("a/b=x.json"));
    assert_eq!(
        parts("semi.csv?delimiter=semicolon"),
        bare("semi.csv?delimiter=semicolon")
    );
    assert_eq!(parts("a--b=f.csv"), bare("a--b=f.csv"));
}

#[test]
fn a_word_and_a_colon_is_a_reading_a_scheme_or_a_refusal() {
    assert_eq!(parts("json2:shelf.json"), bare("json2:shelf.json"));
    assert_eq!(
        parts("lib=json2:shelf.json?root=/books"),
        named("lib", "json2:shelf.json?root=/books")
    );
    // readings stand one before another
    assert_eq!(
        parts("web:text:https://example.org/a?b=c"),
        bare("web:text:https://example.org/a?b=c")
    );
    // a URL is whole, whatever its scheme: its `=` and `?` are its own
    assert_eq!(
        parts("https://example.org/a?b=c"),
        bare("https://example.org/a?b=c")
    );
    assert_eq!(
        parts("ga=bigquery://p/quarb_ga?account=a@b.c"),
        named("ga", "bigquery://p/quarb_ga?account=a@b.c")
    );
    assert_eq!(
        parts("nosuchscheme://host/x"),
        bare("nosuchscheme://host/x")
    );
    // a source's own scheme, where the host knows the word
    assert_eq!(
        parts("kafka:orders?from=earliest"),
        bare("kafka:orders?from=earliest")
    );
    assert_eq!(parts("repo=git:."), named("repo", "git:."));
    // an unknown word is refused, never a file's name
    let e = read("zzz:fleet.json").unwrap_err();
    assert!(
        e.contains("the mount string 'zzz:fleet.json': 'zzz:' is no reading"),
        "{e}"
    );
    assert!(e.contains("'./zzz:fleet.json'"), "{e}");
    // a format is no word before a colon: it is the target's option,
    // and the refusal writes the string that replaces it (the user's
    // ruling of 2026-12-02; a browser's session took a format word
    // there through 0.75)
    for (written, replaced) in [
        ("csv:fleet.txt", "fleet.txt?format=csv"),
        (
            "f=md:notes.txt?root=/a",
            "f=notes.txt?root=/a&format=markdown",
        ),
        ("text:tsv:grain.txt", "text:grain.txt?format=tsv"),
        (
            "yml:https://x.org/api?page=2?",
            "https://x.org/api?page=2?format=yaml",
        ),
        ("csv:\"what?.txt\"", "\"what?.txt\"?format=csv"),
    ] {
        let e = read(written).unwrap_err();
        assert!(
            e.contains(&format!(
                "is no reading: a format is an option of the target, written after it, \
                 '{replaced}'"
            )),
            "{written}: {e}"
        );
    }
    // a word the `?format=` option of every host does not take is
    // the unknown word
    let e = read("sqlite:blog.db").unwrap_err();
    assert!(
        e.contains("'sqlite:' is no reading and no source this build opens"),
        "{e}"
    );
    // with `./` in front it is a path, and so is a drive
    assert_eq!(parts("./zzz:fleet.json"), bare("./zzz:fleet.json"));
    assert_eq!(parts("C:\\data\\x.json"), bare("C:\\data\\x.json"));
    assert_eq!(parts("d=C:/data/x.json"), named("d", "C:/data/x.json"));
    // a head that is no word (a digit first, a slash in it) is a path
    assert_eq!(parts("10:30.txt"), bare("10:30.txt"));
    assert_eq!(parts("dir/a:b.txt"), bare("dir/a:b.txt"));
}

#[test]
fn quotes_take_a_target_whole() {
    // a path that would read as a name, or as a word and a colon,
    // stands with `./` in front so that it reads back as a path
    assert_eq!(
        parts("\"year=2024/fleet.json\""),
        bare("./year=2024/fleet.json")
    );
    assert_eq!(parts("\"zzz:x.json\""), bare("./zzz:x.json"));
    assert_eq!(parts("data=\"a=b.json\""), named("data", "./a=b.json"));
    assert_eq!(
        parts("json2:\"json2:x.json\""),
        bare("json2:./json2:x.json")
    );
    // an absolute path, and one that reads as no more than a path,
    // are as they are
    assert_eq!(
        parts("\"/srv/year=2024/x.json\""),
        bare("/srv/year=2024/x.json")
    );
    assert_eq!(parts("\"my docs/fleet.json\""), bare("my docs/fleet.json"));
    // the options follow the closing quote; a quote inside is `\"`
    assert_eq!(
        parts("\"my docs/fleet.json\"?root=/hosts"),
        bare("my docs/fleet.json?root=/hosts")
    );
    // (a path that holds a quote, or a `?`, is handed on in its
    // quotes: it reads back as itself, and no reader of options
    // stops inside it)
    assert_eq!(parts("\"a \\\"b\\\".json\""), bare("\"a \\\"b\\\".json\""));
    assert_eq!(parts("\"what?.json\""), bare("\"what?.json\""));
    assert_eq!(
        parts("lib=json2:\"what?.json\"?root=/a"),
        named("lib", "json2:\"what?.json\"?root=/a")
    );
    assert_eq!(
        quarb::target_and_options("json2:\"what?.json\"?root=/a"),
        ("json2:\"what?.json\"", Some("root=/a"))
    );
    assert_eq!(
        quarb::target_and_options("\"what?.json\""),
        ("\"what?.json\"", None)
    );
    assert_eq!(quarb::unquoted_target("\"what?.json\""), "what?.json");
    assert_eq!(
        quarb::unquoted_target("\"a \\\"b\\\".json\""),
        "a \"b\".json"
    );
    assert_eq!(quarb::unquoted_target("plain.json"), "plain.json");
    assert_eq!(quarb::requoted_target("what?.json"), "\"what?.json\"");
    assert_eq!(quarb::requoted_target("plain.json"), "plain.json");
    // what is refused
    assert!(read("\"open.json").unwrap_err().contains("never closes"));
    assert!(
        read("\"a.json\"x")
            .unwrap_err()
            .contains("only the options follow")
    );
    assert!(read("\"\"").unwrap_err().contains("hold no target"));
    assert!(
        read("my\"docs\".json")
            .unwrap_err()
            .contains("quotes go around the whole target")
    );
    assert!(read("lib=").is_ok_and(|m| m.name.is_none()));
    assert!(read("").unwrap_err().contains("names no source"));
}

#[test]
fn a_read_string_reads_back_as_itself() {
    for text in [
        "shelf.json",
        "lib=shelf.json",
        "\"year=2024/fleet.json\"",
        "data=\"a=b.json\"",
        "json2:\"json2:x.json\"?root=/a",
        "lib=json2:shelf.json?root=/books",
        "https://example.org/a?b=c",
    ] {
        let once = read(text).unwrap();
        let twice = read(&once.raw_text()).unwrap();
        assert_eq!(once, twice, "{text}");
    }
}

#[test]
fn the_options_open_at_the_first_question_mark() {
    assert_eq!(target_and_options("shelf.json"), ("shelf.json", None));
    assert_eq!(
        target_and_options("semi.csv?delimiter=semicolon&null=NA"),
        ("semi.csv", Some("delimiter=semicolon&null=NA"))
    );
    // a `?` in an option's value is the value's: the directory's
    // wildcard needs no rule of its own
    assert_eq!(
        target_and_options("docs?include=?ar.txt"),
        ("docs", Some("include=?ar.txt"))
    );
    assert_eq!(target_and_options("shelf.json?"), ("shelf.json", Some("")));
}

#[test]
fn several_strings_are_split_at_white_space_outside_quotes() {
    assert_eq!(
        split_mount_strings("lib=shelf.json  authors=authors.csv"),
        ["lib=shelf.json", "authors=authors.csv"]
    );
    assert_eq!(
        split_mount_strings("docs=\"my docs/x.json\" b=y.csv"),
        ["docs=\"my docs/x.json\"", "b=y.csv"]
    );
    assert_eq!(split_mount_strings("  one.json\n"), ["one.json"]);
    assert_eq!(
        split_mount_strings("\"a \\\" b.json\" c"),
        ["\"a \\\" b.json\"", "c"]
    );
    assert!(split_mount_strings("   ").is_empty());
}

/// A mount string prints masked and reads back as written: what a
/// text quotes holds no secret, and what a host reads again is whole.
#[test]
fn a_mount_string_prints_masked_and_reads_back_whole() {
    let m = read("db=neo4j://ada:MadeUp7@127.0.0.1:1/app?key=id").unwrap();
    assert_eq!(m.to_string(), "db=neo4j://ada:***@127.0.0.1:1/app?key=id");
    assert_eq!(
        m.raw_text(),
        "db=neo4j://ada:MadeUp7@127.0.0.1:1/app?key=id"
    );
    assert_eq!(format!("{m:?}").contains("MadeUp7"), false, "{m:?}");
    // a mount string that does not read is refused with no secret
    let refused = read("pg:host=h port=1 user=virgil password='M u 7'").unwrap_err();
    assert!(
        !refused.contains("M u 7") && !refused.contains("u 7"),
        "{refused}"
    );
    assert!(refused.contains("password=***"), "{refused}");
}
