//! A list command at the head of a field under the map pipe reads
//! the item, and is told nothing (the review of 2026-12-17,
//! commands-stdlib W6).
//!
//! "Under the map pipe an item is the command's topic by that pipe's
//! own rule, and nothing is told": `= @(1; 2; 3) $| sum` answers the
//! items and says nothing. The same reducer at the head of a field,
//! `$| %(s = sum; m = mean)`, was told NOT_A_LIST in the plain pipe's
//! words, once for each, the field's head being a pipeline of its
//! own that set the map pipe's mark aside. A command after a plain
//! pipe inside the field is under that pipe's rule and is told, as
//! is the head of a field after the plain pipe.
//!
//! Every value held here is what the tool printed when the work was
//! built.

/// Standard output without its last line end, and standard error
/// trimmed.
fn qua(query: &str) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .arg(query)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

#[test]
fn the_head_of_a_field_under_the_map_pipe_is_told_nothing() {
    assert_eq!(
        qua("= @(1; 2; 3) $| sum"),
        ("@(1; 2; 3)".to_string(), String::new())
    );
    assert_eq!(
        qua("= @(1; 2; 3) $| %(s = sum; m = mean)"),
        (
            "@%(@(s; m); %(1; 1.0); %(2; 2.0); %(3; 3.0))".to_string(),
            String::new()
        )
    );
    // an item that is a list is read as the list it is
    assert_eq!(
        qua("= @(@(1; 2); @(3)) $| %(s = sum)"),
        ("@%(@(s); %(3); %(3))".to_string(), String::new())
    );
}

#[test]
fn the_plain_pipe_in_a_field_keeps_its_rule() {
    // after a plain pipe inside the field
    let (out, said) = qua("= @(1; 2; 3) $| %(s = ($_ + 1 | sum))");
    assert_eq!(out, "@%(@(s); %(2); %(3); %(4))");
    assert_eq!(said, WANT_AFTER_A_PIPE);
    // the second command of the field's own tail
    let (out, said) = qua("= @(@(1; 2); @(3)) $| %(s = sum | mean)");
    assert_eq!(out, WANT_SECOND_OUT);
    assert_eq!(said, WANT_SECOND_SAID);
    // the head of a field after the plain pipe
    let (out, said) = qua("= 5 | %(a = sum)");
    assert_eq!(out, "%(a = 5)");
    assert_eq!(said, WANT_PLAIN_HEAD);
}

const WANT_AFTER_A_PIPE: &str = "warning NOT_A_LIST (pipeline): 'sum' takes a list: after the plain pipe it was handed a lone value 3 times (the first: 2) and read each as a list of one; the threads together are read after the aggregation pipe, '@| sum', and a list is handed to it as the topic, '::tags | sum'. Spell it another way: qua man NOT_A_LIST";
const WANT_SECOND_OUT: &str = "@%(@(s); %(3.0); %(3.0))";
const WANT_SECOND_SAID: &str = "warning NOT_A_LIST (pipeline): 'mean' takes a list: after the plain pipe it was handed a lone value 2 times (the first: 3) and read each as a list of one; the threads together are read after the aggregation pipe, '@| mean', and a list is handed to it as the topic, '::tags | mean'. Spell it another way: qua man NOT_A_LIST";
const WANT_PLAIN_HEAD: &str = "warning NOT_A_LIST (pipeline): 'sum' takes a list: after the plain pipe it was handed a lone value (5) and read it as a list of one; the threads together are read after the aggregation pipe, '@| sum', and a list is handed to it as the topic, '::tags | sum'. Spell it another way: qua man NOT_A_LIST";
