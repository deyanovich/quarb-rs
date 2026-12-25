//! The adapter surface: how a data source plugs into the engine.
//!
//! The live methods — those the engine currently drives — are
//! the navigation set ([`root`](ArborAdapter::root),
//! [`children`](ArborAdapter::children), [`name`](ArborAdapter::name),
//! [`parent`](ArborAdapter::parent)) plus the projection set
//! ([`traits`](ArborAdapter::traits), [`property`](ArborAdapter::property),
//! [`default_value`](ArborAdapter::default_value),
//! [`metadata`](ArborAdapter::metadata)). The projection methods have
//! defaults, so an adapter can implement only what its domain
//! supports. The reference cluster (`->`, `<-`, `-->`, `<--`,
//! `=>`), the search fast paths and provenance are documented on
//! the trait, group by group. See `doc/impl.tex`.

use crate::value::Value;

/// The name of the item at zero-based `index` of a list: its
/// position counted from one, as every position in Quarb is (ruling
/// 2026-11-14: `/shelves/1` is the first shelf, and `:name` agrees
/// with `:index`). Every adapter that names the items of a list by
/// their ordinal names them through this; a name the source itself
/// writes (an object's key, a kaiv namepath's segment) is not one.
pub fn item_name(index: usize) -> String {
    (index + 1).to_string()
}

/// The names of a tabular source's columns, from its header as
/// written (rulings of 2026-11-23: "rename by place with a warning",
/// and of the collision, "yes, that works"). The first column of a
/// name keeps it, wherever it stands: the file's own names win. A
/// column whose name is empty, or was used by a column before it,
/// reads as `cN`, N its place counted from one; where the header
/// itself names a column `cN`, the renamed one takes `cN_`, with one
/// underscore more until the name is free (`x,x,c2` reads x, c2_, c2).
/// Each renamed column raises COLUMN_RENAMED at the mount; `within`
/// opens the message where a source holds several headers (a
/// workbook's sheet).
///
/// One rule for the delimited files and the workbooks: the CSV
/// adapter looked a row's cells up by name, so the second column of a
/// name read the first one's cell, and the workbook renamed in
/// silence, by a rule that could give the file's own `c2` away.
pub fn header_names(header: &[String], within: Option<&str>) -> Vec<String> {
    // the names the file gives itself: every first use of a name
    let own: Vec<bool> = header
        .iter()
        .enumerate()
        .map(|(i, name)| !name.is_empty() && !header[..i].contains(name))
        .collect();
    let mut taken: std::collections::HashSet<String> = header
        .iter()
        .zip(&own)
        .filter(|(_, own)| **own)
        .map(|(name, _)| name.clone())
        .collect();
    let mut names = Vec::with_capacity(header.len());
    for (i, written) in header.iter().enumerate() {
        if own[i] {
            names.push(written.clone());
            continue;
        }
        let place = i + 1;
        let mut given = format!("c{place}");
        while taken.contains(&given) {
            given.push('_');
        }
        taken.insert(given.clone());
        let lead = match within {
            Some(within) => format!("{within}: "),
            None => String::new(),
        };
        let what = match header[..i].iter().position(|name| name == written) {
            Some(first) if !written.is_empty() => format!(
                "is named '{written}' in the header, as column {} is, and",
                first + 1
            ),
            _ => "has no name in the header and".to_string(),
        };
        crate::value::ambient::raise_at_mount(crate::Diagnostic::warning(
            crate::diagnostic::COLUMN_RENAMED,
            "mount",
            format!("{lead}column {place} {what} reads as '{given}'"),
        ));
        names.push(given);
    }
    names
}

/// The mount option that names the row of a tabular source's header
/// (the user's ruling of 2026-12-22, "L107: agreed: 1(a) (how about
/// ?headerrow=2)"). Its spelling is still his to strike, `headerrow`
/// or `header-row`, so it is written here and nowhere else: the
/// opener matches the option through this, and the readers' refusals
/// name it through this.
pub const HEADER_ROW_OPTION: &str = "headerrow";

/// The row the header-row option names: a whole number counted from
/// one, the row as the source counts it (a sheet's row, a delimited
/// file's line, empty ones counted). Anything else is refused in
/// words that name the option and say what it takes; the value is
/// not written, as no refusal of an option writes one. One reading
/// for the delimited files and the workbooks.
pub fn header_row(value: &str) -> Result<usize, String> {
    let digits = !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
    match value.parse::<usize>() {
        Ok(row) if digits && row > 0 => Ok(row),
        _ => Err(format!(
            "{HEADER_ROW_OPTION}= takes the number of the row that holds the header, counted \
             from one, as in ?{HEADER_ROW_OPTION}=3"
        )),
    }
}

/// The zero-based index a list item's name stands for, when the name
/// is an ordinal as [`item_name`] writes it (`"1"` the first; `"0"`,
/// `"01"` and `"+1"` name nothing).
pub fn item_index(name: &str) -> Option<usize> {
    let n: usize = name.parse().ok()?;
    (n > 0 && n.to_string() == name).then(|| n - 1)
}

/// An opaque handle to a node in an arbor.
///
/// The engine treats a `NodeId` as an opaque token: it is minted and
/// interpreted solely by the adapter that produced it. The `u64`
/// payload is an adapter-private index or key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u64);

/// Per-node data provenance: the three optional components behind
/// the `:source` / `:instant` / `:dpid` core-metadata keys and
/// their composite `:provenance` (`?src@ts#dpid`, kaiv's
/// spelling). A component is present only where the source genuinely
/// records it; wrapper adapters layer them ([`or`](Self::or), inner
/// wins per component).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Provenance {
    /// The name of the mount the node was read from, none under an
    /// apex mount (the user's ruling of 2026-12-05, D19). The mount
    /// answers it and no adapter does. A node that a model elevates
    /// was read from no mount: it answers the sources of the value it
    /// was made from ([`ArborAdapter::elevated_from`]), and until 0.80
    /// it answered a derivation, the word `model` and its container.
    /// Until 0.78 the source was the document, the file, the store or
    /// the page as the innermost layer wrote it.
    pub source: Option<String>,
    /// The node's path under its mount: its locator path
    /// ([`crate::locator_path`]), the file one step among the others
    /// and `!` where the path enters a grafted document. The source
    /// and the path are the node's locator, which names the node
    /// without the engine's id. Filled by the layer that knows the
    /// arbor above the node (a mount, a graft), else by the engine
    /// from the arbor root.
    pub path: Option<String>,
    /// When the datum was observed — `(secs, nanos, offset_min)`,
    /// the shape `Value::Instant` carries — by the rung
    /// [`instant_from`](Self::instant_from) names.
    pub instant: Option<(i64, u32, Option<i16>)>,
    /// Which rung answered the instant: the datum's own
    /// timestamp, its source's modification time, or the moment of
    /// reading. `None` with no instant.
    pub instant_from: Option<InstantFrom>,
    /// The source-assigned data-point identifier (kaiv `#dpid`).
    pub dpid: Option<String>,
    /// What the datum's own record declares of its source: the
    /// source a line of a kaiv file names, the address of a stored
    /// web page. A component of its own, kept apart from `source`,
    /// which therefore has one meaning (the user's ruling of
    /// 2026-12-05, D21; `:claim`, AS109). The kaiv export declares
    /// it.
    pub claim: Option<String>,
    /// On an entry of a value: the property the value was read from
    /// at the node, where it was read from a property (spec:
    /// Provenance of a Value). No adapter says it: an entry of a
    /// node has none.
    pub field: Option<String>,
    /// On an entry that stands for many: the number of the value's
    /// data points in the source. `None` on an entry of one datum.
    pub count: Option<u64>,
    /// On an entry that stands for many: whether the count is an
    /// upper bound. `None` on an entry of one datum.
    pub at_most: Option<bool>,
    /// On an entry that stands for many, for an aggregate at the top
    /// level of a query: the text of the query before it, which
    /// returns the data points when it is run.
    pub query: Option<String>,
    /// The digests of the node the entry names (spec: Digests), each
    /// as a digest is written, 64 hexadecimal characters: the node
    /// digest, the ancestry digest and the subtree digest. An entry
    /// bears the ones the run asked for and no other (the user's
    /// ruling of 2026-12-23: "--prov writes no digest; we should have
    /// separate --ancestor-digest, --node-digest, and
    /// --subtree-digest"; the first is `--ancestry-digest`, the
    /// digest's ruled name). The engine says them where an entry is
    /// made for a reader, the provenance string, the record forms
    /// and the layer, and nowhere else: no adapter says one and no
    /// layer fills one, so a read of `:source` or `:instant` takes
    /// no digest. `None` where the run did not ask, where the node
    /// (for the ancestry digest, a node above it; for the subtree
    /// digest, a node beneath it) has no node digest, and on an
    /// entry that stands for many. Through the working pins of 0.80
    /// an entry bore its ancestry digest always, after `##` and the
    /// word `sha256:`.
    pub node_digest: Option<String>,
    pub ancestry_digest: Option<String>,
    pub subtree_digest: Option<String>,
    /// Whether the node is the root of a document of its own inside
    /// its source: a file of a directory. A reference written at it or
    /// beneath it is relative to it, so `searching.html` in
    /// `guide/reading.html` names the file beside that one
    /// (`identity_of`). No member of the entry: no key reads it, and
    /// no layer fills it for a node beneath. Until 0.78 such a node
    /// said so by a path of `/` and by naming itself as its source.
    /// Both are the mount's to say since (rulings D19 and D20), and
    /// a link from a page in a subdirectory was then resolved against
    /// the directory's root.
    pub document: bool,
}

/// Whether `source` is a derivation, `model:/CONTAINER`, the source
/// that a node a model elevates answered until 0.80. No adapter says
/// one since (the user's ruling of 2026-12-23: such a node answers
/// the sources of the value it was made from), and the one reader
/// left is the arm of [`Provenance::locator`] that wrote it.
fn is_derivation(source: &str) -> bool {
    source.starts_with("model:/")
}

/// The rung an instant came from — three facts that share one
/// field: a row's own timestamp, a file's mtime, the clock at the
/// read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstantFrom {
    /// The datum's own timestamp (a kaiv `@ts`, a commit date, a
    /// row's `modified`).
    Node,
    /// The source's modification time (a file's mtime).
    Source,
    /// The moment the query read it: the invocation instant.
    Access,
}

impl InstantFrom {
    pub fn name(self) -> &'static str {
        match self {
            InstantFrom::Node => "node",
            InstantFrom::Source => "source",
            InstantFrom::Access => "access",
        }
    }
}

impl Provenance {
    /// Component-wise layering: `self` (inner, more specific) wins;
    /// missing components fill from `outer`. The instant and its
    /// rung are taken together.
    pub fn or(self, outer: Provenance) -> Provenance {
        let (instant, instant_from) = if self.instant.is_some() {
            (self.instant, self.instant_from)
        } else {
            (outer.instant, outer.instant_from)
        };
        Provenance {
            source: self.source.or(outer.source),
            path: self.path.or(outer.path),
            instant,
            instant_from,
            dpid: self.dpid.or(outer.dpid),
            claim: self.claim.or(outer.claim),
            // (an entry's own members: no layer fills them)
            field: self.field,
            count: self.count,
            at_most: self.at_most,
            query: self.query,
            node_digest: self.node_digest,
            ancestry_digest: self.ancestry_digest,
            subtree_digest: self.subtree_digest,
            document: self.document,
        }
    }

    /// Nothing recorded — the path does not count, it is derivable.
    pub fn is_empty(&self) -> bool {
        self.source.is_none()
            && self.instant.is_none()
            && self.dpid.is_none()
            && self.claim.is_none()
    }

    /// The node's locator: the source and the path together,
    /// `/lib/books/2` for the node at `/books/2` of the mount `lib`,
    /// and the path alone under an apex mount. A node a model
    /// elevates is located by its derivation. `None` where neither
    /// is known.
    pub fn locator(&self) -> Option<String> {
        match (&self.source, &self.path) {
            (Some(s), _) if is_derivation(s) => Some(s.clone()),
            (Some(s), path) => {
                let mount = crate::syntax::unparse::written_name(s);
                Some(match path.as_deref() {
                    None | Some("/") => format!("/{mount}"),
                    Some(path) => format!("/{mount}{path}"),
                })
            }
            (None, path) => path.clone(),
        }
    }

    /// The line of a list: one `?`, the entries separated by `;`,
    /// each written as [`canonical`](Self::canonical) writes it.
    /// `None` when no entry writes anything. Every source of a value
    /// stands in its line: past the bound of its origins a value has
    /// an entry for each source, with the count of its data points
    /// there. Until 0.78 the line ended in `;+N`, the number of the
    /// origins it did not name (the user's ruling of 2026-12-05, D3).
    pub fn canonical_list(entries: &[Provenance]) -> Option<String> {
        // Two entries that name one place and write alike are one in
        // the text: one datum has one entry before the writer sees
        // the list, so this drops nothing of a value's own origins.
        // Entries that name no place, digests alone, are each
        // written, alike or not: two data points of one content are
        // two entries (spec: Provenance of a Value, "Every entry
        // stands in the line"), as a provenance layer with structure
        // holds two records.
        let mut parts: Vec<String> = Vec::new();
        for e in entries {
            let Some(c) = e.written() else { continue };
            if !e.has_place() || !parts.contains(&c) {
                parts.push(c);
            }
        }
        if parts.is_empty() {
            return None;
        }
        // (one question mark, before the first entry, where the
        // entries name a place: it is the source's mark, and a list
        // of entries that name none, digests alone, has none)
        let placed = entries.iter().any(|e| e.has_place());
        Some(format!(
            "{}{}",
            if placed { "?" } else { "" },
            parts.join(";")
        ))
    }

    /// The provenance string, made for a reader (spec: Data
    /// Provenance; the term is the user's of 2026-12-09, "a
    /// ?-prefixed compact representation of the provenance fields").
    /// It is its parts, each after its mark (the user's ruling of
    /// 2026-12-23: "a string composed of
    /// {source}{dpid}{instant}{digests}, and each component is
    /// identified by a prefix - ?, #, @, *, **, ***"): `?` and the
    /// place, `@` and the instant, `#` and the identifier, `*` and
    /// the node digest, `**` and the ancestry digest, `***` and the
    /// subtree digest, in that order, a part the entry does not hold
    /// absent with its mark:
    /// `?lib:/books/2::title@2026-07-28T14:00:00Z#books/2**9bc0…`.
    ///
    /// The place is the source's name, a colon and the node's path
    /// under its source, then the property of a value's entry as a
    /// query writes it ("I like the ?model:/books syntax better as
    /// it is independent of the way the source was mounted"). A
    /// source mounted alone is named as one mounted under a name is,
    /// by the name the run gives it ([`crate::Run::apex_source`]);
    /// where the run gives none the path stands alone, `?/books/2`.
    /// An entry that names no place, a layer of digests alone, has
    /// no question mark: `@2026-07-28T14:00:00Z**9bc0…`.
    ///
    /// The instant is in Quarb's dashed-extended display form.
    /// `None` where the entry holds nothing to write.
    ///
    /// Through the working pins of 0.80 the place was the node's
    /// locator in the run's arbor, `/lib/books/2` under a name and
    /// `/books/2` alone, and the one digest an entry bore, the
    /// ancestry digest, stood after `##` and the word `sha256:`.
    /// Until 0.78 the line was `?src@ts#dpid` in kaiv's grammar. The
    /// kaiv export writes kaiv's own line, from the components.
    pub fn canonical(&self) -> Option<String> {
        let written = self.written()?;
        Some(if self.has_place() {
            format!("?{written}")
        } else {
            written
        })
    }

    /// Whether the entry names a place: a source or a path.
    pub fn has_place(&self) -> bool {
        self.source.is_some() || self.path.is_some()
    }

    /// The place as the string writes it: the source's name, a
    /// colon, and the path under the source, each with a name that
    /// holds one of the string's marks in quotes. `None` where the
    /// entry names neither.
    fn place(&self) -> Option<String> {
        match (&self.source, &self.path) {
            // (a node that a model elevates, until it answers its
            // value's origins: its derivation, written as it is)
            (Some(s), _) if is_derivation(s) => Some(s.clone()),
            (Some(s), path) => {
                let name = in_line(&crate::syntax::unparse::written_name(s));
                Some(match path.as_deref() {
                    None | Some("/") => format!("{name}:/"),
                    Some(path) => format!("{name}:{}", in_line(path)),
                })
            }
            (None, Some(path)) => Some(in_line(path)),
            (None, None) => None,
        }
    }

    /// [`canonical`](Self::canonical) without the question mark: an
    /// entry as it stands in a list after the first.
    fn written(&self) -> Option<String> {
        let place = self.place();
        let mut out = place.clone().unwrap_or_default();
        // An entry that stands for many is the place of the node
        // above the data points and their count after `×`, with `≤`
        // before a count that is an upper bound: `big:/×10000`,
        // `/big×≤20000` (the user's ruling of 2026-12-05, AS108). It
        // names no property, no instant, no identifier and no digest.
        // Where the place is not asked the count stands alone, `×12`
        // (his ruling of 2026-12-23 on L124).
        if let Some(count) = self.count {
            out.push('×');
            if self.at_most == Some(true) {
                out.push('≤');
            }
            out.push_str(&count.to_string());
            return Some(out);
        }
        // An entry of a value is the datum's address: the property
        // after the path, as a query writes it, `lib:/books/2::title`.
        if place.is_some()
            && let Some(field) = &self.field
        {
            out.push_str(&crate::syntax::unparse::projection(
                &crate::syntax::ast::Projection::Property(Some(field.clone())),
            ));
        }
        if let Some((secs, _, offset)) = self.instant {
            // kaiv's instant has no sub-second field: whole seconds,
            // whatever the rung recorded.
            out.push('@');
            out.push_str(&crate::temporal::format_instant(secs, 0, offset));
        }
        if let Some(dpid) = &self.dpid {
            out.push('#');
            out.push_str(&in_line(dpid));
        }
        // (a digest as it is written holds none of the string's
        // marks: hexadecimal characters. Node, ancestry, subtree,
        // each at most once: the bytes a Darbor line writes too.)
        for (mark, digest) in [
            ("*", &self.node_digest),
            ("**", &self.ancestry_digest),
            ("***", &self.subtree_digest),
        ] {
            if let Some(digest) = digest {
                out.push_str(mark);
                out.push_str(digest);
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

impl Provenance {
    /// A provenance string read back into its entries, one for each
    /// that the string holds, with the parts the string has and no
    /// other (spec: The Provenance Layer, `decode(provenance)`; the
    /// user's ruling of 2026-12-23: "Yes on decode(provenance)"):
    /// the inverse of [`canonical_list`](Self::canonical_list). The
    /// source and the path are parted at the colon after the name, a
    /// name out of the quotes the string put it in for a mark, the
    /// path as `:path` answers it, and an entry that stands for many
    /// has its count and whether it is an upper bound. `None` for a
    /// text that is no provenance string.
    ///
    /// The identifier is answered with each of its steps as a path
    /// writes a name, which is how the identifier of a row, of a
    /// message and of a line is made. An identifier that a source
    /// keeps as one opaque text with a mark in it, a graph database's
    /// `4:abc:12`, stands in quotes in the string and reads back in
    /// them: the string does not say whose the quotes were.
    pub fn read_list(text: &str) -> Option<Vec<Provenance>> {
        let text = text.strip_prefix('?').unwrap_or(text);
        if text.is_empty() {
            return None;
        }
        let mut entries = Vec::new();
        let mut rest = text;
        loop {
            let end = unquoted(rest, |c, _| c == ';').unwrap_or(rest.len());
            entries.push(Self::read_entry(&rest[..end])?);
            if end == rest.len() {
                break;
            }
            rest = &rest[end + 1..];
        }
        Some(entries)
    }

    /// One entry of a provenance string, without its question mark.
    fn read_entry(text: &str) -> Option<Provenance> {
        if text.is_empty() {
            return None;
        }
        let mut entry = Provenance::default();
        // the place: to the first mark that is not the colon between
        // the source's name and the path
        let place_end = unquoted(text, |c, next| match c {
            ':' => next == Some(':'),
            '@' | '#' | '*' | '×' => true,
            _ => false,
        })
        .unwrap_or(text.len());
        let (place, mut rest) = text.split_at(place_end);
        if !place.is_empty() {
            let path = match unquoted(place, |c, _| c == ':') {
                Some(at) => {
                    entry.source = Some(name_out_of_line(&place[..at])?);
                    &place[at + 1..]
                }
                None => place,
            };
            if !path.starts_with('/') {
                return None;
            }
            entry.path = Some(out_of_line(path)?);
        }
        // an entry that stands for many: its count, and nothing else
        if let Some(count) = rest.strip_prefix('×') {
            let (at_most, digits) = match count.strip_prefix('≤') {
                Some(digits) => (true, digits),
                None => (false, count),
            };
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            entry.count = Some(digits.parse().ok()?);
            entry.at_most = Some(at_most);
            // (with its place, or alone where digests alone were
            // asked: the count is always kept)
            return Some(entry);
        }
        if let Some(after) = rest.strip_prefix("::") {
            let end = unquoted(after, |c, _| matches!(c, '@' | '#' | '*')).unwrap_or(after.len());
            entry.field = Some(name_out_of_line(&after[..end])?);
            rest = &after[end..];
        }
        if let Some(after) = rest.strip_prefix('@') {
            let end = after.find(['#', '*']).unwrap_or(after.len());
            entry.instant = Some(crate::temporal::parse_iso(&after[..end])?);
            rest = &after[end..];
        }
        if let Some(after) = rest.strip_prefix('#') {
            let end = unquoted(after, |c, _| c == '*').unwrap_or(after.len());
            if end == 0 {
                return None;
            }
            entry.dpid = Some(out_of_line(&after[..end])?);
            rest = &after[end..];
        }
        // the digests, each after its stars, in their order
        let mut last = 0;
        while !rest.is_empty() {
            let stars = rest.bytes().take_while(|b| *b == b'*').count();
            let digest = rest.get(stars..stars + 64)?;
            if stars <= last
                || stars > 3
                || !digest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return None;
            }
            let slot = match stars {
                1 => &mut entry.node_digest,
                2 => &mut entry.ancestry_digest,
                _ => &mut entry.subtree_digest,
            };
            *slot = Some(digest.to_string());
            last = stars;
            rest = &rest[stars + 64..];
        }
        Some(entry)
    }
}

/// Where in `text` the first character outside double quotes stands
/// that `mark` says is one, asked with the character after it.
fn unquoted(text: &str, mark: impl Fn(char, Option<char>) -> bool) -> Option<usize> {
    let mut quoted = false;
    let mut escaped = false;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if quoted {
            match c {
                '\\' if !escaped => escaped = true,
                '"' if !escaped => quoted = false,
                _ => escaped = false,
            }
        } else if c == '"' {
            quoted = true;
        } else if mark(c, chars.peek().map(|(_, next)| *next)) {
            return Some(at);
        }
    }
    None
}

/// A name as the data has it, out of the quotes a provenance string
/// or a path writes it in: the text between the quotes with its
/// escapes read, and a bare name as it stands. `None` for a text
/// that is neither.
fn name_out_of_line(written: &str) -> Option<String> {
    let Some(inner) = written.strip_prefix('"') else {
        return (!written.is_empty() && !written.contains('"')).then(|| written.to_string());
    };
    let inner = inner.strip_suffix('"')?;
    let mut name = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => name.push(chars.next()?),
            '"' => return None,
            c => name.push(c),
        }
    }
    Some(name)
}

