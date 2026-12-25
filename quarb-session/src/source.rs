//! A source as a host hands it over in text or bytes — the browser
//! hosts, which hold no path — read as the native opener reads a
//! target: its format word, the options a mount writes after `?`,
//! and the composing layer every native mount gets (spec: Mounts;
//! Grafting). Wasm-safe: nothing here touches a filesystem.
//!
//! The native opener (quarb-open) does the same from a path, with
//! the whole fleet behind it; this is its counterpart for a host
//! that fetched the bytes itself, so that one notebook reads the
//! same in both (ruling 2026-11-12: a mount line's options reach
//! the browser's adapters as written; a `mount NAME=?options`
//! line re-reads a source under them).

use crate::doc::{Doc, Dyn};
use anyhow::{Context, Result, bail};
use quarb::NodeId;
use quarb::source::LIT_READS;
use quarb_text::TextModel;
use std::rc::Rc;

/// What a host knows of a source.
#[derive(Clone, Copy, Default)]
pub struct Source<'a> {
    /// The format word: a notation (`json`, `csv`, `lines`, …), a
    /// reading of one (`text-html`, `corpus-atd`, `lit-tei`), or a
    /// binary form (`sqlite`, `site-tar`, `xlsx`, `zip`, `tar`,
    /// `text-docx`, `corpus-odt`).
    pub format: &'a str,
    /// The source's text, for a text format.
    pub text: Option<&'a str>,
    /// The source's bytes, for a binary one.
    pub bytes: Option<&'a [u8]>,
    /// The mount options as a target writes them after `?`
    /// (`null=NA&decimal=comma`); empty for none.
    pub options: &'a str,
    /// The source's own URL, when it has one: the identity a
    /// document's links resolve against.
    pub url: Option<&'a str>,
    /// The files the mount's options name (`conllu=`, `sentences=`,
    /// `cast=`, `places=`, `desm=`), each by the option's value as
    /// written and its text: the host read them, the reader finds a
    /// file by the value.
    pub files: &'a [(&'a str, &'a str)],
}

/// The readings a format word may open with.
const READINGS: [&str; 4] = ["text", "corpus", "lit", "koine"];

/// The name of the option that says which row holds a tabular
/// source's header, as the engine spells it (one place:
/// [`quarb::adapter::HEADER_ROW_OPTION`]).
const HEADER_ROW: &str = quarb::adapter::HEADER_ROW_OPTION;

/// The options every source takes, as a refusal lists them.
fn options_listed() -> String {
    format!(
        "format=, graft=, delimiter=, decimal=, null=, {HEADER_ROW}=, autounits, autounit=, \
         units=, slugs, sci, root=, base=, crosslinks=; a text reading takes notes=, scheme=, \
         milestones=, references= as well, a corpus: or lit: reading conllu=, sentences=, \
         cast=, places=, desm=, modernize= too"
    )
}

/// What a source's options alone show wrong, as the native opener
/// tells it (`quarb-open`'s `mount_string_fault`): `error SYNTAX
/// (mount): parse error: …`, the words as they were. An option that
/// is not known, a value that an option does not take, an option
/// that the source's kind does not take (the documents' session's
/// ruling of 2026-12-23 on the row of SOURCE_NOT_OPENED). What the
/// reading of the source shows is left with no code, for the host
/// to tell under SOURCE_NOT_OPENED.
fn options_fault(words: String) -> anyhow::Error {
    quarb::QuarbError::parse(words).with_site("mount").into()
}

/// Refuse a source for what its options alone show wrong
/// ([`options_fault`]), in the words given as `format!` takes them.
macro_rules! bail_options {
    ($($words:tt)+) => {
        return Err(options_fault(format!($($words)+)))
    };
}

/// Hold a source's options to a condition, or refuse them
/// ([`bail_options`]).
macro_rules! ensure_options {
    ($held:expr, $($words:tt)+) => {
        if !$held {
            bail_options!($($words)+);
        }
    };
}

/// The options of the corpus and literary readings (the native
/// opener's `corpus_level` and `lit_level` take the same): the
/// files they name are the host's to hand over ([`Source::files`]).
#[derive(Default)]
struct Reading<'a> {
    conllu: Option<&'a str>,
    sentences: Option<&'a str>,
    desm: Vec<&'a str>,
    cast: Option<&'a str>,
    places: Option<&'a str>,
    modernize: Option<&'a str>,
    /// `notes=mounted` / `notes=hidden`: every text reading's, the
    /// text and koine levels' too (the pair as written, for the
    /// refusal on a source that is no text, and its value).
    notes: Option<(&'a str, &'a str)>,
    /// `scheme=` and `milestones=inline`: every text reading's too,
    /// what the mount asks of the milestones its source declares
    /// (each the pair as written and its value).
    scheme: Option<(&'a str, &'a str)>,
    milestones: Option<(&'a str, &'a str)>,
    /// `references=STANDARD`: every text reading's, the reference
    /// list lowered under the standard, as the native opener's
    /// `apply_references` lowers it (the pair as written and the
    /// standard). The option was unknown here, so `text-html` under
    /// `references=gost` was refused where every native text mount
    /// takes it. (The review of 2026-12-17, frontends W3.)
    references: Option<(&'a str, &'a str)>,
    /// The first of the corpus and literary readings' own a query
    /// named, for the refusal on a source under another reading.
    named: Option<&'a str>,
}

/// A mount's options, read off its query.
#[derive(Default)]
struct Options<'a> {
    root: Option<&'a str>,
    suffixes: Option<quarb::autounits::Suffixes>,
    slugs: Option<String>,
    units: Vec<(String, String)>,
    sci: bool,
    format: Option<&'a str>,
    csv: quarb_csv::CsvOptions,
    /// The CSV option a query named, for the refusal on a source
    /// that is no CSV.
    csv_named: Option<&'a str>,
    /// `headerrow=N`: the row that holds a tabular source's header,
    /// a delimited file's line or a row of every sheet of a workbook
    /// (the user's ruling of 2026-12-22, L107), as the native opener
    /// reads it. The option was unknown here.
    header_row: Option<usize>,
    base: Option<&'a str>,
    /// `graft=json2`: the pair as written and its value, the
    /// reading of the documents the mount grafts of its own.
    graft: Option<(&'a str, &'a str)>,
    /// `crosslinks=order,customer` on a database file: the
    /// references of these labels held in memory, as the native
    /// opener holds them (the pair as written and its labels). The
    /// option was unknown here. (The review of 2026-12-17, frontends
    /// W3.)
    crosslinks: Option<(&'a str, &'a str)>,
    reading: Reading<'a>,
}

