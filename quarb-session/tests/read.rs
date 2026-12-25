//! `Session::read`: what a session's text is, read once for every
//! host (the review of 2026-11-23, front ends R2 and T3). The
//! terminal's loop, the notebook runner, the browser's line and its
//! cell each decided it for themselves, and differed.
use quarb_session::doc::Doc;
use quarb_session::{LocalExecutor, MemStore, Read, Reader, Session};

fn session() -> Session {
    let doc = Doc::parse(
        r#"{"books": [{"title": "Anna Karenina", "price": 25}, {"title": "Iliad", "price": 18}]}"#,
        "json",
    )
    .unwrap();
    let mut s = Session::new(
        Box::new(LocalExecutor::new(doc, (1_753_500_000, 0), false)),
        Box::new(MemStore),
    );
    // line 1 has run
    let cells = s.eval("/books/*/price::").unwrap();
    s.commit("/books/*/price::", cells);
    s
}

fn query(text: &str, fresh: bool) -> Read {
    Read::Query {
        text: text.to_string(),
        fresh,
    }
}

#[test]
fn a_line_is_read_once_for_every_host() {
    let s = session();
    let line = |t: &str| s.read(t, Reader::Line);
    // the manual and the build are no queries
    assert!(matches!(line("man sort"), Read::Manual(Ok(_))));
    assert!(matches!(line("version"), Read::Manual(Ok(_))));
    assert!(matches!(line("man nosuchword"), Read::Manual(Err(_))));
    // a query, as written
    assert_eq!(
        line("  /books/* @| count "),
        query("/books/* @| count", false)
    );
    // the mount statement is a line, whatever its mount strings
    // say, and the colon statement of 0.75 too (the host refuses it
    // in the model's words); `remount` is a word of its own
    assert_eq!(
        line("mount books=?null=NA"),
        Read::Mount("mount books=?null=NA".to_string())
    );
    assert_eq!(
        line("mount books=other.json authors=authors.csv;"),
        Read::Mount("mount books=other.json authors=authors.csv;".to_string())
    );
    assert_eq!(
        line("mount books: other.json"),
        Read::Mount("mount books: other.json".to_string())
    );
    assert_eq!(line("remount"), Read::Remount);
    assert_eq!(line("remount;"), Read::Remount);
    // any other statement of the model grammar is a model cell (the
    // user's ruling of 2026-12-22, IM107), and a path whose first
    // step bears such a word is a query
    assert_eq!(
        line("unit cubit = 0.45 m;"),
        Read::Model("unit cubit = 0.45 m;".to_string())
    );
    assert_eq!(
        line("ref /books/*::author --> /authors/row[::name = $];"),
        Read::Model("ref /books/*::author --> /authors/row[::name = $];".to_string())
    );
    assert_eq!(line("/unit::x"), query("/unit::x", false));
    assert_eq!(
        line("unmount books authors;"),
        Read::Unmount(vec!["books".to_string(), "authors".to_string()])
    );
    assert_eq!(line("unmount"), Read::Unmount(Vec::new()));
    assert_eq!(
        line("remount books"),
        Read::Refused(
            "'remount' reads every source again and takes no operand: 'books' was given; to \
             read one source under other options, 'mount NAME=?options'"
                .to_string()
        )
    );
    // the previous line, resolved to its label before anything else
    // reads the line
    assert_eq!(line("&_ @| count"), query("&1 @| count", false));
    assert_eq!(line("&_!"), query("&1", true));
    assert_eq!(line("&_="), Read::Stored(1));
    assert!(matches!(line("&-5"), Read::Refused(_)));
    // a definition is a line that opens with the word
    assert_eq!(
        line("def &cheap: [::price < 20];"),
        Read::Definitions("def &cheap: [::price < 20];".to_string())
    );
    // the history's suffixes, plain and rounded, alone and heading a
    // pipe
    assert_eq!(line("&1="), Read::Stored(1));
    assert_eq!(line("(=1=)"), Read::Stored(1));
    assert_eq!(line("&1! @| sum"), query("&1 @| sum", true));
    assert_eq!(line("(=1!) @| sum"), query("&1 @| sum", true));
    assert_eq!(line("&1= @| sum"), query("= @(25; 18) | ... @| sum", false));
    // a stored result of a line that has not run, and one that
    // stands where it has no meaning
    assert_eq!(
        line("&9= @| sum"),
        Read::Refused("&9= has no captured result (line 9 hasn't run)".to_string())
    );
    assert!(matches!(line("= (&1=) | dim"), Read::Refused(why) if why.contains("or at its head")));
    // the suffix of 0.74, by name, wherever it stands; a table's
    // sigil and a text are the query's own
    for t in ["&1#", "&1# @| sum", "= (&1#) | dim"] {
        assert_eq!(
            line(t),
            Read::Refused("'&1#' is retired: the stored result of line 1 is '&1='".to_string()),
            "{t}"
        );
    }
    assert_eq!(line("/books/* @| #"), query("/books/* @| #", false));
    assert_eq!(
        line(r#"= "see &1# and &1= there""#),
        query(r#"= "see &1# and &1= there""#, false)
    );
}

#[test]
fn a_cell_is_read_as_a_files() {
    let s = session();
    let cell = |t: &str| s.read(t, Reader::Cell);
    assert!(matches!(cell("man sort"), Read::Manual(Ok(_))));
    // a file names its cell
    assert!(
        matches!(cell("&_ @| count"), Read::Refused(why) if why.contains("a notebook names its cell"))
    );
    // definitions alone are the table's; a definition and its query
    // are the query, run whole
    let defs = "def &cheap: [::price < 20];";
    assert_eq!(cell(defs), Read::Definitions(defs.to_string()));
    let both = "def &cheap: [::price < 20];\n/books/* @| &cheap @| count";
    assert_eq!(cell(both), query(both, false));
    // a model cell, and the re-read of the one source
    assert_eq!(
        cell("mount books=other.json;"),
        Read::Model("mount books=other.json;".to_string())
    );
    assert_eq!(
        cell("mount ?null=NA"),
        Read::Model("mount ?null=NA".to_string())
    );
    assert_eq!(cell("remount"), Read::Remount);
    // the history's suffixes are a cell's as they are a line's (the
    // browser's cell sent them to the engine)
    assert_eq!(cell("&1="), Read::Stored(1));
    assert_eq!(cell("&1! @| sum"), query("&1 @| sum", true));
    assert_eq!(cell("&1= @| sum"), query("= @(25; 18) | ... @| sum", false));
    assert_eq!(
        cell("&1#"),
        Read::Refused("'&1#' is retired: the stored result of line 1 is '&1='".to_string())
    );
}