/// The inverse of [`in_line`]: a path or an identifier as the node
/// answers it, each step that stands in quotes written again by the
/// parser's rule alone, so a step that the string quoted for one of
/// its marks is bare again and one that a path quotes stays quoted.
fn out_of_line(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let end = unquoted(rest, |c, _| c == '/' || c == '!').unwrap_or(rest.len());
        let step = &rest[..end];
        match step.strip_prefix('"') {
            Some(after) => {
                // the closing quote, and what follows it (an ordinal)
                let mut escaped = false;
                let close = after.char_indices().find_map(|(at, c)| match c {
                    '\\' if !escaped => {
                        escaped = true;
                        None
                    }
                    '"' if !escaped => Some(at),
                    _ => {
                        escaped = false;
                        None
                    }
                })?;
                let name = name_out_of_line(&step[..close + 2])?;
                out.push_str(&crate::syntax::unparse::written_name(&name));
                out.push_str(&after[close + 1..]);
            }
            None => out.push_str(step),
        }
        if end == rest.len() {
            break;
        }
        out.push_str(&rest[end..end + 1]);
        rest = &rest[end + 1..];
    }
    Some(out)
}

/// The marks of a provenance string: `:` after the source's name
/// (and twice before a property), `@` before the instant, `#` before
/// the identifier, `*` before a digest (one, two or three), `;`
/// between two entries, `×` before a count.
const LINE_MARKS: [char; 6] = [':', '@', '#', '*', ';', '×'];

/// A locator or an identifier as the provenance string writes it (the
/// user's ruling of 2026-12-07, AS125): a name that holds one of the
/// line's own marks stands in quotes, as a path writes a name that a
/// bare step would not spell, so a mark outside quotes is the line's
/// own. `/@hosts/0/name` is `/"@hosts"/0/name` in the line, and the
/// line still reads as a query after its `?`.
///
/// The path a node answers and the locator it prints go by the
/// parser's rule alone, under which a bare step spells `@hosts`: the
/// line of a kaiv table's node then held two `@`, the name's and the
/// instant's, and a reader that parted the line at the first cut the
/// name.
///
/// `text` is steps parted by `/`, and by `!` where a path enters a
/// grafted document. A step already in quotes is kept, with what
/// follows its closing quote. A bare step keeps its ordinal outside
/// the quotes, `"@t"[2]`.
fn in_line(text: &str) -> String {
    if !text.contains(LINE_MARKS) {
        return text.to_string();
    }
    fn flush(step: &mut String, out: &mut String) {
        if !step.contains(LINE_MARKS) {
            out.push_str(step);
        } else {
            // (the ordinal among siblings of one name, `[k]`, is the
            // path's and no part of the name)
            let (name, ordinal) = match step.rfind('[') {
                Some(at)
                    if at > 0
                        && step.ends_with(']')
                        && step.len() > at + 2
                        && step[at + 1..step.len() - 1]
                            .bytes()
                            .all(|b| b.is_ascii_digit()) =>
                {
                    step.split_at(at)
                }
                _ => (step.as_str(), ""),
            };
            out.push_str(&crate::value::quarb_string(name));
            out.push_str(ordinal);
        }
        step.clear();
    }
    let mut out = String::with_capacity(text.len() + 8);
    let mut step = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '/' | '!' => {
                flush(&mut step, &mut out);
                out.push(c);
            }
            // a step in quotes: kept as it stands, to the quote that
            // closes it, and with it what follows up to the next step
            '"' if step.is_empty() => {
                out.push(c);
                let mut escaped = false;
                for q in chars.by_ref() {
                    out.push(q);
                    match q {
                        '\\' if !escaped => escaped = true,
                        '"' if !escaped => break,
                        _ => escaped = false,
                    }
                }
                for rest in chars.by_ref() {
                    if rest == '/' || rest == '!' {
                        out.push(rest);
                        break;
                    }
                    out.push(rest);
                }
            }
            _ => step.push(c),
        }
    }
    flush(&mut step, &mut out);
    out
}

/// A node's provenance as a list: several entries where the datum
/// was recorded from several sources (a kaiv leaf's `?a;b`), and how
/// many further sources the record elides (its `;+N`). The singular
/// [`ArborAdapter::provenance`] is the list's anchoring first entry.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProvenanceList {
    pub entries: Vec<Provenance>,
    pub elided: u32,
}

impl ProvenanceList {
    /// The one-entry list — empty when the entry is.
    pub fn single(p: Provenance) -> ProvenanceList {
        ProvenanceList {
            entries: if p.is_empty() { Vec::new() } else { vec![p] },
            elided: 0,
        }
    }

    /// The anchoring entry (the first), empty when there is none.
    pub fn first(&self) -> Provenance {
        self.entries.first().cloned().unwrap_or_default()
    }

    /// The node's one entry, its own (spec: Data Provenance). A
    /// record that declares several sources for one datum, a kaiv
    /// leaf written `?a;b`, declares them of one datum still: the
    /// entry is the first's, with the newest instant the record
    /// declares and the rung that answered it.
    pub fn own(&self) -> Provenance {
        let mut own = self.first();
        let newest = self
            .entries
            .iter()
            .filter(|p| p.instant.is_some())
            .max_by_key(|p| p.instant.map(|i| (i.0, i.1)));
        if let Some(newest) = newest {
            own.instant = newest.instant;
            own.instant_from = newest.instant_from;
        }
        // The claim lists the sources the record declares, in its
        // order, separated by `;` (spec: Data Provenance).
        let mut claims: Vec<&str> = Vec::new();
        for claim in self.entries.iter().filter_map(|p| p.claim.as_deref()) {
            if !claims.contains(&claim) {
                claims.push(claim);
            }
        }
        if claims.len() > 1 {
            own.claim = Some(claims.join(";"));
        }
        own
    }

    /// The latest instant any entry carries: a datum with several
    /// sources is as fresh as its newest.
    pub fn instant_max(&self) -> Option<(i64, u32, Option<i16>)> {
        self.entries
            .iter()
            .filter_map(|p| p.instant)
            .max_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)))
    }

    /// The canonical list text, `?a@ts#x;b#y;+N`.
    pub fn canonical(&self) -> Option<String> {
        Provenance::canonical_list(&self.entries)
    }

    /// Component-wise layering of every entry over `outer` (see
    /// [`Provenance::or`]); an empty list takes `outer` as its one
    /// entry.
    pub fn or(self, outer: Provenance) -> ProvenanceList {
        if self.entries.is_empty() {
            return ProvenanceList {
                entries: ProvenanceList::single(outer).entries,
                elided: self.elided,
            };
        }
        ProvenanceList {
            entries: self
                .entries
                .into_iter()
                .map(|p| p.or(outer.clone()))
                .collect(),
            elided: self.elided,
        }
    }
}

/// The direction of a crosslink walk, for the batching hint
/// [`ArborAdapter::prefetch_links`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkDir {
    /// `->`: the links a node carries.
    Out,
    /// `<-`: the links that reach a node.
    In,
}

/// What a step names of the crosslinks it follows, for an adapter
/// that reads its links when asked: a link step's one label
/// (`<-manager`), or the property a resolution reads
/// (`::order_id-->`, `<--(::order_id)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkBy<'a> {
    Label(&'a str),
    Property(&'a str),
}

/// A reference to a document outside the arbor, as an adapter read
/// it from its own reference syntax: which document, and where in
/// it. The engine treats both as opaque.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalRef {
    /// The document's identity (a URL, a path, a key — whatever
    /// the mounts are registered under).
    pub document: String,
    /// The location within that document, for the adapter that
    /// owns it to resolve; `None` for the document itself.
    pub within: Option<String>,
}

impl ExternalRef {
    /// Read a URI reference: everything before the first `#` is the
    /// document, a non-empty fragment after it the location. A
    /// convenience for adapters whose references are URIs (html,
    /// the text level, a JSON `$ref`); an adapter with another
    /// syntax builds the two parts its own way.
    pub fn uri(reference: &str) -> Self {
        match reference.split_once('#') {
            Some((document, fragment)) => ExternalRef {
                document: document.to_string(),
                within: (!fragment.is_empty()).then(|| fragment.to_string()),
            },
            None => ExternalRef {
                document: reference.to_string(),
                within: None,
            },
        }
    }

    /// The reference as one URI again.
    pub fn to_uri(&self) -> String {
        match &self.within {
            Some(w) => format!("{}#{w}", self.document),
            None => self.document.clone(),
        }
    }
}

/// What one navigation step asks of an adapter, lowered for
/// [`ArborAdapter::select`]: the axis, the name matcher, the
/// predicate conjuncts the engine can express as plain comparisons,
/// and — when the command after the step consumes them — a limit and
/// an order. An adapter answers from an index what it can and names
/// what it applied; the engine tests the rest.
#[derive(Debug, Clone)]
pub struct StepPlan<'a> {
    /// The axis: a child step or a descendant search.
    pub axis: PlanAxis,
    /// The name the step matches, when it is one literal name.
    pub name: Option<&'a str>,
    /// The leading predicates lowered to comparisons, in order.
    pub conjuncts: Vec<Conjunct<'a>>,
    /// The step's `<trait>` filters, each one literal trait name
    /// (a clause with alternatives or a negation is not lowered).
    pub traits: Vec<&'a str>,
    /// How many results the command after the step keeps, when it
    /// keeps a prefix (`[..n]`, `@| first(n)`).
    pub limit: Option<usize>,
    /// Where an estimator may stop counting: past this many nodes
    /// or bytes the answer already exceeds the run's budget, so a
    /// listing, a header walk or an arena count stops there and
    /// reports `(counted, u64::MAX)`. Unbounded when no budget.
    pub cap: Cap,
    /// The property the command after the step orders by, and whether
    /// ascending.
    pub order: Option<(&'a str, bool)>,
}

/// Where counting may stop: the most nodes and bytes a budget
/// allows, so an estimator short-circuits at the first entry past
/// either ([`StepPlan::cap`], [`Catalog`] producers).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cap {
    pub nodes: Option<u64>,
    pub bytes: Option<u64>,
}

impl Cap {
    /// No cap: count everything (within the walk's own budget).
    pub const NONE: Cap = Cap {
        nodes: None,
        bytes: None,
    };

    /// Whether `nodes` counted or `bytes` summed so far already
    /// pass the cap: the walk may stop.
    pub fn past(&self, nodes: u64, bytes: u64) -> bool {
        self.nodes.is_some_and(|max| nodes > max) || self.bytes.is_some_and(|max| bytes > max)
    }
}

/// The axis of a [`StepPlan`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanAxis {
    /// `/name`: the children.
    Child,
    /// `//name`: the descendants, each with its depth.
    Descendant,
}

/// One lowered predicate of a [`StepPlan`].
#[derive(Debug, Clone)]
pub enum Conjunct<'a> {
    /// `[::prop = value]` under the engine's standard equality, with
    /// a text value: what an index or a keyed read answers.
    Equals(&'a str, &'a Value),
    /// `[::prop OP literal]`: a comparison on one property, lowered
    /// for pricing (a listing's sizes, a store's statistics). An
    /// adapter never applies it in [`ArborAdapter::select`]; the
    /// engine runs it. `Cmp::Eq` here is an equality on a
    /// non-text literal.
    Compare(&'a str, Cmp, &'a Value),
}

/// A comparison a [`Conjunct::Compare`] lowers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    /// `*=`: the property's text contains the literal.
    Contains,
}

impl Cmp {
    /// The operator as written.
    pub fn text(self) -> &'static str {
        match self {
            Cmp::Eq => "=",
            Cmp::Ne => "!=",
            Cmp::Lt => "<",
            Cmp::Le => "<=",
            Cmp::Gt => ">",
            Cmp::Ge => ">=",
            Cmp::Contains => "*=",
        }
    }

    /// Whether `value` stands to `literal` as the operator says,
    /// under the engine's value ordering.
    pub fn holds(self, value: &Value, literal: &Value) -> bool {
        use std::cmp::Ordering::*;
        match self {
            Cmp::Contains => match (value, literal) {
                (Value::Str(a), Value::Str(b)) => a.contains(b.as_str()),
                _ => false,
            },
            _ => {
                // the comparison the predicate makes, so a listing
                // prices what the engine would answer: a bare literal
                // beside a size reads in the size's written unit
                use crate::syntax::ast::CmpOp;
                let op = match self {
                    Cmp::Eq => CmpOp::Eq,
                    Cmp::Ne => CmpOp::Ne,
                    Cmp::Lt => CmpOp::Lt,
                    Cmp::Le => CmpOp::Le,
                    Cmp::Gt => CmpOp::Gt,
                    Cmp::Ge => CmpOp::Ge,
                    Cmp::Contains => unreachable!(),
                };
                let _ = (Equal, Less, Greater);
                crate::stdlib::compare::compare(
                    value,
                    op,
                    literal,
                    &crate::value::quantity::scale_expr,
                )
            }
        }
    }
}

/// What an adapter answers to a [`StepPlan`]: the nodes (each with
/// its depth from the step's base; children are depth 1) in
/// document order, and which conjuncts the adapter already applied
/// (the engine runs the rest).
#[derive(Debug, Clone, Default)]
pub struct Selection {
    pub nodes: Vec<(NodeId, usize)>,
    pub applied: Vec<bool>,
}

/// What reaching one step's nodes would cost, as an adapter can
/// say before running it ([`ArborAdapter::estimate`]): intervals, a
/// request count, a latency class and how sure the adapter is. A
/// host composes these along a query ([`crate::graph::plan::Plan`]) and
/// refuses before running when a budget is exceeded.
#[derive(Debug, Clone, PartialEq)]
pub struct Estimate {
    /// The nodes the step yields, from the least to the most.
    pub nodes: (u64, u64),
    /// The bytes read to yield them, when the adapter can say (a
    /// warehouse's dry run, a file's size).
    pub bytes: Option<(u64, u64)>,
    /// Round trips to a remote, when any.
    pub requests: Option<u32>,
    pub latency: Latency,
    pub confidence: Confidence,
}

/// Where a step's cost is paid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Latency {
    /// The nodes are in memory.
    Memory,
    /// A local file or store.
    Local,
    /// A network round trip.
    Remote,
}

/// How much an [`Estimate`] is worth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    /// A guess from statistics or defaults.
    Guess,
    /// An upper bound (a clustered table's dry run, a partition's
    /// size): the actual may come in lower.
    Bound,
    /// Exact: the catalog or the store knows.
    Exact,
}

/// Why a text did not graft on demand ([`ArborAdapter::graft_text`]).
#[derive(Debug, Clone, PartialEq)]
pub enum GraftRefusal {
    /// The text is not written in the notation asked of it (spec:
    /// Grafting): the command answers null, as a null topic does,
    /// and the run tells NOT_IN_NOTATION. The notation as the
    /// operand names it, or as the leaf declares it where none was
    /// named, and the text.
    NotWritten { notation: String, text: String },
    /// Anything else, in the words of the query's refusal: an operand
    /// that names no notation, a reading that reads no lone text, a
    /// text that declares nothing where nothing was named.
    Refused(String),
}

impl From<String> for GraftRefusal {
    fn from(why: String) -> Self {
        GraftRefusal::Refused(why)
    }
}

/// The surface a source declares for a container
/// ([`ArborAdapter::surface`]): what its members have, all of it. Each
/// side is declared or open on its own: a CSV declares its columns
/// and not what a model will link.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Surface {
    /// The members, as a message names them from the source's root:
    /// a table by its path (`/employees`), a CSV's rows by theirs
    /// (`/row`).
    pub container: String,
    /// The names of the properties a member has (a table's columns),
    /// where the list is whole; `None` where it is open.
    pub properties: Option<Vec<String>>,
    /// The labels of the edges that leave or reach a member (the
    /// table's declared keys and those that point at it), where the
    /// list is whole; `None` where it is open.
    pub labels: Option<Vec<String>>,
    /// Of those labels, the ones an edge that leaves a member bears
    /// (`->label`: a table's own keys), where the source says which
    /// way each goes. A message lists a label by its arrows.
    pub leaving: Vec<String>,
    /// Of those labels, the ones an edge that reaches a member bears
    /// (`<-label`: the keys that point at the table). A label may be
    /// in both, a key of a table that points at the table itself.
    pub reaching: Vec<String>,
}

impl Surface {
    /// The surface as a composite hands it on: the container named
    /// from the composite's root, the source's own root standing at
    /// `at` there (`/db` before `/employees`).
    pub fn under(mut self, at: &str) -> Surface {
        let at = at.trim_end_matches('/');
        if !at.is_empty() {
            self.container = if self.container == "/" {
                at.to_string()
            } else {
                format!("{at}{}", self.container)
            };
        }
        self
    }
}

/// The children a source declares for a node, every one of them
/// ([`ArborAdapter::declared_children`]): a database's tables, a
/// workbook's sheets.
#[derive(Debug, Clone, PartialEq)]
pub struct DeclaredChildren {
    /// What one of them is, as a message says it: `table`, `sheet`.
    pub one: &'static str,
    /// The same word for several: `tables`, `sheets`.
    pub many: &'static str,
    /// Their names, in the source's order.
    pub names: Vec<String>,
}

/// What a source knows about itself before it is read: how many
/// entries it holds (files under a directory, members of an
/// archive, rows of a table, documents on a shelf) and how many
/// bytes they come to — from a listing, a central directory, a
/// `stat`, a store's catalog, never from the contents. A latent
/// mount answers the plan from it; an [`Unopened`] source is only
/// it; an opened arena answers from its nodes instead.
#[derive(Debug, Clone, PartialEq)]
pub struct Catalog {
    /// The entries, from the least to the most. A listing that
    /// stopped early reports `(counted, u64::MAX)`: unbounded.
    pub entries: (u64, u64),
    /// Their bytes, when the listing says.
    pub bytes: Option<(u64, u64)>,
    pub latency: Latency,
    pub confidence: Confidence,
    /// Which of the asked conjuncts the listing applied before
    /// counting (empty: none; a catalog that applies filters sets
    /// one flag per conjunct asked).
    pub applied: Vec<bool>,
    /// Whether the asked trait filters were all applied.
    pub traits_applied: bool,
}

impl Catalog {
    /// A catalog that applied nothing.
    pub fn plain(
        entries: (u64, u64),
        bytes: Option<(u64, u64)>,
        latency: Latency,
        confidence: Confidence,
    ) -> Catalog {
        Catalog {
            entries,
            bytes,
            latency,
            confidence,
            applied: Vec::new(),
            traits_applied: false,
        }
    }
}

/// What a catalog is asked for: the literal path under the source,
/// where counting may stop, and the step's filters a listing may
/// apply before counting (it says which in [`Catalog::applied`]).
pub struct Ask<'a> {
    pub scope: &'a [&'a str],
    pub cap: Cap,
    pub conjuncts: &'a [Conjunct<'a>],
    pub traits: &'a [&'a str],
}

impl<'a> Ask<'a> {
    /// A bare ask: the path and the cap, no filters.
    pub fn at(scope: &'a [&'a str], cap: Cap) -> Ask<'a> {
        Ask {
            scope,
            cap,
            conjuncts: &[],
            traits: &[],
        }
    }
}

/// A source known only by its catalog: a root with nothing under
/// it, answering the plan's estimate for a step from the root out
/// of the catalog. A front end plans and budgets a query against
/// it before paying to open the source — a directory of a hundred
/// thousand files, a tarball of books — and opens only within
/// budget.
pub struct Unopened(pub CatalogLookup);

/// A catalog by literal path from a source's root: `&[]` is the
/// whole source, `&["shelf", "karenina.txt"]` one entry under it (a
/// directory's own listing, one member's header), `None` where the
/// path names nothing the catalog can see. The cap says where
/// counting may stop.
pub type CatalogLookup = Box<dyn Fn(&Ask<'_>) -> Option<Catalog>>;

impl Unopened {
    /// A source with one catalog, for its root alone.
    pub fn fixed(c: Catalog) -> Unopened {
        Unopened(Box::new(move |ask| ask.scope.is_empty().then(|| c.clone())))
    }
}

/// The bare root (spec: the expression head): the source a
/// calculator query runs against — one node, no name, no children,
/// no properties. `qua '= expr'` without an input and `qc` run on
/// it, so the two agree by construction.
pub struct Bare;

impl ArborAdapter for Bare {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, _: NodeId) -> Vec<NodeId> {
        Vec::new()
    }
    fn name(&self, _: NodeId) -> Option<String> {
        None
    }
}

impl ArborAdapter for Unopened {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, _: NodeId) -> Vec<NodeId> {
        Vec::new()
    }
    fn name(&self, _: NodeId) -> Option<String> {
        None
    }
    fn estimate(&self, scope: &[&str], plan: &StepPlan<'_>) -> Option<Estimate> {
        Estimate::at_catalog(&*self.0, scope, plan)
    }
}

impl Estimate {
    /// The estimate a catalog gives a step from the source's root.
    /// The entries are files or members, the step yields nodes,
    /// and the two meet only as bounds: a child step reaches at most
    /// the entries (`/*`, or a named one, a subset), an unfiltered
    /// descendant step reaches at least every entry (`//*`: each is
    /// a node, with what the reading finds under it), anything else
    /// is open. The bytes are the source's: what opening it reads.
    pub fn from_catalog(c: &Catalog, plan: &StepPlan<'_>) -> Estimate {
        // Filters the listing applied make the count a bound on the
        // matches: nothing under an entry answers a listing's
        // property, so a filtered descendant step is bounded too.
        let filtered = !plan.conjuncts.is_empty() || !plan.traits.is_empty();
        let applied = filtered
            && c.applied.len() == plan.conjuncts.len()
            && c.applied.iter().all(|&b| b)
            && (plan.traits.is_empty() || c.traits_applied);
        let rows = match (plan.axis, plan.name, filtered) {
            (PlanAxis::Child, _, _) => (0, c.entries.1),
            (PlanAxis::Descendant, None, false) => (c.entries.0, u64::MAX),
            (PlanAxis::Descendant, None, true) if applied => (0, c.entries.1),
            _ => (0, u64::MAX),
        };
        Estimate {
            nodes: rows,
            bytes: c.bytes,
            requests: Some(0),
            latency: c.latency,
            confidence: c.confidence.min(Confidence::Bound),
        }
    }