impl<'a> Options<'a> {
    fn read(query: &'a str) -> Result<Options<'a>> {
        let pairs = query
            .trim_start_matches('?')
            .split('&')
            .map(str::trim)
            .filter(|p| !p.is_empty());
        let (suffixes, slugs, units, rest) =
            quarb::autounits::take_options_with_units(pairs).map_err(options_fault)?;
        let mut o = Options {
            suffixes,
            slugs,
            units,
            ..Options::default()
        };
        for pair in rest {
            // (a refusal names an option and never writes its value)
            let named = quarb::target::option_written(pair);
            match pair.split_once('=') {
                Some(("root", v)) => o.root = Some(v),
                None if pair == "sci" => o.sci = true,
                Some(("sci", v)) => bail_options!(
                    "sci={v}: sci takes no value (it reads the tables scientifically: a \
                     superscript digit after a number an exponent, K the kelvin)"
                ),
                Some(("format", v)) => o.format = Some(v),
                Some(("graft", label)) => o.graft = Some((pair, label)),
                Some(("crosslinks", labels)) => o.crosslinks = Some((pair, labels)),
                Some(("delimiter", label)) => {
                    o.csv = std::mem::take(&mut o.csv)
                        .with_delimiter_label(label)
                        .map_err(|e| options_fault(e.to_string()))?;
                    o.csv_named = Some(pair);
                }
                Some(("decimal", label)) => {
                    o.csv = std::mem::take(&mut o.csv)
                        .with_decimal_label(label)
                        .map_err(|e| options_fault(e.to_string()))?;
                    o.csv_named = Some(pair);
                }
                Some(("null", label)) => {
                    o.csv = std::mem::take(&mut o.csv)
                        .with_null_label(label)
                        .map_err(|e| options_fault(e.to_string()))?;
                    o.csv_named = Some(pair);
                }
                // `headerrow=3`, and the key alone, which names no
                // row: the engine's one reading of the value, as the
                // native opener takes it
                Some((key, row)) if key == HEADER_ROW => {
                    let row = quarb::adapter::header_row(row).map_err(options_fault)?;
                    o.header_row = Some(row);
                    o.csv.header_row = Some(row);
                }
                None if pair == HEADER_ROW => {
                    bail_options!("{}", quarb::adapter::header_row("").unwrap_err())
                }
                Some(("base", v)) => o.base = Some(v),
                Some((
                    key @ ("conllu" | "sentences" | "desm" | "cast" | "places" | "modernize"
                    | "notes" | "scheme" | "milestones" | "references"),
                    v,
                )) => {
                    let r = &mut o.reading;
                    match key {
                        "conllu" => r.conllu = Some(v),
                        "sentences" => r.sentences = Some(v),
                        "desm" => r.desm.push(v),
                        "cast" => r.cast = Some(v),
                        "places" => r.places = Some(v),
                        "modernize" => r.modernize = Some(v),
                        "notes" => r.notes = Some((pair, v)),
                        "scheme" => r.scheme = Some((pair, v)),
                        "references" => r.references = Some((pair, v)),
                        _ => {
                            // (the native opener's
                            // `set_milestones_option`, word for word)
                            ensure_options!(
                                v == "inline",
                                "milestones={v} — milestones= takes inline (each milestone \
                                 written into the prose as its value in square brackets; the \
                                 prose holds no mark by default)"
                            );
                            r.milestones = Some((pair, v));
                        }
                    }
                    if !matches!(key, "notes" | "scheme" | "milestones" | "references") {
                        r.named.get_or_insert(pair);
                    }
                }
                // the native opener runs it under the shell gate
                Some(("annotate", _)) => bail_options!(
                    "{pair:?} runs a command over the text, and this host runs none: annotate \
                     the text beforehand and name the layer with conllu="
                ),
                // the text is a string already: the host decoded it
                Some(("encoding", _)) => bail_options!(
                    "{pair:?} has no place here: the host hands the source over as text, \
                     decoded already"
                ),
                _ => bail_options!(
                    "unknown option '{named}' — a source here takes {}",
                    options_listed()
                ),
            }
        }
        Ok(o)
    }
}

/// The format word under a `format=` option: the notation it names
/// in place of the word's own. A reading written before a notation
/// is kept (`text-html` under `format=md` is `text-md`), and so is
/// the bare `corpus`, `lit` or `koine`; the bare `text` is a plain
/// text file by its name, which `notes.txt?format=csv` reads as
/// CSV.
fn with_notation(format: &str, notation: &str) -> String {
    let notation = match notation {
        "txt" | "plain" => "text",
        other => other,
    };
    match format.split_once('-') {
        Some((reading, _)) if READINGS.contains(&reading) => format!("{reading}-{notation}"),
        _ if matches!(format, "corpus" | "lit" | "koine") => format!("{format}-{notation}"),
        _ => notation.to_string(),
    }
}

impl Doc {
    /// Read a source a host hands over: the format word, the mount
    /// options, the composing layer. A text format takes `text`, a
    /// binary one `bytes`.
    pub fn read(src: &Source) -> Result<Doc> {
        let opts = Options::read(src.options)?;
        // On an archive `format=NOTATION` declares every member, as
        // the native opener's composing layer takes it for its
        // default notation (the user's ruling of 2026-11-29): the
        // source stays the archive it is. It was read as the
        // notation itself, so a zip under `format=json` was "a text
        // format: hand its text over". (The review of 2026-12-17,
        // frontends W3.)
        let members_as = opts
            .format
            .filter(|_| matches!(src.format, "zip" | "tar" | "archive"));
        let format = match opts.format {
            Some(n) if members_as.is_none() => with_notation(src.format, n),
            _ => src.format.to_string(),
        };
        let format = format.as_str();
        let is_csv = matches!(format, "csv" | "tsv");
        if let Some(named) = opts.csv_named
            && !is_csv
        {
            bail_options!("{named:?} is a CSV option, and this source is read as {format}");
        }
        // `headerrow=N` on a source that has no header's row, in the
        // native opener's words: a delimited file and a workbook
        // take it, below, where each is read
        if opts.header_row.is_some() && !is_csv && !matches!(format, "xlsx" | "xls" | "ods") {
            bail_options!(
                "{HEADER_ROW}= names the row that holds the header of a tabular source (a \
                 delimited file's line, a row of every sheet of a workbook); this source is \
                 read as {format} and has none"
            );
        }
        let is_site = matches!(format, "site-tar" | "web");
        if let Some(base) = opts.base
            && !is_site
        {
            bail_options!(
                "\"base={base}\" is a site's option, and this source is read as {format}"
            );
        }
        // `graft=json2` (ruling 2026-11-17) selects the reading of
        // the documents a mount grafts of its own: an archive's
        // members, a database's cells. A source that is one document
        // grafts none, and reads under the property reading by its
        // format word.
        if let Some((named, _)) = opts.graft
            && !matches!(format, "sqlite" | "db" | "zip" | "tar" | "archive")
        {
            bail_options!(
                "{named:?} selects the reading of the documents a mount grafts (the members \
                 of an archive, the cells of a database), and this source is read as \
                 {format}: read it under the property reading by its format word, json2 \
                 (yaml2, toml2)"
            );
        }
        #[cfg(feature = "compose")]
        let data_graft = match opts.graft {
            Some((_, label)) => quarb_compose::DataGraft::parse(label).map_err(options_fault)?,
            None => quarb_compose::DataGraft::default(),
        };
        #[cfg(not(feature = "compose"))]
        if let Some((named, _)) = opts.graft {
            bail_options!("{named:?}: this build grafts no documents");
        }
        let reading = match format.split_once('-') {
            Some((r @ ("corpus" | "lit"), notation)) => Some((r, notation)),
            None if matches!(format, "corpus" | "lit") => Some((format, "")),
            _ => None,
        };
        if let Some(named) = opts.reading.named
            && reading.is_none()
        {
            bail_options!(
                "{named:?} is an option of the corpus: and lit: readings, and this source is \
                 read as {format}"
            );
        }
        // (the source is read under the mount's `scheme=` and
        // `milestones=`, as the native opener reads one)
        let citing = (
            opts.reading.scheme.map(|(_, scheme)| scheme),
            opts.reading.milestones.is_some(),
        );
        let mut doc = cited(citing, || -> Result<Doc> {
            Ok(match (format, src.bytes, src.text) {
                // a reading under its options: the files they name were
                // handed over beside the source
                // (`notes=` too: it is set before the text is tokenized;
                // and `scheme=`, which the literary reader is handed)
                _ if reading.is_some()
                    && reading_over_archive(format).is_none()
                    && (opts.reading.named.is_some()
                        || opts.reading.notes.is_some()
                        || opts.reading.scheme.is_some()
                        || opts.reading.references.is_some()) =>
                {
                    let (level, notation) = reading.unwrap_or_default();
                    Doc::Text(reading_with(level, notation, src, &opts.reading)?)
                }
                ("sqlite" | "db", Some(bytes), _) => {
                    #[cfg_attr(not(feature = "sqlite"), allow(unused_mut))]
                    let mut doc = Doc::sqlite_bytes(bytes)?;
                    #[cfg(feature = "sqlite")]
                    if let (Some((named, labels)), Doc::Sqlite(a)) = (opts.crosslinks, &mut doc) {
                        // (the native opener's `set_crosslinks_option`,
                        // word for word)
                        let labels: Vec<String> = labels
                            .split(',')
                            .map(|l| l.trim().to_string())
                            .filter(|l| !l.is_empty())
                            .collect();
                        ensure_options!(
                            !labels.is_empty(),
                            "{named}: crosslinks= names the references to hold in memory by \
                             their labels, as in ?crosslinks=order,customer"
                        );
                        a.hold_crosslinks(&labels).map_err(anyhow::Error::msg)?;
                    }
                    doc
                }
                // a workbook, every sheet a table: calamine tells xlsx,
                // xls and ods by the bytes
                #[cfg(feature = "xlsx")]
                ("xlsx" | "xls" | "ods", Some(bytes), _) => {
                    // (its headers on the row the mount names, where
                    // it names one, `headerrow=N`; and where the mount
                    // names one sheet as its root too, the row is that
                    // sheet's alone and no other sheet is looked at,
                    // as the native opener reads it)
                    // (and the mount holds that sheet alone whether or
                    // not it names a row, so nothing is told of a
                    // sheet that is not mounted)
                    let read = match opts.root.and_then(quarb::target::first_step) {
                        Some(sheet) => quarb_xlsx::XlsxAdapter::from_bytes_sheet_at(
                            bytes,
                            opts.header_row,
                            &sheet,
                        ),
                        None => quarb_xlsx::XlsxAdapter::from_bytes_at(bytes, opts.header_row),
                    };
                    let a =
                        Rc::new(read.map_err(|e| anyhow::anyhow!("reading the workbook: {e}"))?);
                    let r = a.clone();
                    Doc::Boxed(
                        Dyn(Box::new(quarb_mount::Shared(a))),
                        Box::new(move |n| r.locator(n)),
                        "xlsx",
                    )
                }
                ("xlsx" | "xls" | "ods", _, _) => binary_source(format, "a workbook", "xlsx")?,
                // an archive, a zip or a tar (plain or compressed) by its
                // first bytes
                #[cfg(feature = "archives")]
                ("zip" | "tar" | "archive", Some(bytes), _) => {
                    let archive = quarb_archive::ArchiveAdapter::from_bytes(bytes)
                        .map_err(|e| anyhow::anyhow!("reading the archive: {e}"))?;
                    // the whole composing layer, as the opener mounts an
                    // archive: a member that names a notation grafts on
                    // entry, and an archive inside it opens from its
                    // bytes and composes in turn
                    let a = Rc::new(
                        quarb_compose::ComposeAdapter::new(archive)
                            .with_source_bytes(quarb_compose::archive_member_bytes)
                            .with_source_unread(quarb_compose::archive_member_unread)
                            .with_data_graft(data_graft)
                            .with_default_notation(members_as.map(str::to_string))
                            .with_string_reader(string_reader()),
                    );
                    let r = a.clone();
                    Doc::Boxed(
                        Dyn(Box::new(quarb_mount::Shared(a))),
                        Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
                        "archive",
                    )
                }
                ("zip" | "tar" | "archive", _, _) => {
                    binary_source(format, "an archive", "archives")?
                }
                // A reading over an archive's members, `text:forms.zip`
                // (the native opener's archive of documents; the user's
                // ruling of 2026-12-21 on L26, "(a)": a reading's
                // members are read as a directory's files are). The
                // members stand as the archive lists them, and each
                // one that the reading takes is read at its level from
                // its bytes. (No host handed an archive over under a
                // reading: the page fetched it as a text, and the
                // text level read the archive's bytes as plain prose,
                // nine paragraphs for a zip of forty-six Word files.)
                #[cfg(feature = "archives")]
                (f, Some(bytes), _) if reading_over_archive(f).is_some() => {
                    let (level, _) = reading_over_archive(f).unwrap_or_default();
                    if let Some(named) = opts.reading.named {
                        bail_options!(
                            "{named:?} is an option of a reading over one document, and this \
                             host hands the members of an archive to the reading with none"
                        );
                    }
                    let archive = quarb_archive::ArchiveAdapter::from_bytes(bytes)
                        .map_err(|e| anyhow::anyhow!("reading the archive: {e}"))?;
                    let reader = member_reader(level);
                    let a = Rc::new(
                        quarb_compose::ComposeAdapter::new(archive)
                            .with_source_bytes(quarb_compose::archive_member_bytes)
                            .with_source_unread(quarb_compose::archive_member_unread)
                            .with_document_graft(quarb_compose::DocumentGraft::Text)
                            // (an archive inside this one hands the same
                            // reader to its own members)
                            .with_member_documents(reader.clone())
                            .with_document_nodes(reader)
                            .with_data_graft(data_graft)
                            .with_string_reader(string_reader()),
                    );
                    let r = a.clone();
                    Doc::Boxed(
                        Dyn(Box::new(quarb_mount::Shared(a))),
                        Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
                        "archive",
                    )
                }
                (f, _, _) if reading_over_archive(f).is_some() => {
                    binary_source(format, "an archive", "archives")?
                }
                // a word processor's file at the text level, and its
                // prose as a corpus
                ("text-docx" | "text-odt", _, _) => {
                    Doc::Text(document_text(&format[5..], src.bytes)?)
                }
                ("corpus-docx" | "corpus-odt", _, _) => {
                    let mut m = document_text(&format[7..], src.bytes)?;
                    m.tokenize();
                    Doc::Text(m)
                }
                ("lit-docx" | "lit-odt" | "koine-docx" | "koine-odt", _, _) => {
                    let (level, kind) = format.split_once('-').unwrap_or_default();
                    return Err(no_such_reading(level, kind));
                }
                ("sqlite" | "db", None, _) => bail!("a database is handed over as bytes"),
                // the base is the option's alone, as `web:site.tar.gz` is
                // read natively: the pages link by the paths they sit at
                ("site-tar" | "web", Some(bytes), _) => {
                    site_tarball(bytes, opts.base.unwrap_or(""))?
                }
                ("site-tar" | "web", None, _) => bail!("a site archive is handed over as bytes"),
                ("csv" | "tsv", _, Some(text)) => {
                    let by_extension = if format == "tsv" { b'\t' } else { b',' };
                    quarb_csv::CsvAdapter::parse_declared(text, by_extension, opts.csv.clone())
                        .map(Doc::Csv)
                        .with_context(|| format!("parsing {}", format.to_uppercase()))?
                }
                (_, _, Some(text)) => Doc::parse(text, format)?,
                (_, Some(_), None) => bail!("{format} is a text format: hand its text over"),
                (_, None, None) => bail!("a source needs text or bytes"),
            })
        })?;
        // (a database's option on a source that is none, in the
        // native opener's words)
        if let Some((named, _)) = opts.crosslinks
            && !matches!(format, "sqlite" | "db")
        {
            bail_options!(
                "{named}: crosslinks= holds the named references of a database in memory; \
                 this source declares none"
            );
        }
        // (the options of the text readings, on a source that is none)
        if let Some((named, _)) = opts.reading.scheme.or(opts.reading.milestones)
            && !matches!(doc, Doc::Text(_))
        {
            bail_options!(
                "{named:?} is an option of the text readings (text:, corpus:, lit:, koine:), \
                 and this source is read as {format}"
            );
        }
        // `references=` at the text and koine levels: the list
        // lowered in the model just built, before its notes are
        // mounted, in the native opener's order
        if let Some((named, standard)) = opts.reading.references
            && reading.is_none()
        {
            match &mut doc {
                // (it refuses a standard that it does not read: a
                // value that the option does not take)
                Doc::Text(model) => {
                    model.lower_references(standard).map_err(options_fault)?;
                }
                _ => bail_options!(
                    "{named:?} is an option of the text readings (text:, corpus:, lit:, \
                     koine:), and this source is read as {format}"
                ),
            }
        }
        // `notes=` at the text and koine levels, where nothing is
        // tokenized: the notes in the tree
        if let Some((named, how)) = opts.reading.notes
            && reading.is_none()
        {
            match &mut doc {
                Doc::Text(model) => mount_notes_as(model, how, None)?,
                _ => bail_options!(
                    "{named:?} is an option of the text readings (text:, corpus:, lit:, \
                     koine:), and this source is read as {format}"
                ),
            }
        }
        if let Some(url) = src.url {
            doc.attach_url(url);
        }
        // the layers a native mount gets, in its order: the
        // composing layer, the scientific reading, the unit
        // convention, the root
        let family = doc.family();
        // around a database the whole layer, as the native opener
        // mounts one: a text column that holds JSON walks as a
        // subtree (an archive came with its own, above)
        let relational = family == "sqlite";
        let (adapter, render) = doc.into_mounted()?;
        #[cfg(feature = "compose")]
        let (adapter, render) = composed(adapter, render, relational, data_graft);
        #[cfg(not(feature = "compose"))]
        let (adapter, render) = composed(adapter, render, relational);
        let (adapter, render): (Box<dyn quarb::ArborAdapter>, Render) = if opts.sci {
            (Box::new(quarb::Scientific { inner: adapter }), render)
        } else {
            (adapter, render)
        };
        let (adapter, render): (Box<dyn quarb::ArborAdapter>, Render) =
            if opts.suffixes.is_none() && opts.slugs.is_none() && opts.units.is_empty() {
                (adapter, render)
            } else {
                // `?units=pounds:_lb` alone reads the titles under
                // the override, as `?autounits` does
                let suffixes = opts.suffixes.or_else(|| {
                    (!opts.units.is_empty()).then_some(quarb::autounits::Suffixes::Known)
                });
                let wrapped = Rc::new(
                    quarb::autounits::AutoUnits::with(
                        adapter,
                        suffixes,
                        opts.slugs.clone(),
                        src.url.unwrap_or(""),
                    )
                    .with_units(opts.units.clone()),
                );
                let w = wrapped.clone();
                (
                    Box::new(quarb_mount::Shared(wrapped)),
                    Box::new(move |n| w.locate(n, &*render)),
                )
            };
        let (adapter, render): (Box<dyn quarb::ArborAdapter>, Render) = match opts.root {
            None => (adapter, render),
            Some(root) => {
                let rooted = quarb::rooted::Rooted::at(adapter, root)
                    .map_err(|e| anyhow::anyhow!("root={root}: {e}"))?;
                // the locator renders relative to the root as the
                // paths do
                let root_loc = render(quarb::ArborAdapter::root(&rooted));
                (
                    Box::new(rooted),
                    Box::new(move |n| {
                        let loc = render(n);
                        match loc.strip_prefix(root_loc.as_str()) {
                            Some("") => "/".to_string(),
                            Some(rest) if rest.starts_with('/') => rest.to_string(),
                            _ => loc,
                        }
                    }),
                )
            }
        };
        Ok(Doc::Boxed(Dyn(adapter), render, family))
    }
}

type Render = Box<dyn Fn(NodeId) -> String>;

/// A reading over an archive's members, by the format word a host
/// hands over, `text-zip`, `corpus-tar`, `lit-archive`: the reading
/// and the archive's word. `None` for any other format.
fn reading_over_archive(format: &str) -> Option<(&'static str, &str)> {
    let (reading, kind) = format.split_once('-')?;
    let reading = ["text", "corpus", "lit"]
        .into_iter()
        .find(|r| *r == reading)?;
    matches!(kind, "zip" | "tar" | "archive").then_some((reading, kind))
}

/// The reader of an archive's members under a reading, the twin of
/// the native opener's: a member that the reading takes by its name
/// is read at the reading's level from its bytes, and knows itself
/// by its path under the archive's root. A member that the reading
/// does not take, one this host has no reader for and one whose
/// bytes do not read stay leaves.
#[cfg(feature = "archives")]
fn member_reader(
    level: &'static str,
) -> quarb_compose::DocumentNodes<quarb_archive::ArchiveAdapter> {
    Rc::new(
        move |archive: &quarb_archive::ArchiveAdapter, node: NodeId| {
            let name = quarb::ArborAdapter::name(archive, node)?;
            let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())?;
            let ext = ext.as_str();
            // (what the native reader takes of a directory's files,
            // for the notations this host reads)
            let edition = matches!(ext, "atd" | "atk" | "usfm" | "sfm" | "fb2");
            let takes = match level {
                "lit" => edition || ext == "xml",
                _ => {
                    edition
                        || matches!(
                            ext,
                            "docx"
                                | "odt"
                                | "md"
                                | "markdown"
                                | "html"
                                | "htm"
                                | "txt"
                                | "tex"
                                | "xml"
                                | "rtf"
                        )
                }
            };
            if !takes {
                return None;
            }
            let bytes = archive.member_octets(node)?;
            let mut model = match ext {
                "docx" | "odt" => {
                    let mut m = document_text(ext, Some(&bytes)).ok()?;
                    if level == "corpus" {
                        m.tokenize();
                    }
                    m
                }
                _ => text_reading(level, ext, std::str::from_utf8(&bytes).ok()?).ok()?,
            };
            model.set_document_path(&quarb::name_path(archive, node));
            model.forget_source_offsets();
            Some(model)
        },
    )
}

