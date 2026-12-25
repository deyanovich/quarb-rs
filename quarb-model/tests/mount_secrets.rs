//! A model's refusal of a `mount` statement prints no secret of the
//! target it quotes. (The review of 2026-12-17: the MOUNT_NAME
//! refusal printed a target's password three times from a model,
//! and DECLARED_TWICE quoted the statement whole.) Every refusal of
//! a model is made in one place and passes through the mask there.

/// The made-up secret of these statements.
const S: &str = "MadeUp7x";

/// What the model's reader says of `model`, where it refuses it. (A
/// model's text is read here with no file and no host: what a host
/// refuses of a model that reads is the host's test.)
fn refused(model: &str) -> Option<String> {
    quarb_model::parse_model(model).err().map(|e| e.to_string())
}

#[test]
fn a_models_refusal_of_a_mount_prints_no_secret() {
    let target = format!("neo4j://virgil:{S}@127.0.0.1:1/db");
    let mut refusals = 0;
    for model in [
        // a name no bare step spells
        format!("mount a--b={target};"),
        // one name twice
        format!("mount s={target};\nmount s={target};"),
        // an apex mount beside another source
        format!("mount {target} s=shelf.json;"),
        format!("mount s=shelf.json;\nmount {target};"),
        // the statement of 0.75
        format!("mount db: {target};"),
        // options alone, a secret's among them
        format!("mount db=?password={S};"),
        format!("mount ?token={S};"),
        // a password that holds a mark of an address
        format!("mount a--b=neo4j://virgil:Zq#{S}@127.0.0.1:1/db;"),
        format!("mount s=neo4j://virgil:Zq/{S}@h/db;\nmount s=x.json;"),
    ] {
        let Some(said) = refused(&model) else {
            continue;
        };
        refusals += 1;
        assert!(!said.contains(S), "{model}\n{said}");
        assert!(!said.contains("Zq"), "{model}\n{said}");
    }
    // (the count, so that a reader that takes them all is seen)
    assert!(refusals >= 5, "{refusals} refusals");
    // a model that is taken holds its target whole for the opener,
    // and prints it masked
    let m = quarb_model::parse_model(&format!("mount db={target};")).unwrap();
    assert_eq!(m.mounts[0].target.raw(), target);
    assert_eq!(
        m.mounts[0].target.to_string(),
        "neo4j://virgil:***@127.0.0.1:1/db"
    );
    assert!(!format!("{:?}", m.mounts[0]).contains(S));
}