    /// The estimate a catalogued source gives a step at a literal
    /// `scope`, narrowing to the path the plan records: a bare step
    /// by name is one entry when the catalog finds it (and costs
    /// nothing; the step that reads under it is priced by that
    /// entry's own catalog) and may read the whole when it does not
    /// (a node inside a document); a reading step at a path the
    /// catalog resolves is priced by it, and one the catalog cannot
    /// place is a bounded unknown under the source. `None` when the
    /// source itself has no catalog.
    pub fn at_catalog(
        lookup: &dyn Fn(&Ask<'_>) -> Option<Catalog>,
        scope: &[&str],
        plan: &StepPlan<'_>,
    ) -> Option<Estimate> {
        let whole = |scope: &[&str]| lookup(&Ask::at(scope, plan.cap));
        let bare =
            plan.conjuncts.is_empty() && plan.traits.is_empty() && plan.axis == PlanAxis::Child;
        if bare && let Some(name) = plan.name {
            let mut sub: Vec<&str> = scope.to_vec();
            sub.push(name);
            return Some(match whole(&sub) {
                Some(c) => Estimate {
                    nodes: (1, 1),
                    bytes: None,
                    requests: Some(0),
                    latency: c.latency,
                    confidence: Confidence::Exact,
                },
                // Not an entry the catalog sees (a node inside a
                // document): reaching it from the root may read the
                // whole; deeper, the whole was charged already.
                None => {
                    let whole = whole(&[])?;
                    if scope.is_empty() {
                        Estimate::from_catalog(&whole, plan)
                    } else {
                        Estimate::beneath_catalog(&whole)
                    }
                }
            });
        }
        // A reading step asks with its filters: a listing that can
        // apply them counts the matches alone.
        let ask = Ask {
            scope,
            cap: plan.cap,
            conjuncts: &plan.conjuncts,
            traits: &plan.traits,
        };
        Some(match lookup(&ask) {
            Some(c) => Estimate::from_catalog(&c, plan),
            None => Estimate::beneath_catalog(&whole(&[])?),
        })
    }

    /// The estimate a catalog gives a step deeper than the root:
    /// nothing is known of the nodes, and the bytes were counted at
    /// the root (`None` here, so the branch keeps them).
    pub fn beneath_catalog(c: &Catalog) -> Estimate {
        Estimate {
            nodes: (0, u64::MAX),
            bytes: None,
            requests: Some(0),
            latency: c.latency,
            confidence: Confidence::Bound,
        }
    }

    /// `self` followed by `next` along one branch: the nodes are
    /// the next step's, the bytes and requests add, the latency is
    /// the slower, the confidence the weaker.
    pub fn then(&self, next: &Estimate) -> Estimate {
        Estimate {
            nodes: next.nodes,
            bytes: match (self.bytes, next.bytes) {
                (Some(a), Some(b)) => Some((a.0.saturating_add(b.0), a.1.saturating_add(b.1))),
                (a, None) => a,
                (None, b) => b,
            },
            requests: match (self.requests, next.requests) {
                (Some(a), Some(b)) => Some(a + b),
                (a, None) => a,
                (None, b) => b,
            },
            latency: self.latency.max(next.latency),
            confidence: self.confidence.min(next.confidence),
        }
    }

    /// `self` beside `other` (two branches of one query): nodes,
    /// bytes and requests add.
    pub fn beside(&self, other: &Estimate) -> Estimate {
        Estimate {
            nodes: (
                self.nodes.0.saturating_add(other.nodes.0),
                self.nodes.1.saturating_add(other.nodes.1),
            ),
            ..self.then(other)
        }
    }
}

/// Nodes an arena walk may touch while estimating before it stops
/// counting: past this many the count is a lower bound.
pub const ARENA_ESTIMATE_BUDGET: u64 = 2_000_000;

/// The class a file's extension says, the extension in lower case:
/// `code`, `text`, `document`, `image`, `audio`, `video`, `archive`,
/// `data`. One table for a file of a directory and a member of an
/// archive, which read alike (ruled 2026-12-21, lang's L25).
pub fn file_class(ext: &str) -> Option<&'static str> {
    let class = match ext {
        "rs" | "py" | "c" | "cpp" | "cc" | "h" | "hpp" | "js" | "mjs" | "cjs" | "jsx" | "ts"
        | "go" | "java" | "rb" | "php" | "sh" | "swift" | "kt" | "lua" | "pl" | "scala" | "clj"
        | "ex" | "hs" => "code",
        "txt" | "md" | "rst" | "adoc" | "org" | "tex" => "text",
        "pdf" | "doc" | "docx" | "odt" | "rtf" | "ps" | "epub" => "document",
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "bmp" | "tiff" | "ico" => "image",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => "audio",
        "mp4" | "mkv" | "webm" | "mov" | "avi" => "video",
        "zip" | "tar" | "gz" | "bz2" | "xz" | "7z" | "rar" | "zst" | "tgz" | "tbz2" | "txz"
        | "tzst" => "archive",
        "json" | "yaml" | "yml" | "toml" | "xml" | "csv" | "ini" => "data",
        _ => return None,
    };
    Some(class)
}

/// The language trait for source files the code level lowers —
/// named exactly as the code level's `:::lang` answers, so
/// `//*<javascript>` covers the whole extension family where
/// `*.js` names one spelling. Grows with the grammar set.
pub fn source_language(ext: &str) -> Option<&'static str> {
    match ext {
        "rs" => Some("rust"),
        "py" => Some("python"),
        "js" | "mjs" | "cjs" | "jsx" => Some("javascript"),
        "c" | "h" => Some("c"),
        _ => None,
    }
}

/// The traits a file's name gives it, after its kind: the class of
/// its extension and the language, and for a file the extension
/// itself, with the inner `tar` of a compound suffix (`.tar.gz`,
/// `.tar.xz` and kin). `name` is the file's name or a path that
/// ends in it. The file system's adapter and the archive's both
/// write a node's traits with it, so a member of an archive bears
/// what the file bears.
pub fn file_name_traits(name: &std::path::Path, is_file: bool, out: &mut Vec<String>) {
    let Some(ext) = name.extension().and_then(|e| e.to_str()) else {
        return;
    };
    let ext = ext.to_ascii_lowercase();
    if let Some(class) = file_class(&ext) {
        out.push(class.into());
    }
    if let Some(lang) = source_language(&ext) {
        out.push(lang.into());
    }
    if is_file {
        // The compound archive suffix: `.tar.gz`, `.tar.xz`
        // and kin carry the inner `tar` too.
        let inner = name
            .file_stem()
            .map(std::path::Path::new)
            .and_then(|s| s.extension())
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        let tar = inner.as_deref() == Some("tar") && ext != "tar";
        out.push(ext);
        if tar {
            out.push("tar".into());
        }
    }
}

/// An estimate for an adapter whose arbor is in memory (a parsed
/// document, a walked directory, an archive's member table, a
/// shelf of documents): the plan's base found by the literal
/// `scope` from the root (one hit per name, else unknown), then the
/// step's nodes counted — the children answering to the name, or
/// the descendants — with `bytes_of` summing what the adapter knows
/// per node. Exact; a bound under a conjunct or past the walk's
/// budget. Not the trait's default: for a lazy or remote adapter a
/// walk is a read.
pub fn arena_estimate<A: ArborAdapter + ?Sized>(
    adapter: &A,
    scope: &[&str],
    plan: &StepPlan<'_>,
    latency: Latency,
    bytes_of: Option<&dyn Fn(NodeId) -> Option<u64>>,
) -> Option<Estimate> {
    let mut at = adapter.root();
    for name in scope {
        let mut hits = adapter.children_named(at, name).into_iter();
        at = hits.next()?;
        if hits.next().is_some() {
            return None;
        }
    }
    let matches = |c: NodeId| plan.name.is_none_or(|n| adapter.answers_to(c, n));
    let mut n: u64 = 0;
    let mut bytes: u64 = 0;
    let mut cut = false;
    // Counts one node; `true` once the cap is passed: stop.
    let mut count = |c: NodeId| {
        if matches(c) {
            n += 1;
            if let Some(f) = bytes_of {
                bytes += f(c).unwrap_or(0);
            }
        }
        plan.cap.past(n, bytes)
    };
    match plan.axis {
        PlanAxis::Child => {
            for c in adapter.children(at) {
                if count(c) {
                    cut = true;
                    break;
                }
            }
        }
        PlanAxis::Descendant => {
            let mut visited: u64 = 0;
            let mut stack = adapter.children(at);
            while let Some(c) = stack.pop() {
                visited += 1;
                if visited > ARENA_ESTIMATE_BUDGET || count(c) {
                    cut = true;
                    break;
                }
                stack.extend(adapter.children(c));
            }
        }
    }
    let filtered = !plan.conjuncts.is_empty();
    Some(Estimate {
        nodes: if cut {
            (n, u64::MAX)
        } else if filtered {
            (0, n)
        } else {
            (n, n)
        },
        bytes: bytes_of.map(|_| if cut { (bytes, u64::MAX) } else { (0, bytes) }),
        requests: Some(0),
        latency,
        confidence: if cut || filtered {
            Confidence::Bound
        } else {
            Confidence::Exact
        },
    })
}

/// The metadata key under which a source's root answers the names
/// its kinds bore in an earlier release: a record, each field an old
/// name and its value the sentence to say of it, whole ("no node of a
/// text reading is named 'dialogue': the drama speech is 'speech'
/// since 0.75"). A field whose name stands in angle brackets,
/// `<dangling>`, is a trait no node of the source wears any more.
/// The engine reads it after a run and tells
/// of a step that asks for such a name (KIND_RENAMED). Metadata, and
/// no method of its own, because every wrapper hands a node's
/// metadata on, and a plan or a name hook is not handed down by all
/// of them (a `//name` from the root is walked by the engine without
/// asking the source by name at all). To leave in 0.77 with the one
/// reading that answers it.
pub const KINDS_RENAMED: &str = "kinds-renamed";

/// What a source of lists answers under [`KINDS_RENAMED`]: the trait
/// its list nodes carried until 0.79, `array` (the user's ruling of
/// 2026-12-09, AS224, by lang's relay: "we should use list
/// consistently"). A query that still filters by `<array>` matches
/// nothing there, and the engine's note names `<list>`. Answered by
/// each reader that has list nodes, since a source of another kind
/// may bear a kind of that name rightly (an array literal of a code
/// arbor).
pub fn list_trait_renamed() -> crate::Value {
    crate::Value::record(vec![list_trait_was()])
}

/// The field of [`list_trait_renamed`].
fn list_trait_was() -> (String, crate::Value) {
    (
        "<array>".to_string(),
        crate::Value::Str(
            "no node of this source carries the trait 'array': a list node carries 'list' \
             since 0.79 ('<list>', and ':kind' answers \"list\")"
                .to_string(),
        ),
    )
}

/// The field for the trait that the container which holds its
/// members under names carried until 0.80, `object`, `map` or
/// `dictionary` by its reader. It carries no trait now and is the
/// plain node (the user's ruling of 2026-12-22, AT9), so a query that
/// still filters by the word matches nothing there, and the engine's
/// note says how such a node is selected.
fn keyed_trait_was(was: &str) -> (String, crate::Value) {
    (
        format!("<{was}>"),
        crate::Value::Str(format!(
            "no node of this source carries the trait '{was}': a container that holds its \
             members under names carries no trait since 0.80 ('<!*>' selects it, and ':kind' \
             answers \"node\")"
        )),
    )
}

/// What a source answers under [`KINDS_RENAMED`] for the trait its
/// keyed container carried until 0.80 ([`keyed_trait_was`]): a
/// reader whose list nodes said `list` already.
pub fn keyed_trait_renamed(was: &str) -> crate::Value {
    crate::Value::record(vec![keyed_trait_was(was)])
}

/// What a source of the JSON data model answers under
/// [`KINDS_RENAMED`]: both words its containers have left, `array`
/// for a list ([`list_trait_renamed`]) and the keyed container's,
/// `object` in JSON, YAML and TOML and `map` in CBOR.
pub fn container_traits_renamed(keyed: &str) -> crate::Value {
    crate::Value::record(vec![list_trait_was(), keyed_trait_was(keyed)])
}

/// The metadata key under which a table node of a text reading
/// answers its grid as its producer laid it out, for `| #` (spec:
/// The Table, the constructor on a node; the Readings, "Tables
/// Denormalize into Lists"): a record of `header`, the header row's
/// texts by column or null; `index`, whether every body row opens
/// with a header cell; and `rows`, each a list of the cells' texts
/// by column, a spanning cell repeated across its span and an empty
/// cell the empty text. The lowered tree keeps no node for an empty
/// cell and names a spanning cell once, so the grid cannot be read
/// off it. Metadata, and no method of its own, for the reason
/// [`KINDS_RENAMED`] is: every wrapper hands a node's metadata on.
/// The key opens with a character no query can write after `:::`,
/// so it is the layers' alone and no part of what a query reads.
pub const TABLE_GRID: &str = "\u{0}table-grid";

/// The key under which a text reading's table answers where its
/// cells' nodes stand in the grid of [`TABLE_GRID`], for a writer,
/// which reads a cell's links and its code from the cell's node: a
/// record of `of`, by row and column of the grid's `rows` the number
/// of a cell in `paths`, from zero, or null where no node stands (an
/// empty cell, a row's label); and `paths`, for each such cell its
/// way down from the table's node, the place among the children at
/// every step, from zero. A way and no node id, since a value passes
/// every wrapper as it is and a node id does not: under a mount the
/// id of a node is the mount's to give, and its children every
/// wrapper hands on in their order. A key of its own, so that `| #`,
/// which reads the grid alone, builds none of it.
pub const TABLE_CELLS: &str = "\u{0}table-cells";

/// The metadata key under which a node says that its name is its
/// store's own handle on it and no datum (spec: Digests, "The chain
/// and the nesting": "a child whose name is no datum where its
/// siblings' names are"): a node of a label that a `?key=` mount
/// names by a key property, where the node has none of the key's
/// properties and is named by the store's id; a message of a topic
/// that has no key and is named by its place. Any answer says so. The
/// engine asks it of the children of a node whose reader answered
/// [`ChildrenStand::Members`] or [`ChildrenStand::Elements`] for it,
/// and of no node that stands by its traits alone. Such a child's
/// line in the node's subtree digest bears no name: among members it
/// stands before the named ones, by its digest, and among elements it
/// keeps its place. Metadata, and no method of its own, for the
/// reason [`KINDS_RENAMED`] is: every wrapper hands a node's metadata
/// on. The key opens with a character no query can write after
/// `:::`, so it is the layers' alone.
pub const NAME_IS_HANDLE: &str = "\u{0}name-is-handle";

/// The metadata key by which a reader says of a node that its
/// content is there and could not be read: a file without a read
/// permission, a member of an archive that is encrypted or packed in
/// a way the reader does not unpack. Any answer says so. The node's
/// value is null, as READING tells where it is asked, and the node
/// has no digest (spec: Digests; the user's ruling of 2026-12-23 on
/// L115, "(a)": "a node whose content is there and could not be read
/// has no node digest. Every digest taken over it answers null, the
/// subtree digest of its directory among them"). A digest is asked
/// as evidence that a source was not changed, and one taken over a
/// record that leaves a file's content out would read as whole. A
/// symbolic link that leads to nothing has no content, and its
/// reader answers nothing here: it keeps the digest of its empty
/// record. Metadata, and no method of its own, for the reason
/// [`NAME_IS_HANDLE`] is, and spelt as that key is.
pub const CONTENT_UNREAD: &str = "\u{0}content-unread";

/// The metadata key under which a node answers the names of the
/// properties its kind had in an earlier release and has no more: a
/// record, each field an old name and its value the sentence to say
/// of it ("a page's 'pagerank' is an annotation since 0.80:
/// ':::pagerank'"). The engine asks it where a read of such a name
/// is about to be told as a name that is not there
/// (UNKNOWN_PROPERTY), and the sentence closes that line, so a query
/// of the release before is told where its read went. A source that
/// moved nothing answers nothing and pays one metadata read where a
/// warning is told. Metadata, and no method of its own, for the
/// reason [`KINDS_RENAMED`] is, and spelt as [`NAME_IS_HANDLE`] is.
pub const PROPERTIES_MOVED: &str = "\u{0}properties-moved";

/// [`ArborAdapter::select`]'s default, through the individual hooks:
/// a child step by `children_named`; a descendant search by
/// `descendants_where` when the plan leads with an equality the
/// adapter indexes, else `descendants_named`. A wrapper that
/// translates node ids forwards `select` to its inner adapter and
/// falls back to this over its own hooks.
pub fn select_by_hooks<A: ArborAdapter + ?Sized>(
    adapter: &A,
    from: NodeId,
    plan: &StepPlan<'_>,
) -> Option<Selection> {
    let name = plan.name?;
    match plan.axis {
        PlanAxis::Child => Some(Selection {
            nodes: adapter
                .children_named(from, name)
                .into_iter()
                .map(|n| (n, 1))
                .collect(),
            applied: vec![false; plan.conjuncts.len()],
        }),
        PlanAxis::Descendant => {
            if let Some(Conjunct::Equals(prop, value)) = plan.conjuncts.first()
                && let Some(nodes) = adapter.descendants_where(from, name, prop, value)
            {
                let mut applied = vec![false; plan.conjuncts.len()];
                applied[0] = true;
                return Some(Selection { nodes, applied });
            }
            let nodes = adapter.descendants_named(from, name)?;
            Some(Selection {
                nodes,
                applied: vec![false; plan.conjuncts.len()],
            })
        }
    }
}

/// The probe behind [`ArborAdapter::has_node`]'s default: run a
/// closure that may panic on a foreign node id, answering `false`
/// when it does, without the panic reaching stderr. The process's
/// hook is wrapped once (the first probe installs the wrapper,
/// which defers to whatever hook was there) and a thread-local
/// flag silences it only on the probing thread.
mod probe {
    use std::cell::Cell;
    use std::sync::Once;

    thread_local! {
        static SILENT: Cell<bool> = const { Cell::new(false) };
    }
    static INSTALL: Once = Once::new();

    pub(super) fn silently<R: Default>(f: impl FnOnce() -> R) -> R {
        INSTALL.call_once(|| {
            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                if !SILENT.with(|s| s.get()) {
                    previous(info);
                }
            }));
        });
        SILENT.with(|s| s.set(true));
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_default();
        SILENT.with(|s| s.set(false));
        out
    }
}

/// The kind word of a value held by a node (spec: Traits): the one
/// structural word an adapter leads its traits with when the node
/// is a field holding that value — what JSON's adapter mints for
/// its scalars and containers, so every store's fields answer
/// `:kind` alike.
pub fn value_kind(v: &crate::Value) -> &'static str {
    use crate::Value;
    match v {
        Value::Record(_) => "map",
        Value::List(_) => "list",
        Value::Str(_) => "string",
        Value::Bytes(_) => "bytes",
        Value::Int(_) | Value::Float(_) => "number",
        Value::Bool(_) => "boolean",
        Value::Null => "null",
        Value::Instant { .. } => "instant",
        Value::Quantity { base, .. } if base == "s" => "duration",
        Value::Period { .. } => "period",
        Value::Quantity { .. } => "quantity",
        Value::Table(_) => "table",
        Value::Foreign(_) => "opaque",
        Value::Node(_) => "node",
        Value::Projection { .. } => "projector",
        Value::Quarq(_) => "quarq",
    }
}

/// How a node's children stand in its source's own model (spec:
/// Digests, "The chain and the nesting"): two facts that are the
/// reader's to say of its source. Whether the source ORDERS the
/// children, their order a part of the format's own model (a list, a
/// document's content, a grid's rows), or holds them as a set under
/// names (an object's members, a catalog's tables, a directory's
/// entries). And whether the source NAMES them, or the reader does,
/// by their ordinals or by a word of its own. A subtree digest is
/// taken by it ([`ArborAdapter::children_stand`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildrenStand {
    /// Ordered and named: in the source's order, each under its
    /// name. A document's elements, a sheet's rows. A child whose
    /// name is no datum says so ([`NAME_IS_HANDLE`]) and keeps its
    /// place, its line bearing no name.
    Elements,
    /// Ordered and not named: in the source's order, with no name. A
    /// list's items, the rows of a delimited file.
    Items,
    /// Not ordered, and named: in the order RFC 8785 gives the names,
    /// each under its name, and children of one name in the ascending
    /// order of their subtree digests. An object's members, a
    /// database's tables, the rows of a table under their keys, a
    /// directory's entries. A child whose name is no datum where its
    /// siblings' names are says so ([`NAME_IS_HANDLE`]).
    Members,
    /// Not ordered and not named: in the ascending order of their
    /// subtree digests, with no name. The rows of a table that has no
    /// key.
    Unordered,
    /// The node holds sources under the names a reader gave them, the
    /// root of an arbor of named mounts: its children stand as
    /// [`Unordered`](Self::Unordered) ones do, and the node is no link
    /// of their ancestry chains, the root of a source being a root
    /// under a named mount as under an apex mount.
    Sources,
}

impl ChildrenStand {
    /// What a node's traits say of its children where its reader
    /// says nothing ([`ArborAdapter::children_stand`] answers `None`):
    /// the items of a node that carries `list` are ordered and not
    /// named, as the serializers tell an array; the members of a node
    /// that carries no trait are named and not ordered (the user's
    /// ruling of 2026-12-22, AT9: the container that holds its
    /// members under names is the plain node); the children of every
    /// other node are ordered and named. A layer that lends a node
    /// another document's children reads that document's root by it.
    pub fn of_traits(traits: &[String]) -> ChildrenStand {
        if traits.iter().any(|t| t == "list") {
            ChildrenStand::Items
        } else if traits.is_empty() {
            ChildrenStand::Members
        } else {
            ChildrenStand::Elements
        }
    }
}

/// The interface a data source implements to be queried by Quarb.
///
/// An adapter maps its native structure onto the arbor model: a tree
/// backbone whose edges carry *names*. The engine drives navigation
/// purely through this trait, so the same query language runs over
/// any adapter. Three methods are required (`root`, `children`,
/// `name`); every other one has a default an adapter overrides
/// only where its substrate has more to say. The methods fall into
/// groups:
///
/// - **The tree**: `root`, `children`, `name`, `parent`,
///   `child_host` (a transparent link lends its target's
///   children), `non_tree_nodes` (joined by crosslinks alone),
///   `has_node`.
/// - **Naming and traits**: `answers_to` (per-node spelling
///   aliases, consulted wherever a literal name is matched),
///   `traits`, `has_trait`.
/// - **Properties and metadata**: `property`, `properties`,
///   `property_names`, `default_value`, `metadata`,
///   `aliased_metadata`.
/// - **References**, three protocols the engine consults in this
///   order. *Materialized edges*: `links` / `backlinks` (the `->` /
///   `<-` steps) with `link_property` and the `prefetch_links`
///   batching hint. *Property resolution* (`::prop-->`, `-->`,
///   `<--`): `resolve`, `ref_property`, `ref_label`,
///   `resolve_needs_label`, `reverse_resolve`, `reverse_label`,
///   `can_refer_to`, `reference_properties`,
///   `walks_for_references`, `resolves_references`. *Cross-document*
///   (a reference naming another document): `external_ref`,
///   `resolve_fragment`, `document_by_ref`, `tree_identities`; the
///   engine joins the identity against the tree the reference was
///   written in and lands through the host's registered targets,
///   then `document_by_ref`, then the identities, and records what
///   it could not reach. The engine performs no I/O for any of it.
/// - **Declared indexes** (a model's `index SCOPE::prop;`):
///   `index_lookup`, `index_referrers`.
/// - **Search fast paths**: [`select`](Self::select) — one plan
///   per step (axis, name matcher, the conjuncts the engine can
///   lower, a limit, an order) an adapter may answer from an index;
///   its default folds `children_named`, `descendants_named` and
///   `descendants_where`, which an adapter may still implement
///   individually. A fast path changes cost, never the answer.
/// - **Evaluation hints**: `quantifier_bound` (the depth the
///   adapter's own structures need; a run may override it),
///   `unit_scale`.
/// - **Provenance**: `provenance`, `provenance_list`.
///
/// Pairs the engine relies on being observationally equal, so an
/// override must keep them so: `children_named(n, x)` is
/// `children(n)` filtered by `answers_to(_, x)` (except deliberate
/// container-scoped aliasing, documented on the method);
/// `has_trait(n, t)` is `t ∈ traits(n)`; `property_names(n)` covers
/// the names of `properties(n)`, the `ref_property`, and the child
/// names; `provenance_list(n)`'s first entry is `provenance(n)`;
/// `select` answers exactly what the walk would find. The
/// conformance suite ([`crate::graph::conformance::check`]) tests these
/// over a sample of an adapter's nodes.
///
/// Optional capabilities with a single implementor each — fine to
/// leave at the default: `unit_scale` (kaiv's units),
/// `descendants_where` (the corpus reading's positional index),
/// `child_host` (filesystem symlinks), `aliased_metadata` (git's
/// closed surface), `provenance_list` (kaiv's layered sources),
/// `index_lookup` / `index_referrers` (a model's declared indexes).
pub trait ArborAdapter {
    /// The root node — the initial navigation context.
    fn root(&self) -> NodeId;

    /// The tree children of `node`, in document order.
    ///
    /// Returns an empty vector for a leaf (or an unreadable node).
    fn children(&self, node: NodeId) -> Vec<NodeId>;

    /// The name of `node` — the label of its incoming tree edge.
    ///
    /// `None` when the adapter leaves a node unnamed (typically the
    /// root; e.g. the filesystem root `/` carries no name).
    fn name(&self, node: NodeId) -> Option<String>;