/// The refusal for a binary source this build has no reader for, or
/// one handed over as text.
fn binary_source(format: &str, what: &str, feature: &str) -> Result<Doc> {
    let built = match feature {
        "xlsx" => cfg!(feature = "xlsx"),
        _ => cfg!(feature = "archives"),
    };
    if built {
        bail!("{what} is handed over as bytes")
    }
    bail!("this build has no reader for {format} ({what})")
}

/// The refusal of the literary or the koine reading over a word
/// processor's file: it declares no literary vocabulary, and this
/// host reads it at the text level alone.
fn no_such_reading(level: &str, kind: &str) -> anyhow::Error {
    let what = if kind == "docx" {
        "a Word document"
    } else {
        "an OpenDocument text"
    };
    if level == "lit" {
        anyhow::anyhow!(
            "{LIT_READS} — this source is {what}, whose prose corpus: reads (text: its \
             structure)"
        )
    } else {
        anyhow::anyhow!(
            "{level}: this host reads {what} at the text level alone — text: reads its \
             structure, corpus: its prose"
        )
    }
}

/// The text level of a word processor's file, from its bytes: a Word
/// document (`docx`) or an OpenDocument text (`odt`).
fn document_text(kind: &str, bytes: Option<&[u8]>) -> Result<TextModel> {
    let what = if kind == "docx" {
        "a Word document"
    } else {
        "an OpenDocument text"
    };
    let Some(bytes) = bytes else {
        bail!("{what} is handed over as bytes")
    };
    match kind {
        #[cfg(feature = "docx")]
        "docx" => quarb_text_docx::parse(bytes)
            .map_err(|e| anyhow::anyhow!("reading the Word document: {e}")),
        #[cfg(feature = "odt")]
        "odt" => quarb_text_odt::parse(bytes)
            .map_err(|e| anyhow::anyhow!("reading the OpenDocument text: {e}")),
        _ => {
            let _ = bytes;
            bail!("this build has no reader for {what}")
        }
    }
}

