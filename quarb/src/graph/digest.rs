//! The three digests of a node (spec: Digests; the user's rulings of
//! 2026-12-22, AT3: "Let's do digests in 0.80."): the node digest,
//! over the node's record; the ancestry digest, over the records of
//! the node and of every node above it; the subtree digest, over the
//! node and every node below it. Each is a SHA-256, written
//! `sha256:` and 64 hexadecimal characters in lower case.
//!
//! The text that is hashed for a record is one JSON object in the
//! canonical form of RFC 8785 ("Agreed: RFC 8785 JSON with its sort
//! order"): a member a field, the members in the RFC's order of their
//! names, each value an array of its type's word and its text (a
//! number of either type under the one word `number`), so
//! that the object holds no JSON number. The text is fed to the
//! hasher as it is written
//! ([`Sha256`](crate::value::encoding::Sha256)); no text of a whole
//! record is built.
//!
//! A digest is computed where it is read and nowhere else: by the
//! three core fields in `core_meta`, by an entry of a provenance that
//! is handed to a reader (its `##` part), and by a host that writes a
//! layer or its table of mounts after a run. A run that reads none
//! computes none. Within one run a node's digests are taken once (the
//! run's memo, [`crate::graph::run::run_digest`]); a host's reading
//! after the run has a memo for that one call
//! ([`crate::graph::run::after_a_run`]). Nothing outlives either.

use super::*;
use crate::graph::adapter::ChildrenStand;
use crate::value::encoding::Sha256;

/// A SHA-256, the 32 bytes.
type Digest = [u8; 32];

/// The three digests' places in the run's memo
/// ([`crate::graph::run::run_digest`]).
const NODE: usize = 0;
const ANCESTRY: usize = 1;
const SUBTREE: usize = 2;

/// Where a record's text goes: the hasher, as the text is written,
/// or a buffer where a test reads the text itself.
trait Sink {
    fn put(&mut self, bytes: &[u8]);
}

impl Sink for Sha256 {
    fn put(&mut self, bytes: &[u8]) {
        self.feed(bytes);
    }
}

#[cfg(test)]
impl Sink for Vec<u8> {
    fn put(&mut self, bytes: &[u8]) {
        self.extend_from_slice(bytes);
    }
}

/// A digest as it is written: its 64 hexadecimal characters in lower
/// case, with no word before them (the user's ruling of 2026-12-23:
/// "drop sha256: everywhere"; a digest of 64 digits with no name
/// before it is a SHA-256). Everywhere: as an answer, and in a text
/// that is hashed, the two lines of the chain, a child's line of a
/// subtree digest and a record's text where a field holds a node or
/// bytes (spec: Digests, The chain and the nesting). Through the
/// working pins of 0.80 the word `sha256:` stood before the
/// characters, in the hashed texts too, so every ancestry digest,
/// every subtree digest of a node with children and the node digest
/// of a record that holds a node or bytes had another value. No
/// release held one.
fn put_digest(digest: &Digest, out: &mut impl Sink) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = [0u8; 64];
    for (i, byte) in digest.iter().enumerate() {
        text[i * 2] = HEX[(byte >> 4) as usize];
        text[1 + i * 2] = HEX[(byte & 15) as usize];
    }
    out.put(&text);
}

/// [`put_digest`] as a text.
fn written(digest: &Digest) -> String {
    struct Text(String);
    impl Sink for Text {
        fn put(&mut self, bytes: &[u8]) {
            self.0
                .push_str(std::str::from_utf8(bytes).expect("a digest is ASCII"));
        }
    }
    let mut text = Text(String::with_capacity(64));
    put_digest(digest, &mut text);
    text.0
}

/// A line of the two formulas: a digest as it is written and a line
/// feed.
fn put_line(digest: &Digest, out: &mut impl Sink) {
    put_digest(digest, out);
    out.put(b"\n");
}

/// A JSON string as RFC 8785 writes one (3.2.2.2): the quote and the
/// reverse solidus behind a reverse solidus, the five controls that
/// have a short escape by it, every other control below U+0020 as
/// `\u00hh` in lower case, and every other character as it is, in
/// UTF-8.
fn put_string(text: &str, out: &mut impl Sink) {
    out.put(b"\"");
    let bytes = text.as_bytes();
    let mut from = 0;
    for (i, &byte) in bytes.iter().enumerate() {
        let escape: &[u8] = match byte {
            b'"' => b"\\\"",
            b'\\' => b"\\\\",
            0x08 => b"\\b",
            0x09 => b"\\t",
            0x0a => b"\\n",
            0x0c => b"\\f",
            0x0d => b"\\r",
            0x00..=0x1f => {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                out.put(&bytes[from..i]);
                out.put(&[
                    b'\\',
                    b'u',
                    b'0',
                    b'0',
                    HEX[(byte >> 4) as usize],
                    HEX[(byte & 15) as usize],
                ]);
                from = i + 1;
                continue;
            }
            _ => continue,
        };
        out.put(&bytes[from..i]);
        out.put(escape);
        from = i + 1;
    }
    out.put(&bytes[from..]);
    out.put(b"\"");
}

/// A type's word and one text, `["number","24"]`.
fn put_pair(word: &str, text: &str, out: &mut impl Sink) {
    out.put(b"[\"");
    out.put(word.as_bytes());
    out.put(b"\",");
    put_string(text, out);
    out.put(b"]");
}

/// A child's line in a subtree digest: its subtree digest and,
/// before it, where the name is data, the name written as a JSON
/// string and a space.
fn put_child(name: Option<&str>, digest: &Digest, out: &mut impl Sink) {
    if let Some(name) = name {
        put_string(name, out);
        out.put(b" ");
    }
    put_line(digest, out);
}

/// The order RFC 8785 gives the names of an object's members
/// (3.2.3): by their UTF-16 code units. It parts from the order of
/// the code points where a name outside the basic plane, written as
/// two surrogates, stands beside one in U+E000..U+FFFF.
fn by_name(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// Whether `2 * x` is `t * 10^q` exactly, `x` being `m * 2^e` and `t`
/// odd: whether `x` lies midway between the two decimals of one
/// length whose last digits sum to `t`. The odd parts and the powers
/// of two of the two sides are compared, so nothing is rounded.
fn midway(m: u64, e: i32, t: u128, q: i32) -> bool {
    // m * 2^(e + 1), its powers of two gathered
    let zeros = m.trailing_zeros();
    let odd = (m >> zeros) as u128;
    let twos = e + 1 + zeros as i32;
    let five = |p: u32| 5u128.checked_pow(p);
    if q >= 0 {
        // odd * 2^twos == t * 5^q * 2^q
        twos == q && five(q as u32).and_then(|f| f.checked_mul(t)) == Some(odd)
    } else {
        // odd * 5^p * 2^(twos + p) == t, p being -q
        let p = q.unsigned_abs();
        twos + p as i32 == 0 && five(p).and_then(|f| f.checked_mul(odd)) == Some(t)
    }
}

/// The shortest digits that read back as `x`, a positive number, and
/// the place of the decimal point after the first of them:
/// ECMAScript's `s`, as its digits, and `n` (`Number::toString`, the
/// recommended step 5). Among the digits of the least length the
/// nearest to `x` are taken, and of two that are equally near the
/// even one.
fn shortest_digits(x: f64) -> (String, i32) {
    // `{:e}` writes the shortest digits that read back, `d.ddde±x`,
    // the nearest of them, and of two equally near the greater.
    let scientific = format!("{x:e}");
    let (mantissa, exponent) = scientific
        .split_once('e')
        .expect("the exponent of a number written with one");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let n = exponent.parse::<i32>().expect("an exponent's digits") + 1;
    // The tie: `x` midway between the digits and a neighbour of the
    // same length that reads back too. The even one is ECMAScript's.
    let q = n - digits.len() as i32;
    let bits = x.to_bits();
    let (fraction, biased) = (bits & ((1 << 52) - 1), (bits >> 52) as i32);
    let (m, e) = match biased {
        0 => (fraction, -1074),
        _ => (fraction | (1 << 52), biased - 1075),
    };
    if let Ok(s) = digits.parse::<u64>()
        && s % 2 == 1
    {
        for other in [s - 1, s + 1] {
            let written = other.to_string();
            if written.len() == digits.len()
                && midway(m, e, s as u128 + other as u128, q)
                && format!("{written}e{q}").parse::<f64>() == Ok(x)
            {
                return (written, n);
            }
        }
    }
    (digits, n)
}

/// A number as RFC 8785 writes one (3.2.2.3), which is ECMAScript's
/// `Number::toString`: the shortest digits that read back, written
/// out in full from 1e-6 up to 1e21 and with an exponent past them,
/// and `0` for a negative zero. The three that it has no form for
/// are `inf`, `-inf` and `nan` (spec: Digests, the table's row for
/// `number`).
fn number_text(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    if x == 0.0 {
        return "0".to_string();
    }
    // ECMAScript's k, the count of the digits, and n, the place of
    // the decimal point after the first of them
    let (digits, n) = shortest_digits(x.abs());
    let k = digits.len() as i32;
    let mut out = String::with_capacity(digits.len() + 8);
    if x < 0.0 {
        out.push('-');
    }
    if k <= n && n <= 21 {
        out.push_str(&digits);
        out.extend(std::iter::repeat_n('0', (n - k) as usize));
    } else if 0 < n && n <= 21 {
        out.push_str(&digits[..n as usize]);
        out.push('.');
        out.push_str(&digits[n as usize..]);
    } else if -6 < n && n <= 0 {
        out.push_str("0.");
        out.extend(std::iter::repeat_n('0', (-n) as usize));
        out.push_str(&digits);
    } else {
        out.push_str(&digits[..1]);
        if k > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if n - 1 < 0 { '-' } else { '+' });
        out.push_str(&(n - 1).abs().to_string());
    }
    out
}

/// The node's record for a digest (spec: Digests, "its properties
/// and their values, the default projection among them under the
/// empty name"): the default projection, the bare `::`, under the
/// empty name where the node has one that is no null, then every
/// property that [`ArborAdapter::property_names`] lists with its value
/// as `::name` reads it. A property with no value is no field ("L108:
/// agreed, leave out nulls").
///
/// A node that lists a property under the empty name (a member of a
/// JSON object whose key is the empty text) has that property as the
/// field, and no second one from the bare `::`.
pub(crate) fn record_fields(adapter: &impl ArborAdapter, node: NodeId) -> Vec<(String, Value)> {
    // the record's names as `| %` has them, the default projection
    // under the empty name among them
    // ([`crate::graph::navigate::record_names`])
    crate::graph::navigate::record_names(adapter, node)
        .into_iter()
        .filter_map(|name| {
            let value = match name.as_str() {
                "" => crate::graph::navigate::default_property(adapter, node),
                name => adapter.property(node, name),
            };
            match value {
                None | Some(Value::Null) => None,
                Some(value) => Some((name, value)),
            }
        })
        .collect()
}

/// Why a value has no text.
enum NoText {
    /// A value that a host's library made, of this kind.
    Opaque(String),
    /// A node held as a value that has no node digest of its own:
    /// its record holds a value with no text, or leads back to a node
    /// whose record is being written.
    Node,
}