    /// The parent of `node`, or `None` for the root.
    fn parent(&self, _node: NodeId) -> Option<NodeId> {
        None
    }

    /// The traits of `node` — its adapter-defined classifications,
    /// used by `<trait>` navigation filters (e.g. a filesystem
    /// adapter's `<dir>`, `<code>`, `<image>`).
    fn traits(&self, _node: NodeId) -> Vec<String> {
        Vec::new()
    }

    /// A named property of `node` — `::prop`. `None` if absent.
    fn property(&self, _node: NodeId, _name: &str) -> Option<Value> {
        None
    }

    /// The node's own properties, enumerated — name and value, in
    /// the source's order — for readings that keep values off the
    /// tree (the JSON property reading, where an object's scalar
    /// fields are no nodes). The serializers (`| json`, `| xml`,
    /// `| kaiv`) merge them with the children, a child winning a
    /// shared name. The default is none: for a reading whose values
    /// are all nodes, the children already say everything.
    fn properties(&self, _node: NodeId) -> Vec<(String, Value)> {
        Vec::new()
    }

    /// Whether a reverse resolution or a value match with no scope
    /// may walk the whole arbor to find its referrers. An adapter
    /// over a small, in-memory source opens to the walk; a store or
    /// a service does not, and such a query is refused with a message
    /// asking for a scope — an empty answer could not be told from an
    /// absence of referrers. A declared reference (a foreign key, a
    /// model `ref`) answers through [`reverse_resolve`](Self::reverse_resolve)
    /// and needs no walk.
    fn walks_for_references(&self) -> bool {
        false
    }

    /// Whether the children of `parent` are at hand, so that asking
    /// for them reads nothing of the source: what a store whose names
    /// repeat answers (two messages of a topic under one key, two
    /// items of a table under one partition key), so that a node's
    /// path can tell the two apart by their ordinal
    /// ([`locator_path`](crate::locator_path); the user's ruling of
    /// 2026-12-07, IM12). The default is no: a store's rows are named
    /// by their keys, which do not repeat, and to list a table for
    /// one row's path would read the table. Over an arbor that may be
    /// walked the question is not asked.
    fn siblings_held(&self, _parent: NodeId) -> bool {
        false
    }

    /// Whether a reference *declared* on `source` — a catalog key, a
    /// model `ref`, a reference property the format defines — can
    /// land in `target`'s container. A question of the schema, never
    /// of the data; `None` where nothing is declared at the node.
    /// The default: a node with a reference property of its own can
    /// refer anywhere (an href may point at any element).
    fn can_refer_to(&self, source: NodeId, _target: NodeId) -> Option<bool> {
        self.ref_property(source).map(|_| true)
    }

    /// The reference properties declared on `source` that can land
    /// in `target`'s container: a catalog's key columns into the
    /// target's table, the fields of a model's `ref`s, the node's
    /// own reference property. What `t<--` and `t<--(SCOPE)` read
    /// when the query names no property; empty where none is
    /// declared.
    fn reference_properties(&self, source: NodeId, _target: NodeId) -> Vec<String> {
        self.ref_property(source).into_iter().collect()
    }

    /// Whether resolving `property` of `node` needs a reference
    /// label, because the property itself declares no target: a
    /// column with no key, or any property of a property graph,
    /// where a value names a node only under a node label. A
    /// label-less `::p-->` over such a property is refused with the
    /// remedy, since an empty answer would read as "points nowhere".
    fn resolve_needs_label(&self, _node: NodeId, _property: &str) -> bool {
        false
    }

    /// The reference label under which a referrer's property is
    /// also resolved when a reverse arrow asks about `target` and
    /// the query writes no label. `None` (the default): only the
    /// label-less resolution counts. An adapter whose label names a
    /// container (a table, a collection, a node label) returns the
    /// one `target` stands in, so `/authors/1<--(/books/*::author_id)`
    /// reads `author_id` as a key into `authors` without the query
    /// saying so. The engine derives no label of its own.
    fn reverse_label(&self, _target: NodeId) -> Option<String> {
        None
    }

    /// The trees of this arbor other trees refer to by name: each
    /// identity (a URL, a path, any string a reference may hold)
    /// with the node that stands for the tree. An identity ending
    /// in a separator is a base: every identity beneath it names
    /// the node reached beneath the base's node by the remainder's
    /// segments. Declared in a model (`tree IDENTITY: PATH;`) and
    /// automatic for a mount's own target; the engine reads nothing
    /// inside an identity beyond prefix and separator.
    fn tree_identities(&self) -> Vec<(String, NodeId)> {
        Vec::new()
    }

    /// The names of the properties a node has — what "any
    /// property" means for `<--(SCOPE::*)`, what `:props` lists and
    /// the fields of the node's record, `| %`. By default its
    /// off-tree properties, its reference property, and the names of
    /// the children that `::name` answers for (a row's cells, a
    /// member that holds a scalar: properties under the same names);
    /// an adapter whose properties are not children (an element's
    /// attributes) lists them.
    fn property_names(&self, node: NodeId) -> Vec<String> {
        // A property with no value is no field of the record and is
        // not listed, whatever the source writes there: a null of a
        // document, an empty cell of a sheet, a NULL of a database's
        // row (the user's ruling of 2026-12-22, L108: "agreed, leave
        // out nulls"). A read by name answers null as it did. A
        // JSON object's null member was listed and stood in the
        // record, `b = null`, where a row's NULL cell did not.
        let mut ps: Vec<String> = self
            .properties(node)
            .into_iter()
            .filter(|(_, v)| !matches!(v, Value::Null))
            .map(|(k, _)| k)
            .collect();
        if let Some(r) = self.ref_property(node)
            && !ps.contains(&r)
        {
            ps.push(r);
        }
        // A child is listed where its name reads as a property does,
        // `::name` answering a value for it (a member that holds a
        // scalar, in a reading where every member is a node). A
        // child that answers to navigation alone is no property:
        // `:props` does not list it and it is no field of the node's
        // record (the user's ruling of 2026-12-22, L103: "no nodes in
        // | %, only properties"). Every child's name was listed, and
        // the record held a null under it: `^ | %` over `{"a": 1,
        // "c": {"d": 1}}` answered `%(a = 1; c = null)`.
        let mut asked: std::collections::HashSet<String> = std::collections::HashSet::new();
        for c in self.children(node) {
            if let Some(name) = self.name(c)
                && !ps.contains(&name)
                && asked.insert(name.clone())
                && self
                    .property(node, &name)
                    .is_some_and(|v| !matches!(v, Value::Null))
            {
                ps.push(name);
            }
        }
        ps
    }

    /// Whether this source resolves references at all. An adapter
    /// with no notion of a reference (a CSV file, a directory, a
    /// log stream) says no, and a reverse arrow over it is refused
    /// with the value match as the remedy, rather than answered
    /// with an empty set that would read as "nothing points here".
    fn resolves_references(&self) -> bool {
        true
    }

    /// `index SCOPE::prop;` — the nodes of the declared scope whose
    /// property holds `value`, from an index the model keeps; `None`
    /// when no declaration covers the pair (the walk answers). An
    /// index changes cost, never the answer: the caller still tests
    /// each node it names.
    fn index_lookup(&self, _scope: &str, _property: &str, _value: &Value) -> Option<Vec<NodeId>> {
        None
    }
    /// The declared-scope nodes whose `property` resolves (under the
    /// relation `label`, when given) to `target`, from the same index;
    /// `None` when no declaration covers the pair.
    fn index_referrers(
        &self,
        _scope: &str,
        _property: &str,
        _label: Option<&str>,
        _target: NodeId,
    ) -> Option<Vec<NodeId>> {
        None
    }

    /// The nodes of the arbor that are not in the tree — joined to
    /// it by crosslinks alone, with no parent and no path. The
    /// universal search `*//` reaches them after the tree, in this
    /// order; `:is-non-tree` is true on them. The default is
    /// none: every shipped adapter puts every node in the tree.
    fn non_tree_nodes(&self) -> Vec<NodeId> {
        Vec::new()
    }

    /// The node whose children an explicit child step from `node`
    /// reads. The default is `node` itself. An adapter whose tree
    /// holds transparent links (a filesystem's symlink to a
    /// directory) answers the link's target, so `/link/name` lands
    /// on the target's own child — the same node `/target/name`
    /// reaches. The descendant walk never consults this: it reads
    /// [`children`](Self::children) alone, so a linked subtree is
    /// walked once, under its own parent, and a cycle of links
    /// cannot trap it.
    fn child_host(&self, node: NodeId) -> NodeId {
        node
    }

    /// The children of `node` whose edge name is exactly `name` —
    /// the engine's fast path for name-matcher child steps. The
    /// default filters [`children`](Self::children); an adapter
    /// whose containers cannot be enumerated (permission-scoped or
    /// unbounded remote trees) overrides this with a direct,
    /// name-addressed lookup. Must be observationally identical to
    /// the default wherever enumeration works. The adapter owns the
    /// name test: it may deliberately *alias* — resolve a name to a
    /// node whose edge name differs (git revision syntax landing on
    /// a hash-named commit) — and the engine will not re-filter.
    /// Container-scoped resolution like that stays child-axis only;
    /// per-node spelling aliases belong in
    /// [`answers_to`](Self::answers_to), which this default
    /// consults.
    fn children_named(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        self.children(node)
            .into_iter()
            .filter(|&c| self.answers_to(c, name))
            .collect()
    }

    /// Whether `node` answers to `name` as a literal spelling
    ///. The default is canonical equality. An adapter
    /// may declare per-node aliases — a social feed spelling a
    /// handle `@alice` while the stripped `alice` is the step name —
    /// and the engine consults this wherever a *literal* name is
    /// matched, on every axis, so one override keeps `/@alice` and
    /// `//@alice` in agreement. `:name` stays canonical (locators
    /// and reflection print it; an alias is a way in, never a way
    /// out), and name patterns (`~(...)`, `*`) test the canonical
    /// name only.
    fn answers_to(&self, node: NodeId, name: &str) -> bool {
        self.name(node).as_deref() == Some(name)
    }

    /// Whether `node` bears `name` as a trait, as written in a
    /// `<...>` clause. The default is membership in
    /// [`traits`](Self::traits); an adapter may declare aliases the
    /// way [`answers_to`](Self::answers_to) does for names — a
    /// model file's `alias <chunk> <block>;` or
    /// `alias <s/^tag://i>;` — and the engine consults this
    /// wherever a written trait is matched. Reflection and
    /// serialization print the canonical traits only.
    fn has_trait(&self, node: NodeId, name: &str) -> bool {
        self.traits(node).iter().any(|t| t == name)
    }

    /// The text of `node` where it is a text that the notation
    /// `name` does not read (spec: Grafting): a leaf holding a text
    /// that is not written in the notation the query names at a
    /// step. The engine asks after [`has_trait`](Self::has_trait)
    /// answered no, and only where a named step carries the
    /// notation trait alone; it tells NOT_IN_NOTATION once for the
    /// step, with the count of such texts and the first. `None` by
    /// default, and for a node that holds no text, a name that is no
    /// notation, and a leaf that is read in another notation.
    fn not_in_notation(&self, _node: NodeId, _name: &str) -> Option<String> {
        None
    }

    /// Graft the text a thread's node holds, on demand (spec:
    /// Grafting, `graft` on a thread that stands on a node): a leaf
    /// read as `notation`, or as its name and its bytes declare
    /// where none is named, is grafted where it lies, and the answer
    /// is the node itself, which holds the document from then on;
    /// under a reading (`text:markdown`) or a property reading
    /// (`json2`) the parsed document is a free root, as a text
    /// topic's is. `None` where this adapter has no composing layer
    /// or the node holds no text to read.
    fn graft_node(
        &self,
        _node: NodeId,
        _notation: Option<&str>,
    ) -> Option<Result<NodeId, GraftRefusal>> {
        None
    }

    /// Graft a text property of `node` where a step names it under
    /// a notation (spec: Grafting, "a cell of a row, named by its
    /// column"): the parsed document's root, the same node each time
    /// the same property is asked. `None` where this adapter has no
    /// composing layer, or the node has no property of that name
    /// that holds a text.
    fn graft_property(
        &self,
        _node: NodeId,
        _name: &str,
        _notation: &str,
    ) -> Option<Result<NodeId, GraftRefusal>> {
        None
    }

    /// The default projection of `node` — bare `::`, adapter-specific
    /// (a filesystem adapter returns file content).
    fn default_value(&self, _node: NodeId) -> Option<Value> {
        None
    }

    /// Adapter-defined metadata — `:::key` (a filesystem adapter's
    /// `size`, `modified`, `permissions`, …). `None` if absent.
    fn metadata(&self, _node: NodeId, _key: &str) -> Option<Value> {
        None
    }

    /// The `:::` keys this node answers (spec: the `:meta` core
    /// field, draft 164): the adapter's catalogue filtered by what
    /// the node answers. A composite adapter delegates to the
    /// adapter that owns the node.
    fn metadata_keys(&self, node: NodeId) -> Vec<String> {
        self.metadata_catalogue()
            .iter()
            .filter(|k| self.metadata(node, k).is_some())
            .map(|k| k.to_string())
            .collect()
    }