/// The composing layer around a source (spec: Grafting): grafting on
/// demand only (`graft(NOTATION)`, a `<NOTATION>` trait at a step),
/// the leaves as they were; around a relational source the whole
/// layer, so a text column that holds JSON walks as a subtree, as
/// the native opener mounts one.
#[cfg(feature = "compose")]
fn composed(
    adapter: Box<dyn quarb::ArborAdapter>,
    render: Render,
    relational: bool,
    data_graft: quarb_compose::DataGraft,
) -> (Box<dyn quarb::ArborAdapter>, Render) {
    use quarb_compose::ComposeAdapter;
    if quarb::ArborAdapter::grafts_on_demand(&adapter) {
        return (adapter, render);
    }
    let layer = ComposeAdapter::new(Dyn(adapter))
        .with_data_graft(data_graft)
        .with_string_reader(string_reader());
    let layer = if relational {
        layer
    } else {
        layer.on_demand_only()
    };
    let layer = Rc::new(layer);
    let l = layer.clone();
    (
        Box::new(quarb_mount::Shared(layer)),
        Box::new(move |n| l.locator(n, |o| render(o))),
    )
}

#[cfg(not(feature = "compose"))]
fn composed(
    adapter: Box<dyn quarb::ArborAdapter>,
    render: Render,
    _relational: bool,
) -> (Box<dyn quarb::ArborAdapter>, Render) {
    (adapter, render)
}

