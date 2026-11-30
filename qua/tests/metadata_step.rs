//! The metadata step `^\` through the binary, on a named mount of a
//! literary reading (the user's rulings of 2026-11-27: a second root
//! "with all non-tree nodes under it"; "use ^\ in this pin"): the
//! roots outside the tree, what stands beneath them, the canonical
//! text, the refusals and the pointer for a lost backslash.

fn run(args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

fn qua(args: &[&str]) -> String {
    let out = run(args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[test]
fn the_metadata_step_through_the_binary() {
    let dir = std::env::temp_dir().join(format!("quarb-metadata-step-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let crito = dir.join("crito.tei.xml");
    std::fs::write(
        &crito,
        r##"<TEI xmlns="http://www.tei-c.org/ns/1.0"><text><body>
<p><milestone unit="page" resp="Stephanus" n="43"/><milestone unit="section" resp="Stephanus" n="43a"/>He said <said who="#socrates">“Why have you come at this hour, <persName ref="#crito">Crito</persName>?”</said> and waited.</p>
<p><milestone unit="section" resp="Stephanus" n="43b"/>It was still very early.</p>
</body></text></TEI>"##,
    )
    .unwrap();
    let mount = format!("p=lit:{}", crito.to_str().unwrap());
    for (query, answer) in [
        (r"^\stephanus/* | :name", "43\n43a\n43b"),
        (r"^\*<scheme> | :name", "stephanus"),
        (r"^\stephanus/*<page> | :name", "43"),
        (r"^\stephanus/43b->milestone::", "It"),
        (r"^\*<span> | :name", "quotation\nannotation"),
        (r"^\quotation<said>->start::", "“"),
        (r"^\quotation<said>->token<-start<persname>::", "Crito"),
        // no node of the tree
        (r"^\paragraph @| count", "0"),
        // after a pipe a navigation command opens with it, as one
        // opens with the root's anchor (the user's word of
        // 2026-11-28, of this form: "Keep as is."): from the root,
        // whatever node the thread stands on, the nodes reached once
        (r"/p | ^\stephanus/* | :name", "43\n43a\n43b"),
        (r"/p/paragraph | ^\*<scheme> | :name", "stephanus"),
        (r"/p/paragraph | ^\stephanus/*<page>->milestone::", "He"),
        // in an operand, on any thread, it reads from the root
        (
            r"/p/paragraph[2] | %(out = (^\stephanus/* @| count))",
            "%(out = 3)",
        ),
    ] {
        assert_eq!(qua(&[query, &mount]), answer, "{query}");
    }
    // the canonical text is the step as written
    let query = r"^\stephanus/43b->milestone::";
    assert_eq!(qua(&["--expand", query, &mount]), query);
    // refused: after a step, the deep form (kept), and a root with a
    // bare name after it, which is told of the backslash
    for (query, told) in [
        (r"/p^\stephanus", ""),
        (r"^\\stephanus", "kept for every node beyond the root"),
        ("^stephanus", r"'^\stephanus' its metadata"),
        ("/=>stephanus", ""),
    ] {
        let out = run(&[query, &mount]);
        assert!(!out.status.success(), "{query}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(told), "{query}: {err}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The manual knows the step and the text library's two commands
/// (the inventory's rows, lang's).
#[test]
fn the_manual_has_the_step_and_the_text_library() {
    for (word, told) in [
        (r"^\", "metadata step"),
        ("text:span", "text:span{context}(start; end)"),
        (
            "text:milestone-span",
            "text:milestone-span{context}(milestone?)",
        ),
    ] {
        let page = qua(&["man", word]);
        assert!(page.contains(told), "{word}: {page}");
    }
}