    /// Every `:::` key this adapter can answer, for `metadata_keys`;
    /// an adapter with none declared lists none.
    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &[]
    }

    /// Metadata keys this adapter also answers at `::` (ruling
    /// #29), for the given node — per node, because a composite
    /// adapter (a multi-mount, a graft) answers for whichever
    /// document owns it. Only an adapter whose property surface is *closed* —
    /// fixed by the adapter, never grown by document content — may
    /// declare aliases: a git commit cannot sprout a `short` field,
    /// where a JSON object can sprout anything. Data always wins:
    /// the engine consults `property` first and falls through only
    /// when it answers `None` for that node, so an alias can never
    /// shadow a document. A core field (`:`) is never aliased —
    /// `name`, `id` and `index` exist on every node, and aliasing
    /// them would change what `::name` means wherever a document
    /// happens to lack that field.
    fn aliased_metadata(&self, _node: NodeId) -> &'static [&'static str] {
        &[]
    }

    /// Outgoing crosslinks from `node`, as `(label, target)` pairs,
    /// for `->` navigation (a filesystem adapter's symlinks).
    fn links(&self, _node: NodeId) -> Vec<(String, NodeId)> {
        Vec::new()
    }

    /// Incoming crosslinks to `node`, as `(label, source)` pairs, for
    /// `<-` navigation. May be expensive (an adapter that does not
    /// precompute edges must search for referrers).
    fn backlinks(&self, _node: NodeId) -> Vec<(String, NodeId)> {
        Vec::new()
    }

    /// `links` with each edge's identity: the node that IS the edge,
    /// for an adapter whose edges are rows (a model's `edge … as
    /// flight` over a flights table: the row is the edge, its cells
    /// the edge's properties), `None` for an edge that is nothing but
    /// a link. Two rows on one leg are two edges — each its own
    /// thread, each its own `$-` (spec: Edge rows). The default reads
    /// `links` with no identity.
    fn link_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.links(node)
            .into_iter()
            .map(|(l, t)| (l, t, None))
            .collect()
    }

    /// The edges of the graph as a table (spec: The graph as a
    /// table, The graph library): what `edges` collects and the
    /// graph library reads, from `node` outward. By default the link
    /// rows; a level whose step lands inside the target — the web's
    /// fragment link, which `links` lands on the section — reports
    /// the edge to the target node itself, so that the induced
    /// subgraph of the pages carries it and the stored rank's graph
    /// is the one the library ranks.
    fn edge_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.link_rows(node)
    }

    /// `backlinks` with each edge's identity, as `link_rows`.
    fn backlink_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.backlinks(node)
            .into_iter()
            .map(|(l, s)| (l, s, None))
            .collect()
    }

    /// `link_rows` for a step that names one label (`->customer`):
    /// the rows a step by `label` can take, and any others the
    /// adapter cares to add (the engine selects by the label either
    /// way). An adapter that reads its links when asked reads the
    /// one reference the label names: a relational source the row
    /// one foreign key points at, not the row behind every key of
    /// the table. The default is every row.
    fn link_rows_by(&self, node: NodeId, _label: &str) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.link_rows(node)
    }

    /// `backlink_rows` for a step that names one label
    /// (`<-manager`), as `link_rows_by`: a relational source reads
    /// the referrers under the one key that carries the label, not
    /// every table with a key into this one.
    fn backlink_rows_by(
        &self,
        node: NodeId,
        _label: &str,
    ) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.backlink_rows(node)
    }

    /// Whether the links into `node` are ones this source cannot walk
    /// back (spec: The adapter contract): it answers `links` and
    /// provides no `backlinks`, as a document store whose references
    /// live in the referring documents does. A step that needs the
    /// backward direction there (`<-`, `--`, the navop wildcard,
    /// `edges` over any of them) is refused, the refusal naming what
    /// the source lacks, rather than answered with an empty set that
    /// would read as "nothing points here". `label` is the one label
    /// the step names when it names exactly one, `None` for a
    /// wildcard, a pattern or a selection: a layer that walks some
    /// labels back itself (a model's declared references over such a
    /// source) answers for those and hands the rest down. A source
    /// with no links at all says no: there is nothing to walk back,
    /// and the empty answer is the true one. False by default.
    fn backlinks_unsupported(&self, _node: NodeId, _label: Option<&str>) -> bool {
        false
    }

    /// Whether the link from `source` under `label` is a reference
    /// an edge declaration consumed: a bare wildcard step (`->*`,
    /// `<-*`, `--*`, the crosslink part of `~`) skips it, the label
    /// named (`<-origin`) still walks it (spec: Model Files, Edge
    /// rows). A model's `edge /flights/*: ::origin -- ::dest`
    /// consumes the two references its fields resolve through, so a
    /// wildcard from an airport reaches the carrier edges and not the
    /// flight rows; a reference no edge consumed stays visible to
    /// wildcards. The default consumes nothing.
    fn link_consumed(&self, _source: NodeId, _label: &str) -> bool {
        false
    }

    /// Resolve a cross-reference: `::property-->hint` maps `node`'s
    /// `property` (a value that references another node) to its target,
    /// with an optional adapter-specific `hint` (a relation type such as
    /// an html `rel`, or a target container such as a table). A JSON
    /// adapter resolves a `$ref` JSON Pointer; `None` if unresolvable.
    fn resolve(&self, _node: NodeId, _property: &str, _hint: Option<&str>) -> Option<NodeId> {
        None
    }

    /// The external reference `node`'s `property` holds, if any: the
    /// identity of a document *outside this arbor* and, where the
    /// reference says so, the location within it — both as the
    /// adapter reads them out of its own reference syntax (for html,
    /// the anchor's absolute URL and its fragment). The engine does
    /// not look inside either string: it asks for the document among
    /// the mounts (the host's registration, then
    /// [`document_by_ref`](Self::document_by_ref)), and hands the
    /// location to [`resolve_fragment`](Self::resolve_fragment) on
    /// the document it found. Consulted by `::property-->` when
    /// in-document resolution misses; an unmounted document lands
    /// among the run's unresolved external references for the
    /// host's acquisition loop. The engine itself never fetches.
    fn external_ref(
        &self,
        _node: NodeId,
        _property: &str,
        _hint: Option<&str>,
    ) -> Option<ExternalRef> {
        None
    }

    /// The element `fragment` names inside the document `node`
    /// belongs to — html's `id` lookup. The landing rung of a
    /// fragment-carrying external reference, once its document is
    /// mounted.
    fn resolve_fragment(&self, _node: NodeId, _fragment: &str) -> Option<NodeId> {
        None
    }

    /// The property carrying `node`'s own reference, for the bare
    /// arrow (`//a-->`): an html anchor's `href`, an iframe's
    /// `src`. `None` for a node that references nothing.
    fn ref_property(&self, _node: NodeId) -> Option<String> {
        None
    }

    /// The relation name a resolution edge from `node` via
    /// `property` carries — html's `rel` attribute. `None` falls
    /// back to the property name as the edge label.
    fn ref_label(&self, _node: NodeId, _property: &str) -> Option<String> {
        None
    }

    /// A property of the crosslink `source --label--> target` — the
    /// `$-::prop` read. Adapters whose edges carry data (a property
    /// graph's relationship properties) override this; `None` if the
    /// edge is bare or unknown. Where parallel edges share source,
    /// label, and target, the adapter answers for one of them,
    /// consistently.
    fn link_property(
        &self,
        _source: NodeId,
        _label: &str,
        _target: NodeId,
        _name: &str,
    ) -> Option<Value> {
        None
    }

    /// The document this arbor holds under an external-reference
    /// identifier (a URL, fragment-stripped), when it can answer
    /// without the host's registration: the landing rung of `-->`
    /// after the mounted-document table misses. An adapter over a
    /// store of pages answers by URL lookup; the engine performs
    /// no IO either way.
    fn document_by_ref(&self, _id: &str) -> Option<NodeId> {
        None
    }

    /// Every node whose `property` (or, when `None`, own reference
    /// property) resolves to `node`, in document order — the
    /// reverse index behind `<--`. `None` keeps the engine's walk
    /// of the whole arbor; `Some` is the adapter's complete answer.
    fn reverse_resolve(
        &self,
        _node: NodeId,
        _property: Option<&str>,
        _hint: Option<&str>,
    ) -> Option<Vec<NodeId>> {
        None
    }

    /// The descendants of `node` that answer to `name`, each with
    /// its depth (children are depth 1), in document order — the
    /// fast path behind `//name` for an adapter whose substrate
    /// indexes names. `None` keeps the engine's walk; `Some` must
    /// be exactly what the walk would find.
    fn descendants_named(&self, _node: NodeId, _name: &str) -> Option<Vec<(NodeId, usize)>> {
        None
    }

    /// The descendants of `node` named `name` whose property
    /// `property` equals `value`, each with its depth, in document
    /// order — the fast path behind `//name[::property = "value"]`
    /// for an adapter that indexes a property (the corpus reading's
    /// positional index answers `//token[::lower = "tom"]` from it).
    /// `None` keeps the engine's walk and its comparison; `Some`
    /// must be exactly what the walk would find under the standard
    /// equality, so an adapter answers only the values it can
    /// compare as the engine does (text against text).
    fn descendants_where(
        &self,
        _node: NodeId,
        _name: &str,
        _property: &str,
        _value: &Value,
    ) -> Option<Vec<(NodeId, usize)>> {
        None
    }

    /// Whether a deep walk looking for `name` (None for any name)
    /// with `traits` may still find a match below `node`; a cost
    /// hint only, never a reading. An adapter whose subtrees are
    /// typed answers false where nothing sought can stand beneath
    /// (a web page's subtree is its document: no page, dir, redirect,
    /// tag or category below it), and the walk skips the subtree.
    /// True by default.
    fn may_hold_below(&self, _node: NodeId, _name: Option<&str>, _traits: &[&str]) -> bool {
        true
    }

    /// The search fast path: the nodes one step reaches from `from`
    /// under `plan`, answered from an index — `None` keeps the
    /// engine's walk (the default folds `children_named`,
    /// `descendants_named` and `descendants_where`:
    /// [`select_by_hooks`]). `Some` must be exactly what the walk
    /// would find for the conjuncts it marks applied, under the
    /// engine's standard equality; the engine tests the remaining
    /// conjuncts and every other predicate on the nodes returned. A
    /// child plan's answer is never re-filtered by name (the adapter
    /// owns the name test, as `children_named` does); a descendant
    /// plan's nodes still pass the nameless tests.
    fn select(&self, from: NodeId, plan: &StepPlan<'_>) -> Option<Selection> {
        select_by_hooks(self, from, plan)
    }
    /// The dry-run form of [`select`](Self::select): which of the
    /// plan's conjuncts the adapter would apply, decided from its
    /// catalog alone (a column's existence and type, an index's
    /// presence), with no node in hand. `scope` is the literal path
    /// from the root to the step's base (`["invoices"]` for
    /// `/invoices/*[...]`), empty at the root. `None` when the
    /// adapter cannot say — the static plan then counts every
    /// conjunct as the engine's.
    fn select_plan(&self, _scope: &[&str], _plan: &StepPlan<'_>) -> Option<Vec<bool>> {
        None
    }
    /// What reaching one step's nodes would cost, said from the
    /// catalog with no node in hand (`scope` as for
    /// [`select_plan`](Self::select_plan)): a warehouse's dry run,
    /// a table's statistics, a file's size, an arena's count.
    /// `None` where the adapter has no estimator — the plan then
    /// reads "unknown" for the step.
    fn estimate(&self, _scope: &[&str], _plan: &StepPlan<'_>) -> Option<Estimate> {
        None
    }
    /// How many nodes one step reaches from `from` under `plan`,
    /// without materializing them — `@| count` right after the step
    /// asks before walking. `None` walks; `Some` must be exactly the
    /// walk's count for the conjuncts the plan carries (every one of
    /// them, or none: a count cannot be partially applied). SQL:
    /// `SELECT COUNT(*)`; a document index: the bucket's length.
    fn count(&self, _from: NodeId, _plan: &StepPlan<'_>) -> Option<usize> {
        None
    }
    /// The surface the source declares for the container `node` is a
    /// member of (ruling 2026-11-10): where a source declares every
    /// property its members have and every label that leaves or
    /// reaches them (a table's columns and keys, a CSV's header), it
    /// says so for a member (a row), and a query that names what the
    /// surface lacks is warned. `None`, the default, is a source that
    /// declares nothing: a key absent from one JSON object is
    /// ordinary data, and the run is the judge
    /// ([`judged_by_the_run`](Self::judged_by_the_run)). So is a
    /// node that is no member (the table itself, a cell), of which
    /// nothing is said. A composite answers for
    /// the adapter that owns the node and names the container from
    /// its own root ([`Surface::under`]).
    fn surface(&self, _node: NodeId) -> Option<Surface> {
        None
    }
    /// Whether a property `name` that `node` lacks, where no surface
    /// answers for the node, is evidence for the run's verdict
    /// (ruling 2026-11-25): a source that declares nothing is judged
    /// by the run itself, and a name no node read under it has is
    /// told of when the run ends. `true`, the default, is such a
    /// source (a JSON document, a markup tree). A source that
    /// declares its members' surfaces answers `false`: the nodes
    /// there that are no members (a table, a cell) declare nothing
    /// of their own, and what they lack is nobody's mistake. So does
    /// a layer for a name it declares itself (a model's property,
    /// absent outside its scope). A composite answers for the
    /// adapter that owns the node.
    fn judged_by_the_run(&self, _node: NodeId, _name: &str) -> bool {
        true
    }
    /// The names of the sources mounted under this root, where the
    /// root holds named mounts (several sources under one root, or
    /// one under a written name): a child step from the root under a
    /// name none of them carries names no source, and the run says
    /// so (UNKNOWN_SOURCE; the user's ruling of 2026-12-01). `None`,
    /// the default, is a source of its own, an apex mount: a child
    /// that is not there is a missing node, and nothing is said. A
    /// layer over a root of mounts answers for it.
    fn mount_names(&self) -> Option<Vec<String>> {
        None
    }
    /// How the children of `node` stand in the source's own model
    /// ([`ChildrenStand`]): whether the source orders them, and
    /// whether it names them. `None`, the default, says nothing, and
    /// the engine reads the node's traits: the items of a node that
    /// carries `list` are ordered and not named, the members of a
    /// node that carries no trait are named and not ordered, and the
    /// children of every other node are ordered and named. A reader
    /// answers where its source says otherwise: a table's rows, a
    /// directory's entries. A layer over another adapter answers for
    /// the adapter that owns the node, and the root over named
    /// mounts answers [`ChildrenStand::Sources`].
    fn children_stand(&self, _node: NodeId) -> Option<ChildrenStand> {
        None
    }

    /// The children the source declares for `node`, where they are a
    /// whole, closed list: a database's tables, a workbook's sheets.
    /// A child step from such a node under a literal name that none
    /// of them carries names what cannot be there, and the run says
    /// so with the names there are (UNKNOWN_TABLE; the user's ruling
    /// of 2026-12-22, "L105: agreed, (a) - warning"). `None`, the
    /// default, is a node whose children are data: a child that a
    /// document lacks is an ordinary answer, a row that a table lacks
    /// too, and nothing is said. A composite answers for the adapter
    /// that owns the node; the root of named mounts declares its
    /// sources through [`mount_names`](Self::mount_names).
    fn declared_children(&self, _node: NodeId) -> Option<DeclaredChildren> {
        None
    }
    /// The columns of the rows `row_text` serves, asked for the
    /// source `node` belongs to (the one-pass typed build,
    /// 2026-11-06): a source whose rows are records of one shape — a
    /// CSV's — names them; `None` where the rows have no one shape,
    /// and a table build reads each node's record. A mount of several
    /// sources answers for the one holding `node`.
    fn row_columns(&self, _node: NodeId) -> Option<Vec<String>> {
        None
    }
    /// The node `node` stands for (ruling 2026-11-06, identity is
    /// intrinsic): a node of a model's role answers the source node
    /// it aliases, so `:id`, `:name` and `:path` are the source's and
    /// `collapse`, `unique`, `((!N))` and the cycle check see one
    /// node; the role stays visible to navigation alone. Every other
    /// node stands for itself.
    fn intrinsic(&self, node: NodeId) -> NodeId {
        node
    }
    /// The cells of a row node as text, in the order of
    /// `row_columns`, handed to `f` once — an empty text a cell the
    /// row lacks (null), each text in the source's canonical form —
    /// and `true`; `false` where the node is no row of that shape,
    /// and the build reads its record. The one-pass typed build
    /// parses the cells from the text, no value made on the way.
    fn row_text(&self, _node: NodeId, _f: &mut dyn FnMut(&[&str])) -> bool {
        false
    }
    /// A batching hint, the projection twin of `prefetch_links`: the
    /// engine is about to read the properties `names` of every node
    /// in `nodes` (the next command projects them). A remote adapter
    /// fetches the columns for the frontier in one round trip;
    /// semantics are unchanged either way.
    fn prefetch_properties(&self, _nodes: &[NodeId], _names: &[&str]) {}
    /// A batching hint: the engine is about to follow `dir`
    /// crosslinks from every node in `nodes`. An adapter backed by
    /// a store may fetch them in one statement; semantics are
    /// unchanged either way.
    fn prefetch_links(&self, _nodes: &[NodeId], _dir: LinkDir) {}
    /// `prefetch_links` for a step that names what it follows: the
    /// one label of a link step, or the property a resolution reads.
    /// A store fetches that reference alone. The default is the
    /// whole hint.
    fn prefetch_links_by(&self, nodes: &[NodeId], dir: LinkDir, _by: LinkBy<'_>) {
        self.prefetch_links(nodes, dir)
    }
    /// Drop any pushed-down listing filter: from here on every
    /// table's listing is the whole table. A model's fabric indexes
    /// a ref's target container by listing it, and a listing the
    /// planner narrowed to the query's rows would drop every edge
    /// whose far end the predicate excluded; the engine re-applies
    /// the pushed predicates, so a whole listing changes no answer.
    /// A no-op for an adapter that never filters a listing.
    fn whole_listings(&self) {}
    /// A standing session is about to run a query (`--resident`, a
    /// notebook's session): a source that can change under the
    /// session looks again at what may have moved, so the query
    /// answers the source as it stands. A git repository looks at
    /// its refs (one `git show-ref`) and forgets what it read off
    /// them where one moved; what a hash names it keeps. A no-op for
    /// a source read whole at the open, which a session serves as
    /// it was then.
    fn refresh(&self) {}

    /// The names of the properties an edge carries — the weights a
    /// budget quantifier may sum (spec: The budget quantifier) and
    /// the columns `@| edges` lists. Empty by default: an adapter
    /// whose edges carry properties ([`ArborAdapter::link_property`])
    /// names them here, so the engine can pick the one of the
    /// budget's dimension.
    fn link_property_names(&self, _source: NodeId, _label: &str, _target: NodeId) -> Vec<String> {
        Vec::new()
    }

    /// The WEIGHTS an edge carries (spec: the edge model, ruling
    /// 2026-11-07): quantities with pairwise distinct dimensions,
    /// none dimensionless, in the canonical dimension order — what a
    /// budget quantifier sums for its dimension and `--weight=UNIT`
    /// reads, never inferred from the edge's properties. Empty by
    /// default: a model declares them (`weights(::km)`, a
    /// `weight-potential`); a substrate that carries weights of its
    /// own mints them here. `row` is the edge's own row where the
    /// edge is one; `forward` whether the walk crosses the edge from
    /// its source to its target (a potential's difference flips its
    /// sign with the traversal).
    fn edge_weights(
        &self,
        _source: NodeId,
        _label: &str,
        _target: NodeId,
        _row: Option<NodeId>,
        _forward: bool,
    ) -> Vec<Value> {
        Vec::new()
    }

    /// The promise that no walk over the link `label` returns to a
    /// node (spec: Model Files, Acyclic links): the declaration, or
    /// the source's own word, that makes it — for the refusal that
    /// names it when the data breaks it. `None` for a link that
    /// makes no promise, every link by default. Under the promise the
    /// exact forms of a quantified walk expand by node and round
    /// instead of by history. The question is asked for each link
    /// step, at `node`, where the path stands when it takes it. A
    /// source's own word is about its own links, so an adapter over
    /// several sources hands the question to the one that holds the
    /// node, and a source that promises nothing takes no promise from
    /// the one beside it. The promise is of the link walked one way,
    /// forward or backward: the walk tells a return that closes over
    /// a step with no promise from one the data breaks its promise by.
    fn acyclic_link(&self, _node: NodeId, _label: &str) -> Option<String> {
        None
    }

    /// The quantifier bound N_max: the depth to which open-ended path
    /// quantifiers (`+`, `*`, `{m;}`) expand. An explicit `{m;n}`
    /// runs to its own ceiling, above the bound as below it (ruling
    /// 2026-11-28), up to 100,000 rounds or the bound, whichever is
    /// more; a ceiling past that is refused, not cut.
    /// An adapter whose natural structures run deep may raise it; a
    /// run may override it (`Run::quantifier_bound`, the CLI's
    /// `--quantifier-bound`). The shell gate and the invocation
    /// instant are the run's alone (`Run::allow_shell`, `Run::now`).
    fn quantifier_bound(&self) -> usize {
        32
    }

    /// The frontier bound: the most expansion paths one round of a
    /// quantified walk may hold in flight beyond one for each node
    /// they stand at (ruling 2026-11-15). A set walk (an open
    /// quantifier with a floor of at most one, under all matches or
    /// the proximal reach, no push or mark) reaches each node once
    /// and never nears it; an exact walk keeps one acyclic walk per
    /// history, and over data with many routes to a node that count
    /// explodes — the bound refuses the walk by name instead of
    /// running for hours. A run
    /// may override it (`Run::frontier_bound`, the CLI's
    /// `--frontier-bound`).
    fn frontier_bound(&self) -> usize {
        100_000
    }

    /// Whether `property(node, name)` answered None because the caller
    /// may not read the property, rather than the node lacking it
    /// (spec: omitted data). Asked only after an absent read. The
    /// property stays absent; the engine warns once per query, and
    /// refuses where the read would key a filter, a sort, a group or
    /// an aggregate. False by default.
    fn property_withheld(&self, _node: NodeId, _name: &str) -> bool {
        false
    }

    /// The properties the caller may not read anywhere in the source
    /// (spec: omitted data): never pushed into the store's query as a
    /// conjunct or an index lookup. None by default.
    fn withheld_properties(&self) -> Vec<String> {
        Vec::new()
    }

    /// Whether the source dropped whole nodes for the caller in this
    /// run (spec: omitted data): a gated table or branch that is
    /// simply not there. Asked once after the run; true raises the
    /// omission warning. False by default.
    fn nodes_withheld(&self) -> bool {
        false
    }

    /// The graph bound (spec: The graph library, Other bounds): the
    /// most cost units a library command may compute over, a unit
    /// being a node or an edge of the induced subgraph (their product
    /// for betweenness); reaching it refuses before the command
    /// computes. Ten million unless the adapter says otherwise.
    fn graph_bound(&self) -> usize {
        10_000_000
    }

    /// The graphs the source maintains measures over (spec: Graph
    /// Declarations): a model's `graph` statements, or a level's own
    /// stored measures (the web level's rank). None by default.
    fn graph_declarations(&self) -> Vec<crate::graph::edges::GraphDeclaration> {
        Vec::new()
    }

    /// A declared measure's values for `nodes`, the declared scope
    /// entire in the engine's order, once the engine has found the
    /// command's step, options and context to be the declared ones:
    /// one value per node, or one table for a table-answering
    /// command. `None` declines, and the engine computes.
    fn graph_measure(
        &self,
        _scope: &str,
        _step: &str,
        _measure: &str,
        _nodes: &[NodeId],
    ) -> Option<Vec<Value>> {
        None
    }

    /// The values the engine computed for a declared measure the
    /// source declined, offered for the source to keep and answer
    /// next time; nothing by default.
    fn store_graph_measure(
        &self,
        _scope: &str,
        _step: &str,
        _measure: &str,
        _nodes: &[NodeId],
        _values: &[Value],
    ) {
    }

    /// The data provenance of `node` — the `:source` /
    /// `:instant` / `:dpid` / `:provenance` core-metadata
    /// keys. Empty by default: an adapter answers only the
    /// components its substrate genuinely records (never the
    /// invocation clock); wrapper adapters fill missing components
    /// from what they know — the mount its target, a graft its
    /// outer leaf — and forward the rest inward, so resolution is
    /// nearest-ancestor per component. A model answers for a node
    /// it elevates what the value it was made from answers
    /// ([`elevated_from`](Self::elevated_from)).
    fn provenance(&self, _node: NodeId) -> Provenance {
        Provenance::default()
    }

    /// Whether `node` is an id this adapter minted — the guard
    /// behind the node-id anchor `((!N))`, which may name an id
    /// from an earlier run (ids are minted deterministically: the
    /// same source, the same ids). The default probes the id
    /// through `parent` and `name` and treats a panic as absence,
    /// so an adapter that indexes by id needs no override; one that
    /// can answer cheaply should.
    fn has_node(&self, node: NodeId) -> bool {
        if node == self.root() {
            return true;
        }
        // An adapter that indexes its arena panics on a foreign id;
        // the probe catches that. The panic hook is installed once
        // for the process and silenced per thread while probing —
        // never swapped, so other threads keep theirs.
        probe::silently(|| self.parent(node).is_some() || self.name(node).is_some())
    }

    /// The prose of a text between two positions, from the first up
    /// to the second (the engine's own `text:span(START; END)`,
    /// spec: The text library). A position is told by the node that
    /// marks it, a token or a milestone, each standing for the place
    /// just before the token it is or points at; where the node is a
    /// block the place is the one its edge carried there, in
    /// characters (`start_at`, `end_at`: a span's end under a reading
    /// with no tokens), else the block's own start. With no `end`
    /// the adapter finds it from the start alone, where it has a
    /// rule for that. `None` where the adapter reads no text (the
    /// default), where a node marks no position, and where the two
    /// are not two positions of one text in their order.
    fn prose_between(
        &self,
        _start: NodeId,
        _start_at: Option<i64>,
        _end: Option<NodeId>,
        _end_at: Option<i64>,
    ) -> Option<String> {
        None
    }

    /// The data provenance of `node` as a list — every source the
    /// substrate records for the datum, and how many it elides.
    /// The default is the singular answer as a one-entry list; an
    /// adapter whose substrate records several (kaiv's `?a;b;+N`)
    /// overrides it, and a wrapper layers each entry.
    fn provenance_list(&self, node: NodeId) -> ProvenanceList {
        ProvenanceList::single(self.provenance(node))
    }

    /// Whether `node` was made from a value and read from no source,
    /// as a node that a model elevates is (spec: Elevation and
    /// aliasing, "An elevated node is a new value with no base
    /// identity of its own"). Such a node has no record of its own:
    /// its data provenance is that of the value it was made from
    /// ([`elevated_from`](Self::elevated_from)), an entry for each
    /// origin of that value, and none for a value that has no
    /// origin. So of a node that the adapter made of no value at
    /// all, a model's container: it was read from no source, has no
    /// origin and answers an empty provenance ("So does the
    /// container: the model made it, and it was read from no
    /// source"). `false`, the default, for every node read from a
    /// source.
    ///
    /// Answered from what the adapter holds, with no work: a
    /// reference to the node asks this and asks for no provenance.
    fn elevated(&self, _node: NodeId) -> bool {
        false
    }

    /// The origins of the value that an [`elevated`](Self::elevated)
    /// node was made from: the nodes of this adapter the value was
    /// read from, each with the property read there, as the run that
    /// made the value would have kept them, bounded as that run
    /// bounds them. No origin for a value that has none (a literal),
    /// and for every node that is not elevated (the default).
    ///
    /// Asked where a provenance of the node is read and nowhere
    /// else (the owner's rule: provenance is on demand, and a run
    /// that asks for none pays nothing), so an adapter that kept no
    /// origin when it made the node finds them then.
    fn elevated_from(&self, _node: NodeId) -> crate::Origins {
        crate::Origins::default()
    }

    /// The scale of a unit expression — (factor, canonical SI-base
    /// expansion) — for the unital reading's criterion text (spec:
    /// The Quantital Fragment). The default answers from the
    /// engine's frozen built-in table; a unit-aware adapter (kaiv)
    /// overrides it to include the mounted document's own custom
    /// units, so `[::range < '50kellicam']` resolves through the
    /// document's `.!units` imports.
    fn unit_scale(&self, expr: &str) -> Option<(f64, String)> {
        crate::value::quantity::scale_expr(expr)
    }

    /// The unit names the mounted source adds to the built-in
    /// table, every spelling (a model's declarations, a kaiv
    /// document's own units); empty by default. The parser judges
    /// the operand of `convert(U)` and `unit(U)` against the table
    /// and this list (spec: The conversion): an unknown name there
    /// is refused, where a value's unknown unit stays opaque.
    fn unit_names(&self) -> Vec<String> {
        Vec::new()
    }

    /// The notation the substrate declares for a leaf's text (spec:
    /// Grafting): a column typed json or jsonb answers `json`, an
    /// HTTP response its content type's notation. The composition
    /// layer grafts such a leaf as declared; a leaf nothing declares
    /// (not this, not its name, not the mount, not the query) is a
    /// leaf. `None` by default.
    fn declared_notation(&self, _node: NodeId) -> Option<String> {
        None
    }

    /// Graft a text on demand (spec: Grafting, `graft(NOTATION)`):
    /// parse `text` as the notation named, or as what it declares
    /// about itself when none is, and answer the parsed document's
    /// root, a free root with no parent in the arbor. `None` when
    /// this adapter has no composing layer to graft with; `Some(Err)`
    /// says whether the text is not written in the notation, which
    /// answers null and is told, or what else refuses the query.
    fn graft_text(
        &self,
        _text: &str,
        _notation: Option<&str>,
    ) -> Option<Result<NodeId, GraftRefusal>> {
        None
    }

    /// Whether a composing layer stands in this adapter, so that
    /// `graft_text` answers and a host need not add one (the host
    /// wraps every other source in a graft-only layer at the mount).
    fn grafts_on_demand(&self) -> bool {
        false
    }

    /// The construct a node of a reflected query stands for, cloned
    /// (design paper: a handle from each reflected node to its AST
    /// node): what a template expansion grafts when a hole reaches
    /// the node. `None` for every arbor that is no query.
    fn form_of(&self, _node: NodeId) -> Option<crate::Form> {
        None
    }
}

/// [`forward_arbor_adapter!`] under the name it had until 0.80,
/// kept for one release and told as deprecated where it is used.
#[deprecated(since = "0.80.0", note = "renamed `forward_arbor_adapter!`")]
#[macro_export]
macro_rules! forward_ast_adapter {
    ($($tokens:tt)*) => {
        $crate::forward_arbor_adapter! { $($tokens)* }
    };
}