/// Why a node's record has no text, as the run is told of it.
enum Why {
    /// It holds a value that a host's library made, of this kind.
    Opaque(String),
    /// It leads back to its own node, through a property that holds
    /// a node.
    Back,
    /// The node's content is there and could not be read
    /// ([`crate::graph::adapter::CONTENT_UNREAD`]): the record that
    /// was read leaves it out.
    Unread,
}

/// One level of a subtree digest in the making.
struct Level {
    node: NodeId,
    own: Digest,
    children: Vec<NodeId>,
    next: usize,
    stand: ChildrenStand,
    /// Whether the node's reader said itself that its children are
    /// members or elements, the two ways that name them: one of
    /// them may then say that its name is no datum
    /// ([`crate::graph::adapter::NAME_IS_HANDLE`]). A node that
    /// stands by its traits alone is not asked.
    spoken: bool,
    /// The node digest's line and, as they are done, the lines of
    /// the children that the source orders.
    lines: Sha256,
    /// The lines of the children that the source does not order,
    /// which wait for their order: by their names where it names
    /// them, by their digests where it does not.
    waiting: Vec<(Option<String>, Digest)>,
}

impl Level {
    /// A child's subtree digest taken into the level: its line at
    /// once where the source orders the children, a place among those
    /// that wait where it does not. The name is asked only where the
    /// source names the children.
    fn take(&mut self, name: impl FnOnce() -> Option<String>, digest: Digest) {
        match self.stand {
            ChildrenStand::Items => put_child(None, &digest, &mut self.lines),
            ChildrenStand::Elements => put_child(name().as_deref(), &digest, &mut self.lines),
            ChildrenStand::Members => self.waiting.push((name(), digest)),
            ChildrenStand::Unordered | ChildrenStand::Sources => self.waiting.push((None, digest)),
        }
    }

    /// The level's subtree digest, its children all taken: the node
    /// digest where it has none, else the SHA-256 of the node
    /// digest's line and of a line a child, every line ended by a
    /// line feed.
    fn close(mut self) -> Digest {
        if self.children.is_empty() {
            return self.own;
        }
        match self.stand {
            // First the children whose line bears no name, one with
            // no name or one whose name is no datum, among
            // themselves in the ascending order of their subtree
            // digests: "such children stand before the named ones".
            // Then the named in the order RFC 8785 gives their names,
            // those of one name by their digests. A child named by
            // the empty text is a named child, the first of them.
            // "Nothing of the order in which a set was listed is left
            // in its digest."
            ChildrenStand::Members => self.waiting.sort_by(|a, b| match (&a.0, &b.0) {
                (Some(x), Some(y)) => by_name(x, y).then_with(|| a.1.cmp(&b.1)),
                (None, None) => a.1.cmp(&b.1),
                (x, y) => x.is_some().cmp(&y.is_some()),
            }),
            // in the ascending order of their subtree digests as
            // written (the bytes stand as the text does)
            ChildrenStand::Unordered | ChildrenStand::Sources => {
                self.waiting.sort_by(|a, b| a.1.cmp(&b.1))
            }
            ChildrenStand::Items | ChildrenStand::Elements => {}
        }
        for (name, child) in &self.waiting {
            put_child(name.as_deref(), child, &mut self.lines);
        }
        self.lines.finish()
    }
}

/// One level deeper in a value: a list in a list, a node that a
/// record holds. A value nests as deep as its source wrote it, so
/// each level asks for room on the stack and takes a new segment
/// where it is short, as the evaluator does.
fn deep<R>(f: impl FnOnce() -> R) -> R {
    stacker::maybe_grow(128 * 1024, 2 * 1024 * 1024, f)
}

/// One read of a digest.
struct Reading<'a, A: ArborAdapter> {
    adapter: &'a A,
    /// The node digests of the nodes that records hold as values,
    /// each taken once in this read.
    held: HashMap<NodeId, Option<Digest>>,
    /// The nodes whose records are being written, outermost first: a
    /// record that holds its own node, straight or through others,
    /// has no text.
    open: Vec<NodeId>,
    /// A node whose record was found to lead back to it, until the
    /// writing of that record ends: the node met again while its own
    /// record was open.
    back: Option<NodeId>,
    /// The first node found whose record has no text, the property
    /// that holds what has none, and why.
    untold: Option<(NodeId, String, Why)>,
}