/// The readings of a lone string, for `graft(READING:NOTATION)`:
/// the same readers a source's format word names.
#[cfg(feature = "compose")]
fn string_reader() -> quarb_compose::StringReader {
    Rc::new(|reading: &str, notation: &str, text: &str| {
        READINGS
            .contains(&reading)
            .then(|| text_reading(reading, notation, text).map_err(|e| format!("{e:#}")))
    })
}

/// A site's pages from a tarball (gzipped or not), the web level
/// over them: every page grafted at the text level on entry.
fn site_tarball(bytes: &[u8], base: &str) -> Result<Doc> {
    let site = quarb_web::archive::open_tar(bytes, base)
        .map_err(|e| anyhow::anyhow!("reading the archive as a site: {e}"))?;
    let a = Rc::new(site);
    let r = a.clone();
    Ok(Doc::Boxed(
        Dyn(Box::new(quarb_mount::Shared(a))),
        Box::new(move |n| r.locator(n)),
        "web",
    ))
}

/// The corpus or literary reading of a text under its options: the
/// native opener's `corpus_level` and `lit_level` with
/// `finish_corpus`, the files read from what the host handed over
/// instead of a disk. Keep the steps and their order in step with
/// those three: the notes and the spelling table first, then the
/// tier (a given segmentation, an annotation layer, or the tokenizer
/// under the mount's bonds), then the cast and places tables.
fn reading_with(level: &str, notation: &str, src: &Source, o: &Reading) -> Result<TextModel> {
    let files = src.files;
    let text = || -> Result<&str> {
        src.text
            .ok_or_else(|| anyhow::anyhow!("{level}: this source is a text: hand its text over"))
    };
    let file = |option: &str, name: &str| -> Result<&str> {
        files
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, t)| *t)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "{level}: {option}={name} names a file this host was not handed (a \
                     notebook's mount names it by URL; a source without one has no second file)"
                )
            })
    };
    let table = |option: &str, name: Option<&str>| -> Result<Option<Vec<quarb_text::CastRow>>> {
        let Some(name) = name else { return Ok(None) };
        let what = if option == "cast" { "cast" } else { "places" };
        quarb_text::CastRow::read_csv_text(file(option, name)?)
            .map(Some)
            .map_err(|e| anyhow::anyhow!("{level}: reading the {what} table {name}: {e}"))
    };
    let notation = notation.to_ascii_lowercase();
    let notation = notation.as_str();
    let mut model = match (level, notation) {
        // A treebank is its own annotation and its own tokens: the
        // spelling table and the two tables still apply.
        ("corpus", "conllu" | "conllup") => {
            ensure_options!(
                o.conllu.is_none(),
                "corpus: a treebank is its own annotation — conllu= applies to prose"
            );
            let mut m = TextModel::parse_conllu_corpus(text()?)
                .map_err(|e| anyhow::anyhow!("reading CoNLL-U: {e}"))?;
            if let Some(t) = o.modernize {
                m.set_orthography(t)
                    .map_err(|e| options_fault(format!("corpus: {e}")))?;
            }
            if let Some(rows) = table("cast", o.cast)? {
                m.apply_cast(&rows);
            }
            if let Some(rows) = table("places", o.places)? {
                m.apply_places(&rows);
            }
            return Ok(m);
        }
        ("corpus", "docx" | "odt") => document_text(notation, src.bytes)?,
        ("corpus", _) => text_level(notation, text()?)?,
        (_, "docx" | "odt") => return Err(no_such_reading(level, notation)),
        _ => lit_level(notation, text()?, o.scheme.map(|(_, scheme)| scheme))?,
    };
    // (the reference list first, then the notes, before the text is
    // tokenized: the native opener's order)
    if let Some((_, standard)) = o.references {
        model
            .lower_references(standard)
            .map_err(|e| options_fault(format!("{level}: {e}")))?;
    }
    if let Some((_, how)) = o.notes {
        mount_notes_as(&mut model, how, Some(level))?;
    }
    if let Some(t) = o.modernize {
        model
            .set_orthography(t)
            .map_err(|e| options_fault(format!("{level}: {e}")))?;
    }
    if let Some(name) = o.sentences {
        ensure_options!(
            o.conllu.is_none(),
            "{level}: sentences= is a given segmentation of its own; it takes neither \
             conllu= nor annotate="
        );
        ensure_options!(
            o.desm.is_empty(),
            "{level}: sentences= gives the sentences as they are; desm= does not apply"
        );
        model
            .tokenize_given(file("sentences", name)?)
            .map_err(|e| anyhow::anyhow!("{level}: {name}: {e}"))?;
    } else if let Some(name) = o.conllu {
        model
            .annotate_conllu(file("conllu", name)?)
            .map_err(|e| anyhow::anyhow!("{level}: {e}"))?;
    } else {
        // this mount's own bonds; a bonds file that draws on another
        // has only its own text here
        let mut bonds: Option<syndesmos::Syndesmos> = None;
        for name in &o.desm {
            let more = syndesmos::Syndesmos::parse(file("desm", name)?)
                .map_err(|e| anyhow::anyhow!("reading {name}: {e}"))?;
            bonds
                .get_or_insert_with(syndesmos::Syndesmos::empty)
                .extend(more);
        }
        model.tokenize_with(bonds.as_ref());
    }
    if let Some(rows) = table("cast", o.cast)? {
        model.apply_cast(&rows);
    }
    if let Some(rows) = table("places", o.places)? {
        model.apply_places(&rows);
    }
    Ok(model)
}