/// Forwards every [`ArborAdapter`] method to a wrapped adapter — the
/// one definition behind the wrappers (the boxed carrier, the
/// decoding layer, the mount and model wrappers), so a method added to the
/// trait is forwarded everywhere at once instead of silently
/// falling back to the trait default in whichever wrapper the
/// hand-written list missed.
///
/// The first argument names the wrapped adapter: a field (`inner`,
/// `0`) reached as `self.FIELD`, or `*` for a `Box<dyn ArborAdapter>`
/// forwarding through `**self`. The optional `except` list names the
/// methods the wrapper defines itself, right after the invocation:
///
/// ```ignore
/// impl<A: ArborAdapter> ArborAdapter for Bounded<'_, A> {
///     quarb::forward_arbor_adapter!(inner; except quantifier_bound);
///     fn quantifier_bound(&self) -> usize {
///         self.bound
///     }
/// }
/// ```
///
/// The method table inside the macro is checked against the trait
/// by `forwarding::the_macro_lists_every_trait_method`, and each
/// shipped wrapper against a probe adapter by
/// `forwarding::every_wrapper_forwards_every_method`. The same table
/// is [`ARBOR_ADAPTER_METHODS`], which holds the forwarders written by
/// hand ([`methods_left_to_defaults`]).
#[macro_export]
macro_rules! forward_arbor_adapter {
    ($inner:tt $(; except $($except:ident),+ $(,)?)? $(;)?) => {
        $crate::forward_arbor_adapter!(@methods [@each [$inner] [$($($except)+)?]]);
    };
    // Every method of `ArborAdapter`, in the trait's order, after the
    // tokens handed in: the one table, read by the arm that writes
    // the forwarders and by the arm that names the methods.
    (@methods [$($head:tt)*]) => {
        $crate::forward_arbor_adapter! { $($head)*
            root children name parent traits property properties
            walks_for_references siblings_held can_refer_to reference_properties
            resolve_needs_label reverse_label tree_identities
            property_names resolves_references index_lookup
            index_referrers non_tree_nodes child_host children_named
            answers_to has_trait not_in_notation graft_node graft_property default_value metadata
            metadata_keys metadata_catalogue
            aliased_metadata links backlinks link_rows edge_rows backlink_rows
            link_rows_by backlink_rows_by backlinks_unsupported
            link_consumed resolve external_ref
            resolve_fragment ref_property ref_label link_property
            document_by_ref reverse_resolve descendants_named
            descendants_where may_hold_below select select_plan estimate count
            surface judged_by_the_run mount_names children_stand declared_children row_columns intrinsic row_text
            prefetch_properties
            prefetch_links prefetch_links_by whole_listings refresh link_property_names edge_weights acyclic_link quantifier_bound frontier_bound
            property_withheld withheld_properties nodes_withheld
            graph_bound graph_declarations graph_measure store_graph_measure
            provenance has_node prose_between
            provenance_list elevated elevated_from
            unit_scale unit_names declared_notation graft_text grafts_on_demand
            form_of
        }
    };
    (@names $($m:ident)*) => {
        &[$(stringify!($m)),*]
    };
    (@each [$inner:tt] $ex:tt $($m:ident)*) => {
        $( $crate::forward_arbor_adapter!(@unless [$inner] $ex $m); )*
    };

    // The excepted method heads the list: emit nothing. One arm per
    // method, since a macro cannot compare two captured identifiers.
    (@unless [$i:tt] [root $($r:ident)*] root) => {};
    (@unless [$i:tt] [children $($r:ident)*] children) => {};
    (@unless [$i:tt] [name $($r:ident)*] name) => {};
    (@unless [$i:tt] [parent $($r:ident)*] parent) => {};
    (@unless [$i:tt] [traits $($r:ident)*] traits) => {};
    (@unless [$i:tt] [property $($r:ident)*] property) => {};
    (@unless [$i:tt] [properties $($r:ident)*] properties) => {};
    (@unless [$i:tt] [walks_for_references $($r:ident)*] walks_for_references) => {};
    (@unless [$i:tt] [siblings_held $($r:ident)*] siblings_held) => {};
    (@unless [$i:tt] [can_refer_to $($r:ident)*] can_refer_to) => {};
    (@unless [$i:tt] [reference_properties $($r:ident)*] reference_properties) => {};
    (@unless [$i:tt] [resolve_needs_label $($r:ident)*] resolve_needs_label) => {};
    (@unless [$i:tt] [reverse_label $($r:ident)*] reverse_label) => {};
    (@unless [$i:tt] [tree_identities $($r:ident)*] tree_identities) => {};
    (@unless [$i:tt] [property_names $($r:ident)*] property_names) => {};
    (@unless [$i:tt] [resolves_references $($r:ident)*] resolves_references) => {};
    (@unless [$i:tt] [index_lookup $($r:ident)*] index_lookup) => {};
    (@unless [$i:tt] [index_referrers $($r:ident)*] index_referrers) => {};
    (@unless [$i:tt] [non_tree_nodes $($r:ident)*] non_tree_nodes) => {};
    (@unless [$i:tt] [child_host $($r:ident)*] child_host) => {};
    (@unless [$i:tt] [children_named $($r:ident)*] children_named) => {};
    (@unless [$i:tt] [answers_to $($r:ident)*] answers_to) => {};
    (@unless [$i:tt] [has_trait $($r:ident)*] has_trait) => {};
    (@unless [$i:tt] [default_value $($r:ident)*] default_value) => {};
    (@unless [$i:tt] [metadata $($r:ident)*] metadata) => {};
    (@unless [$i:tt] [metadata_keys $($r:ident)*] metadata_keys) => {};
    (@unless [$i:tt] [metadata_catalogue $($r:ident)*] metadata_catalogue) => {};
    (@unless [$i:tt] [aliased_metadata $($r:ident)*] aliased_metadata) => {};
    (@unless [$i:tt] [links $($r:ident)*] links) => {};
    (@unless [$i:tt] [backlinks $($r:ident)*] backlinks) => {};
    (@unless [$i:tt] [link_rows $($r:ident)*] link_rows) => {};
    (@unless [$i:tt] [edge_rows $($r:ident)*] edge_rows) => {};
    (@unless [$i:tt] [graph_bound $($r:ident)*] graph_bound) => {};
    (@unless [$i:tt] [may_hold_below $($r:ident)*] may_hold_below) => {};
    (@unless [$i:tt] [property_withheld $($r:ident)*] property_withheld) => {};
    (@unless [$i:tt] [withheld_properties $($r:ident)*] withheld_properties) => {};
    (@unless [$i:tt] [nodes_withheld $($r:ident)*] nodes_withheld) => {};
    (@unless [$i:tt] [graph_declarations $($r:ident)*] graph_declarations) => {};
    (@unless [$i:tt] [graph_measure $($r:ident)*] graph_measure) => {};
    (@unless [$i:tt] [store_graph_measure $($r:ident)*] store_graph_measure) => {};
    (@unless [$i:tt] [backlink_rows $($r:ident)*] backlink_rows) => {};
    (@unless [$i:tt] [link_rows_by $($r:ident)*] link_rows_by) => {};
    (@unless [$i:tt] [backlink_rows_by $($r:ident)*] backlink_rows_by) => {};
    (@unless [$i:tt] [prefetch_links_by $($r:ident)*] prefetch_links_by) => {};
    // A wrapper that defines its own links defines what a step by
    // one label takes too: the narrowed methods are not forwarded
    // past it, and the trait's defaults read the wrapper's own.
    (@unless [$i:tt] [links $($r:ident)*] link_rows_by) => {};
    (@unless [$i:tt] [link_rows $($r:ident)*] link_rows_by) => {};
    (@unless [$i:tt] [backlinks $($r:ident)*] backlink_rows_by) => {};
    (@unless [$i:tt] [backlink_rows $($r:ident)*] backlink_rows_by) => {};
    (@unless [$i:tt] [prefetch_links $($r:ident)*] prefetch_links_by) => {};
    (@unless [$i:tt] [backlinks_unsupported $($r:ident)*] backlinks_unsupported) => {};
    (@unless [$i:tt] [link_consumed $($r:ident)*] link_consumed) => {};
    (@unless [$i:tt] [resolve $($r:ident)*] resolve) => {};
    (@unless [$i:tt] [external_ref $($r:ident)*] external_ref) => {};
    (@unless [$i:tt] [resolve_fragment $($r:ident)*] resolve_fragment) => {};
    (@unless [$i:tt] [ref_property $($r:ident)*] ref_property) => {};
    (@unless [$i:tt] [ref_label $($r:ident)*] ref_label) => {};
    (@unless [$i:tt] [link_property $($r:ident)*] link_property) => {};
    (@unless [$i:tt] [document_by_ref $($r:ident)*] document_by_ref) => {};
    (@unless [$i:tt] [reverse_resolve $($r:ident)*] reverse_resolve) => {};
    (@unless [$i:tt] [descendants_named $($r:ident)*] descendants_named) => {};
    (@unless [$i:tt] [descendants_where $($r:ident)*] descendants_where) => {};
    (@unless [$i:tt] [select $($r:ident)*] select) => {};
    (@unless [$i:tt] [select_plan $($r:ident)*] select_plan) => {};
    (@unless [$i:tt] [estimate $($r:ident)*] estimate) => {};
    (@unless [$i:tt] [count $($r:ident)*] count) => {};
    (@unless [$i:tt] [row_columns $($r:ident)*] row_columns) => {};
    (@unless [$i:tt] [surface $($r:ident)*] surface) => {};
    (@unless [$i:tt] [judged_by_the_run $($r:ident)*] judged_by_the_run) => {};
    (@unless [$i:tt] [mount_names $($r:ident)*] mount_names) => {};
    (@unless [$i:tt] [children_stand $($r:ident)*] children_stand) => {};
    (@unless [$i:tt] [declared_children $($r:ident)*] declared_children) => {};
    (@unless [$i:tt] [intrinsic $($r:ident)*] intrinsic) => {};
    (@unless [$i:tt] [row_text $($r:ident)*] row_text) => {};
    (@unless [$i:tt] [prefetch_properties $($r:ident)*] prefetch_properties) => {};
    (@unless [$i:tt] [prefetch_links $($r:ident)*] prefetch_links) => {};
    (@unless [$i:tt] [whole_listings $($r:ident)*] whole_listings) => {};
    (@unless [$i:tt] [refresh $($r:ident)*] refresh) => {};
    (@unless [$i:tt] [quantifier_bound $($r:ident)*] quantifier_bound) => {};
    (@unless [$i:tt] [frontier_bound $($r:ident)*] frontier_bound) => {};
    (@unless [$i:tt] [link_property_names $($r:ident)*] link_property_names) => {};
    (@unless [$i:tt] [edge_weights $($r:ident)*] edge_weights) => {};
    (@unless [$i:tt] [acyclic_link $($r:ident)*] acyclic_link) => {};
    (@unless [$i:tt] [provenance $($r:ident)*] provenance) => {};
    (@unless [$i:tt] [has_node $($r:ident)*] has_node) => {};
    (@unless [$i:tt] [prose_between $($r:ident)*] prose_between) => {};
    (@unless [$i:tt] [provenance_list $($r:ident)*] provenance_list) => {};
    (@unless [$i:tt] [elevated $($r:ident)*] elevated) => {};
    (@unless [$i:tt] [elevated_from $($r:ident)*] elevated_from) => {};
    (@unless [$i:tt] [unit_scale $($r:ident)*] unit_scale) => {};
    (@unless [$i:tt] [unit_names $($r:ident)*] unit_names) => {};
    (@unless [$i:tt] [declared_notation $($r:ident)*] declared_notation) => {};
    (@unless [$i:tt] [not_in_notation $($r:ident)*] not_in_notation) => {};
    (@unless [$i:tt] [graft_node $($r:ident)*] graft_node) => {};
    (@unless [$i:tt] [graft_property $($r:ident)*] graft_property) => {};
    (@unless [$i:tt] [graft_text $($r:ident)*] graft_text) => {};
    (@unless [$i:tt] [grafts_on_demand $($r:ident)*] grafts_on_demand) => {};
    (@unless [$i:tt] [form_of $($r:ident)*] form_of) => {};
    // Another method heads the list: look further down.
    (@unless [$i:tt] [$x:ident $($r:ident)*] $m:ident) => {
        $crate::forward_arbor_adapter!(@unless [$i] [$($r)*] $m);
    };
    // Not excepted: forward.
    (@unless [$i:tt] [] $m:ident) => {
        $crate::forward_arbor_adapter!(@fwd [$i] $m);
    };

    // The wrapped adapter, as an expression on `self`.
    (@target $s:ident *) => { (**$s) };
    (@target $s:ident $f:tt) => { $s.$f };

    (@fwd [$i:tt] root) => {
        fn root(&self) -> $crate::NodeId {
            $crate::forward_arbor_adapter!(@target self $i).root()
        }
    };
    (@fwd [$i:tt] children) => {
        fn children(&self, node: $crate::NodeId) -> Vec<$crate::NodeId> {
            $crate::forward_arbor_adapter!(@target self $i).children(node)
        }
    };
    (@fwd [$i:tt] name) => {
        fn name(&self, node: $crate::NodeId) -> Option<String> {
            $crate::forward_arbor_adapter!(@target self $i).name(node)
        }
    };
    (@fwd [$i:tt] parent) => {
        fn parent(&self, node: $crate::NodeId) -> Option<$crate::NodeId> {
            $crate::forward_arbor_adapter!(@target self $i).parent(node)
        }
    };
    (@fwd [$i:tt] traits) => {
        fn traits(&self, node: $crate::NodeId) -> Vec<String> {
            $crate::forward_arbor_adapter!(@target self $i).traits(node)
        }
    };
    (@fwd [$i:tt] property) => {
        fn property(&self, node: $crate::NodeId, name: &str) -> Option<$crate::Value> {
            $crate::forward_arbor_adapter!(@target self $i).property(node, name)
        }
    };
    (@fwd [$i:tt] properties) => {
        fn properties(&self, node: $crate::NodeId) -> Vec<(String, $crate::Value)> {
            $crate::forward_arbor_adapter!(@target self $i).properties(node)
        }
    };
    (@fwd [$i:tt] walks_for_references) => {
        fn walks_for_references(&self) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).walks_for_references()
        }
    };
    (@fwd [$i:tt] siblings_held) => {
        fn siblings_held(&self, parent: $crate::NodeId) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).siblings_held(parent)
        }
    };
    (@fwd [$i:tt] can_refer_to) => {
        fn can_refer_to(&self, source: $crate::NodeId, target: $crate::NodeId) -> Option<bool> {
            $crate::forward_arbor_adapter!(@target self $i).can_refer_to(source, target)
        }
    };
    (@fwd [$i:tt] reference_properties) => {
        fn reference_properties(
            &self,
            source: $crate::NodeId,
            target: $crate::NodeId,
        ) -> Vec<String> {
            $crate::forward_arbor_adapter!(@target self $i).reference_properties(source, target)
        }
    };
    (@fwd [$i:tt] resolve_needs_label) => {
        fn resolve_needs_label(&self, node: $crate::NodeId, property: &str) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).resolve_needs_label(node, property)
        }
    };
    (@fwd [$i:tt] reverse_label) => {
        fn reverse_label(&self, target: $crate::NodeId) -> Option<String> {
            $crate::forward_arbor_adapter!(@target self $i).reverse_label(target)
        }
    };
    (@fwd [$i:tt] tree_identities) => {
        fn tree_identities(&self) -> Vec<(String, $crate::NodeId)> {
            $crate::forward_arbor_adapter!(@target self $i).tree_identities()
        }
    };
    (@fwd [$i:tt] property_names) => {
        fn property_names(&self, node: $crate::NodeId) -> Vec<String> {
            $crate::forward_arbor_adapter!(@target self $i).property_names(node)
        }
    };
    (@fwd [$i:tt] resolves_references) => {
        fn resolves_references(&self) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).resolves_references()
        }
    };
    (@fwd [$i:tt] index_lookup) => {
        fn index_lookup(
            &self,
            scope: &str,
            property: &str,
            value: &$crate::Value,
        ) -> Option<Vec<$crate::NodeId>> {
            $crate::forward_arbor_adapter!(@target self $i).index_lookup(scope, property, value)
        }
    };
    (@fwd [$i:tt] index_referrers) => {
        fn index_referrers(
            &self,
            scope: &str,
            property: &str,
            label: Option<&str>,
            target: $crate::NodeId,
        ) -> Option<Vec<$crate::NodeId>> {
            $crate::forward_arbor_adapter!(@target self $i)
                .index_referrers(scope, property, label, target)
        }
    };
    (@fwd [$i:tt] non_tree_nodes) => {
        fn non_tree_nodes(&self) -> Vec<$crate::NodeId> {
            $crate::forward_arbor_adapter!(@target self $i).non_tree_nodes()
        }
    };
    (@fwd [$i:tt] child_host) => {
        fn child_host(&self, node: $crate::NodeId) -> $crate::NodeId {
            $crate::forward_arbor_adapter!(@target self $i).child_host(node)
        }
    };
    (@fwd [$i:tt] children_named) => {
        fn children_named(&self, node: $crate::NodeId, name: &str) -> Vec<$crate::NodeId> {
            $crate::forward_arbor_adapter!(@target self $i).children_named(node, name)
        }
    };
    (@fwd [$i:tt] answers_to) => {
        fn answers_to(&self, node: $crate::NodeId, name: &str) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).answers_to(node, name)
        }
    };
    (@fwd [$i:tt] has_trait) => {
        fn has_trait(&self, node: $crate::NodeId, name: &str) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).has_trait(node, name)
        }
    };
    (@fwd [$i:tt] default_value) => {
        fn default_value(&self, node: $crate::NodeId) -> Option<$crate::Value> {
            $crate::forward_arbor_adapter!(@target self $i).default_value(node)
        }
    };
    (@fwd [$i:tt] metadata) => {
        fn metadata(&self, node: $crate::NodeId, key: &str) -> Option<$crate::Value> {
            $crate::forward_arbor_adapter!(@target self $i).metadata(node, key)
        }
    };
    (@fwd [$i:tt] metadata_keys) => {
        fn metadata_keys(&self, node: $crate::NodeId) -> Vec<String> {
            $crate::forward_arbor_adapter!(@target self $i).metadata_keys(node)
        }
    };
    (@fwd [$i:tt] metadata_catalogue) => {
        fn metadata_catalogue(&self) -> &'static [&'static str] {
            $crate::forward_arbor_adapter!(@target self $i).metadata_catalogue()
        }
    };
    (@fwd [$i:tt] aliased_metadata) => {
        fn aliased_metadata(&self, node: $crate::NodeId) -> &'static [&'static str] {
            $crate::forward_arbor_adapter!(@target self $i).aliased_metadata(node)
        }
    };
    (@fwd [$i:tt] links) => {
        fn links(&self, node: $crate::NodeId) -> Vec<(String, $crate::NodeId)> {
            $crate::forward_arbor_adapter!(@target self $i).links(node)
        }
    };
    (@fwd [$i:tt] backlinks) => {
        fn backlinks(&self, node: $crate::NodeId) -> Vec<(String, $crate::NodeId)> {
            $crate::forward_arbor_adapter!(@target self $i).backlinks(node)
        }
    };
    (@fwd [$i:tt] link_rows) => {
        fn link_rows(&self, node: $crate::NodeId) -> Vec<(String, $crate::NodeId, Option<$crate::NodeId>)> {
            $crate::forward_arbor_adapter!(@target self $i).link_rows(node)
        }
    };
    (@fwd [$i:tt] edge_rows) => {
        fn edge_rows(&self, node: $crate::NodeId) -> Vec<(String, $crate::NodeId, Option<$crate::NodeId>)> {
            $crate::forward_arbor_adapter!(@target self $i).edge_rows(node)
        }
    };
    (@fwd [$i:tt] graph_bound) => {
        fn graph_bound(&self) -> usize {
            $crate::forward_arbor_adapter!(@target self $i).graph_bound()
        }
    };
    (@fwd [$i:tt] may_hold_below) => {
        fn may_hold_below(&self, node: $crate::NodeId, name: Option<&str>, traits: &[&str]) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).may_hold_below(node, name, traits)
        }
    };
    (@fwd [$i:tt] property_withheld) => {
        fn property_withheld(&self, node: $crate::NodeId, name: &str) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).property_withheld(node, name)
        }
    };
    (@fwd [$i:tt] withheld_properties) => {
        fn withheld_properties(&self) -> Vec<String> {
            $crate::forward_arbor_adapter!(@target self $i).withheld_properties()
        }
    };
    (@fwd [$i:tt] nodes_withheld) => {
        fn nodes_withheld(&self) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).nodes_withheld()
        }
    };
    (@fwd [$i:tt] graph_declarations) => {
        fn graph_declarations(&self) -> Vec<$crate::GraphDeclaration> {
            $crate::forward_arbor_adapter!(@target self $i).graph_declarations()
        }
    };
    (@fwd [$i:tt] graph_measure) => {
        fn graph_measure(&self, scope: &str, step: &str, measure: &str, nodes: &[$crate::NodeId]) -> Option<Vec<$crate::Value>> {
            $crate::forward_arbor_adapter!(@target self $i).graph_measure(scope, step, measure, nodes)
        }
    };
    (@fwd [$i:tt] store_graph_measure) => {
        fn store_graph_measure(&self, scope: &str, step: &str, measure: &str, nodes: &[$crate::NodeId], values: &[$crate::Value]) {
            $crate::forward_arbor_adapter!(@target self $i).store_graph_measure(scope, step, measure, nodes, values)
        }
    };
    (@fwd [$i:tt] backlink_rows) => {
        fn backlink_rows(&self, node: $crate::NodeId) -> Vec<(String, $crate::NodeId, Option<$crate::NodeId>)> {
            $crate::forward_arbor_adapter!(@target self $i).backlink_rows(node)
        }
    };
    (@fwd [$i:tt] backlinks_unsupported) => {
        fn backlinks_unsupported(&self, node: $crate::NodeId, label: Option<&str>) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).backlinks_unsupported(node, label)
        }
    };
    (@fwd [$i:tt] link_consumed) => {
        fn link_consumed(&self, source: $crate::NodeId, label: &str) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).link_consumed(source, label)
        }
    };
    (@fwd [$i:tt] resolve) => {
        fn resolve(
            &self,
            node: $crate::NodeId,
            property: &str,
            hint: Option<&str>,
        ) -> Option<$crate::NodeId> {
            $crate::forward_arbor_adapter!(@target self $i).resolve(node, property, hint)
        }
    };
    (@fwd [$i:tt] external_ref) => {
        fn external_ref(
            &self,
            node: $crate::NodeId,
            property: &str,
            hint: Option<&str>,
        ) -> Option<$crate::ExternalRef> {
            $crate::forward_arbor_adapter!(@target self $i).external_ref(node, property, hint)
        }
    };
    (@fwd [$i:tt] resolve_fragment) => {
        fn resolve_fragment(&self, node: $crate::NodeId, fragment: &str) -> Option<$crate::NodeId> {
            $crate::forward_arbor_adapter!(@target self $i).resolve_fragment(node, fragment)
        }
    };
    (@fwd [$i:tt] ref_property) => {
        fn ref_property(&self, node: $crate::NodeId) -> Option<String> {
            $crate::forward_arbor_adapter!(@target self $i).ref_property(node)
        }
    };
    (@fwd [$i:tt] ref_label) => {
        fn ref_label(&self, node: $crate::NodeId, property: &str) -> Option<String> {
            $crate::forward_arbor_adapter!(@target self $i).ref_label(node, property)
        }
    };
    (@fwd [$i:tt] link_property) => {
        fn link_property(
            &self,
            source: $crate::NodeId,
            label: &str,
            target: $crate::NodeId,
            name: &str,
        ) -> Option<$crate::Value> {
            $crate::forward_arbor_adapter!(@target self $i).link_property(source, label, target, name)
        }
    };
    (@fwd [$i:tt] document_by_ref) => {
        fn document_by_ref(&self, id: &str) -> Option<$crate::NodeId> {
            $crate::forward_arbor_adapter!(@target self $i).document_by_ref(id)
        }
    };
    (@fwd [$i:tt] reverse_resolve) => {
        fn reverse_resolve(
            &self,
            node: $crate::NodeId,
            property: Option<&str>,
            hint: Option<&str>,
        ) -> Option<Vec<$crate::NodeId>> {
            $crate::forward_arbor_adapter!(@target self $i).reverse_resolve(node, property, hint)
        }
    };
    (@fwd [$i:tt] descendants_named) => {
        fn descendants_named(
            &self,
            node: $crate::NodeId,
            name: &str,
        ) -> Option<Vec<($crate::NodeId, usize)>> {
            $crate::forward_arbor_adapter!(@target self $i).descendants_named(node, name)
        }
    };
    (@fwd [$i:tt] descendants_where) => {
        fn descendants_where(
            &self,
            node: $crate::NodeId,
            name: &str,
            property: &str,
            value: &$crate::Value,
        ) -> Option<Vec<($crate::NodeId, usize)>> {
            $crate::forward_arbor_adapter!(@target self $i)
                .descendants_where(node, name, property, value)
        }
    };
    (@fwd [$i:tt] select) => {
        fn select(
            &self,
            from: $crate::NodeId,
            plan: &$crate::adapter::StepPlan<'_>,
        ) -> Option<$crate::adapter::Selection> {
            $crate::forward_arbor_adapter!(@target self $i).select(from, plan)
        }
    };
    (@fwd [$i:tt] select_plan) => {
        fn select_plan(
            &self,
            scope: &[&str],
            plan: &$crate::adapter::StepPlan<'_>,
        ) -> Option<Vec<bool>> {
            $crate::forward_arbor_adapter!(@target self $i).select_plan(scope, plan)
        }
    };
    (@fwd [$i:tt] estimate) => {
        fn estimate(
            &self,
            scope: &[&str],
            plan: &$crate::adapter::StepPlan<'_>,
        ) -> Option<$crate::adapter::Estimate> {
            $crate::forward_arbor_adapter!(@target self $i).estimate(scope, plan)
        }
    };
    (@fwd [$i:tt] count) => {
        fn count(&self, from: $crate::NodeId, plan: &$crate::adapter::StepPlan<'_>) -> Option<usize> {
            $crate::forward_arbor_adapter!(@target self $i).count(from, plan)
        }
    };
    (@fwd [$i:tt] row_columns) => {
        fn row_columns(&self, node: $crate::NodeId) -> Option<Vec<String>> {
            $crate::forward_arbor_adapter!(@target self $i).row_columns(node)
        }
    };
    (@fwd [$i:tt] surface) => {
        fn surface(&self, node: $crate::NodeId) -> Option<$crate::Surface> {
            $crate::forward_arbor_adapter!(@target self $i).surface(node)
        }
    };
    (@fwd [$i:tt] judged_by_the_run) => {
        fn judged_by_the_run(&self, node: $crate::NodeId, name: &str) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).judged_by_the_run(node, name)
        }
    };
    (@fwd [$i:tt] mount_names) => {
        fn mount_names(&self) -> Option<Vec<String>> {
            $crate::forward_arbor_adapter!(@target self $i).mount_names()
        }
    };
    (@fwd [$i:tt] children_stand) => {
        fn children_stand(
            &self,
            node: $crate::NodeId,
        ) -> Option<$crate::adapter::ChildrenStand> {
            $crate::forward_arbor_adapter!(@target self $i).children_stand(node)
        }
    };
    (@fwd [$i:tt] declared_children) => {
        fn declared_children(
            &self,
            node: $crate::NodeId,
        ) -> Option<$crate::adapter::DeclaredChildren> {
            $crate::forward_arbor_adapter!(@target self $i).declared_children(node)
        }
    };
    (@fwd [$i:tt] intrinsic) => {
        fn intrinsic(&self, node: $crate::NodeId) -> $crate::NodeId {
            $crate::forward_arbor_adapter!(@target self $i).intrinsic(node)
        }
    };
    (@fwd [$i:tt] row_text) => {
        fn row_text(&self, node: $crate::NodeId, f: &mut dyn FnMut(&[&str])) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).row_text(node, f)
        }
    };
    (@fwd [$i:tt] prefetch_properties) => {
        fn prefetch_properties(&self, nodes: &[$crate::NodeId], names: &[&str]) {
            $crate::forward_arbor_adapter!(@target self $i).prefetch_properties(nodes, names)
        }
    };
    (@fwd [$i:tt] prefetch_links) => {
        fn prefetch_links(&self, nodes: &[$crate::NodeId], dir: $crate::LinkDir) {
            $crate::forward_arbor_adapter!(@target self $i).prefetch_links(nodes, dir)
        }
    };
    (@fwd [$i:tt] prefetch_links_by) => {
        fn prefetch_links_by(
            &self,
            nodes: &[$crate::NodeId],
            dir: $crate::LinkDir,
            by: $crate::LinkBy<'_>,
        ) {
            $crate::forward_arbor_adapter!(@target self $i).prefetch_links_by(nodes, dir, by)
        }
    };
    (@fwd [$i:tt] link_rows_by) => {
        fn link_rows_by(
            &self,
            node: $crate::NodeId,
            label: &str,
        ) -> Vec<(String, $crate::NodeId, Option<$crate::NodeId>)> {
            $crate::forward_arbor_adapter!(@target self $i).link_rows_by(node, label)
        }
    };
    (@fwd [$i:tt] backlink_rows_by) => {
        fn backlink_rows_by(
            &self,
            node: $crate::NodeId,
            label: &str,
        ) -> Vec<(String, $crate::NodeId, Option<$crate::NodeId>)> {
            $crate::forward_arbor_adapter!(@target self $i).backlink_rows_by(node, label)
        }
    };
    (@fwd [$i:tt] whole_listings) => {
        fn whole_listings(&self) {
            $crate::forward_arbor_adapter!(@target self $i).whole_listings()
        }
    };
    (@fwd [$i:tt] refresh) => {
        fn refresh(&self) {
            $crate::forward_arbor_adapter!(@target self $i).refresh()
        }
    };
    (@fwd [$i:tt] quantifier_bound) => {
        fn quantifier_bound(&self) -> usize {
            $crate::forward_arbor_adapter!(@target self $i).quantifier_bound()
        }
    };
    (@fwd [$i:tt] frontier_bound) => {
        fn frontier_bound(&self) -> usize {
            $crate::forward_arbor_adapter!(@target self $i).frontier_bound()
        }
    };
    (@fwd [$i:tt] link_property_names) => {
        fn link_property_names(
            &self,
            source: $crate::NodeId,
            label: &str,
            target: $crate::NodeId,
        ) -> Vec<String> {
            $crate::forward_arbor_adapter!(@target self $i).link_property_names(source, label, target)
        }
    };
    (@fwd [$i:tt] edge_weights) => {
        fn edge_weights(
            &self,
            source: $crate::NodeId,
            label: &str,
            target: $crate::NodeId,
            row: Option<$crate::NodeId>,
            forward: bool,
        ) -> Vec<$crate::Value> {
            $crate::forward_arbor_adapter!(@target self $i).edge_weights(source, label, target, row, forward)
        }
    };
    (@fwd [$i:tt] acyclic_link) => {
        fn acyclic_link(&self, node: $crate::NodeId, label: &str) -> Option<String> {
            $crate::forward_arbor_adapter!(@target self $i).acyclic_link(node, label)
        }
    };
    (@fwd [$i:tt] provenance) => {
        fn provenance(&self, node: $crate::NodeId) -> $crate::Provenance {
            $crate::forward_arbor_adapter!(@target self $i).provenance(node)
        }
    };
    (@fwd [$i:tt] has_node) => {
        fn has_node(&self, node: $crate::NodeId) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).has_node(node)
        }
    };
    (@fwd [$i:tt] prose_between) => {
        fn prose_between(
            &self,
            start: $crate::NodeId,
            start_at: Option<i64>,
            end: Option<$crate::NodeId>,
            end_at: Option<i64>,
        ) -> Option<String> {
            $crate::forward_arbor_adapter!(@target self $i)
                .prose_between(start, start_at, end, end_at)
        }
    };
    (@fwd [$i:tt] provenance_list) => {
        fn provenance_list(&self, node: $crate::NodeId) -> $crate::ProvenanceList {
            $crate::forward_arbor_adapter!(@target self $i).provenance_list(node)
        }
    };
    (@fwd [$i:tt] elevated) => {
        fn elevated(&self, node: $crate::NodeId) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).elevated(node)
        }
    };
    (@fwd [$i:tt] elevated_from) => {
        fn elevated_from(&self, node: $crate::NodeId) -> $crate::Origins {
            $crate::forward_arbor_adapter!(@target self $i).elevated_from(node)
        }
    };
    (@fwd [$i:tt] declared_notation) => {
        fn declared_notation(&self, node: $crate::NodeId) -> Option<String> {
            $crate::forward_arbor_adapter!(@target self $i).declared_notation(node)
        }
    };
    (@fwd [$i:tt] not_in_notation) => {
        fn not_in_notation(&self, node: $crate::NodeId, name: &str) -> Option<String> {
            $crate::forward_arbor_adapter!(@target self $i).not_in_notation(node, name)
        }
    };
    (@fwd [$i:tt] graft_node) => {
        fn graft_node(
            &self,
            node: $crate::NodeId,
            notation: Option<&str>,
        ) -> Option<Result<$crate::NodeId, $crate::GraftRefusal>> {
            $crate::forward_arbor_adapter!(@target self $i).graft_node(node, notation)
        }
    };
    (@fwd [$i:tt] graft_property) => {
        fn graft_property(
            &self,
            node: $crate::NodeId,
            name: &str,
            notation: &str,
        ) -> Option<Result<$crate::NodeId, $crate::GraftRefusal>> {
            $crate::forward_arbor_adapter!(@target self $i).graft_property(node, name, notation)
        }
    };
    (@fwd [$i:tt] graft_text) => {
        fn graft_text(
            &self,
            text: &str,
            notation: Option<&str>,
        ) -> Option<Result<$crate::NodeId, $crate::GraftRefusal>> {
            $crate::forward_arbor_adapter!(@target self $i).graft_text(text, notation)
        }
    };
    (@fwd [$i:tt] grafts_on_demand) => {
        fn grafts_on_demand(&self) -> bool {
            $crate::forward_arbor_adapter!(@target self $i).grafts_on_demand()
        }
    };
    (@fwd [$i:tt] form_of) => {
        fn form_of(&self, node: NodeId) -> Option<$crate::Form> {
            $crate::forward_arbor_adapter!(@target self $i).form_of(node)
        }
    };
    (@fwd [$i:tt] unit_scale) => {
        fn unit_scale(&self, expr: &str) -> Option<(f64, String)> {
            $crate::forward_arbor_adapter!(@target self $i).unit_scale(expr)
        }
    };
    (@fwd [$i:tt] unit_names) => {
        fn unit_names(&self) -> Vec<String> {
            $crate::forward_arbor_adapter!(@target self $i).unit_names()
        }
    };
}