impl<'a, A: ArborAdapter> Reading<'a, A> {
    fn of(adapter: &'a A) -> Reading<'a, A> {
        Reading {
            adapter,
            held: HashMap::new(),
            open: Vec::new(),
            back: None,
            untold: None,
        }
    }

    /// A value as an array, the word of its type first, the word that
    /// `| type` answers, and its text after it (spec: Digests, the
    /// table). A number of either type is written under the one word
    /// `number`, an int by its digits and a float as RFC 8785 writes
    /// a number, so that two numbers that are equal are written
    /// alike, 1 and 1.0 (the user's ruling of 2026-12-24, as lang
    /// relayed it: "Digests: agreed: before 0.80 ships, standardize").
    /// Through the gated pins of 0.80 the words were `int` and
    /// `float`, the type's: a release that reads a number of a file
    /// into another kind would have changed every digest over one.
    fn value(&mut self, value: &Value, out: &mut impl Sink) -> Result<(), NoText> {
        match value {
            Value::Null => out.put(b"[\"null\"]"),
            Value::Bool(b) => put_pair("bool", if *b { "true" } else { "false" }, out),
            Value::Int(n) => put_pair("number", &n.to_string(), out),
            Value::Float(x) => put_pair("number", &number_text(*x), out),
            Value::Str(s) => put_pair("text", s, out),
            // (the digest of the bytes: "yes, hash the bytes")
            Value::Bytes(bytes) => {
                let mut of_bytes = Sha256::new();
                of_bytes.feed(bytes);
                out.put(b"[\"bytes\",\"");
                put_digest(&of_bytes.finish(), out);
                out.put(b"\"]");
            }
            // An instant at the grain it prints at and with the
            // offset it carries (spec: Digests, the table; the
            // calendar coercion): its canonical print and nothing
            // else, the day for a midnight instant with no offset
            // however it was written, the second otherwise. A value
            // holds no memory of how it was written.
            Value::Instant {
                secs,
                nanos,
                offset_min,
                ..
            } => put_pair(
                "instant",
                &crate::temporal::format_instant(*secs, *nanos, *offset_min),
                out,
            ),
            // as its literal is written
            Value::Period { .. } => put_pair("period", &value.to_string(), out),
            // its length in seconds; the second is the base
            Value::Quantity { value, base, .. } if base == "s" => {
                put_pair("duration", &number_text(*value), out)
            }
            // two texts, the magnitude in the base unit and that
            // unit: `1_km` and `1000_m` alike
            Value::Quantity { value, base, .. } => {
                out.put(b"[\"quantity\",");
                put_string(&number_text(*value), out);
                out.put(b",");
                put_string(base, out);
                out.put(b"]");
            }
            Value::List(items) => {
                out.put(b"[\"list\",[");
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.put(b",");
                    }
                    deep(|| self.value(item, out))?;
                }
                out.put(b"]]");
            }
            Value::Record(fields) => {
                out.put(b"[\"record\",");
                deep(|| self.object(fields, out)).map_err(|(_, why)| why)?;
                out.put(b"]");
            }
            // Its rows in their order, each the array that a record
            // is written as, or that a list is where the table has
            // no header (a table of one column too, whose row the
            // row reading gives as the lone value).
            Value::Table(table) => {
                out.put(b"[\"table\",[");
                for (i, cells) in table.rows().enumerate() {
                    if i > 0 {
                        out.put(b",");
                    }
                    let row = match &table.header {
                        Some(_) => table.row(i + 1).unwrap_or(Value::Null),
                        None => Value::list(cells.cells()),
                    };
                    deep(|| self.value(&row, out))?;
                }
                out.put(b"]]");
            }
            Value::Node(held) => {
                let digest = self.held_node(NodeId(held.id)).ok_or(NoText::Node)?;
                out.put(b"[\"node\",\"");
                put_digest(&digest, out);
                out.put(b"\"]");
            }
            Value::Projection {
                ladder,
                key,
                typing,
            } => put_pair(
                "projector",
                &Value::projector_spelling(*ladder, key, typing.as_ref()),
                out,
            ),
            Value::Quarq(quarq) => put_pair("quarq", &quarq.source, out),
            Value::Foreign(opaque) => return Err(NoText::Opaque(opaque.kind())),
        }
        Ok(())
    }

    /// The fields as one JSON object, a member a field, in the RFC's
    /// order of their names. A field that has no text fails the
    /// object, with its place among `fields`.
    fn object(
        &mut self,
        fields: &[(String, Value)],
        out: &mut impl Sink,
    ) -> Result<(), (usize, NoText)> {
        let mut order: Vec<usize> = (0..fields.len()).collect();
        order.sort_by(|a, b| by_name(&fields[*a].0, &fields[*b].0));
        out.put(b"{");
        for (i, at) in order.into_iter().enumerate() {
            if i > 0 {
                out.put(b",");
            }
            let (name, value) = &fields[at];
            put_string(name, out);
            out.put(b":");
            self.value(value, out).map_err(|why| (at, why))?;
        }
        out.put(b"}");
        Ok(())
    }

    /// The text of a node's record, written to `out`; whether it has
    /// one. A record that leads back to its own node, through a
    /// property that holds a node, has none (spec: Digests, "has no
    /// text either, and is told the same way"): the node is met
    /// again while its own record is open.
    fn record(&mut self, node: NodeId, out: &mut impl Sink) -> bool {
        if self.open.contains(&node) {
            self.back.get_or_insert(node);
            return false;
        }
        let fields = record_fields(self.adapter, node);
        // A node whose content is there and could not be read has no
        // digest (L115): its record as read holds no content, and a
        // digest of that would stand for the file as a digest of an
        // empty file does. Asked after the record is read, which is
        // where READING tells why the content could not be read.
        if self
            .adapter
            .metadata(node, crate::graph::adapter::CONTENT_UNREAD)
            .is_some()
        {
            if self.untold.is_none() {
                self.untold = Some((node, String::new(), Why::Unread));
            }
            return false;
        }
        self.open.push(node);
        let done = self.object(&fields, out);
        self.open.pop();
        match done {
            Ok(()) => true,
            Err((at, why)) => {
                let why = match why {
                    NoText::Opaque(kind) => Some(Why::Opaque(kind)),
                    // this node's own record led back to it, through
                    // the field that failed
                    NoText::Node if self.back == Some(node) => {
                        self.back = None;
                        Some(Why::Back)
                    }
                    // a node held here has no digest, for a reason
                    // that is its own
                    NoText::Node => None,
                };
                if let Some(why) = why
                    && self.untold.is_none()
                {
                    self.untold = Some((node, fields[at].0.clone(), why));
                }
                false
            }
        }
    }

    /// The adapter's address, the key of the run's memo beside the
    /// node, as the run's other memos are keyed.
    fn at(&self) -> usize {
        self.adapter as *const A as *const () as usize
    }

    /// The node digest: the SHA-256 of the record's text. Taken once
    /// in a run for a node ([`crate::graph::run::run_digest`]); a
    /// node that has none is asked again, so that the read which
    /// answers null can say why.
    fn node(&mut self, node: NodeId) -> Option<Digest> {
        if let Some(known) = crate::graph::run::run_digest(self.at(), node, NODE) {
            return Some(known);
        }
        let mut text = Sha256::new();
        let digest = self.record(node, &mut text).then(|| text.finish())?;
        crate::graph::run::keep_run_digest(self.at(), node, NODE, digest);
        Some(digest)
    }

    /// The node digest of a node that a record holds as a value.
    fn held_node(&mut self, node: NodeId) -> Option<Digest> {
        if let Some(known) = self.held.get(&node) {
            return *known;
        }
        let digest = deep(|| self.node(node));
        self.held.insert(node, digest);
        digest
    }

    /// Whether `node` holds sources, the root of an arbor of named
    /// mounts: its adapter says so, and nothing else does.
    fn holds_sources(&self, node: NodeId) -> bool {
        self.adapter.children_stand(node) == Some(ChildrenStand::Sources)
    }

    /// The ancestry digest (spec: Digests, "The chain and the
    /// nesting"): a root's is its node digest; any other node's is
    /// the SHA-256 of two lines, its parent's ancestry digest and its
    /// own node digest. A node with no node digest above leaves none
    /// below.
    ///
    /// The chain of a node begins at the root of its own source,
    /// under a named mount as under an apex mount, "so that no digest
    /// moves with the name a source is mounted under": a node that
    /// holds sources is no link of its children's chains, so the
    /// chain ends at the node whose parent holds sources, as at the
    /// node that has no parent.
    fn ancestry(&mut self, node: NodeId) -> Option<Digest> {
        // The chain upward, as far as the run has not walked it: a
        // node whose ancestry digest the run holds ends it.
        let at = self.at();
        let mut chain = vec![node];
        let mut above: Option<Digest> = None;
        loop {
            let last = chain[chain.len() - 1];
            if let Some(known) = crate::graph::run::run_digest(at, last, ANCESTRY) {
                chain.pop();
                above = Some(known);
                break;
            }
            match self.adapter.parent(last) {
                Some(parent) if !self.holds_sources(parent) => chain.push(parent),
                _ => break,
            }
        }
        for n in chain.into_iter().rev() {
            let own = self.node(n)?;
            let digest = match above {
                None => own,
                Some(parent) => {
                    let mut lines = Sha256::new();
                    put_line(&parent, &mut lines);
                    put_line(&own, &mut lines);
                    lines.finish()
                }
            };
            crate::graph::run::keep_run_digest(at, n, ANCESTRY, digest);
            above = Some(digest);
        }
        above
    }

    /// A level of the subtree digest opened at `node`: its node
    /// digest, its children and how they stand.
    fn level(&mut self, node: NodeId) -> Option<Level> {
        let own = self.node(node)?;
        let children = self.adapter.children(node);
        // How the children stand: as the node's adapter says
        // ([`ArborAdapter::children_stand`]), and where it says nothing
        // as the node's traits have it
        // ([`ChildrenStand::of_traits`]). (A node with no children
        // has no line but its own.)
        let said = match children.is_empty() {
            true => None,
            false => self.adapter.children_stand(node),
        };
        let stand = match (said, children.is_empty()) {
            (Some(said), _) => said,
            (None, true) => ChildrenStand::Elements,
            (None, false) => ChildrenStand::of_traits(&self.adapter.traits(node)),
        };
        let mut lines = Sha256::new();
        put_line(&own, &mut lines);
        Some(Level {
            node,
            own,
            children,
            next: 0,
            stand,
            spoken: matches!(said, Some(ChildrenStand::Members | ChildrenStand::Elements)),
            lines,
            waiting: Vec::new(),
        })
    }

    /// The subtree digest (spec: Digests, "The chain and the
    /// nesting"): of a node that has no children its node digest; of
    /// a node with children the SHA-256 of its node digest's line and
    /// then of one line for each child. Built from the leaves up on a
    /// stack of its own, so a document nested as deep as its source
    /// allows is read within the thread's stack. A node with no node
    /// digest below leaves none above.
    ///
    /// How the children stand is the reader's to say ([`Self::stand`]).
    /// A source's root answers the same under a named mount as
    /// mounted alone, its name being no part of its own digest; the
    /// node that holds the sources holds them by their subtree
    /// digests.
    fn subtree(&mut self, node: NodeId) -> Option<Digest> {
        let at = self.at();
        if let Some(known) = crate::graph::run::run_digest(at, node, SUBTREE) {
            return Some(known);
        }
        let adapter = self.adapter;
        // A child's name as its line bears it: none where the child
        // says that its name is no datum, its store's handle on it or
        // the reader's count, which is asked under a node whose reader
        // spoke of members or of elements. Among elements such a
        // child keeps its place, its line bearing no name.
        let name_of = |child: NodeId, spoken: bool| {
            let handle = spoken
                && adapter
                    .metadata(child, crate::graph::adapter::NAME_IS_HANDLE)
                    .is_some();
            match handle {
                true => None,
                false => adapter.name(child),
            }
        };
        let mut stack = vec![self.level(node)?];
        loop {
            let top = stack.last_mut().expect("a level");
            if let Some(&child) = top.children.get(top.next) {
                top.next += 1;
                // a child whose subtree the run has taken stands by
                // what it holds, with no second walk
                if let Some(known) = crate::graph::run::run_digest(at, child, SUBTREE) {
                    let spoken = top.spoken;
                    top.take(|| name_of(child, spoken), known);
                    continue;
                }
                stack.push(self.level(child)?);
                continue;
            }
            let done = stack.pop().expect("a level");
            let child = done.node;
            let digest = done.close();
            crate::graph::run::keep_run_digest(at, child, SUBTREE, digest);
            let Some(parent) = stack.last_mut() else {
                return Some(digest);
            };
            let spoken = parent.spoken;
            parent.take(|| name_of(child, spoken), digest);
        }
    }

    /// The digest as the field answers it, and the run told where it
    /// has none (`NO_DIGEST`): once a run, naming the first node whose
    /// record has no text and the property that holds what has none,
    /// a value that a host's library made or a node whose record
    /// leads back.
    fn answer(mut self, take: impl FnOnce(&mut Self) -> Option<Digest>) -> Option<String> {
        let digest = take(&mut self);
        if digest.is_none()
            && let Some((node, property, why)) = self.untold.take()
        {
            let told = crate::value::ambient::ambient(|a| {
                a.diagnostics
                    .iter()
                    .any(|d| d.code == crate::diagnostic::NO_DIGEST)
            });
            if !told {
                let at = match node_ref(self.adapter, node) {
                    Value::Node(held) => held.locator.to_string(),
                    _ => String::new(),
                };
                let holder = if property.is_empty() {
                    "its default projection holds".to_string()
                } else {
                    format!("its property '{property}' holds")
                };
                let why = match why {
                    Why::Opaque(kind) => format!("{holder} a value with no text ({kind})"),
                    Why::Back => format!("{holder} a node whose record leads back to {at}"),
                    // (READING, told where the record was read, says
                    // why: the two lines say two things)
                    Why::Unread => {
                        "its content is there and could not be read, as READING tells".to_string()
                    }
                };
                crate::value::ambient::record_diagnostic(crate::diagnostic::Diagnostic::warning(
                    crate::diagnostic::NO_DIGEST,
                    at.as_str(),
                    format!(
                        "no digest of {at}: {why}; every digest that is taken over the node \
                         answers null"
                    ),
                ));
            }
        }
        digest.map(|d| written(&d))
    }
}

/// `:node-digest`: the node digest of `node` as it is written, none
/// where its record holds a value with no text.
pub(crate) fn node_digest(adapter: &impl ArborAdapter, node: NodeId) -> Option<String> {
    Reading::of(adapter).answer(|r| r.node(node))
}

/// `:ancestry-digest`: the ancestry digest of `node` as it is
/// written, none where the node or a node above it has no node
/// digest.
pub(crate) fn ancestry_digest(adapter: &impl ArborAdapter, node: NodeId) -> Option<String> {
    Reading::of(adapter).answer(|r| r.ancestry(node))
}

/// `:subtree-digest`: the subtree digest of `node` as it is written,
/// none where the node or a node below it has no node digest.
pub(crate) fn subtree_digest(adapter: &impl ArborAdapter, node: NodeId) -> Option<String> {
    Reading::of(adapter).answer(|r| r.subtree(node))
}