/// Run the read of one source under the mount's `scheme=` and
/// `milestones=inline` (the native opener's `SourceCtx::cited`):
/// atrep's importers and the lowering read them there, whatever the
/// reading. A build without those importers has no milestone to
/// write.
#[cfg(feature = "koine")]
fn cited<R>((scheme, inline): (Option<&str>, bool), read: impl FnOnce() -> R) -> R {
    quarb_text_koine::with_citing(
        quarb_text_koine::Citing {
            scheme: scheme.map(str::to_string),
            inline,
        },
        read,
    )
}

#[cfg(not(feature = "koine"))]
fn cited<R>(_: (Option<&str>, bool), read: impl FnOnce() -> R) -> R {
    read()
}

/// `notes=mounted` / `notes=hidden` on a model just built, before it
/// is tokenized: the native opener's `notes_option` and
/// `mount_notes_as`, word for word. A note stands outside the tree
/// by default; mounted, each family's notes stand in it under
/// `footnotes` or `endnotes` at the root; hidden, they stand there
/// and hold no tokens (`omit`, its name through 0.74, is taken as it).
fn mount_notes_as(model: &mut TextModel, how: &str, level: Option<&str>) -> Result<()> {
    let level = level.map(|l| format!("{l}: ")).unwrap_or_default();
    ensure_options!(
        matches!(how, "mounted" | "hidden" | "omit"),
        "{level}notes={how} — notes= takes mounted or hidden (a note stands outside the tree \
         by default)"
    );
    model.mount_notes();
    if how != "mounted" {
        model.omit_notes(true);
    }
    Ok(())
}