impl ArborAdapter for Box<dyn ArborAdapter> {
    crate::forward_arbor_adapter!(*);
}

/// Every method of [`ArborAdapter`], in the trait's order: the table
/// [`forward_arbor_adapter!`] forwards, as names.
pub const ARBOR_ADAPTER_METHODS: &[&str] = crate::forward_arbor_adapter!(@methods [@names]);

/// The names of the `fn` items at `indent` within `block`.
fn fn_names<'a>(block: &'a str, indent: &str) -> Vec<&'a str> {
    block
        .lines()
        .filter_map(|l| l.strip_prefix(indent)?.strip_prefix("fn "))
        .map(|rest| {
            rest.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next()
                .unwrap_or_default()
        })
        .collect()
}

/// The methods of [`ArborAdapter`] that the `impl` block opening with
/// the line `head` in `source` does not define, in the trait's order:
/// what a forwarder written by hand leaves to the trait's defaults.
/// The forwarder's own test holds this against the names it leaves on
/// purpose, each with its reason, so a method added to the trait
/// fails that test until it is forwarded or named there. The source
/// is read as `rustfmt` leaves it, the block at the file's top level.
///
/// # Panics
///
/// Where no block in `source` opens with `head`.
#[doc(hidden)]
pub fn methods_left_to_defaults(source: &str, head: &str) -> Vec<&'static str> {
    let Some((_, block)) = source.split_once(head) else {
        panic!("no block opens with `{head}`");
    };
    let block = block.split_once("\n}\n").map_or(block, |(b, _)| b);
    let defined = fn_names(block, "    ");
    ARBOR_ADAPTER_METHODS
        .iter()
        .copied()
        .filter(|m| !defined.contains(m))
        .collect()
}

/// The label a reference declared by `property` gives its edge:
/// the property's name without a trailing `_id` or camel-case `Id`
/// (`manager_id` → `manager`, `authorId` → `author`; spec: A table
/// with foreign keys). A name that is only the suffix (`id`, `_id`)
/// or ends otherwise labels the edge as written.
///
/// `Id` after an underscore is no camel case, and the name is
/// "named without the suffix": `Album_Id` labels its edge by its
/// full name. It lost the `Id` and kept the underscore, `->Album_`
/// (lang's finding of 2026-12-18; whether a suffix in another case
/// is the suffix is its question L34, the owner's).
pub fn reference_label(property: &str) -> &str {
    if let Some(stem) = property.strip_suffix("_id")
        && !stem.is_empty()
    {
        return stem;
    }
    if let Some(stem) = property.strip_suffix("Id")
        && !stem.is_empty()
        && !stem.ends_with('_')
    {
        return stem;
    }
    property
}

/// The labels of one scope's declared references, in declaration
/// order: where two would share a name, the later keeps its full
/// property name.
pub fn reference_labels<'a>(properties: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in properties {
        let label = reference_label(p);
        if out.iter().any(|o| o == label) {
            out.push(p.to_string());
        } else {
            out.push(label.to_string());
        }
    }
    out
}

#[cfg(test)]
mod line {
    /// The label of a reference is its column without a trailing
    /// `_id` or camel-case `Id`, and the full name otherwise (spec: A
    /// table with foreign keys).
    #[test]
    fn a_reference_is_labelled_by_its_column_without_the_suffix() {
        use super::reference_label;
        for (column, label) in [
            ("manager_id", "manager"),
            ("authorId", "author"),
            ("manager", "manager"),
            ("id", "id"),
            ("_id", "_id"),
            ("Id", "Id"),
            // `Id` after an underscore is no camel case: the full
            // name (it was `Album_`)
            ("Album_Id", "Album_Id"),
            // a suffix in capitals is none of the two the text names
            ("ALBUM_ID", "ALBUM_ID"),
            ("AlbumID", "AlbumID"),
        ] {
            assert_eq!(reference_label(column), label, "{column}");
        }
    }

    use super::*;

    /// In the line a name that holds one of the line's marks stands
    /// in quotes, and nothing else moves (ruling AS125).
    #[test]
    fn a_name_that_holds_a_mark_is_quoted_in_the_line() {
        for (written, in_the_line) in [
            // no mark: as it is
            ("/lib/books/2", "/lib/books/2"),
            ("/", "/"),
            ("/row[3]", "/row[3]"),
            // a kaiv table's name, with an ordinal, under a mount
            ("/@hosts/0/name", "/\"@hosts\"/0/name"),
            ("/h/@hosts/0", "/h/\"@hosts\"/0"),
            ("/x/@t[2]/y", "/x/\"@t\"[2]/y"),
            // each of the four marks
            ("/a#1/b", "/\"a#1\"/b"),
            ("/a;b", "/\"a;b\""),
            ("/a×b/c", "/\"a×b\"/c"),
            // a name in quotes already is kept, a mark inside it too,
            // and an escaped quote does not end it
            ("/\"a b\"/c", "/\"a b\"/c"),
            ("/\"a@b\"/c", "/\"a@b\"/c"),
            ("/\"a\\\"@b\"[2]/@c", "/\"a\\\"@b\"[2]/\"@c\""),
            // into a grafted document
            ("/d/notes.kaiv!/@hosts/0", "/d/notes.kaiv!/\"@hosts\"/0"),
            // an identifier: steps with no leading slash
            ("books/2", "books/2"),
            ("users/ada@example.org", "users/\"ada@example.org\""),
        ] {
            assert_eq!(in_line(written), in_the_line, "{written}");
        }
    }

    #[test]
    fn the_line_of_an_entry() {
        let entry = Provenance {
            source: Some("h".to_string()),
            path: Some("/@hosts/0/name".to_string()),
            instant: Some((1_785_247_200, 0, Some(0))),
            dpid: Some("hosts/a@b".to_string()),
            ..Provenance::default()
        };
        // the source's name, a colon, the path under the source
        assert_eq!(
            entry.canonical().as_deref(),
            Some("?h:/\"@hosts\"/0/name@2026-07-28T14:00:00Z#hosts/\"a@b\"")
        );
        // the path and the locator are as the parser's rule has them
        assert_eq!(entry.locator().as_deref(), Some("/h/@hosts/0/name"));
        // a source's own root, and a source the run gave no name
        let root = Provenance {
            source: Some("h".to_string()),
            ..Provenance::default()
        };
        assert_eq!(root.canonical().as_deref(), Some("?h:/"));
        let unnamed = Provenance {
            path: Some("/row[2]".to_string()),
            ..Provenance::default()
        };
        assert_eq!(unnamed.canonical().as_deref(), Some("?/row[2]"));
        // an entry that stands for many
        let many = Provenance {
            path: Some("/@hosts".to_string()),
            count: Some(2000),
            at_most: Some(true),
            ..Provenance::default()
        };
        assert_eq!(many.canonical().as_deref(), Some("?/\"@hosts\"×≤2000"));
        let many_of_a_source = Provenance {
            source: Some("big".to_string()),
            path: Some("/".to_string()),
            count: Some(10000),
            at_most: Some(false),
            ..Provenance::default()
        };
        assert_eq!(
            many_of_a_source.canonical().as_deref(),
            Some("?big:/×10000")
        );
        // The digests, each after its mark and each at most once,
        // node, ancestry, subtree: after the identifier, after the
        // instant where the entry has no identifier, and after the
        // place where it has neither. A digest is its 64 characters
        // with no word before them.
        const NODE: &str = "9bc05ec3342333ff548297ff395d96e1f0fa414cd6456ed3c26aa88ca1eafba9";
        const ANCESTRY: &str = "58ece926295a8c433f412d2e7d9fa494921dfd535d62924e45985fca4fe438d8";
        const SUBTREE: &str = "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a";
        let all = |entry: &Provenance| Provenance {
            node_digest: Some(NODE.to_string()),
            ancestry_digest: Some(ANCESTRY.to_string()),
            subtree_digest: Some(SUBTREE.to_string()),
            ..entry.clone()
        };
        assert_eq!(
            all(&entry).canonical().expect("a line"),
            format!(
                "?h:/\"@hosts\"/0/name@2026-07-28T14:00:00Z#hosts/\"a@b\"*{NODE}**{ANCESTRY}\
                 ***{SUBTREE}"
            )
        );
        let ancestry = |entry: &Provenance| {
            Provenance {
                ancestry_digest: Some(ANCESTRY.to_string()),
                ..entry.clone()
            }
            .canonical()
            .expect("a line")
        };
        let no_dpid = Provenance {
            dpid: None,
            ..entry.clone()
        };
        assert_eq!(
            ancestry(&no_dpid),
            format!("?h:/\"@hosts\"/0/name@2026-07-28T14:00:00Z**{ANCESTRY}")
        );
        let read = Provenance {
            path: Some("/row[2]".to_string()),
            field: Some("title".to_string()),
            ..Provenance::default()
        };
        assert_eq!(ancestry(&read), format!("?/row[2]::title**{ANCESTRY}"));
        // two entries, each with its own, under one question mark
        assert_eq!(
            Provenance::canonical_list(&[
                Provenance {
                    ancestry_digest: Some(ANCESTRY.to_string()),
                    ..read.clone()
                },
                read.clone(),
            ])
            .as_deref(),
            Some(format!("?/row[2]::title**{ANCESTRY};/row[2]::title").as_str())
        );
        // an entry that stands for many writes its place and its
        // count, as before
        assert_eq!(
            all(&many).canonical().expect("a line"),
            "?/\"@hosts\"×≤2000"
        );
        // An entry that names no place, of a layer of digests alone:
        // no question mark, the instant and the digests.
        let digests_alone = Provenance {
            instant: Some((1_785_247_200, 0, Some(0))),
            node_digest: Some(NODE.to_string()),
            ..Provenance::default()
        };
        assert_eq!(
            digests_alone.canonical().expect("a line"),
            format!("@2026-07-28T14:00:00Z*{NODE}")
        );
        // (two such entries that write alike are two in the line)
        assert_eq!(
            Provenance::canonical_list(&[digests_alone.clone(), digests_alone]).as_deref(),
            Some(format!("@2026-07-28T14:00:00Z*{NODE};@2026-07-28T14:00:00Z*{NODE}").as_str())
        );
        // a name that holds a mark stands in quotes, a star among them
        let starred = Provenance {
            path: Some("/a*b/1".to_string()),
            ..Provenance::default()
        };
        assert_eq!(starred.canonical().as_deref(), Some("?/\"a*b\"/1"));
    }

    /// A string read back is the entries it was written from, with
    /// the parts it holds: `decode(provenance)`.
    #[test]
    fn a_string_reads_back_into_its_entries() {
        const NODE: &str = "9bc05ec3342333ff548297ff395d96e1f0fa414cd6456ed3c26aa88ca1eafba9";
        const SUBTREE: &str = "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a";
        let entries = vec![
            Provenance {
                source: Some("lib".to_string()),
                path: Some("/@hosts/0/name".to_string()),
                field: Some("title".to_string()),
                instant: Some((1_785_247_200, 0, Some(0))),
                // (a part of a key as a step writes it, in its quotes)
                dpid: Some("hosts/\"a@b\"".to_string()),
                node_digest: Some(NODE.to_string()),
                subtree_digest: Some(SUBTREE.to_string()),
                ..Provenance::default()
            },
            // a source's own root, a name that holds a colon
            Provenance {
                source: Some("a:b".to_string()),
                path: Some("/".to_string()),
                ..Provenance::default()
            },
            // no source, a step that a path writes in quotes and one
            // with an ordinal, and an identifier whose step the
            // string alone puts in quotes, for the mark it holds
            Provenance {
                path: Some("/\"shelf name\"/row[2]".to_string()),
                field: Some("first name".to_string()),
                dpid: Some("@log/7".to_string()),
                ..Provenance::default()
            },
            // an entry that stands for many
            Provenance {
                source: Some("big".to_string()),
                path: Some("/".to_string()),
                count: Some(10000),
                at_most: Some(true),
                ..Provenance::default()
            },
        ];
        let line = Provenance::canonical_list(&entries).expect("a line");
        assert_eq!(
            line,
            format!(
                "?lib:/\"@hosts\"/0/name::title@2026-07-28T14:00:00Z#hosts/\"a@b\"*{NODE}***{SUBTREE};\
                 \"a:b\":/;/\"shelf name\"/row[2]::\"first name\"#\"@log\"/7;big:/×≤10000"
            )
        );
        assert_eq!(Provenance::read_list(&line), Some(entries));
        // digests alone, with no question mark
        let alone = Provenance {
            instant: Some((1_785_247_200, 0, Some(0))),
            node_digest: Some(NODE.to_string()),
            ..Provenance::default()
        };
        assert_eq!(
            Provenance::read_list(&format!("@2026-07-28T14:00:00Z*{NODE}")),
            Some(vec![alone])
        );
        // an entry that stands for many with no place: its count alone
        let many_alone = Provenance {
            count: Some(12),
            at_most: Some(false),
            ..Provenance::default()
        };
        assert_eq!(many_alone.canonical().as_deref(), Some("×12"));
        assert_eq!(Provenance::read_list("×12"), Some(vec![many_alone]));
        // what is no provenance string
        for text in [
            "",
            "?",
            "?lib",
            "?lib:books",
            "?/a@yesterday",
            "?/a*1234",
            &format!("?/a***{SUBTREE}*{NODE}"),
            "?/a×",
            "?/a;",
            "?/\"a",
        ] {
            assert_eq!(Provenance::read_list(text), None, "{text}");
        }
    }
}

#[cfg(test)]
mod forwarding {
    use super::*;

    /// The macro's method table is the trait's method list — a
    /// method added to `ArborAdapter` without a forwarding arm would
    /// otherwise answer with the trait default inside every wrapper.
    #[test]
    fn the_macro_lists_every_trait_method() {
        let src = include_str!("adapter.rs");
        let trait_src = &src[src.find("pub trait ArborAdapter {").unwrap()..];
        let trait_src = &trait_src[..trait_src.find("\n}\n").unwrap()];
        let in_trait = fn_names(trait_src, "    ");

        assert_eq!(
            ARBOR_ADAPTER_METHODS, in_trait,
            "the forwarding table drifted from the trait"
        );

        let macro_src = &src[src.find("macro_rules! forward_arbor_adapter").unwrap()..];
        let macro_src = &macro_src[..macro_src.find("\n}\n").unwrap()];
        for m in &in_trait {
            assert!(
                macro_src.contains(&format!(
                    "(@unless [$i:tt] [{m} $($r:ident)*] {m}) => {{}};"
                )),
                "no except arm for {m}"
            );
            assert!(
                macro_src.contains(&format!("(@fwd [$i:tt] {m}) => {{")),
                "no forwarding arm for {m}"
            );
        }
    }

    /// Answers every method distinctively, so a wrapper that
    /// forwards one method to another (or to the default) is caught.
    struct Probe;

    fn n(k: u64) -> NodeId {
        NodeId(k)
    }

    fn int(v: &Value) -> u64 {
        match v {
            Value::Int(i) => *i as u64,
            _ => 0,
        }
    }

