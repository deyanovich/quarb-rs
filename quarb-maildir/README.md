# quarb-maildir

The mailbox adapter of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A Maildir or an mbox file is
read as its messages, each a node under the root. A header is a
property of its message, the body is its value, and a reply is a
link to the message it answers.

```text
$ qua '/* | %(:name; ::from; ::subject)' mail:letters
%(name = "a1"; from = "Cicero <cicero@tusculum.example>"; subject = "The library at Tusculum")
%(name = "a2"; from = "Atticus <atticus@athens.example>"; subject = "Re: The library at Tusculum")
%(name = "a3"; from = "Cicero <cicero@tusculum.example>"; subject = "Re: The library at Tusculum")
%(name = "a4"; from = "Tiro <tiro@tusculum.example>"; subject = "Re: The library at Tusculum")
%(name = "a5"; from = "Cicero <cicero@tusculum.example>"; subject = "The journey to Brundisium")

$ qua '/a3 | %(::subject; answers = ::in-reply-to-->::from)' mail:letters
%(subject = "Re: The library at Tusculum"; answers = "Atticus <atticus@athens.example>")

$ qua '/a1<-in-reply-to | %(:name; ::from)' mail:letters
%(name = "a2"; from = "Atticus <atticus@athens.example>")
%(name = "a4"; from = "Tiro <tiro@tusculum.example>")
```

The prefix `mail:` before a directory mounts a Maildir, the layout
with one file per message under `cur` and `new`. Before a file it
mounts an mbox. In a Maildir a message is named by its file name
up to the first colon, and in an mbox the messages are numbered
from one. A header is a property under its name in small letters,
with encoded words decoded, and a header written more than once is
the list of its occurrences. `:::date` is the `Date` header as an
instant, `:::epoch` the same moment in seconds, and `:::new` is
true for a message that waits under `new`. The body of a multipart
message is the body as stored. A mailbox is read whole when it is
mounted. The adapter never moves a message and never touches a
flag.

## Where it is used

`qua`, the command-line tool, mounts a `mail:` target through this
crate: `cargo install qua`. So does the session `quai`. `qm`, the
inbox tool for the terminal, is built on it, and `quarb-imap`
reads the charset a message declares with it. In Rust the adapter
is `quarb_maildir::MaildirAdapter`, on
[docs.rs](https://docs.rs/quarb-maildir).

More on [the mailbox adapter](https://quarb.org/adapters/maildir.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