/// A text under a reading, by its notation: what `text:`, `corpus:`,
/// `lit:` and `koine:` read from a file of that extension. The
/// readings' own options (`conllu=`, `cast=`, …) go through
/// [`Doc::read`], which holds the files they name.
pub(crate) fn text_reading(reading: &str, notation: &str, text: &str) -> Result<TextModel> {
    let notation = notation.to_ascii_lowercase();
    let notation = notation.as_str();
    match reading {
        "text" => text_level(notation, text),
        "corpus" => {
            let mut m = match notation {
                // a treebank is its own tokens
                "conllu" | "conllup" => {
                    return TextModel::parse_conllu_corpus(text)
                        .map_err(|e| anyhow::anyhow!("reading CoNLL-U: {e}"));
                }
                _ => text_level(notation, text)?,
            };
            m.tokenize();
            Ok(m)
        }
        "lit" => {
            let mut m = lit_level(notation, text, None)?;
            m.tokenize();
            Ok(m)
        }
        "koine" => koine_level(notation, text),
        other => bail!("'{other}' is no reading (text, corpus, lit, koine)"),
    }
}

/// The text level of a text, by its notation: the native opener's
/// dispatch by extension.
fn text_level(notation: &str, text: &str) -> Result<TextModel> {
    Ok(match notation {
        // A treebank read as a document: sections, paragraphs and
        // sentences from its comments.
        "conllu" | "conllup" => TextModel::parse_conllu_text(text)
            .map_err(|e| anyhow::anyhow!("reading CoNLL-U: {e}"))?,
        "html" | "htm" => quarb_text_html::parse(text),
        "md" | "markdown" => quarb_text_markdown::parse(text),
        "tex" | "latex" => quarb_text_latex::parse(text),
        "txt" | "text" | "plain" => TextModel::parse_plain(text),
        "rtf" => quarb_text_rtf::parse(text.as_bytes())
            .map_err(|e| anyhow::anyhow!("reading RTF: {e}"))?,
        // the editions and the XML vocabularies, through the koine
        // reader
        "atd" | "atk" | "usfm" | "sfm" | "fb2" | "xml" | "tei" => koine_edition(notation, text)?,
        _ if text.trim_start().starts_with('<') && xml_kind(text).is_some() => {
            koine_edition("xml", text)?
        }
        // a DOCTYPE declares markup; a bare `<` declares nothing
        _ if declares_html(text) => quarb_text_html::parse(text),
        _ => TextModel::parse_plain(text),
    })
}

