//! "Without a collation `sort` orders by class, null first, then
//! booleans, numbers, instants, quantities, text and lists, each class
//! in its own order" (spec: sort), and the order is total: a list
//! sorts one way however it is given. Until 0.80 a quantity whose
//! dimension's name stands before `1` in the text order (a price,
//! `2_$/kg`, of dimension `$/M`) stood below a ratio by name, the
//! ratio below a number by magnitude, and the number below the price
//! by name, so one list of the three sorted three ways. The review of
//! 2026-12-17, values B14.
//!
//! Every value held here is what the tool printed when the work was
//! built.

/// Standard output folded to one line; after it, behind ` !! `, what
/// standard error says.
fn qua(query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .arg(query)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let fold = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (o, e) = (fold(&out.stdout), fold(&out.stderr));
    if e.is_empty() {
        o
    } else {
        format!("{o} !! {e}")
    }
}

fn held(pairs: &[(&str, &str)]) {
    let mut wrong = Vec::new();
    for (query, want) in pairs {
        let got = qua(query);
        if got != *want {
            wrong.push(format!("{query}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn one_list_sorts_one_way() {
    held(&[
        ("= @(5; 3_%; 2_$/kg) | sort", "@(3_%; 5; 2_$/kg)"),
        ("= @(3_%; 2_$/kg; 5) | sort", "@(3_%; 5; 2_$/kg)"),
        ("= @(2_$/kg; 5; 3_%) | sort", "@(3_%; 5; 2_$/kg)"),
        (
            "= @(2_$/kg; 5; 3_%; 1_km; 0.01; 7_$/kg; 2_m) | sort",
            "@(0.01; 3_%; 5; 2_m; 1_km; 2_$/kg; 7_$/kg)",
        ),
        (
            "= @(1_km; 2_$/kg; 0.01; 2_m; 7_$/kg; 3_%; 5) | sort",
            "@(0.01; 3_%; 5; 2_m; 1_km; 2_$/kg; 7_$/kg)",
        ),
        // a ratio and a number meet by magnitude, as before
        ("= @(0.5; 5_%; 1; 150_%) | sort", "@(5_%; 0.5; 1; 150_%)"),
    ]);
}
