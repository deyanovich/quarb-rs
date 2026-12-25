//! A chain nested in chains, in a session: a line of a session is
//! as long as it is written, so the tree it reads is as deep as the
//! nesting bound times the chain's. (Ten levels of 4,900 operands
//! ended a session of the release build on a stack overflow, in a
//! walk of the parser's that asked for no room: the lead the review
//! of 2026-12-17 left under syntax B6. That walk and the next grow
//! their stack. What is held here is the depth this build answers:
//! a deeper tree is still met by walks that grow none, the ledger's
//! fix F14.)
use std::path::PathBuf;
use std::process::Command;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quai-chains-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `levels` of parentheses, each a chain of `chain` operands whose
/// first is the level below: a tree `levels * chain` deep.
fn nest(levels: usize, chain: usize) -> String {
    let mut inner = "1".to_string();
    for _ in 0..levels {
        inner = format!("({inner}{})", " + 1".repeat(chain));
    }
    format!("= {inner}")
}

#[test]
fn a_chain_nested_in_chains_is_answered() {
    let dir = scratch("run");
    for (levels, chain) in [(2, 4900), (4, 4900)] {
        std::fs::write(
            dir.join("sum.quai"),
            format!("    {}\n", nest(levels, chain)),
        )
        .unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_quai"))
            .args(["--run", "sum.quai"])
            .current_dir(&dir)
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        let told = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{levels} levels of {chain}: {}",
            &told[..told.len().min(300)]
        );
        assert!(
            said.ends_with(&format!("\n    {}\n\n", levels * chain + 1)),
            "{levels} levels of {chain}: …{}",
            &said[said.len().saturating_sub(40)..]
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
