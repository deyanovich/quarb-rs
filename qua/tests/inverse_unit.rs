//! A unit that only divides, `1/h`, at the command line (the user's
//! rulings of 2026-12-21): a number divided by a quantity is a
//! quantity of the inverse dimension (L17, (b)); a unit may open
//! with `1/` wherever a unit is read, so that what the engine prints
//! reads back (L89, 1(a): "1(a) is not specific to the division of a
//! number by a quantity - you can already get the same issue with
//! 4_m/s div 2_m (result: 2_1/s)"); `idiv` and `mod` of a number by a
//! quantity stay refused (L89, 2(a)).
//!
//! The lines are the ones the rulings were made on: `6 / 2_h` was
//! null with no word, `5_1/h` and `<_1/s>` were parse errors, a text
//! `2 1/s` beside a quantity was read as none, and a quantity written
//! into a file as `2_1/s` came back a text.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-inverse-unit-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("rates.csv"),
        "name,f,g\na,2,2 1/s\nb,3,3_1/s\nc,4,4 Hz\n",
    )
    .unwrap();
    dir
}

fn qua(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap().trim().to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

/// The answer of a run that succeeds and says nothing.
fn quiet(dir: &Path, args: &[&str]) -> String {
    let (success, out, err) = qua(dir, args);
    assert!(success, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

fn refused(dir: &Path, args: &[&str]) -> String {
    let (success, out, err) = qua(dir, args);
    assert!(!success, "{args:?} answered: {out}");
    err
}

#[test]
fn a_number_by_a_quantity_is_a_quantity_of_the_inverse_dimension() {
    let d = fixture("operator");
    assert_eq!(quiet(&d, &["= 6 / 2_h"]), "3_1/h");
    assert_eq!(quiet(&d, &["= 6 div 2_h"]), "3_1/h");
    assert_eq!(quiet(&d, &["= 10_km / 2_km / 5_h"]), "1_1/h");
    assert_eq!(quiet(&d, &["= 1 / 4_s | unit(Hz)"]), "0.25_Hz");
    // the quotients of two quantities, as before
    assert_eq!(quiet(&d, &["= 6_m / (2_m * 3_m)"]), "1_1/m");
    assert_eq!(quiet(&d, &["= 2_pages / (1_pages * 4_h)"]), "0.5_1/h");
    assert_eq!(quiet(&d, &["= 6_m / (2_m * 3_s) | unit(Hz)"]), "1_Hz");
    // the whole quotient and the remainder stay refused
    for word in ["idiv", "mod"] {
        let query = format!("= 7 {word} 2_h");
        let e = refused(&d, &[query.as_str()]);
        assert!(
            e.contains(&format!(
                "'{word}' takes a quantity by a bare number, answered in the quantity's unit \
                 (10_km {word} 3), or by a quantity of its dimension (10_km {word} 3_km); a \
                 number by a quantity is not defined"
            )),
            "{e}"
        );
    }
}

#[test]
fn a_unit_opens_with_one_over_wherever_a_unit_is_read() {
    let d = fixture("readers");
    // a command's operand, as before
    assert_eq!(quiet(&d, &["= 2_Hz | unit(1/s)"]), "2_1/s");
    // the literal
    assert_eq!(quiet(&d, &["= 5_1/h"]), "5_1/h");
    assert_eq!(quiet(&d, &["= 5_1/h * 2_h"]), "10.0");
    // a text beside a quantity
    assert_eq!(quiet(&d, &[r#"= "2 km/h" = 2_km/h"#]), "true");
    assert_eq!(quiet(&d, &[r#"= "2 1/s" = 2_Hz"#]), "true");
    // the unit under a read
    assert_eq!(
        quiet(&d, &["/row::f<_km/h>", "rates.csv"]),
        "2_km/h\n3_km/h\n4_km/h"
    );
    assert_eq!(
        quiet(&d, &["/row::f<_1/s>", "rates.csv"]),
        "2_1/s\n3_1/s\n4_1/s"
    );
    assert_eq!(
        quiet(&d, &["/row::g<_Hz>", "rates.csv"]),
        "2_Hz\n3_Hz\n4_Hz"
    );
    assert_eq!(quiet(&d, &["/row[::g = 2_Hz]::name", "rates.csv"]), "a");
}

#[test]
fn a_quantity_written_into_a_file_comes_back_as_one() {
    let d = fixture("roundtrip");
    let written = quiet(&d, &[r#"= %(name = "a"; rate = (4_m/s div 2_m)) @| csv"#]);
    assert_eq!(written, "name,rate\na,2_1/s");
    std::fs::write(d.join("back.csv"), format!("{written}\n")).unwrap();
    assert_eq!(quiet(&d, &["/row::rate", "back.csv"]), "2_1/s");
    assert_eq!(quiet(&d, &["/row[::rate = 2_Hz]::name", "back.csv"]), "a");
    assert_eq!(quiet(&d, &["/row::rate<quantity>", "back.csv"]), "2_1/s");
}
