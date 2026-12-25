//! Live test against the bundled mini IMAP server
//! (tests/server.py). Needs python3; spawns the server on a
//! scratch port.

use quarb_imap::ImapAdapter;

fn values(a: &ImapAdapter, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    }
}

#[test]
fn folders_messages_and_headers() {
    let server = std::process::Command::new("python3")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/server.py"))
        .arg("10944")
        .stdout(std::process::Stdio::piped())
        .spawn();
    let Ok(mut server) = server else {
        eprintln!("skipping: python3 !available");
        return;
    };
    // Wait for the ready line.
    {
        use std::io::{BufRead, BufReader};
        let out = server.stdout.take().unwrap();
        let mut line = String::new();
        BufReader::new(out).read_line(&mut line).unwrap();
        assert_eq!(line.trim(), "ready");
    }
    // SAFETY: single-threaded test process at this point.
    unsafe {
        std::env::set_var("QUARB_IMAP_USER", "u");
        std::env::set_var("QUARB_IMAP_PASS", "p");
    }
    let a = ImapAdapter::connect("imap://127.0.0.1:10944").unwrap();
    let v = |q: &str| values(&a, q);
    assert_eq!(v("/* @| count"), ["2"]); // INBOX + Archive
    assert_eq!(v("/INBOX/* @| count"), ["3"]);
    assert_eq!(
        v("/INBOX/*[::from *= \"cy\"]::subject"),
        ["Re: Release plan"]
    );
    assert_eq!(v("/INBOX/2::"), ["Friday works. Docs are ready.\n"]);
    assert_eq!(v("/INBOX/*[:::epoch > 1783410000] @| count"), ["2"]);
    // a header that occurs more than once is the list of its
    // occurrences, in the message's order; one that occurs once is
    // the string it was
    assert_eq!(v("/INBOX/1::received | ..."), ["by relay-b", "by relay-a"]);
    assert_eq!(v("/INBOX/*[::received == (/relay-a/)] @| count"), ["3"]);
    assert_eq!(v("/INBOX/1::subject"), ["Release plan"]);
    // A message's identifier is its UID, the mailbox a step before it
    // where the mount holds more than one (spec: Data Provenance; the
    // user's ruling of 2026-12-21, L18). A mailbox has none, and the
    // Message-ID header is a property.
    assert_eq!(v("/INBOX/4 | :dpid"), ["INBOX/4"]);
    assert_eq!(v("/Archive/7 | :dpid"), ["Archive/7"]);
    assert_eq!(v("/INBOX/4 | :provenance"), ["?/INBOX/4#INBOX/4"]);
    assert_eq!(v("/*[:dpid] @| count"), ["0"]);
    assert_eq!(v("/INBOX | :provenance"), ["?/INBOX"]);
    assert_eq!(v("/INBOX/4::message-id"), ["<re-2@ship.dev>"]);
    // A mount that names its mailbox holds that one, and the mount
    // string says which: the UID alone.
    let one = ImapAdapter::connect("imap://127.0.0.1:10944/INBOX").unwrap();
    assert_eq!(values(&one, "/INBOX/* | :dpid"), ["1", "2", "4"]);
    assert_eq!(values(&one, "/INBOX/4 | :provenance"), ["?/INBOX/4#4"]);
    // How the nodes hold their children (spec: Digests, "The chain
    // and the nesting"): the mailboxes are a set under their names; a
    // mailbox's messages bear no name and stand by their digests, the
    // UID each is listed under being the server's handle on it.
    use quarb::ArborAdapter;
    use quarb::adapter::ChildrenStand;
    assert_eq!(a.children_stand(a.root()), Some(ChildrenStand::Members));
    let mailboxes = a.children(a.root());
    assert_eq!(mailboxes.len(), 2);
    for mailbox in mailboxes {
        assert_eq!(a.children_stand(mailbox), Some(ChildrenStand::Unordered));
        for message in a.children(mailbox) {
            assert_eq!(a.children_stand(message), None);
        }
    }
    // so a mailbox's subtree digest is its own line and its messages'
    // digests in ascending order, with no UID in a line
    let own = v("/INBOX | :node-digest");
    let mut messages = v("/INBOX/* | :subtree-digest");
    assert_eq!(messages.len(), 3);
    messages.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    let text = format!(
        "{}\n{}\n{}\n{}\n",
        own[0], messages[0], messages[1], messages[2]
    );
    assert_eq!(
        v("/INBOX | :subtree-digest"),
        [quarb::sha256_hex(text.as_bytes())]
    );
    let _ = server.kill();
}