/// Whether a text opens with an HTML DOCTYPE.
fn declares_html(text: &str) -> bool {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    // by `get`: the ninth byte of a text that opens with a curly
    // quote is no character boundary
    t.get(..9)
        .is_some_and(|w| w.eq_ignore_ascii_case("<!doctype"))
        && t[9..]
            .trim_start()
            .get(..4)
            .is_some_and(|w| w.eq_ignore_ascii_case("html"))
}

#[cfg(feature = "koine")]
fn xml_kind(text: &str) -> Option<&'static str> {
    quarb_text_koine::detect_xml_kind(text)
}

#[cfg(not(feature = "koine"))]
fn xml_kind(_text: &str) -> Option<&'static str> {
    None
}

/// An edition or an XML vocabulary at the text level, through the
/// koine reader: an atrep document, USFM, FictionBook, or an XML
/// file by its declared identity.
#[cfg(feature = "koine")]
fn koine_edition(notation: &str, text: &str) -> Result<TextModel> {
    use std::path::Path;
    match notation {
        "atd" | "atk" => quarb_text_koine::parse_str(strip_bom(text), Path::new(""))
            .map_err(|e| anyhow::anyhow!("reading the atrep document: {e}")),
        "usfm" | "sfm" => quarb_text_koine::parse_xml_as(text, "usfm")
            .map_err(|e| anyhow::anyhow!("reading USFM: {e}")),
        "fb2" => quarb_text_koine::parse_xml_as(text, "fb2")
            .map_err(|e| anyhow::anyhow!("reading FictionBook: {e}")),
        _ => match quarb_text_koine::detect_xml_kind(text) {
            Some(kind) => quarb_text_koine::parse_xml_as(text, kind)
                .map_err(|e| anyhow::anyhow!("reading {kind} through the koine route: {e}")),
            None => bail!(
                "the file declares no XML identity the text model knows (no namespace, \
                 DOCTYPE, or unambiguous root) — name the vocabulary with \
                 ?format=tei|docbook|jats|usx|osis|fb2|rnc|opencorpora|proiel under koine:, \
                 or read the markup itself as xml"
            ),
        },
    }
}

#[cfg(not(feature = "koine"))]
fn koine_edition(notation: &str, _text: &str) -> Result<TextModel> {
    bail!("this build has no reader for {notation} at the text level")
}

#[cfg(feature = "koine")]
fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// The literary reading: an atrep document or one of the literary
/// XML vocabularies, every inline simmere kept as a node.
#[cfg(feature = "koine")]
fn lit_level(notation: &str, text: &str, scheme: Option<&str>) -> Result<TextModel> {
    use std::path::Path;
    let kind = match notation {
        "atd" | "atk" => "atd",
        "usx" => "usx",
        "usfm" | "sfm" => "usfm",
        "fb2" => "fb2",
        "tei" | "osis" | "rnc" | "opencorpora" | "proiel" => notation,
        _ => match quarb_text_koine::detect_xml_kind(text) {
            Some(k) => k,
            None => bail!(
                "{LIT_READS} — this text declares none of them; the corpus reading reads prose"
            ),
        },
    };
    match kind {
        "atd" => {
            anyhow::ensure!(
                scheme.is_none(),
                "lit: scheme= over an atrep document needs the file beside its includes; \
                 this host holds one text"
            );
            quarb_text_koine::parse_lit_str(strip_bom(text), Path::new(""))
                .map_err(|e| anyhow::anyhow!("reading the atrep document: {e}"))
        }
        "tei" | "usx" | "osis" | "fb2" | "usfm" | "rnc" | "opencorpora" | "proiel" => {
            quarb_text_koine::parse_lit_xml_as_with(text, kind, scheme)
                .map_err(|e| anyhow::anyhow!("reading {}: {e}", kind.to_uppercase()))
        }
        other => bail!(
            "{LIT_READS} — not \
             {other} (the koine reading reads the others)"
        ),
    }
}

#[cfg(not(feature = "koine"))]
fn lit_level(notation: &str, _text: &str, _scheme: Option<&str>) -> Result<TextModel> {
    bail!("this build has no literary reading of {notation}")
}

/// The koine route: atrep's importer fed the text, by its notation.
#[cfg(feature = "koine")]
fn koine_level(notation: &str, text: &str) -> Result<TextModel> {
    use std::path::Path;
    let text = strip_bom(text);
    let imported = match notation {
        "atd" | "atk" => quarb_text_koine::parse_str(text, Path::new("")),
        "usfm" | "sfm" => quarb_text_koine::parse_xml_as(text, "usfm"),
        "md" | "markdown" => quarb_text_koine::parse_markdown(text),
        "html" | "htm" => quarb_text_koine::parse_html(text),
        "rst" => quarb_text_koine::parse_rst(text),
        "org" => quarb_text_koine::parse_org(text),
        "dj" | "djot" => quarb_text_koine::parse_djot(text),
        "tei" | "docbook" | "jats" | "usx" | "osis" | "fb2" | "rnc" | "opencorpora" | "proiel" => {
            quarb_text_koine::parse_xml_as(text, notation)
        }
        "xml" => match quarb_text_koine::detect_xml_kind(text) {
            Some(kind) => quarb_text_koine::parse_xml_as(text, kind),
            None => bail!(
                "the file declares no XML identity this route knows (no namespace, DOCTYPE, \
                 or unambiguous root) — force one with ?format=tei|docbook|jats|usx|osis|fb2"
            ),
        },
        other => bail!("no atrep import for '{other}' — the text reading reads it"),
    };
    imported.map_err(|e| anyhow::anyhow!("importing through atrep: {e}"))
}

#[cfg(not(feature = "koine"))]
fn koine_level(notation: &str, _text: &str) -> Result<TextModel> {
    bail!("this build has no koine reading of {notation}")
}
