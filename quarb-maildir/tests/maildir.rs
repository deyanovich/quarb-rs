//! A Maildir fixture with one thread.
use quarb_maildir::MaildirAdapter;

fn fixture() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("quarb-maildir-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("cur")).unwrap();
    std::fs::create_dir_all(dir.join("new")).unwrap();
    std::fs::write(
        dir.join("cur/100.a:2,S"),
        "From: ada@x\nSubject: Plan\nMessage-ID: <p1@x>\n\
         Date: Tue, 7 Jul 2026 09:00:00 +0200\n\nShip Friday.\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("new/200.b"),
        "From: bo@x\nSubject: Re: Plan\nMessage-ID: <r1@x>\nIn-Reply-To: <p1@x>\n\
         Date: Tue, 7 Jul 2026 10:30:00 +0200\n\nWorks.\n",
    )
    .unwrap();
    dir
}

fn values(a: &MaildirAdapter, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    }
}

#[test]
fn headers_body_and_thread() {
    let a = MaildirAdapter::open(&fixture()).unwrap();
    assert_eq!(values(&a, "/* @| count"), ["2"]);
    assert_eq!(values(&a, "/*[::from = \"ada@x\"]::subject"), ["Plan"]);
    assert_eq!(values(&a, "/*[::from = \"bo@x\"]::"), ["Works.\n"]);
    // The thread: resolve up, backlink down.
    assert_eq!(
        values(&a, "/*[::from = \"bo@x\"]::in-reply-to-->::subject"),
        ["Plan"]
    );
    assert_eq!(
        values(&a, "/*[::message-id *= \"p1\"]<-in-reply-to::from"),
        ["bo@x"]
    );
    // The parsed epoch: 09:00 +0200 = 07:00 UTC.
    assert_eq!(values(&a, "/*[::from = \"ada@x\"]:::epoch"), ["1783407600"]);
    // A message's own identifier, the name of its file without the
    // flags written after it (the user's ruling of 2026-12-21, L18;
    // it was the Message-ID without the angle brackets, `p1@x` and
    // `r1@x`). (No test held a store's identifier. The review of
    // 2026-12-17.)
    assert_eq!(values(&a, "/*[::from = \"ada@x\"] | :dpid"), ["100.a"]);
    assert_eq!(values(&a, "/*[::from = \"bo@x\"] | :dpid"), ["200.b"]);
    // The identifier ends the provenance string, after `#`.
    assert_eq!(
        values(&a, "/* | :provenance"),
        ["?/100.a#100.a", "?/200.b#200.b"]
    );
    // The mailbox itself has none.
    assert_eq!(values(&a, "^ | :provenance"), ["?/"]);
}