/// The file digest (the user's ruling of 2026-12-22, AT3: "A file's
/// digest, the SHA-256 of its bytes, is another number than the node
/// digest of the file's node"): the SHA-256 of the bytes of the file
/// at `path`, as a digest is written. The bytes are hashed as they
/// are read, so a file is never held whole.
pub fn file_digest(path: &std::path::Path) -> std::io::Result<String> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut block = vec![0u8; 64 * 1024];
    loop {
        match file.read(&mut block) {
            Ok(0) => break,
            Ok(n) => hasher.feed(&block[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(written(&hasher.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::encoding::sha256_hex;

    /// A node of a tree made by hand.
    #[derive(Default)]
    struct Made {
        name: Option<String>,
        parent: Option<u64>,
        children: Vec<u64>,
        traits: Vec<String>,
        own: Option<Value>,
        properties: Vec<(String, Value)>,
        /// What the reader says of the node's children, where it says
        /// anything.
        stand: Option<ChildrenStand>,
        /// Whether the node's name is its store's handle on it and
        /// no datum.
        handle: bool,
        /// Whether the node's content is there and could not be
        /// read.
        unread: bool,
    }

    /// A tree made by hand; node 0 is its root, which has no name.
    /// With the flag the root holds sources under names, and its
    /// children are the roots of the sources.
    struct Tree(Vec<Made>, bool);

    impl Tree {
        fn new() -> Tree {
            Tree(vec![Made::default()], false)
        }

        /// A tree whose root holds its sources under names.
        fn of_mounts() -> Tree {
            Tree(vec![Made::default()], true)
        }

        fn add(
            &mut self,
            parent: NodeId,
            name: &str,
            traits: &[&str],
            own: Option<Value>,
            properties: &[(&str, Value)],
        ) -> NodeId {
            let id = self.0.len() as u64;
            self.0.push(Made {
                name: Some(name.to_string()),
                parent: Some(parent.0),
                children: Vec::new(),
                traits: traits.iter().map(|t| t.to_string()).collect(),
                own,
                properties: Vec::new(),
                stand: None,
                handle: false,
                unread: false,
            });
            self.0[parent.0 as usize].children.push(id);
            for (k, v) in properties {
                self.set(NodeId(id), k, v.clone());
            }
            NodeId(id)
        }

        fn set(&mut self, node: NodeId, name: &str, value: Value) {
            let properties = &mut self.0[node.0 as usize].properties;
            match properties.iter_mut().find(|(k, _)| k == name) {
                Some(slot) => slot.1 = value,
                None => properties.push((name.to_string(), value)),
            }
        }
    }

    impl ArborAdapter for Tree {
        fn root(&self) -> NodeId {
            NodeId(0)
        }
        fn children(&self, node: NodeId) -> Vec<NodeId> {
            self.0[node.0 as usize]
                .children
                .iter()
                .map(|&c| NodeId(c))
                .collect()
        }
        fn name(&self, node: NodeId) -> Option<String> {
            self.0[node.0 as usize].name.clone()
        }
        fn parent(&self, node: NodeId) -> Option<NodeId> {
            self.0[node.0 as usize].parent.map(NodeId)
        }
        fn traits(&self, node: NodeId) -> Vec<String> {
            self.0[node.0 as usize].traits.clone()
        }
        fn property(&self, node: NodeId, name: &str) -> Option<Value> {
            self.0[node.0 as usize]
                .properties
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        }
        fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
            self.0[node.0 as usize].properties.clone()
        }
        fn default_value(&self, node: NodeId) -> Option<Value> {
            self.0[node.0 as usize].own.clone()
        }
        fn children_stand(&self, node: NodeId) -> Option<ChildrenStand> {
            if node == NodeId(0) && self.1 {
                return Some(ChildrenStand::Sources);
            }
            self.0[node.0 as usize].stand
        }
        fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
            let made = &self.0[node.0 as usize];
            ((key == crate::graph::adapter::NAME_IS_HANDLE && made.handle)
                || (key == crate::graph::adapter::CONTENT_UNREAD && made.unread))
                .then_some(Value::Bool(true))
        }
    }

    fn text(s: &str) -> Value {
        Value::Str(s.to_string())
    }

    /// The text that is hashed for the node's record.
    fn record_text(tree: &Tree, node: NodeId) -> Option<String> {
        let mut out = Vec::new();
        Reading::of(tree)
            .record(node, &mut out)
            .then(|| String::from_utf8(out).expect("a record's text is UTF-8"))
    }

    /// The text of one value, as the one property `v` of a node.
    fn value_text(value: Value) -> String {
        let mut tree = Tree::new();
        let node = tree.add(NodeId(0), "n", &[], None, &[("v", value)]);
        let whole = record_text(&tree, node).expect("the value has a text");
        whole
            .strip_prefix("{\"v\":")
            .and_then(|s| s.strip_suffix('}'))
            .expect("one member")
            .to_string()
    }

    /// A digest as it is written, of a text hashed whole (the
    /// engine's `sha256`, held to FIPS 180-4's vectors and to the
    /// system's `sha256sum` where it is defined): a text or a line
    /// written out in a test, so that a writer that drifts fails.
    fn sha(text: &str) -> String {
        sha256_hex(text.as_bytes())
    }

    /// A value that a host's library made.
    struct Frame;

    impl crate::value::Foreign for Frame {
        fn kind(&self) -> String {
            "DataFrame 2×2".to_string()
        }
        fn display(&self) -> String {
            "a frame".to_string()
        }
        fn rows(&self) -> Result<Value, String> {
            Err("no rows".to_string())
        }
        fn columns(&self) -> Result<Value, String> {
            Err("no columns".to_string())
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    fn opaque() -> Value {
        Value::Foreign(crate::value::ForeignValue::new(Frame))
    }

    /// The specification's own example: the record of the element
    /// `<line amount="100">widget</line>`, byte for byte.
    #[test]
    fn the_text_of_the_specifications_example() {
        const TEXT: &str = r#"{"":["text","widget"],"amount":["text","100"]}"#;
        let mut tree = Tree::new();
        let line = tree.add(
            NodeId(0),
            "line",
            &["element"],
            Some(text("widget")),
            &[("amount", text("100"))],
        );
        assert_eq!(record_text(&tree, line).as_deref(), Some(TEXT));
        // the node digest: the SHA-256 of that text, by the engine's
        // `sha256` of the whole and by the system's `sha256sum`
        let node = sha(TEXT);
        assert_eq!(
            node,
            "9bc05ec3342333ff548297ff395d96e1f0fa414cd6456ed3c26aa88ca1eafba9"
        );
        assert_eq!(node_digest(&tree, line), Some(node.clone()));
        // the element has no children: its subtree digest is its node
        // digest
        assert_eq!(subtree_digest(&tree, line), Some(node.clone()));
        // the root above it has no property: its record is `{}`
        assert_eq!(record_text(&tree, NodeId(0)).as_deref(), Some("{}"));
        let root = sha("{}");
        assert_eq!(node_digest(&tree, NodeId(0)), Some(root.clone()));
        assert_eq!(ancestry_digest(&tree, NodeId(0)), Some(root.clone()));
        assert_eq!(
            ancestry_digest(&tree, line),
            Some(sha(&format!("{root}\n{node}\n")))
        );
        assert_eq!(
            subtree_digest(&tree, NodeId(0)),
            Some(sha(&format!("{root}\n\"line\" {node}\n")))
        );
    }

    /// The specification's example of nesting: the record
    /// `%(n = 2; tags = @("a"; "b"))`, byte for byte.
    #[test]
    fn the_text_of_the_specifications_nested_example() {
        const TEXT: &str = r#"{"n":["number","2"],"tags":["list",[["text","a"],["text","b"]]]}"#;
        let mut tree = Tree::new();
        let node = tree.add(
            NodeId(0),
            "n",
            &[],
            None,
            &[
                ("n", Value::Int(2)),
                ("tags", Value::list(vec![text("a"), text("b")])),
            ],
        );
        assert_eq!(record_text(&tree, node).as_deref(), Some(TEXT));
        // (the digest of the text by the system's `sha256sum`)
        let digest = sha(TEXT);
        assert_eq!(
            digest,
            "ca4c374044cee37ac55bc4eeee94cc19d0a78e93133f493b2848f19fed8f2fc6"
        );
        assert_eq!(node_digest(&tree, node), Some(digest));
        // the same fields written in the other order: the same text
        let other = tree.add(
            NodeId(0),
            "o",
            &[],
            None,
            &[
                ("tags", Value::list(vec![text("a"), text("b")])),
                ("n", Value::Int(2)),
            ],
        );
        assert_eq!(record_text(&tree, other).as_deref(), Some(TEXT));
    }

    /// The record: the default projection under the empty name, then
    /// the properties as the node lists them; a null is no field.
    #[test]
    fn the_record_holds_the_default_projection_under_the_empty_name() {
        let mut tree = Tree::new();
        let line = tree.add(
            NodeId(0),
            "line",
            &["element"],
            Some(text("widget")),
            &[
                ("unit", text("each")),
                ("note", Value::Null),
                ("amount", text("100")),
            ],
        );
        assert_eq!(
            record_fields(&tree, line),
            vec![
                (String::new(), text("widget")),
                ("unit".to_string(), text("each")),
                ("amount".to_string(), text("100")),
            ]
        );
        // a null default projection is no field either
        let bare = tree.add(NodeId(0), "bare", &[], Some(Value::Null), &[]);
        assert_eq!(record_fields(&tree, bare), Vec::new());
        assert_eq!(record_text(&tree, bare).as_deref(), Some("{}"));
        // a member that a keyed container holds under the empty name
        // is that property: the default projection and it are one
        let keyed = tree.add(
            NodeId(0),
            "keyed",
            &[],
            None,
            &[("a", Value::Int(1)), ("", Value::Int(5))],
        );
        assert_eq!(
            record_text(&tree, keyed).as_deref(),
            Some(r#"{"":["number","5"],"a":["number","1"]}"#)
        );
        // a null member is no part: the same text, the same digest
        let with = tree.add(
            NodeId(0),
            "with",
            &[],
            None,
            &[("a", Value::Int(1)), ("b", Value::Null)],
        );
        let without = tree.add(NodeId(0), "without", &[], None, &[("a", Value::Int(1))]);
        assert_eq!(
            record_text(&tree, with).as_deref(),
            Some(r#"{"a":["number","1"]}"#)
        );
        assert_eq!(node_digest(&tree, with), node_digest(&tree, without));
    }

    /// The members stand in the order RFC 8785 gives their names, by
    /// UTF-16 code units: the names of the RFC's own example (3.2.3),
    /// where a name outside the basic plane (two surrogates, D83D
    /// DE00) stands before U+FB33, which the order of the code points
    /// puts first.
    #[test]
    fn the_names_stand_in_the_order_of_their_utf16_code_units() {
        let mut tree = Tree::new();
        let node = tree.add(
            NodeId(0),
            "n",
            &[],
            None,
            &[
                ("\u{20ac}", text("Euro Sign")),
                ("\r", text("Carriage Return")),
                ("\u{fb33}", text("Hebrew Letter Dalet With Dagesh")),
                ("1", text("One")),
                ("\u{1f600}", text("Emoji: Grinning Face")),
                ("\u{80}", text("Control")),
                ("\u{f6}", text("Latin Small Letter O With Diaeresis")),
            ],
        );
        assert_eq!(
            record_text(&tree, node).as_deref(),
            Some(
                "{\"\\r\":[\"text\",\"Carriage Return\"],\
                 \"1\":[\"text\",\"One\"],\
                 \"\u{80}\":[\"text\",\"Control\"],\
                 \"\u{f6}\":[\"text\",\"Latin Small Letter O With Diaeresis\"],\
                 \"\u{20ac}\":[\"text\",\"Euro Sign\"],\
                 \"\u{1f600}\":[\"text\",\"Emoji: Grinning Face\"],\
                 \"\u{fb33}\":[\"text\",\"Hebrew Letter Dalet With Dagesh\"]}"
            )
        );
        // the two orders part on exactly this pair
        assert_eq!(by_name("\u{1f600}", "\u{e000}"), std::cmp::Ordering::Less);
        assert_eq!("\u{1f600}".cmp("\u{e000}"), std::cmp::Ordering::Greater);
        // the empty name is the first of all
        assert_eq!(by_name("", "\0"), std::cmp::Ordering::Less);
        // a field of a record that a property holds stands the same
        // way
        assert_eq!(
            value_text(Value::record(vec![
                ("\u{fb33}".to_string(), Value::Int(1)),
                ("\u{1f600}".to_string(), Value::Int(2)),
            ])),
            "[\"record\",{\"\u{1f600}\":[\"number\",\"2\"],\"\u{fb33}\":[\"number\",\"1\"]}]"
        );
    }

    /// The strings as RFC 8785 escapes them (3.2.2.2): two characters
    /// behind a reverse solidus, five controls by their short escape,
    /// the other controls as `\u00hh` in lower case, and everything
    /// else as it is, U+007F, U+2028 and a character outside the
    /// basic plane among them.
    #[test]
    fn the_strings_are_escaped_as_the_rfc_says() {
        let written = value_text(text(
            "\"\\/\u{8}\t\n\u{c}\r\u{0}\u{1}\u{b}\u{1f} \u{7f}\u{20ac}\u{2028}\u{1f600}",
        ));
        assert_eq!(
            written,
            "[\"text\",\"\\\"\\\\/\\b\\t\\n\\f\\r\\u0000\\u0001\\u000b\\u001f \
             \u{7f}\u{20ac}\u{2028}\u{1f600}\"]"
        );
        // a name is written the same way
        let mut tree = Tree::new();
        let node = tree.add(NodeId(0), "n", &[], None, &[("a\"b\n", Value::Int(1))]);
        assert_eq!(
            record_text(&tree, node).as_deref(),
            Some("{\"a\\\"b\\n\":[\"number\",\"1\"]}")
        );
    }

    /// Each row of the specification's table: the type's word, the
    /// word that `| type` answers, and the text.
    #[test]
    fn each_type_is_written_by_its_row_of_the_table() {
        let instant = |s: &str| {
            let (secs, nanos, offset_min) = crate::temporal::parse_iso(s).expect("an instant");
            Value::Instant {
                secs,
                nanos,
                offset_min,
                calendar: Default::default(),
            }
        };
        let period = |s: &str| {
            let p = crate::period::Period::parse(s).expect("a period");
            Value::Period {
                start: p.start,
                grain: p.grain,
                calendar: p.calendar,
            }
        };
        let quantity = |s: &str| {
            let (value, base, magnitude, unit) =
                crate::value::quantity::parse_unit_text(s).expect("a quantity");
            Value::Quantity {
                value,
                base,
                written: Some((magnitude, unit.into())),
                glued: false,
            }
        };
        let quarq = Value::Quarq(crate::value::Quarq {
            source: "q(+ 3)".to_string(),
            body: std::sync::Arc::new(Vec::new()),
            projector: None,
            holes: std::sync::Arc::new(Vec::new()),
            form: None,
            at: None,
        });
        let bytes: &[u8] = &[0, 159, 146, 150];
        let rows: Vec<(Value, String)> = vec![
            (text("Iliad"), r#"["text","Iliad"]"#.to_string()),
            (Value::Int(-24), r#"["number","-24"]"#.to_string()),
            (Value::Float(1.5), r#"["number","1.5"]"#.to_string()),
            // two numbers that are equal are written alike, whatever
            // type holds each
            (Value::Float(24.0), r#"["number","24"]"#.to_string()),
            (Value::Int(24), r#"["number","24"]"#.to_string()),
            (Value::Float(1.0), r#"["number","1"]"#.to_string()),
            (Value::Int(1), r#"["number","1"]"#.to_string()),
            // a whole number past 2^53 is its own digits as an int,
            // where the float beside it is the double's
            (
                Value::Int(9_007_199_254_740_993),
                r#"["number","9007199254740993"]"#.to_string(),
            ),
            (
                Value::Float(9_007_199_254_740_993.0),
                r#"["number","9007199254740992"]"#.to_string(),
            ),
            (
                Value::Float(f64::NEG_INFINITY),
                r#"["number","-inf"]"#.to_string(),
            ),
            (Value::Bool(true), r#"["bool","true"]"#.to_string()),
            (Value::Bool(false), r#"["bool","false"]"#.to_string()),
            (
                instant("2026-07-28T14:00:00Z"),
                r#"["instant","2026-07-28T14:00:00Z"]"#.to_string(),
            ),
            // the offset it carries
            (
                instant("2026-07-28T14:00:00+02:00"),
                r#"["instant","2026-07-28T14:00:00+02:00"]"#.to_string(),
            ),
            // at the grain it prints at: the day for a midnight
            // instant with no offset, however it was written
            (
                instant("2026-03-07"),
                r#"["instant","2026-03-07"]"#.to_string(),
            ),
            (
                instant("2026-03-07T00:00:00"),
                r#"["instant","2026-03-07"]"#.to_string(),
            ),
            // the second otherwise
            (
                instant("2026-03-07T00:00:00Z"),
                r#"["instant","2026-03-07T00:00:00Z"]"#.to_string(),
            ),
            (
                instant("2026-03-07T09:30:00"),
                r#"["instant","2026-03-07T09:30:00"]"#.to_string(),
            ),
            (period("2025-10"), r#"["period","2025-10"]"#.to_string()),
            (period("1812"), r#"["period","1812"]"#.to_string()),
            // its length in seconds
            (
                Value::seconds(5400, 0),
                r#"["duration","5400"]"#.to_string(),
            ),
            (quantity("90 min"), r#"["duration","5400"]"#.to_string()),
            // two texts, the magnitude in the base unit and that unit
            (quantity("1 km"), r#"["quantity","1000","m"]"#.to_string()),
            (quantity("1000 m"), r#"["quantity","1000","m"]"#.to_string()),
            (
                Value::Bytes(bytes.into()),
                format!(r#"["bytes","{}"]"#, sha256_hex(bytes)),
            ),
            (
                Value::list(vec![Value::Int(1), Value::Null, text("a")]),
                r#"["list",[["number","1"],["null"],["text","a"]]]"#.to_string(),
            ),
            (Value::list(Vec::new()), r#"["list",[]]"#.to_string()),
            // a field with no value is the word alone
            (
                Value::record(vec![
                    ("b".to_string(), Value::Int(1)),
                    ("a".to_string(), Value::Null),
                ]),
                r#"["record",{"a":["null"],"b":["number","1"]}]"#.to_string(),
            ),
            (
                Value::projection(2, "title"),
                r#"["projector","::title"]"#.to_string(),
            ),
            (quarq, r#"["quarq","q(+ 3)"]"#.to_string()),
        ];
        for (value, expected) in rows {
            let written = value_text(value.clone());
            assert_eq!(written, expected, "{value:?}");
            // the word is the one `| type` answers, and `number` for
            // a number of either type
            let word = match crate::stdlib::functions::type_of(&value).to_string() {
                word if word == "int" || word == "float" => "number".to_string(),
                word => word,
            };
            assert!(
                written.starts_with(&format!("[\"{word}\"")),
                "{written}: | type answers {word}"
            );
        }
        // a table: its rows in their order, each written as a record
        let table = Value::table_or_records(
            Some(vec!["title".to_string(), "books".to_string()]),
            vec![
                vec![text("Iliad"), Value::Int(24)],
                vec![text("Odyssey"), Value::Null],
            ],
        );
        assert!(matches!(table, Value::Table(_)), "{table:?}");
        assert_eq!(
            value_text(table),
            "[\"table\",[[\"record\",{\"books\":[\"number\",\"24\"],\"title\":[\"text\",\"Iliad\"]}],\
             [\"record\",{\"books\":[\"null\"],\"title\":[\"text\",\"Odyssey\"]}]]]"
        );
        // a table with no header: each row the array that a list is
        // written as, a table of one column too
        let grid = Value::table_or_records(
            None,
            vec![
                vec![Value::Int(1), text("a")],
                vec![Value::Int(2), Value::Null],
            ],
        );
        assert!(matches!(grid, Value::Table(_)), "{grid:?}");
        assert_eq!(
            value_text(grid),
            "[\"table\",[[\"list\",[[\"number\",\"1\"],[\"text\",\"a\"]]],\
             [\"list\",[[\"number\",\"2\"],[\"null\"]]]]]"
        );
        let column = Value::table_or_records(None, vec![vec![Value::Int(1)], vec![Value::Int(2)]]);
        assert!(matches!(column, Value::Table(_)), "{column:?}");
        assert_eq!(
            value_text(column),
            r#"["table",[["list",[["number","1"]]],["list",[["number","2"]]]]]"#
        );
        // a node that a property holds: the node digest of that node
        let mut tree = Tree::new();
        let homer = tree.add(NodeId(0), "homer", &[], Some(text("Homer")), &[]);
        let held = Value::Node(crate::value::NodeRef::new(homer.0, "/homer"));
        let iliad = tree.add(NodeId(0), "iliad", &[], None, &[("author", held.clone())]);
        assert_eq!(
            record_text(&tree, iliad),
            Some(format!(
                "{{\"author\":[\"node\",\"{}\"]}}",
                sha(r#"{"":["text","Homer"]}"#)
            ))
        );
        assert_eq!(crate::stdlib::functions::type_of(&held).to_string(), "node");
        // an opaque value has no text
        let frame = tree.add(NodeId(0), "frame", &[], None, &[("f", opaque())]);
        assert_eq!(record_text(&tree, frame), None);
        assert_eq!(
            crate::stdlib::functions::type_of(&opaque()).to_string(),
            "opaque"
        );
    }

    /// The sample numbers of RFC 8785, appendix B: the IEEE-754 bits
    /// and the text. Each text read back as a number gives the bits
    /// it stands beside, which holds the table itself.
    #[test]
    fn a_float_is_written_as_the_rfc_writes_a_number() {
        const SAMPLES: &[(u64, &str)] = &[
            (0x0000000000000000, "0"),
            (0x8000000000000000, "0"),
            (0x0000000000000001, "5e-324"),
            (0x8000000000000001, "-5e-324"),
            (0x7fefffffffffffff, "1.7976931348623157e+308"),
            (0xffefffffffffffff, "-1.7976931348623157e+308"),
            (0x4340000000000000, "9007199254740992"),
            (0xc340000000000000, "-9007199254740992"),
            (0x4430000000000000, "295147905179352830000"),
            (0x44b52d02c7e14af5, "9.999999999999997e+22"),
            (0x44b52d02c7e14af6, "1e+23"),
            (0x44b52d02c7e14af7, "1.0000000000000001e+23"),
            (0x444b1ae4d6e2ef4e, "999999999999999700000"),
            (0x444b1ae4d6e2ef4f, "999999999999999900000"),
            (0x444b1ae4d6e2ef50, "1e+21"),
            (0x3eb0c6f7a0b5ed8c, "9.999999999999997e-7"),
            (0x3eb0c6f7a0b5ed8d, "0.000001"),
            (0x41b3de4355555553, "333333333.3333332"),
            (0x41b3de4355555554, "333333333.33333325"),
            (0x41b3de4355555555, "333333333.3333333"),
            (0x41b3de4355555556, "333333333.3333334"),
            (0x41b3de4355555557, "333333333.33333343"),
            (0xbecbf647612f3696, "-0.0000033333333333333333"),
            (0x43143ff3c1cb0959, "1424953923781206.2"),
        ];
        for &(bits, expected) in SAMPLES {
            let x = f64::from_bits(bits);
            assert_eq!(number_text(x), expected, "{bits:016x}");
            let back: f64 = expected.parse().expect("a number");
            // (a negative zero is written `0`, which reads back as
            // the positive one)
            if bits != 0x8000000000000000 {
                assert_eq!(back.to_bits(), bits, "{expected} reads back as {bits:016x}");
            }
        }
        // The row the RFC marks "round to even": the number is
        // 1424953923781206.25, midway between two texts of seventeen
        // digits that both read back, and the even one is written.
        let tie = f64::from_bits(0x43143ff3c1cb0959);
        assert_eq!(tie, 1424953923781206.25);
        assert_eq!("1424953923781206.3".parse::<f64>(), Ok(tie));
        assert_eq!("1424953923781206.2".parse::<f64>(), Ok(tie));
        assert_eq!(number_text(-tie), "-1424953923781206.2");
        // (its neighbours are no ties)
        assert_eq!(
            number_text(f64::from_bits(0x43143ff3c1cb0958)),
            "1424953923781206"
        );
        assert_eq!(
            number_text(f64::from_bits(0x43143ff3c1cb095a)),
            "1424953923781206.5"
        );
        // the three that the RFC has no form for (its rows for a NaN
        // and an infinity are errors there)
        assert_eq!(number_text(f64::from_bits(0x7fffffffffffffff)), "nan");
        assert_eq!(number_text(f64::from_bits(0x7ff0000000000000)), "inf");
        assert_eq!(number_text(f64::from_bits(0xfff0000000000000)), "-inf");
        // where the exponent begins and ends
        for (x, expected) in [
            (1e-6, "0.000001"),
            (1e-7, "1e-7"),
            (1.5e-7, "1.5e-7"),
            (1e20, "100000000000000000000"),
            (1e21, "1e+21"),
            (123456.0, "123456"),
            (0.5, "0.5"),
            (-2.5, "-2.5"),
            (100.0, "100"),
        ] {
            assert_eq!(number_text(x), expected);
        }
    }

    /// A small tree for the two formulas: a root that holds its
    /// members under names (no trait), a list of two items and an
    /// element with two children that are not in the order of their
    /// names.
    struct Shelf {
        tree: Tree,
        books: NodeId,
        clio: NodeId,
        euterpe: NodeId,
        author: NodeId,
        born: NodeId,
        age: NodeId,
    }

    fn shelf() -> Shelf {
        let mut tree = Tree::new();
        tree.set(NodeId(0), "title", text("Histories"));
        // (the list before the element, though `author` is the first
        // by name)
        let books = tree.add(NodeId(0), "books", &["list"], None, &[]);
        let clio = tree.add(books, "1", &["scalar"], Some(text("Clio")), &[]);
        let euterpe = tree.add(books, "2", &["scalar"], Some(text("Euterpe")), &[]);
        let author = tree.add(
            NodeId(0),
            "author",
            &["element"],
            Some(text("Herodotus")),
            &[],
        );
        let born = tree.add(
            author,
            "born",
            &["element"],
            Some(text("Halicarnassus")),
            &[],
        );
        let age = tree.add(author, "age", &["element"], Some(text("sixty")), &[]);
        Shelf {
            tree,
            books,
            clio,
            euterpe,
            author,
            born,
            age,
        }
    }

    /// The two formulas, each line computed here by hand from the
    /// SHA-256 of the texts.
    #[test]
    fn the_chain_and_the_nesting() {
        let s = shelf();
        let root = NodeId(0);
        // the node digests, of the records' texts
        let n_root = sha(r#"{"title":["text","Histories"]}"#);
        let n_books = sha("{}");
        let n_clio = sha(r#"{"":["text","Clio"]}"#);
        let n_euterpe = sha(r#"{"":["text","Euterpe"]}"#);
        let n_author = sha(r#"{"":["text","Herodotus"]}"#);
        let n_born = sha(r#"{"":["text","Halicarnassus"]}"#);
        let n_age = sha(r#"{"":["text","sixty"]}"#);
        for (node, expected) in [
            (root, &n_root),
            (s.books, &n_books),
            (s.clio, &n_clio),
            (s.euterpe, &n_euterpe),
            (s.author, &n_author),
            (s.born, &n_born),
            (s.age, &n_age),
        ] {
            assert_eq!(node_digest(&s.tree, node).as_ref(), Some(expected));
        }
        // the chain: a root's ancestry digest is its node digest, any
        // other node's the SHA-256 of two lines
        let a_books = sha(&format!("{n_root}\n{n_books}\n"));
        let a_author = sha(&format!("{n_root}\n{n_author}\n"));
        for (node, expected) in [
            (root, n_root.clone()),
            (s.books, a_books.clone()),
            (s.clio, sha(&format!("{a_books}\n{n_clio}\n"))),
            (s.euterpe, sha(&format!("{a_books}\n{n_euterpe}\n"))),
            (s.author, a_author.clone()),
            (s.born, sha(&format!("{a_author}\n{n_born}\n"))),
            (s.age, sha(&format!("{a_author}\n{n_age}\n"))),
        ] {
            assert_eq!(ancestry_digest(&s.tree, node), Some(expected));
        }
        // the nesting: a node with no children answers its node
        // digest
        for (node, expected) in [
            (s.clio, &n_clio),
            (s.euterpe, &n_euterpe),
            (s.born, &n_born),
            (s.age, &n_age),
        ] {
            assert_eq!(subtree_digest(&s.tree, node).as_ref(), Some(expected));
        }
        // a list's items stand in the list's order and bear no name
        let s_books = sha(&format!("{n_books}\n{n_clio}\n{n_euterpe}\n"));
        assert_eq!(subtree_digest(&s.tree, s.books), Some(s_books.clone()));
        // the elements of a document stand in its order under their
        // names
        let s_author = sha(&format!("{n_author}\n\"born\" {n_born}\n\"age\" {n_age}\n"));
        assert_eq!(subtree_digest(&s.tree, s.author), Some(s_author.clone()));
        // members under their keys stand in the order of their names
        assert_eq!(
            subtree_digest(&s.tree, root),
            Some(sha(&format!(
                "{n_root}\n\"author\" {s_author}\n\"books\" {s_books}\n"
            )))
        );
    }

    /// Two sources under names: a work with one member, and a list
    /// of two items. `names` are the names they are mounted under,
    /// `turned` puts the second before the first.
    fn mounted(names: [&str; 2], turned: bool) -> (Tree, [NodeId; 2], NodeId) {
        let mut tree = Tree::of_mounts();
        let mut work = None;
        let mut list = None;
        let mut title = None;
        for which in if turned { [1, 0] } else { [0, 1] } {
            if which == 0 {
                let root = tree.add(NodeId(0), names[0], &[], None, &[("books", Value::Int(24))]);
                title = Some(tree.add(root, "title", &["scalar"], Some(text("Iliad")), &[]));
                work = Some(root);
            } else {
                let root = tree.add(NodeId(0), names[1], &["list"], None, &[]);
                tree.add(root, "1", &["scalar"], Some(text("Clio")), &[]);
                tree.add(root, "2", &["scalar"], Some(text("Euterpe")), &[]);
                list = Some(root);
            }
        }
        (tree, [work.unwrap(), list.unwrap()], title.unwrap())
    }

    /// The chain of a node begins at the root of its own source: no
    /// digest moves with the name a source is mounted under, and the
    /// node above named mounts holds the sources by their subtree
    /// digests, in the ascending order of the digests as written,
    /// with no name.
    #[test]
    fn a_source_digests_alike_under_a_name_and_alone() {
        // the first source alone: an apex mount, its root the
        // arbor's
        let mut alone = Tree::new();
        alone.set(NodeId(0), "books", Value::Int(24));
        let alone_title = alone.add(NodeId(0), "title", &["scalar"], Some(text("Iliad")), &[]);
        let n_work = sha(r#"{"books":["number","24"]}"#);
        let n_title = sha(r#"{"":["text","Iliad"]}"#);
        let a_title = sha(&format!("{n_work}\n{n_title}\n"));
        let s_work = sha(&format!("{n_work}\n\"title\" {n_title}\n"));
        assert_eq!(ancestry_digest(&alone, NodeId(0)), Some(n_work.clone()));
        assert_eq!(ancestry_digest(&alone, alone_title), Some(a_title.clone()));
        assert_eq!(subtree_digest(&alone, NodeId(0)), Some(s_work.clone()));
        // the second source's subtree digest: a list, its items with
        // no name
        let n_list = sha("{}");
        let s_list = sha(&format!(
            "{n_list}\n{}\n{}\n",
            sha(r#"{"":["text","Clio"]}"#),
            sha(r#"{"":["text","Euterpe"]}"#)
        ));
        // the node above the mounts: its own record is empty, and the
        // sources' lines stand in the ascending order of the digests
        // as written, the texts compared as bytes, three lines and
        // three line feeds
        let mut lines = [s_work.clone(), s_list.clone()];
        lines.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        let above = sha(&format!("{}\n{}\n{}\n", sha("{}"), lines[0], lines[1]));
        // under two pairs of names and in both orders of mounting
        for (names, turned) in [
            (["lib", "muses"], false),
            (["lib", "muses"], true),
            (["zeta", "alpha"], false),
            (["zeta", "alpha"], true),
        ] {
            let (tree, [work, list], title) = mounted(names, turned);
            // the source's root is a root: its ancestry digest is
            // its node digest, and its three are the file's alone
            assert_eq!(node_digest(&tree, work), Some(n_work.clone()));
            assert_eq!(ancestry_digest(&tree, work), Some(n_work.clone()));
            assert_eq!(subtree_digest(&tree, work), Some(s_work.clone()));
            // a node beneath it: the chain begins at the source's
            // root, and the node above the mounts is no link of it
            assert_eq!(ancestry_digest(&tree, title), Some(a_title.clone()));
            assert_eq!(ancestry_digest(&tree, list), Some(n_list.clone()));
            assert_eq!(subtree_digest(&tree, list), Some(s_list.clone()));
            assert_eq!(
                subtree_digest(&tree, NodeId(0)),
                Some(above.clone()),
                "{names:?}, turned {turned}"
            );
        }
        // the same tree with no mounts said: the root is the one
        // source's, a link of every chain, and its children stand
        // under their names
        let (mut plain, [work, _], title) = mounted(["lib", "muses"], false);
        plain.1 = false;
        let n_root = sha("{}");
        let a_work = sha(&format!("{n_root}\n{n_work}\n"));
        assert_eq!(ancestry_digest(&plain, work), Some(a_work.clone()));
        assert_eq!(
            ancestry_digest(&plain, title),
            Some(sha(&format!("{a_work}\n{n_title}\n")))
        );
        assert_eq!(
            subtree_digest(&plain, NodeId(0)),
            Some(sha(&format!(
                "{n_root}\n\"lib\" {s_work}\n\"muses\" {s_list}\n"
            )))
        );
    }

    /// All three digests of every node of the shelf.
    fn all(s: &Shelf) -> Vec<[Option<String>; 3]> {
        [
            NodeId(0),
            s.books,
            s.clio,
            s.euterpe,
            s.author,
            s.born,
            s.age,
        ]
        .into_iter()
        .map(|n| {
            [
                node_digest(&s.tree, n),
                ancestry_digest(&s.tree, n),
                subtree_digest(&s.tree, n),
            ]
        })
        .collect()
    }

    /// A property that changes moves the node digest of its node, the
    /// ancestry digests of the node and of the nodes beneath it, the
    /// subtree digests of the node and of the nodes above it, and no
    /// other digest.
    #[test]
    fn a_change_moves_the_digests_that_are_taken_over_it() {
        let mut s = shelf();
        let before = all(&s);
        s.tree.set(s.author, "born", text("484 BC"));
        let after = all(&s);
        // [node, ancestry, subtree] of root, books, clio, euterpe,
        // author, born, age
        let moved: Vec<[bool; 3]> = before
            .iter()
            .zip(&after)
            .map(|(b, a)| [b[0] != a[0], b[1] != a[1], b[2] != a[2]])
            .collect();
        assert_eq!(
            moved,
            [
                [false, false, true],
                [false, false, false],
                [false, false, false],
                [false, false, false],
                [true, true, true],
                [false, true, false],
                [false, true, false],
            ]
        );
        assert!(after.iter().flatten().all(Option::is_some));
    }

    /// A value that a host's library made has no text: its node has
    /// no node digest, every digest taken over that node answers
    /// null, and the run is told once.
    #[test]
    fn an_opaque_value_leaves_no_digest_and_the_run_is_told_once() {
        let mut s = shelf();
        s.tree.set(s.author, "frame", opaque());
        let d = all(&s);
        // root: its own two stand, its subtree's has none
        assert!(d[0][0].is_some() && d[0][1].is_some() && d[0][2].is_none());
        // the list and its items are not taken over the node
        for at in 1..=3 {
            assert!(d[at].iter().all(Option::is_some), "{at}");
        }
        // the node: none of the three
        assert_eq!(d[4], [None, None, None]);
        // beneath it: the node's and the subtree's stand, the
        // ancestry's has none
        for at in 5..=6 {
            assert!(
                d[at][0].is_some() && d[at][1].is_none() && d[at][2].is_some(),
                "{at}"
            );
        }
        // an opaque item of a list, a field of a record: the same
        for inside in [
            Value::list(vec![Value::Int(1), opaque()]),
            Value::record(vec![("f".to_string(), opaque())]),
        ] {
            let mut tree = Tree::new();
            let node = tree.add(NodeId(0), "n", &[], None, &[("v", inside)]);
            assert_eq!(node_digest(&tree, node), None);
        }
        // a record that holds a node with no digest has none
        let mut tree = Tree::new();
        let frame = tree.add(NodeId(0), "frame", &[], None, &[("f", opaque())]);
        let held = Value::Node(crate::value::NodeRef::new(frame.0, "/frame"));
        let holder = tree.add(NodeId(0), "holder", &[], None, &[("of", held)]);
        assert_eq!(node_digest(&tree, holder), None);
        // a run: three reads with no digest, one message, of the
        // first node and the property
        let query = crate::Query::parse("//* | :ancestry-digest", &s.tree).expect("a query");
        let out = query
            .run(&s.tree, &crate::Run::ambient())
            .expect("an answer");
        let crate::QueryResult::Values(values) = &out.result else {
            panic!("values: {:?}", out.result);
        };
        assert_eq!(
            values
                .iter()
                .map(|v| matches!(v, Value::Null))
                .collect::<Vec<_>>(),
            [false, false, false, true, true, true]
        );
        let told: Vec<String> = out
            .diagnostics
            .iter()
            .filter(|d| d.code == crate::diagnostic::NO_DIGEST)
            .map(|d| d.to_string())
            .collect();
        assert_eq!(
            told,
            [
                "warning NO_DIGEST (/author): no digest of /author: its property 'frame' holds a \
              value with no text (DataFrame 2×2); every digest that is taken over the node \
              answers null. Leave it out: qua man NO_DIGEST"
            ]
        );
    }

    /// A node whose content is there and could not be read has no
    /// digest (the user's ruling of 2026-12-23 on L115, "(a)"): its
    /// node digest and its ancestry digest answer null, and so does
    /// the subtree digest of every node above it, where a sibling
    /// that reads keeps its own. The run is told once, in a reason of
    /// its own. As read, such a node's record is the empty one, which
    /// a directory's is by right: its digest stood for the file.
    #[test]
    fn a_node_whose_content_could_not_be_read_has_no_digest() {
        let mut tree = Tree::new();
        let shelf = tree.add(NodeId(0), "shelf", &[], None, &[]);
        tree.add(shelf, "iliad.txt", &[], Some(text("Sing, O goddess")), &[]);
        let sealed = tree.add(shelf, "sealed.txt", &[], None, &[]);
        assert_eq!(node_digest(&tree, sealed), Some(sha("{}")));
        assert!(subtree_digest(&tree, NodeId(0)).is_some());
        tree.0[sealed.0 as usize].unread = true;
        // what a run says of a read: which answers are null, and the
        // messages under the code
        let read = |q: &str| {
            let out = crate::Query::parse(q, &tree)
                .expect("a query")
                .run(&tree, &crate::Run::ambient())
                .expect("an answer");
            let crate::QueryResult::Values(values) = out.result else {
                panic!("values: {:?}", out.result);
            };
            let told: Vec<String> = out
                .diagnostics
                .iter()
                .filter(|d| d.code == crate::diagnostic::NO_DIGEST)
                .map(|d| d.to_string())
                .collect();
            let nulls: Vec<bool> = values.iter().map(|v| matches!(v, Value::Null)).collect();
            (nulls, told)
        };
        let line = "warning NO_DIGEST (/shelf/sealed.txt): no digest of /shelf/sealed.txt: its \
                    content is there and could not be read, as READING tells; every digest that \
                    is taken over the node answers null. Leave it out: qua man NO_DIGEST"
            .to_string();
        for field in ["node-digest", "ancestry-digest", "subtree-digest"] {
            let (nulls, told) = read(&format!("/shelf/sealed.txt | :{field}"));
            assert_eq!(nulls, [true], "{field}");
            assert_eq!(told, [line.clone()], "{field}");
        }
        // above it the node digests stand and the subtree digests do
        // not: the shelf, the file that reads, the file that does not
        let (nulls, told) = read("//* | :node-digest");
        assert_eq!(nulls, [false, false, true]);
        assert_eq!(told, [line.clone()]);
        let (nulls, told) = read("//* | :subtree-digest");
        assert_eq!(nulls, [true, false, true]);
        assert_eq!(told, [line]);
        assert_eq!(subtree_digest(&tree, NodeId(0)), None);
        // beside it
        for field in ["node-digest", "ancestry-digest", "subtree-digest"] {
            let (nulls, told) = read(&format!("/shelf/iliad.txt | :{field}"));
            assert_eq!(nulls, [false], "{field}");
            assert_eq!(told, [] as [&str; 0], "{field}");
        }
    }

    /// A node that two properties hold is written alike in both. A
    /// record that leads back to its own node, straight or through
    /// another, has no text: its digests answer null and the run is
    /// told, in a reason of its own.
    #[test]
    fn a_node_held_as_a_value() {
        let mut tree = Tree::new();
        let homer = tree.add(NodeId(0), "homer", &[], Some(text("Homer")), &[]);
        let iliad = tree.add(NodeId(0), "iliad", &[], None, &[]);
        let node = |n: NodeId, at: &str| Value::Node(crate::value::NodeRef::new(n.0, at));
        tree.set(iliad, "author", node(homer, "/homer"));
        tree.set(iliad, "poet", node(homer, "/homer"));
        let of_homer = sha(r#"{"":["text","Homer"]}"#);
        assert_eq!(
            record_text(&tree, iliad),
            Some(format!(
                "{{\"author\":[\"node\",\"{of_homer}\"],\"poet\":[\"node\",\"{of_homer}\"]}}"
            ))
        );
        // what a run says of a read: the values, and the messages
        // under the code
        let read = |tree: &Tree, q: &str| {
            let out = crate::Query::parse(q, tree)
                .expect("a query")
                .run(tree, &crate::Run::ambient())
                .expect("an answer");
            let crate::QueryResult::Values(values) = out.result else {
                panic!("values: {:?}", out.result);
            };
            let told: Vec<String> = out
                .diagnostics
                .iter()
                .filter(|d| d.code == crate::diagnostic::NO_DIGEST)
                .map(|d| d.to_string())
                .collect();
            (values, told)
        };
        let (values, told) = read(&tree, "/iliad | :node-digest");
        assert!(matches!(values[..], [Value::Str(_)]), "{values:?}");
        assert_eq!(told, Vec::<String>::new());
        // homer holds the iliad, which holds homer: neither record
        // has a text
        tree.set(homer, "work", node(iliad, "/iliad"));
        assert_eq!(node_digest(&tree, homer), None);
        assert_eq!(node_digest(&tree, iliad), None);
        // the run is told once, of the first node whose record was
        // found to lead back and the property it leads back through
        let (values, told) = read(&tree, "//* | :node-digest");
        assert_eq!(values, [Value::Null, Value::Null]);
        assert_eq!(
            told,
            [
                "warning NO_DIGEST (/homer): no digest of /homer: its property 'work' holds a \
                 node whose record leads back to /homer; every digest that is taken over the \
                 node answers null. Leave it out: qua man NO_DIGEST"
            ]
        );
        let (_, told) = read(&tree, "/iliad | :subtree-digest");
        assert_eq!(
            told,
            [
                "warning NO_DIGEST (/iliad): no digest of /iliad: its property 'author' holds \
                 a node whose record leads back to /iliad; every digest that is taken over the \
                 node answers null. Leave it out: qua man NO_DIGEST"
            ]
        );
        // a record that holds its own node
        tree.set(homer, "work", node(homer, "/homer"));
        assert_eq!(node_digest(&tree, homer), None);
        let (values, told) = read(&tree, "/homer | :ancestry-digest");
        assert_eq!(values, [Value::Null]);
        assert_eq!(
            told,
            [
                "warning NO_DIGEST (/homer): no digest of /homer: its property 'work' holds a \
                 node whose record leads back to /homer; every digest that is taken over the \
                 node answers null. Leave it out: qua man NO_DIGEST"
            ]
        );
        // a node that holds one whose record leads back has no digest
        // either, and the one that leads back is the one named
        let shelf = tree.add(
            NodeId(0),
            "shelf",
            &[],
            None,
            &[("first", node(homer, "/homer"))],
        );
        let (values, told) = read(&tree, "/shelf | :node-digest");
        assert_eq!(values, [Value::Null]);
        assert!(
            told[0].starts_with("warning NO_DIGEST (/homer): "),
            "{told:?}"
        );
        let _ = shelf;
    }

    /// What a reader says of a node's children decides their lines,
    /// whatever traits the node carries: the four ways two facts
    /// make, whether the source orders the children and whether it
    /// names them.
    #[test]
    fn the_children_stand_as_the_reader_says() {
        // a container with a kind of its own and three children, not
        // in the order of their names nor of their digests
        let build = |stand: Option<ChildrenStand>, traits: &[&str]| {
            let mut tree = Tree::new();
            let table = tree.add(NodeId(0), "works", traits, None, &[]);
            tree.0[table.0 as usize].stand = stand;
            for (name, own) in [("b", "Odyssey"), ("c", "Iliad"), ("a", "Histories")] {
                tree.add(table, name, &["row"], Some(text(own)), &[]);
            }
            subtree_digest(&tree, table).expect("a digest")
        };
        let own = sha("{}");
        let odyssey = sha(r#"{"":["text","Odyssey"]}"#);
        let iliad = sha(r#"{"":["text","Iliad"]}"#);
        let histories = sha(r#"{"":["text","Histories"]}"#);
        // ordered and named
        let elements = sha(&format!(
            "{own}\n\"b\" {odyssey}\n\"c\" {iliad}\n\"a\" {histories}\n"
        ));
        // ordered, not named
        let items = sha(&format!("{own}\n{odyssey}\n{iliad}\n{histories}\n"));
        // not ordered, named: the order of the names
        let members = sha(&format!(
            "{own}\n\"a\" {histories}\n\"b\" {odyssey}\n\"c\" {iliad}\n"
        ));
        // not ordered, not named: the ascending order of the digests
        // as written, the texts compared as bytes
        let mut by_digest = [odyssey.clone(), iliad.clone(), histories.clone()];
        by_digest.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        let unordered = sha(&format!(
            "{own}\n{}\n{}\n{}\n",
            by_digest[0], by_digest[1], by_digest[2]
        ));
        for traits in [&["table"][..], &["list"][..], &[][..]] {
            assert_eq!(build(Some(ChildrenStand::Elements), traits), elements);
            assert_eq!(build(Some(ChildrenStand::Items), traits), items);
            assert_eq!(build(Some(ChildrenStand::Members), traits), members);
            assert_eq!(build(Some(ChildrenStand::Unordered), traits), unordered);
            assert_eq!(build(Some(ChildrenStand::Sources), traits), unordered);
        }
        // where the reader says nothing, the traits
        assert_eq!(build(None, &["table"]), elements);
        assert_eq!(build(None, &["list"]), items);
        assert_eq!(build(None, &[]), members);
        // the four are four
        let all = [&elements, &items, &members, &unordered];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    /// A container with the children given, in the order given: its
    /// subtree digest. Each child is a leaf with a text of its own; a
    /// name that opens with `#` is the store's handle on the child.
    fn holding(stand: Option<ChildrenStand>, traits: &[&str], listed: &[(&str, &str)]) -> String {
        let mut tree = Tree::new();
        let holder = tree.add(NodeId(0), "works", traits, None, &[]);
        tree.0[holder.0 as usize].stand = stand;
        for (name, own) in listed {
            let child = tree.add(holder, name, &["row"], Some(text(own)), &[]);
            tree.0[child.0 as usize].handle = name.starts_with('#');
        }
        subtree_digest(&tree, holder).expect("a digest")
    }

    /// Members of one name stand in the ascending order of their
    /// subtree digests, so that "nothing of the order in which a set
    /// was listed is left in its digest": two listings of one set give
    /// one digest. A document's repeated elements keep the document's
    /// order.
    #[test]
    fn members_of_one_name_stand_by_their_digests() {
        let own = sha("{}");
        let iliad = sha(r#"{"":["text","Iliad"]}"#);
        let odyssey = sha(r#"{"":["text","Odyssey"]}"#);
        let histories = sha(r#"{"":["text","Histories"]}"#);
        // a set listed in two orders: two works and a note
        let one = [
            ("work", "Odyssey"),
            ("note", "Histories"),
            ("work", "Iliad"),
        ];
        let other = [
            ("work", "Iliad"),
            ("work", "Odyssey"),
            ("note", "Histories"),
        ];
        // by name, and the two of one name by their digests as
        // written, the texts compared as bytes
        let mut works = [iliad.clone(), odyssey.clone()];
        works.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        let members = sha(&format!(
            "{own}\n\"note\" {histories}\n\"work\" {}\n\"work\" {}\n",
            works[0], works[1]
        ));
        // where the reader says it, and where the traits do
        for (stand, traits) in [
            (Some(ChildrenStand::Members), &["table"][..]),
            (Some(ChildrenStand::Members), &[][..]),
            (None, &[][..]),
        ] {
            assert_eq!(holding(stand, traits, &one), members);
            assert_eq!(holding(stand, traits, &other), members);
        }
        // the elements of a document: each listing is its own
        // document, and neither is moved
        for (stand, traits) in [
            (Some(ChildrenStand::Elements), &[][..]),
            (None, &["element"][..]),
        ] {
            assert_eq!(
                holding(stand, traits, &one),
                sha(&format!(
                    "{own}\n\"work\" {odyssey}\n\"note\" {histories}\n\"work\" {iliad}\n"
                ))
            );
            assert_eq!(
                holding(stand, traits, &other),
                sha(&format!(
                    "{own}\n\"work\" {iliad}\n\"work\" {odyssey}\n\"note\" {histories}\n"
                ))
            );
        }
    }

    /// A child whose name is no datum where its siblings' names are,
    /// a store's handle on it: "its line bears no name, and such
    /// children stand before the named ones", among themselves by
    /// their digests. A child whose name is the empty text is a named
    /// child: its line opens with `""` and a space, and it stands
    /// first among the named, after the nameless.
    #[test]
    fn a_child_whose_name_is_a_handle_bears_no_name() {
        let own = sha("{}");
        let iliad = sha(r#"{"":["text","Iliad"]}"#);
        let odyssey = sha(r#"{"":["text","Odyssey"]}"#);
        let histories = sha(r#"{"":["text","Histories"]}"#);
        let theogony = sha(r#"{"":["text","Theogony"]}"#);
        let frogs = sha(r#"{"":["text","Frogs"]}"#);
        // a nameless child, a child named "" and a child named "a"
        let three = [("a", "Histories"), ("", "Frogs"), ("#17", "Iliad")];
        let members = Some(ChildrenStand::Members);
        assert_eq!(
            holding(members, &["label"], &three),
            sha(&format!(
                "{own}\n{iliad}\n\"\" {frogs}\n\"a\" {histories}\n"
            ))
        );
        // two children under names of the data, two under the store's
        // handles, and one under the empty name
        let one = [
            ("homer", "Odyssey"),
            ("#17", "Iliad"),
            ("", "Frogs"),
            ("a", "Histories"),
            ("#4", "Theogony"),
        ];
        // the same set as another load of it lists and numbers it
        let other = [
            ("#1", "Theogony"),
            ("a", "Histories"),
            ("#2", "Iliad"),
            ("homer", "Odyssey"),
            ("", "Frogs"),
        ];
        let mut handles = [iliad.clone(), theogony.clone()];
        handles.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        let expected = sha(&format!(
            "{own}\n{}\n{}\n\"\" {frogs}\n\"a\" {histories}\n\"homer\" {odyssey}\n",
            handles[0], handles[1]
        ));
        assert_eq!(holding(members, &["label"], &one), expected);
        assert_eq!(holding(members, &["label"], &other), expected);
        // one handle among its children does not turn the node
        // unordered: the named keep their names
        assert_ne!(
            expected,
            holding(Some(ChildrenStand::Unordered), &["label"], &one)
        );
        // A handle is asked of where the reader speaks: a node that
        // stands as members by its traits alone keeps every name.
        assert_eq!(
            holding(None, &[], &one),
            sha(&format!(
                "{own}\n\"\" {frogs}\n\"#17\" {iliad}\n\"#4\" {theogony}\n\
                 \"a\" {histories}\n\"homer\" {odyssey}\n"
            ))
        );
        // Where the reader says elements, the handles keep their
        // places and their lines bear no name.
        assert_eq!(
            holding(Some(ChildrenStand::Elements), &["label"], &one),
            sha(&format!(
                "{own}\n\"homer\" {odyssey}\n{iliad}\n\"\" {frogs}\n\
                 \"a\" {histories}\n{theogony}\n"
            ))
        );
    }

    /// Among elements a child whose name is no datum keeps its place
    /// in the source's order, and its line bears no name: a message
    /// of a topic that has no key, among those that have one.
    #[test]
    fn an_element_whose_name_is_a_handle_keeps_its_place() {
        let own = sha("{}");
        let iliad = sha(r#"{"":["text","Iliad"]}"#);
        let odyssey = sha(r#"{"":["text","Odyssey"]}"#);
        let histories = sha(r#"{"":["text","Histories"]}"#);
        // three elements, of which the second says it is a handle
        let listed = [
            ("homer", "Iliad"),
            ("#2", "Histories"),
            ("homer", "Odyssey"),
        ];
        let elements = Some(ChildrenStand::Elements);
        assert_eq!(
            holding(elements, &["topic"], &listed),
            sha(&format!(
                "{own}\n\"homer\" {iliad}\n{histories}\n\"homer\" {odyssey}\n"
            ))
        );
        // the order is the source's: the same three turned are
        // another digest, and two of one name are not moved
        let turned = [
            ("homer", "Odyssey"),
            ("#2", "Histories"),
            ("homer", "Iliad"),
        ];
        assert_eq!(
            holding(elements, &["topic"], &turned),
            sha(&format!(
                "{own}\n\"homer\" {odyssey}\n{histories}\n\"homer\" {iliad}\n"
            ))
        );
        // a node that stands as elements by its traits alone is not
        // asked, and every name is written
        assert_eq!(
            holding(None, &["topic"], &listed),
            sha(&format!(
                "{own}\n\"homer\" {iliad}\n\"#2\" {histories}\n\"homer\" {odyssey}\n"
            ))
        );
    }

    /// A node that holds sources is no link of its children's
    /// chains, wherever it stands: the root of a macro's expansion
    /// holds the dataset under `data`, and the dataset's own root
    /// holds its sources where they are mounted under names.
    #[test]
    fn a_chain_begins_under_the_node_that_holds_sources() {
        let n_work = sha(r#"{"books":["number","24"]}"#);
        let n_title = sha(r#"{"":["text","Iliad"]}"#);
        let a_title = sha(&format!("{n_work}\n{n_title}\n"));
        // the dataset an apex mount: root, `data`, the title
        let mut tree = Tree::of_mounts();
        let data = tree.add(NodeId(0), "data", &[], None, &[("books", Value::Int(24))]);
        let title = tree.add(data, "title", &["scalar"], Some(text("Iliad")), &[]);
        assert_eq!(ancestry_digest(&tree, data), Some(n_work.clone()));
        assert_eq!(ancestry_digest(&tree, title), Some(a_title.clone()));
        // the dataset an arbor of named mounts: root, `data`, which
        // holds sources itself, `lib`, the title
        let mut tree = Tree::of_mounts();
        let data = tree.add(NodeId(0), "data", &["forest"], None, &[]);
        tree.0[data.0 as usize].stand = Some(ChildrenStand::Sources);
        let lib = tree.add(data, "lib", &[], None, &[("books", Value::Int(24))]);
        let title = tree.add(lib, "title", &["scalar"], Some(text("Iliad")), &[]);
        assert_eq!(ancestry_digest(&tree, lib), Some(n_work.clone()));
        assert_eq!(ancestry_digest(&tree, title), Some(a_title.clone()));
        // `data` is a link of no chain but its own
        assert_eq!(ancestry_digest(&tree, data), Some(sha("{}")));
    }

    /// A quantity written in two units is one value and one text.
    #[test]
    fn a_quantity_in_two_units_digests_alike() {
        let quantity = |s: &str| {
            let (value, base, magnitude, unit) =
                crate::value::quantity::parse_unit_text(s).expect("a quantity");
            Value::Quantity {
                value,
                base,
                written: Some((magnitude, unit.into())),
                glued: false,
            }
        };
        let mut tree = Tree::new();
        let km = tree.add(NodeId(0), "a", &[], None, &[("way", quantity("1 km"))]);
        let m = tree.add(NodeId(0), "b", &[], None, &[("way", quantity("1000 m"))]);
        let mi = tree.add(NodeId(0), "c", &[], None, &[("way", quantity("1 mi"))]);
        assert_eq!(node_digest(&tree, km), node_digest(&tree, m));
        assert_eq!(
            node_digest(&tree, km),
            Some(sha(r#"{"way":["quantity","1000","m"]}"#))
        );
        assert_ne!(node_digest(&tree, km), node_digest(&tree, mi));
    }
}