    impl ArborAdapter for Probe {
        fn root(&self) -> NodeId {
            n(1)
        }
        fn children(&self, node: NodeId) -> Vec<NodeId> {
            vec![n(node.0 * 10)]
        }
        fn name(&self, node: NodeId) -> Option<String> {
            Some(format!("name{}", node.0))
        }
        fn parent(&self, node: NodeId) -> Option<NodeId> {
            Some(n(node.0 + 100))
        }
        fn traits(&self, node: NodeId) -> Vec<String> {
            vec![format!("trait{}", node.0)]
        }
        fn property(&self, node: NodeId, name: &str) -> Option<Value> {
            Some(Value::Str(format!("prop:{}:{name}", node.0)))
        }
        fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
            vec![(format!("p{}", node.0), Value::Int(node.0 as i64))]
        }
        fn walks_for_references(&self) -> bool {
            true
        }
        fn siblings_held(&self, parent: NodeId) -> bool {
            parent.0 == 2
        }
        fn can_refer_to(&self, source: NodeId, target: NodeId) -> Option<bool> {
            Some(source.0 < target.0)
        }
        fn reference_properties(&self, source: NodeId, target: NodeId) -> Vec<String> {
            vec![format!("rp{}-{}", source.0, target.0)]
        }
        fn resolve_needs_label(&self, node: NodeId, property: &str) -> bool {
            node.0 == 7 && property == "x"
        }
        fn reverse_label(&self, target: NodeId) -> Option<String> {
            Some(format!("rl{}", target.0))
        }
        fn tree_identities(&self) -> Vec<(String, NodeId)> {
            vec![("tree".into(), n(42))]
        }
        fn property_names(&self, node: NodeId) -> Vec<String> {
            vec![format!("pn{}", node.0)]
        }
        fn resolves_references(&self) -> bool {
            false
        }
        fn index_lookup(&self, scope: &str, property: &str, value: &Value) -> Option<Vec<NodeId>> {
            Some(vec![
                n((scope.len() + property.len()) as u64),
                n(int(value)),
            ])
        }
        fn index_referrers(
            &self,
            scope: &str,
            property: &str,
            label: Option<&str>,
            target: NodeId,
        ) -> Option<Vec<NodeId>> {
            Some(vec![n(
                (scope.len() + property.len() + label.map_or(0, str::len)) as u64 + target.0,
            )])
        }
        fn non_tree_nodes(&self) -> Vec<NodeId> {
            vec![n(99)]
        }
        fn child_host(&self, node: NodeId) -> NodeId {
            n(node.0 + 1000)
        }
        fn children_named(&self, node: NodeId, name: &str) -> Vec<NodeId> {
            vec![n(node.0 + name.len() as u64)]
        }
        fn answers_to(&self, node: NodeId, name: &str) -> bool {
            node.0 == 3 && name == "alias"
        }
        fn has_trait(&self, node: NodeId, name: &str) -> bool {
            node.0 == 4 && name == "talias"
        }
        fn not_in_notation(&self, node: NodeId, name: &str) -> Option<String> {
            Some(format!("unread:{}:{name}", node.0))
        }
        fn graft_node(
            &self,
            node: NodeId,
            notation: Option<&str>,
        ) -> Option<Result<NodeId, GraftRefusal>> {
            Some(match notation {
                Some(n) => Ok(NodeId(node.0 + n.len() as u64)),
                None => Err(GraftRefusal::Refused(format!("node:{}", node.0))),
            })
        }
        fn graft_property(
            &self,
            node: NodeId,
            name: &str,
            notation: &str,
        ) -> Option<Result<NodeId, GraftRefusal>> {
            Some(Err(GraftRefusal::NotWritten {
                notation: notation.to_string(),
                text: format!("{}:{name}", node.0),
            }))
        }
        fn default_value(&self, node: NodeId) -> Option<Value> {
            Some(Value::Int(-(node.0 as i64)))
        }
        fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
            Some(Value::Str(format!("meta:{}:{key}", node.0)))
        }
        fn metadata_keys(&self, node: NodeId) -> Vec<String> {
            vec![format!("k{}", node.0)]
        }
        fn metadata_catalogue(&self) -> &'static [&'static str] {
            &["k"]
        }
        fn aliased_metadata(&self, node: NodeId) -> &'static [&'static str] {
            if node.0 == 5 { &["size"] } else { &["other"] }
        }
        fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
            vec![("link".into(), n(node.0 + 2))]
        }
        fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
            vec![("back".into(), n(node.0 + 3))]
        }
        fn backlinks_unsupported(&self, node: NodeId, label: Option<&str>) -> bool {
            node.0 == 2 && label == Some("lbl")
        }
        fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
            Some(n(node.0
                + property.len() as u64
                + hint.map_or(0, |h| h.len() as u64)))
        }
        fn external_ref(
            &self,
            node: NodeId,
            property: &str,
            hint: Option<&str>,
        ) -> Option<ExternalRef> {
            Some(ExternalRef {
                document: format!("doc{}:{property}", node.0),
                within: hint.map(str::to_string),
            })
        }
        fn resolve_fragment(&self, node: NodeId, fragment: &str) -> Option<NodeId> {
            Some(n(node.0 + fragment.len() as u64 + 7))
        }
        fn ref_property(&self, node: NodeId) -> Option<String> {
            Some(format!("href{}", node.0))
        }
        fn ref_label(&self, node: NodeId, property: &str) -> Option<String> {
            Some(format!("rel{}:{property}", node.0))
        }
        fn link_property(
            &self,
            source: NodeId,
            label: &str,
            target: NodeId,
            name: &str,
        ) -> Option<Value> {
            Some(Value::Str(format!(
                "{}-{label}-{}-{name}",
                source.0, target.0
            )))
        }
        fn document_by_ref(&self, id: &str) -> Option<NodeId> {
            Some(n(id.len() as u64 + 50))
        }
        fn reverse_resolve(
            &self,
            node: NodeId,
            property: Option<&str>,
            hint: Option<&str>,
        ) -> Option<Vec<NodeId>> {
            Some(vec![n(node.0
                + property.map_or(0, |p| p.len() as u64) * 2
                + hint.map_or(0, |h| h.len() as u64) * 3)])
        }
        fn descendants_named(&self, node: NodeId, name: &str) -> Option<Vec<(NodeId, usize)>> {
            Some(vec![(n(node.0 + 9), name.len())])
        }
        fn descendants_where(
            &self,
            node: NodeId,
            name: &str,
            property: &str,
            value: &Value,
        ) -> Option<Vec<(NodeId, usize)>> {
            Some(vec![(n(node.0 + int(value)), name.len() + property.len())])
        }
        fn select(&self, from: NodeId, plan: &StepPlan<'_>) -> Option<Selection> {
            Some(Selection {
                nodes: vec![(n(from.0 + plan.conjuncts.len() as u64 + 1), 3)],
                applied: vec![true; plan.conjuncts.len()],
            })
        }
        fn select_plan(&self, scope: &[&str], plan: &StepPlan<'_>) -> Option<Vec<bool>> {
            Some(vec![scope.len() == 1; plan.conjuncts.len()])
        }
        fn estimate(&self, scope: &[&str], plan: &StepPlan<'_>) -> Option<Estimate> {
            Some(Estimate {
                nodes: (scope.len() as u64, plan.conjuncts.len() as u64 + 9),
                bytes: None,
                requests: Some(1),
                latency: Latency::Local,
                confidence: Confidence::Bound,
            })
        }
        fn count(&self, from: NodeId, plan: &StepPlan<'_>) -> Option<usize> {
            Some(from.0 as usize + plan.conjuncts.len() + 40)
        }
        fn prefetch_properties(&self, nodes: &[NodeId], names: &[&str]) {
            PREFETCHED.with(|p| p.set(nodes.len() * 100 + names.len()));
        }
        fn prefetch_links(&self, nodes: &[NodeId], dir: LinkDir) {
            PREFETCHED.with(|p| p.set(nodes.len() * 10 + matches!(dir, LinkDir::In) as usize));
        }
        fn prefetch_links_by(&self, nodes: &[NodeId], dir: LinkDir, by: LinkBy<'_>) {
            let named = match by {
                LinkBy::Label(l) => l.len(),
                LinkBy::Property(p) => 100 + p.len(),
            };
            PREFETCHED.with(|p| {
                p.set(nodes.len() * 1000 + named * 2 + matches!(dir, LinkDir::In) as usize)
            });
        }
        fn link_rows_by(&self, node: NodeId, label: &str) -> Vec<(String, NodeId, Option<NodeId>)> {
            vec![(format!("out:{label}"), n(node.0 + 31), None)]
        }
        fn backlink_rows_by(
            &self,
            node: NodeId,
            label: &str,
        ) -> Vec<(String, NodeId, Option<NodeId>)> {
            vec![(format!("in:{label}"), n(node.0 + 37), Some(n(3)))]
        }
        fn quantifier_bound(&self) -> usize {
            77
        }
        fn frontier_bound(&self) -> usize {
            777
        }
        fn link_property_names(&self, source: NodeId, _label: &str, target: NodeId) -> Vec<String> {
            vec![format!("w{}_{}", source.0, target.0)]
        }
        fn provenance(&self, node: NodeId) -> Provenance {
            Provenance {
                source: Some(format!("src{}", node.0)),
                ..Default::default()
            }
        }
        fn has_node(&self, node: NodeId) -> bool {
            node.0 == 8
        }
        fn prose_between(
            &self,
            start: NodeId,
            start_at: Option<i64>,
            end: Option<NodeId>,
            end_at: Option<i64>,
        ) -> Option<String> {
            Some(format!(
                "{}@{start_at:?}..{:?}@{end_at:?}",
                start.0,
                end.map(|e| e.0)
            ))
        }
        fn provenance_list(&self, node: NodeId) -> ProvenanceList {
            ProvenanceList {
                entries: vec![self.provenance(node)],
                elided: node.0 as u32,
            }
        }
        fn elevated(&self, node: NodeId) -> bool {
            node.0 == 2
        }
        fn elevated_from(&self, node: NodeId) -> crate::Origins {
            crate::Origins {
                more: node.0 as u32,
                ..Default::default()
            }
        }
        fn unit_scale(&self, expr: &str) -> Option<(f64, String)> {
            Some((expr.len() as f64, format!("scale:{expr}")))
        }
        fn unit_names(&self) -> Vec<String> {
            vec!["probe".to_string()]
        }
        fn acyclic_link(&self, node: NodeId, label: &str) -> Option<String> {
            Some(format!("promised:{}:{label}", node.0))
        }
        fn link_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
            vec![("row".into(), n(node.0 + 41), Some(n(4)))]
        }
        fn edge_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
            vec![("edge".into(), n(node.0 + 43), Some(n(5)))]
        }
        fn backlink_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
            vec![("backrow".into(), n(node.0 + 47), None)]
        }
        fn link_consumed(&self, source: NodeId, label: &str) -> bool {
            source.0 == 2 && label == "lbl"
        }
        fn may_hold_below(&self, node: NodeId, name: Option<&str>, traits: &[&str]) -> bool {
            !(node.0 == 2 && name == Some("abc") && traits == ["t"])
        }
        fn surface(&self, node: NodeId) -> Option<Surface> {
            Some(Surface {
                container: format!("/c{}", node.0),
                ..Default::default()
            })
        }
        fn judged_by_the_run(&self, node: NodeId, name: &str) -> bool {
            !(node.0 == 2 && name == "nm")
        }
        fn mount_names(&self) -> Option<Vec<String>> {
            Some(vec!["m".to_string()])
        }
        fn children_stand(&self, node: NodeId) -> Option<ChildrenStand> {
            (node.0 == 2).then_some(ChildrenStand::Unordered)
        }

        fn declared_children(&self, node: NodeId) -> Option<DeclaredChildren> {
            Some(DeclaredChildren {
                one: "child",
                many: "children",
                names: vec![format!("child{}", node.0)],
            })
        }
        fn row_columns(&self, node: NodeId) -> Option<Vec<String>> {
            Some(vec![format!("col{}", node.0)])
        }
        fn intrinsic(&self, node: NodeId) -> NodeId {
            n(node.0 + 2000)
        }
        fn row_text(&self, node: NodeId, f: &mut dyn FnMut(&[&str])) -> bool {
            f(&["cell", &node.0.to_string()]);
            node.0 == 2
        }
        fn whole_listings(&self) {
            TOLD.with(|t| t.set(t.get() + 1));
        }
        fn refresh(&self) {
            TOLD.with(|t| t.set(t.get() + 10));
        }
        fn edge_weights(
            &self,
            source: NodeId,
            label: &str,
            target: NodeId,
            row: Option<NodeId>,
            forward: bool,
        ) -> Vec<Value> {
            vec![
                Value::Int((source.0 + target.0 * 10 + row.map_or(0, |r| r.0) * 100) as i64),
                Value::Str(format!("{label}:{forward}")),
            ]
        }
        fn property_withheld(&self, node: NodeId, name: &str) -> bool {
            node.0 == 2 && name == "k"
        }
        fn withheld_properties(&self) -> Vec<String> {
            vec!["held".to_string()]
        }
        fn nodes_withheld(&self) -> bool {
            true
        }
        fn graph_bound(&self) -> usize {
            7777
        }
        fn graph_declarations(&self) -> Vec<crate::graph::edges::GraphDeclaration> {
            vec![crate::graph::edges::GraphDeclaration {
                scope: "/s".into(),
                step: "->*".into(),
                measures: vec!["rank".into()],
            }]
        }
        fn graph_measure(
            &self,
            scope: &str,
            step: &str,
            measure: &str,
            nodes: &[NodeId],
        ) -> Option<Vec<Value>> {
            Some(vec![Value::Int(
                (scope.len() + step.len() * 10 + measure.len() * 100 + nodes.len() * 1000) as i64,
            )])
        }
        fn store_graph_measure(
            &self,
            scope: &str,
            step: &str,
            measure: &str,
            nodes: &[NodeId],
            values: &[Value],
        ) {
            TOLD.with(|t| {
                t.set(
                    scope.len()
                        + step.len() * 10
                        + measure.len() * 100
                        + nodes.len() * 1000
                        + values.len() * 10000,
                )
            });
        }
        fn declared_notation(&self, node: NodeId) -> Option<String> {
            Some(format!("notation{}", node.0))
        }
        fn graft_text(
            &self,
            text: &str,
            notation: Option<&str>,
        ) -> Option<Result<NodeId, GraftRefusal>> {
            Some(match notation {
                Some(n) => Ok(NodeId((text.len() + n.len()) as u64)),
                None => Err(GraftRefusal::Refused(format!("text:{text}"))),
            })
        }
        fn grafts_on_demand(&self) -> bool {
            true
        }
        fn form_of(&self, node: NodeId) -> Option<crate::Form> {
            (node.0 == 2).then(|| crate::Form::Pipeline(Vec::new()))
        }
    }

    thread_local! {
        static PREFETCHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// What the probe was told by a method that answers nothing.
        static TOLD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Every method of `w` answers as `Probe` does, except those in
    /// `except`, which the wrapper defines itself.
    fn assert_forwards(w: &dyn ArborAdapter, except: &[&str]) {
        let p = Probe;
        let v = Value::Int(6);
        macro_rules! same {
            ($m:ident $(, $a:expr)*) => {
                if !except.contains(&stringify!($m)) {
                    assert_eq!(w.$m($($a),*), p.$m($($a),*), stringify!($m));
                }
            };
        }
        same!(root);
        same!(children, n(2));
        same!(name, n(2));
        same!(parent, n(2));
        same!(traits, n(2));
        same!(property, n(2), "k");
        same!(properties, n(2));
        same!(walks_for_references);
        same!(siblings_held, n(2));
        same!(siblings_held, n(3));
        same!(can_refer_to, n(2), n(3));
        same!(reference_properties, n(2), n(3));
        same!(resolve_needs_label, n(7), "x");
        same!(reverse_label, n(2));
        same!(tree_identities);
        same!(property_names, n(2));
        same!(resolves_references);
        same!(index_lookup, "s", "pp", &v);
        same!(index_referrers, "s", "pp", Some("lbl"), n(2));
        same!(non_tree_nodes);
        same!(child_host, n(2));
        same!(children_named, n(2), "abc");
        same!(answers_to, n(3), "alias");
        same!(has_trait, n(4), "talias");
        same!(default_value, n(2));
        same!(metadata, n(2), "key");
        same!(metadata_keys, n(2));
        same!(metadata_catalogue);
        same!(aliased_metadata, n(5));
        same!(links, n(2));
        same!(backlinks, n(2));
        same!(backlinks_unsupported, n(2), Some("lbl"));
        same!(backlinks_unsupported, n(2), None);
        same!(resolve, n(2), "pp", Some("h"));
        same!(external_ref, n(2), "pp", Some("frag"));
        same!(resolve_fragment, n(2), "frag");
        same!(ref_property, n(2));
        same!(ref_label, n(2), "pp");
        same!(link_property, n(2), "lbl", n(3), "nm");
        same!(document_by_ref, "id");
        same!(reverse_resolve, n(2), Some("pp"), Some("h"));
        same!(descendants_named, n(2), "abc");
        same!(descendants_where, n(2), "abc", "pp", &v);
        let plan = StepPlan {
            traits: Vec::new(),
            cap: Default::default(),
            axis: PlanAxis::Descendant,
            name: Some("abc"),
            conjuncts: vec![Conjunct::Equals("pp", &v)],
            limit: None,
            order: None,
        };
        if !except.contains(&"select") {
            assert_eq!(
                w.select(n(2), &plan).map(|s| s.nodes),
                p.select(n(2), &plan).map(|s| s.nodes),
                "select"
            );
        }
        same!(count, n(2), &plan);
        same!(select_plan, &["t"], &plan);
        same!(estimate, &["t"], &plan);
        if !except.contains(&"prefetch_properties") {
            PREFETCHED.with(|p| p.set(0));
            w.prefetch_properties(&[n(1), n(2), n(3)], &["a", "b"]);
            assert_eq!(PREFETCHED.with(|p| p.get()), 302, "prefetch_properties");
        }
        if !except.contains(&"prefetch_links") {
            PREFETCHED.with(|c| c.set(0));
            w.prefetch_links(&[n(1), n(2)], LinkDir::In);
            assert_eq!(PREFETCHED.with(|c| c.get()), 21, "prefetch_links");
        }
        if !except.contains(&"prefetch_links_by") {
            PREFETCHED.with(|c| c.set(0));
            w.prefetch_links_by(&[n(1), n(2)], LinkDir::In, LinkBy::Label("boss"));
            assert_eq!(
                PREFETCHED.with(|c| c.get()),
                2009,
                "prefetch_links_by a label"
            );
            w.prefetch_links_by(&[n(1)], LinkDir::Out, LinkBy::Property("id"));
            assert_eq!(
                PREFETCHED.with(|c| c.get()),
                1204,
                "prefetch_links_by a property"
            );
        }
        same!(link_rows_by, n(2), "lbl");
        same!(backlink_rows_by, n(2), "lbl");
        same!(quantifier_bound);
        same!(frontier_bound);
        same!(link_property_names, n(1), "e", n(2));
        same!(edge_weights, n(1), "e", n(2), None, true);
        same!(acyclic_link, n(2), "e");
        same!(provenance, n(2));
        same!(has_node, n(8));
        same!(has_node, n(9));
        same!(prose_between, n(2), Some(4), Some(n(3)), None);
        same!(prose_between, n(2), None, None, None);
        same!(provenance_list, n(2));
        same!(elevated, n(2));
        same!(elevated, n(3));
        same!(elevated_from, n(2));
        same!(unit_scale, "km");
        same!(unit_names);
        same!(not_in_notation, n(2), "json");
        same!(graft_node, n(2), Some("json"));
        same!(graft_node, n(2), None);
        same!(graft_property, n(2), "col", "json");
        same!(link_rows, n(2));
        same!(edge_rows, n(2));
        same!(backlink_rows, n(2));
        same!(link_consumed, n(2), "lbl");
        same!(link_consumed, n(3), "lbl");
        same!(may_hold_below, n(2), Some("abc"), &["t"]);
        same!(may_hold_below, n(3), None, &[]);
        same!(surface, n(2));
        same!(judged_by_the_run, n(2), "nm");
        same!(judged_by_the_run, n(3), "nm");
        same!(mount_names);
        same!(children_stand, n(2));
        same!(children_stand, n(3));
        same!(declared_children, n(2));
        same!(row_columns, n(2));
        same!(intrinsic, n(2));
        if !except.contains(&"row_text") {
            let read = |a: &dyn ArborAdapter, node: NodeId| {
                let mut cells: Vec<String> = Vec::new();
                let whole = a.row_text(node, &mut |row| {
                    cells.extend(row.iter().map(|c| c.to_string()))
                });
                (whole, cells)
            };
            assert_eq!(read(w, n(2)), read(&p, n(2)), "row_text");
            assert_eq!(read(w, n(3)), read(&p, n(3)), "row_text");
        }
        if !except.contains(&"whole_listings") {
            TOLD.with(|t| t.set(0));
            w.whole_listings();
            assert_eq!(TOLD.with(|t| t.get()), 1, "whole_listings");
        }
        if !except.contains(&"refresh") {
            TOLD.with(|t| t.set(0));
            w.refresh();
            assert_eq!(TOLD.with(|t| t.get()), 10, "refresh");
        }
        same!(property_withheld, n(2), "k");
        same!(property_withheld, n(3), "k");
        same!(withheld_properties);
        same!(nodes_withheld);
        same!(graph_bound);
        same!(graph_declarations);
        same!(graph_measure, "s", "st", "msr", &[n(1), n(2)]);
        if !except.contains(&"store_graph_measure") {
            TOLD.with(|t| t.set(0));
            w.store_graph_measure("s", "st", "msr", &[n(1), n(2)], std::slice::from_ref(&v));
            assert_eq!(TOLD.with(|t| t.get()), 12321, "store_graph_measure");
        }
        same!(declared_notation, n(2));
        same!(graft_text, "txt", Some("json"));
        same!(graft_text, "txt", None);
        same!(grafts_on_demand);
        if !except.contains(&"form_of") {
            let text = |a: &dyn ArborAdapter, node: NodeId| a.form_of(node).map(|f| f.text());
            assert_eq!(text(w, n(2)), text(&p, n(2)), "form_of");
            assert_eq!(text(w, n(3)), text(&p, n(3)), "form_of");
        }
    }

    #[test]
    fn every_wrapper_forwards_every_method() {
        let p = Probe;
        let b: Box<dyn ArborAdapter> = Box::new(Probe);
        assert_forwards(&b, &[]);

        let s = crate::graph::source::Sourced {
            inner: Probe,
            encoding: "utf-8".into(),
            replaced: 0,
        };
        assert_forwards(&s, &["metadata"]);
        assert_eq!(s.metadata(n(2), "key"), p.metadata(n(2), "key"));
        assert_eq!(
            s.metadata(n(1), "encoding"),
            Some(Value::Str("utf-8".into()))
        );

        // the unit suffix convention: the probe's names carry no
        // suffix, so every reading forwards unchanged, except the
        // descendant searches by name, which are the engine's walk
        // under a renaming layer
        let u = crate::graph::autounits::AutoUnits::new(
            Probe,
            crate::graph::autounits::Suffixes::Known,
            "probe",
        );
        // and a member's surface, which the layer leaves open: it
        // renames the properties, and the source's own list would
        // warn of the new names
        assert_forwards(&u, &["descendants_named", "descendants_where", "surface"]);
        assert_eq!(u.descendants_named(n(2), "x"), None);
        assert_eq!(u.surface(n(2)), None);
    }

    /// The probe answers every method of the trait and the comparison
    /// asks every one. A method the probe left to the trait's default
    /// was compared default against default, or not at all, and an
    /// arm of the macro that forwarded it to another method, or to
    /// nothing, passed: 25 of the 88 stood so (the review of
    /// 2026-12-17, fix F25). A method added to the trait fails here
    /// until the probe answers it and `assert_forwards` compares it.
    #[test]
    fn the_probe_answers_and_the_comparison_asks_every_method() {
        let src = include_str!("adapter.rs");
        let block = |head: &str| {
            let from = &src[src.find(head).unwrap()..];
            &from[..from.find("\n    }\n").unwrap()]
        };
        let answered = fn_names(block("    impl ArborAdapter for Probe {"), "        ");
        let compared = block("    fn assert_forwards(");
        for m in ARBOR_ADAPTER_METHODS {
            assert!(
                answered.contains(m),
                "the probe leaves {m} to the trait's default"
            );
            assert!(
                [
                    format!("same!({m});"),
                    format!("same!({m},"),
                    format!("w.{m}("),
                    format!("a.{m}(")
                ]
                .iter()
                .any(|call| compared.contains(call.as_str())),
                "assert_forwards does not compare {m}"
            );
        }
    }
}