/// A message is identified by the name its store gives it (spec:
/// Data Provenance; the user's ruling of 2026-12-21, L18): in a
/// Maildir the name of the message's file without the flags written
/// after it. The identifier was the `Message-ID` header, which the
/// sender's program gives: two copies of one message answered one
/// identifier, and a message with no such header answered none.
#[test]
fn a_message_is_identified_by_the_name_of_its_file() {
    let dir = std::env::temp_dir().join(format!("quarb-maildir-dpid-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("cur")).unwrap();
    std::fs::create_dir_all(dir.join("new")).unwrap();
    // two copies of one message, the second as a server names a
    // file, with its sizes
    std::fs::write(
        dir.join("cur/1700000000.M1P2.troy:2,S"),
        "From: homer@example.org\nSubject: Iliad\nMessage-ID: <i1@example.org>\n\nSing.\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("cur/1700000005.M7P2.troy,S=75,W=79:2,RS"),
        "From: homer@example.org\nSubject: Iliad\nMessage-ID: <i1@example.org>\n\nSing.\n",
    )
    .unwrap();
    // a message with no Message-ID, still under new/
    std::fs::write(
        dir.join("new/1700000009.M3P4.troy"),
        "From: virgil@example.org\nSubject: Aeneid\n\nArms and the man.\n",
    )
    .unwrap();
    let a = MaildirAdapter::open(&dir).unwrap();
    // each copy has an identifier of its own, and the message with
    // no header has one: a name that a bare step does not spell is in
    // quotes, as the path writes it
    assert_eq!(
        values(&a, "/* | :dpid"),
        [
            "1700000000.M1P2.troy",
            r#""1700000005.M7P2.troy,S=75,W=79""#,
            "1700000009.M3P4.troy"
        ]
    );
    assert_eq!(
        values(&a, "/* | :path"),
        [
            "/1700000000.M1P2.troy",
            r#"/"1700000005.M7P2.troy,S=75,W=79""#,
            "/1700000009.M3P4.troy"
        ]
    );
    assert_eq!(
        values(&a, "/* | :provenance"),
        [
            "?/1700000000.M1P2.troy#1700000000.M1P2.troy",
            r###"?/"1700000005.M7P2.troy,S=75,W=79"#"1700000005.M7P2.troy,S=75,W=79""###,
            "?/1700000009.M3P4.troy#1700000009.M3P4.troy"
        ]
    );
    assert_eq!(values(&a, "/* | :dpid @| unique @| count"), ["3"]);
    assert_eq!(
        values(&a, "/*[!::message-id] | :dpid"),
        ["1700000009.M3P4.troy"]
    );
    // the header stays a property of the message, the same in both
    // copies
    assert_eq!(
        values(&a, "/*[::message-id] | ::message-id"),
        ["<i1@example.org>", "<i1@example.org>"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A message of an mbox file has no identifier, the file giving its
/// messages no names (the user's ruling of 2026-12-21, L18): its
/// place in the file is an ordinal. It answered its `Message-ID`,
/// which stays the property `::message-id`.
#[test]
fn a_message_of_an_mbox_has_no_identifier() {
    let dir = std::env::temp_dir().join(format!("quarb-maildir-mbox-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("box.mbox");
    std::fs::write(
        &file,
        "From homer@example.org Thu Jan  1 00:00:00 1970\n\
         From: homer@example.org\nSubject: Iliad\nMessage-ID: <i1@example.org>\n\n\
         Sing, goddess.\n\n\
         From virgil@example.org Thu Jan  1 00:00:00 1970\n\
         From: virgil@example.org\nSubject: Aeneid\nMessage-ID: <a1@example.org>\n\n\
         Arms and the man.\n",
    )
    .unwrap();
    let a = MaildirAdapter::open(&file).unwrap();
    assert_eq!(values(&a, "/* | :name"), ["1", "2"]);
    assert_eq!(values(&a, "/*[:dpid] @| count"), ["0"]);
    assert_eq!(values(&a, "/*[!:dpid] @| count"), ["2"]);
    // the provenance string ends with the path
    assert_eq!(values(&a, "/* | :provenance"), ["?/1", "?/2"]);
    assert_eq!(
        values(&a, "/* | ::message-id"),
        ["<i1@example.org>", "<a1@example.org>"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn encoded_word_headers_decode() {
    let dir = std::env::temp_dir().join("quarb-maildir-words");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("cur")).unwrap();
    std::fs::create_dir_all(dir.join("new")).unwrap();
    // Б: "Отчёт" in windows-1251, base64; Q: "Plan für Juni" in utf-8.
    std::fs::write(
        dir.join("cur/300.c:2,S"),
        "From: =?utf-8?Q?J=C3=BCrgen?= <j@x>\nSubject: =?windows-1251?B?zvL3uPI=?= =?utf-8?Q?_f=C3=BCr_Juni?=\n\
         Message-ID: <e1@x>\nDate: Tue, 7 Jul 2026 11:00:00 +0200\n\nText.\n",
    )
    .unwrap();
    let a = MaildirAdapter::open(&dir).unwrap();
    assert_eq!(
        values(&a, "/*[::message-id *= \"e1\"]::subject"),
        ["Отчёт für Juni"]
    );
    assert_eq!(
        values(&a, "/*[::message-id *= \"e1\"]::from"),
        ["Jürgen <j@x>"]
    );
    // Q text beginning with =XX, and a word folded onto the next line
    std::fs::write(
        dir.join("cur/400.d:2,S"),
        "From: x@x\nSubject: =?utf-8?Q?=D0=98=D0=BB=D0=B8=D0=B0=D0=B4=D0=B0?=\n\
         \x20=?utf-8?B?INCT0L7QvNC10YDQsA==?=\nMessage-ID: <e2@x>\n\nText.\n",
    )
    .unwrap();
    let a = MaildirAdapter::open(&dir).unwrap();
    assert_eq!(
        values(&a, "/*[::message-id *= \"e2\"]::subject"),
        ["Илиада Гомера"]
    );
}

/// `| %` on a message is the record of its headers, in the
/// message's order (it answered the empty record: the headers
/// answered by name and were not listed).
/// A header that occurs more than once is one field, the list of
/// its occurrences in the message's order (ruling 2026-11-14 for
/// 0.65; it read as the first occurrence alone).
#[test]
fn a_messages_record_is_its_headers() {
    let dir = std::env::temp_dir().join(format!("quarb-maildir-record-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("cur")).unwrap();
    std::fs::create_dir_all(dir.join("new")).unwrap();
    std::fs::write(
        dir.join("cur/100.a:2,S"),
        "Received: by relay-b\nReceived: by relay-a\nFrom: ada@x\n\
         Cc: bo@x\nCc: cy@x\n\
         Subject: =?utf-8?B?VGhlIGVuZ2luZQ==?=\nMessage-ID: <p1@x>\n\nIt weaves.\n",
    )
    .unwrap();
    let a = MaildirAdapter::open(&dir).unwrap();
    assert_eq!(
        values(&a, "/* | %"),
        [
            // (the message's body is its default projection, the
            // property with the empty name, first in the record: the
            // user's ruling of 2026-12-22 on the digests, AT3)
            "%(\"\" = \"It weaves.\n\"; received = @(\"by relay-b\"; \"by relay-a\"); from = \"ada@x\"; cc = @(\"bo@x\"; \"cy@x\"); subject = \"The engine\"; message-id = \"<p1@x>\")"
        ]
    );
    assert_eq!(values(&a, "/* | :::n-headers"), ["7"]);
    // the list in the message's order; a header written once is the
    // string it was
    assert_eq!(
        values(&a, "/*::received | ..."),
        ["by relay-b", "by relay-a"]
    );
    assert_eq!(values(&a, "/*::from"), ["ada@x"]);
    // every occurrence is in reach of a query: the second Cc line
    // was read by none
    assert_eq!(values(&a, r#"/*[::cc = "cy@x"]::subject"#), ["The engine"]);
    assert_eq!(values(&a, "/*[::received == (/relay-a/)] | count"), ["1"]);
    assert_eq!(values(&a, "/*::cc | count"), ["2"]);
    // the root has no headers; a message is still its body to a
    // serializer
    assert_eq!(values(&a, "^ | %"), ["%()"]);
    assert_eq!(values(&a, "/* | json"), [r#""It weaves.\n""#]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// How a mailbox holds its messages (spec: Digests, "The chain and
/// the nesting"): the messages of a Maildir are a set under their
/// names, each the name of its file without the flags written after
/// it; an mbox file orders its messages and names none, so they
/// stand in the file's order and bear no name.
#[test]
fn the_messages_stand_as_the_mailbox_holds_them() {
    use quarb::ArborAdapter;
    use quarb::adapter::ChildrenStand;
    let nested = |own: &str, lines: &[String]| {
        let mut text = format!("{own}\n");
        for line in lines {
            text.push_str(line);
            text.push('\n');
        }
        quarb::sha256_hex(text.as_bytes())
    };
    // a Maildir: under the files' names, in the order of the names
    let a = MaildirAdapter::open(&fixture()).unwrap();
    assert_eq!(a.children_stand(a.root()), Some(ChildrenStand::Members));
    for message in a.children(a.root()) {
        assert_eq!(a.children_stand(message), None);
    }
    let own = values(&a, "^ | :node-digest");
    let names = values(&a, "/* | :name");
    let digests = values(&a, "/* | :subtree-digest");
    let mut messages: Vec<(String, String)> = names.into_iter().zip(digests).collect();
    assert_eq!(messages.len(), 2);
    messages.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    let lines: Vec<String> = messages
        .iter()
        .map(|(name, digest)| format!("\"{name}\" {digest}"))
        .collect();
    assert_eq!(values(&a, "^ | :subtree-digest"), [nested(&own[0], &lines)]);
    // an mbox file: in the file's order, with no name
    let dir = std::env::temp_dir().join(format!("quarb-maildir-stand-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("box.mbox");
    std::fs::write(
        &file,
        "From homer@example.org Thu Jan  1 00:00:00 1970\n\
         From: homer@example.org\nSubject: Iliad\n\n\
         Sing, goddess.\n\n\
         From herodotus@example.org Thu Jan  1 00:00:00 1970\n\
         From: herodotus@example.org\nSubject: Histories\n\n\
         This is the showing forth.\n",
    )
    .unwrap();
    let a = MaildirAdapter::open(&file).unwrap();
    assert_eq!(a.children_stand(a.root()), Some(ChildrenStand::Items));
    let own = values(&a, "^ | :node-digest");
    let digests = values(&a, "/* | :subtree-digest");
    assert_eq!(digests.len(), 2);
    assert_eq!(
        values(&a, "^ | :subtree-digest"),
        [nested(&own[0], &digests)]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
