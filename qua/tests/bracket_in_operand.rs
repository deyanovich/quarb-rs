//! A bracket or a field glued to a projection reads each node's own
//! value wherever the path stands (the user's ruling of 2026-11-27:
//! "Agreed, mend the bracket before the release"), through the
//! binary: the answer, and the canonical text `--expand` prints,
//! which keeps the glued spelling and the parenthesis of
//! `(PATH::p)[n]`.

fn qua(args: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[test]
fn a_bracket_and_a_field_glued_to_a_projection_in_an_operand() {
    let dir = std::env::temp_dir().join(format!("quarb-bracket-operand-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let plays = dir.join("plays.json");
    std::fs::write(
        &plays,
        r#"{"plays": [{"title": "Hamlet", "places": ["Elsinore", "a plain in Denmark"]}, {"title": "Macbeth", "places": ["a heath", "Forres", "Inverness"]}]}"#,
    )
    .unwrap();
    let plays = plays.to_str().unwrap();
    for (query, answer) in [
        // each play's second place
        (
            "^ | %(a = /plays/*::places[2])",
            r#"%(a = @("a plain in Denmark"; "Forres"))"#,
        ),
        // the bracket after the parenthesis reads what the group
        // answers: the second play's whole list
        (
            "^ | %(a = (/plays/*::places)[2])",
            r#"%(a = @("a heath"; "Forres"; "Inverness"))"#,
        ),
        // one node, one value
        (
            "^ | %(a = /plays/*[1]::places[2])",
            r#"%(a = "a plain in Denmark")"#,
        ),
    ] {
        assert_eq!(qua(&[query, plays]), answer, "{query}");
        // the canonical text is the query as written
        assert_eq!(qua(&["--expand", query, plays]), query, "{query}");
    }
    // at the head of a query the same read is a command over the pipe
    assert_eq!(
        qua(&["--expand", "/plays/*::places[2]", plays]),
        "/plays/*::places | $_[2]"
    );

    // a field glued to a projection: each paragraph's own record
    let crito = dir.join("crito.tei.xml");
    std::fs::write(
        &crito,
        r##"<TEI xmlns="http://www.tei-c.org/ns/1.0"><text><body>
<p><milestone unit="page" resp="Stephanus" n="43"/><milestone unit="section" resp="Stephanus" n="43a"/>Why have you come at this hour, Crito?</p>
<p><milestone unit="section" resp="Stephanus" n="43b"/>It is still very early.</p>
</body></text></TEI>"##,
    )
    .unwrap();
    let mount = format!("p=lit:{}", crito.to_str().unwrap());
    let query = "^ | %(a = /p//paragraph::milestones:stephanus)";
    assert_eq!(qua(&[query, &mount]), r#"%(a = @("43a"; "43b"))"#);
    assert_eq!(qua(&["--expand", query, &mount]), query);
    let _ = std::fs::remove_dir_all(&dir);
}
