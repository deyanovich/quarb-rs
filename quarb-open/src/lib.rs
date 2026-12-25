//! `quarb-open` — one `open` for every target the Quarb tools
//! speak: filesystem paths, documents by extension or content,
//! the reading prefixes (`text:`, `corpus:`, `lit:`, `koine:`,
//! `code:`, `web:`, `lines:`, `json2:` and its twins `yaml2:`,
//! `toml2:`, `cbor2:`), archives, databases and
//! the adapter-scheme fleet (`gcl:`, `kafka:`, `neo4j://`, …).
//! The CLI, the session (quai, the Python package) and every
//! other front-end mount through [`open_target`], so a target
//! opens the same way everywhere and a format is dispatched in
//! one place.
//!
//! The source boundary lives here too: `?encoding=` comes off a
//! target before it is opened, `?delimiter=` / `?decimal=` for
//! delimited files, `?references=STANDARD` for a text reading,
//! and the record of the decoding a read made goes on the
//! mount's root as `:::encoding` / `:::replaced`.

pub mod ladder;
pub mod offline;

use anyhow::Context;
use quarb::source::LIT_READS;
use quarb::{ArborAdapter, NodeId};
use quarb_age::AgeAdapter;
use quarb_arangodb::ArangoAdapter;
use quarb_archive::ArchiveAdapter;
#[cfg(feature = "heavy")]
use quarb_athena::AthenaAdapter;
use quarb_atrep::AtrepAdapter;
use quarb_azlogs::AzlAdapter;
#[cfg(feature = "heavy")]
use quarb_bigquery::BigqueryAdapter;
use quarb_cflogs::CflAdapter;
use quarb_compose::{ComposeAdapter, DocumentGraft, SourceGraft};
use quarb_cosmos::CosmosAdapter;
use quarb_csv::CsvAdapter;
use quarb_cwlogs::CwlAdapter;
use quarb_datastore::DatastoreAdapter;
use quarb_ddlogs::DdlAdapter;
#[cfg(feature = "heavy")]
use quarb_duckdb::DuckdbAdapter;
use quarb_dynamodb::DynamodbAdapter;
use quarb_falkordb::FalkorAdapter;
use quarb_firebase::FirebaseAdapter;
use quarb_firestore::FirestoreAdapter;
use quarb_fs::{FsAdapter, FsOptions};
use quarb_gcplogs::GclAdapter;
use quarb_git::GitAdapter;
use quarb_github::GithubAdapter;
use quarb_gitlab::GitlabAdapter;
use quarb_gsheet::GsheetAdapter;
use quarb_html::HtmlAdapter;
use quarb_imap::ImapAdapter;
use quarb_json::JsonAdapter;
use quarb_kafka::KafkaAdapter;
use quarb_kubernetes::KubernetesAdapter;
#[cfg(feature = "kuzu")]
use quarb_kuzu::KuzuAdapter;
use quarb_ldap::LdapAdapter;
use quarb_maildir::MaildirAdapter;
use quarb_memgraph::MemgraphAdapter;
#[cfg(unix)]
use quarb_metatheca::MetathecaAdapter;
#[cfg(feature = "heavy")]
use quarb_mongodb::MongodbAdapter;
use quarb_mount::Shared;
#[cfg(feature = "heavy")]
use quarb_mssql::MssqlAdapter;
#[cfg(feature = "heavy")]
use quarb_mysql::MysqlAdapter;
use quarb_neo4j::Neo4jAdapter;
use quarb_neptune::NeptuneAdapter;
use quarb_objstore::ObjstoreAdapter;
#[cfg(feature = "heavy")]
use quarb_oracle::OracleAdapter;
use quarb_postgres::PostgresAdapter;
use quarb_redis::RedisAdapter;
use quarb_serve::ServeAdapter;
use quarb_sparql::SparqlAdapter;
use quarb_sqlite::SqliteAdapter;
use quarb_tree_sitter::TreeSitterAdapter;
use quarb_xlsx::XlsxAdapter;
use quarb_xml::XmlAdapter;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The name of the option that says which row holds a tabular
/// source's header, as the engine spells it (one place:
/// [`quarb::adapter::HEADER_ROW_OPTION`]).
const HEADER_ROW: &str = quarb::adapter::HEADER_ROW_OPTION;

/// What a mount string alone shows wrong, as the error the tools
/// tell it by: `error SYNTAX (mount): parse error: …`, the words as
/// they were, as a word that is no reading is told. An option that
/// is not known, a value that an option does not take, an option
/// that the target's kind does not take, a scheme that no source
/// opens (the engine's item WI115; the documents' session's ruling
/// of 2026-12-23 on the row of SOURCE_NOT_OPENED: "what the mount
/// string alone shows wrong … is SYNTAX at the mount"). What the
/// opening shows is the other code's ([`not_opened`]). Through 0.79
/// each printed with no code, as the plain `Error:`.
fn mount_string_fault(words: String) -> anyhow::Error {
    quarb::QuarbError::parse(words).with_site("mount").into()
}

/// A mount that the run forbids, the source being one that could be
/// opened: `--no-graft` against a mount string that asks for a
/// graft. REFUSED at the mount (lang's reading of 2026-12-23, on the
/// specification's own word, "a mount string that asks for a graft
/// in such a run is refused").
fn run_refuses_mount(words: String) -> anyhow::Error {
    quarb::QuarbError::refused(words).with_site("mount").into()
}

/// Refuse a mount string for what it alone shows wrong
/// ([`mount_string_fault`]), in the words given as `format!` takes
/// them.
macro_rules! bail_mount {
    ($($words:tt)+) => {
        return Err(mount_string_fault(format!($($words)+)))
    };
}

/// Hold a mount string to a condition, or refuse it
/// ([`bail_mount`]).
macro_rules! ensure_mount {
    ($held:expr, $($words:tt)+) => {
        if !$held {
            bail_mount!($($words)+);
        }
    };
}

/// The source boundary of one open: the options the target carried
/// — `?encoding=` (the explicit label), `?delimiter=` / `?decimal=`
/// for a delimited file, `?references=STANDARD` for a text reading —
/// and the record of the decoding a read made, which goes on the
/// mount's root as `:::encoding` / `:::replaced`. One per target
/// opened, passed to every door and reader; nothing about a source
/// lives in a thread-local.
#[derive(Clone, Default)]
pub struct SourceCtx {
    encoding: std::cell::RefCell<Option<String>>,
    /// The `?format=NOTATION` of a plain mount: every leaf beneath
    /// reads as it (spec: Grafting).
    format: std::cell::RefCell<Option<String>>,
    /// The `?graft=json2` of a plain mount: the property readings
    /// its grafts take (leaves, members, cells).
    graft: std::cell::RefCell<quarb_compose::DataGraft>,
    /// Whether a composing layer asked for it: a source that grafts
    /// nothing never does, and its `?graft=` is refused.
    graft_taken: std::cell::Cell<bool>,
    /// Whether the mount string asks for its documents to be grafted:
    /// the key `graft` with no value, `dir?graft`, or with a reading,
    /// `dir?graft=json2` (the user's rulings of 2026-12-01: the mount
    /// string turns the graft on for its one mount, in every host and
    /// in a model; `--graft` stays the command line's switch for
    /// every mount).
    grafted: std::cell::Cell<bool>,
    /// The `?crosslinks=order,customer` of a database file: the
    /// labels of the references it holds in memory.
    crosslinks: std::cell::RefCell<Vec<String>>,
    /// Whether a database took them: another source has no
    /// reference to hold, and its `?crosslinks=` is refused.
    crosslinks_taken: std::cell::Cell<bool>,
    /// The `?schema=NAME` of a database file: the schema it is read
    /// in (a DuckDB file's; the user's ruling AS140 (iii) of
    /// 2026-12-16).
    schema: std::cell::RefCell<Option<String>>,
    /// Whether a database took it: on another source it would do
    /// nothing and is refused.
    schema_taken: std::cell::Cell<bool>,
    /// The `?include=PATTERN` of a directory mount: the files the
    /// directory lists (the user's ruling of 2026-11-28).
    include: std::cell::RefCell<Option<String>>,
    /// Whether a directory's opener took it: on a single file, and on a
    /// directory read as one document, the option would do nothing and
    /// is refused.
    include_taken: std::cell::Cell<bool>,
    csv: std::cell::RefCell<quarb_csv::CsvOptions>,
    /// The `?headerrow=N` of a tabular source: the row that holds its
    /// header, a delimited file's line or a row of every sheet of a
    /// workbook (the user's ruling of 2026-12-22, L107).
    header_row: std::cell::Cell<Option<usize>>,
    /// Whether a reader of tables took it: on another source it would
    /// do nothing and is refused.
    header_row_taken: std::cell::Cell<bool>,
    /// The first step of the mount's `?root=PATH`, where it has one:
    /// in a workbook the sheet that the root names. Where a header's
    /// row is named too it is that sheet's alone, and the workbook's
    /// reader is handed the sheet (spec: Mounts, the header's row).
    root_step: std::cell::RefCell<Option<String>>,
    references: std::cell::RefCell<Option<String>>,
    /// The `?notes=mounted` or `?notes=hidden` of a text reading: the
    /// notes in the tree, under a node of their family at the root.
    notes: std::cell::RefCell<Option<String>>,
    /// The `?scheme=` and `?milestones=inline` of a text reading:
    /// what the mount asks of the milestones its source declares.
    citing: std::cell::RefCell<quarb_text_koine::Citing>,
    /// Where the text last read ([`read_prose`]) starts in its file,
    /// in bytes: 0, or 3 past a byte-order mark; `None` where the
    /// text is not the file's bytes (another encoding, a sequence
    /// replaced) or no file was read. What `:::offset` counts from.
    source_base: std::cell::Cell<Option<u32>>,
    record: std::cell::RefCell<Option<(String, usize)>>,
}

impl SourceCtx {
    /// The `?encoding=` label in force, if one was given.
    pub fn encoding(&self) -> Option<String> {
        self.encoding.borrow().clone()
    }

    /// The `?format=NOTATION` in force for a plain mount, if given.
    pub fn format(&self) -> Option<String> {
        self.format.borrow().clone()
    }

    /// The `?graft=` in force for a plain mount: the readings its
    /// data grafts take (none named: scalars as child nodes).
    pub fn data_graft(&self) -> quarb_compose::DataGraft {
        self.graft_taken.set(true);
        *self.graft.borrow()
    }

    /// The `?crosslinks=` in force for a database file: the labels
    /// of the references it holds in memory (none named: none).
    pub fn crosslinks(&self) -> Vec<String> {
        self.crosslinks_taken.set(true);
        self.crosslinks.borrow().clone()
    }

    /// Whether a `?crosslinks=` was given and no database took it.
    pub fn crosslinks_untaken(&self) -> bool {
        !self.crosslinks.borrow().is_empty() && !self.crosslinks_taken.get()
    }

    /// The `?schema=` in force for a database file: the schema it is
    /// read in (none named: the database's own first).
    pub fn schema(&self) -> Option<String> {
        self.schema_taken.set(true);
        self.schema.borrow().clone()
    }

    /// Whether a `?schema=` was given and no database took it.
    pub fn schema_untaken(&self) -> bool {
        self.schema.borrow().is_some() && !self.schema_taken.get()
    }

    /// What a `?schema=` that no database took is told: which sources
    /// take one.
    pub fn refuse_untaken_schema(shown: &str) -> anyhow::Error {
        mount_string_fault(format!(
            "{shown}: schema= names the schema a database is read in (a DuckDB file's, and \
             in the URL of PostgreSQL and SQL Server); this source has none"
        ))
    }

    /// The `?include=PATTERN` in force for a directory mount: the files
    /// the directory lists (none given: every file). Asked by the
    /// directory's opener, which hands it to the walk.
    pub fn include(&self) -> Option<String> {
        self.include_taken.set(true);
        self.include.borrow().clone()
    }

    /// Whether an `?include=` was given and no directory took it.
    pub fn include_untaken(&self) -> bool {
        self.include.borrow().is_some() && !self.include_taken.get()
    }

    fn set_include(&self, pattern: Option<&str>) {
        *self.include.borrow_mut() = pattern.map(str::to_string);
        self.include_taken.set(false);
    }

    /// Whether a `?graft=` was given and no composing layer took it:
    /// the source is one document and grafts none.
    pub fn graft_untaken(&self) -> bool {
        (*self.graft.borrow() != quarb_compose::DataGraft::default() || self.grafted.get())
            && !self.graft_taken.get()
    }

    /// Whether the mount string asks for its documents to be grafted
    /// (`?graft`, `?graft=READING`).
    pub fn grafted(&self) -> bool {
        self.grafted.get()
    }

    fn set_encoding(&self, label: &str) {
        *self.encoding.borrow_mut() = Some(label.to_string());
    }

    fn clear_encoding(&self) {
        *self.encoding.borrow_mut() = None;
    }

    /// The delimited-file options in force, the header's row among
    /// them: who asks reads delimited files, and takes it.
    pub fn csv(&self) -> quarb_csv::CsvOptions {
        quarb_csv::CsvOptions {
            header_row: self.header_row(),
            ..self.csv.borrow().clone()
        }
    }

    fn set_csv(&self, next: quarb_csv::CsvOptions) {
        *self.csv.borrow_mut() = next;
    }

    /// The `?headerrow=N` in force for a tabular source: the row that
    /// holds its header (none named: the first). Asked by the readers
    /// of delimited files and of workbooks.
    pub fn header_row(&self) -> Option<usize> {
        self.header_row_taken.set(true);
        self.header_row.get()
    }

    /// Whether a `?headerrow=` was given and no reader of tables took
    /// it.
    pub fn header_row_untaken(&self) -> bool {
        self.header_row.get().is_some() && !self.header_row_taken.get()
    }

    /// What a `?headerrow=` that no reader of tables took is told:
    /// which sources take one.
    pub fn refuse_untaken_header_row(shown: &str) -> anyhow::Error {
        mount_string_fault(format!(
            "{shown}: {HEADER_ROW}= names the row that holds the header of a tabular source (a \
             delimited file's line, a row of every sheet of a workbook); this source has none"
        ))
    }

    fn set_header_row(&self, row: Option<usize>) {
        self.header_row.set(row);
        self.header_row_taken.set(false);
    }

    /// The first step of the mount's root (`scrolls` of
    /// `?root=/scrolls/3`), where the mount has one.
    fn root_step(&self) -> Option<String> {
        self.root_step.borrow().clone()
    }

    fn set_root(&self, root: Option<&str>) {
        *self.root_step.borrow_mut() = root.and_then(quarb::target::first_step);
    }

    fn references(&self) -> Option<String> {
        self.references.borrow().clone()
    }

    fn set_references(&self, standard: Option<&str>) {
        *self.references.borrow_mut() = standard.map(str::to_string);
    }

    fn notes(&self) -> Option<String> {
        self.notes.borrow().clone()
    }

    fn set_notes(&self, how: Option<&str>) {
        *self.notes.borrow_mut() = how.map(str::to_string);
    }

    fn set_scheme(&self, scheme: Option<&str>) {
        self.citing.borrow_mut().scheme = scheme.map(str::to_string);
    }

    fn set_milestones_inline(&self, inline: bool) {
        self.citing.borrow_mut().inline = inline;
    }

    /// Run a read of one source under the mount's `?scheme=` and
    /// `?milestones=`: atrep's importers and the lowering read them
    /// there, whatever the reading.
    fn cited<R>(&self, read: impl FnOnce() -> R) -> R {
        let citing = self.citing.borrow().clone();
        quarb_text_koine::with_citing(citing, read)
    }

    fn set_record(&self, encoding: String, replaced: usize) {
        *self.record.borrow_mut() = Some((encoding, replaced));
    }

    /// The decoding record of the read this context saw, taken.
    pub fn take_record(&self) -> Option<(String, usize)> {
        self.record.borrow_mut().take()
    }
}

/// A file that the run names beside its sources and cannot open or
/// read, told under SOURCE_NOT_OPENED at its own site: a model
/// (`model`), a definitions file (`defs`), a units file (`units`), a
/// references document (`refs`), a sentence bond file (`desm`),
/// a notebook (`run`). The user's ruling of 2026-12-23 on L114,
/// "(a)", names a model and a definitions file and reads the code
/// "as a file that the run names and cannot open"; the others follow
/// by the documents' session's reading of it, the general rule. Each
/// printed with no code, as `Error: reading FILE` and the cause
/// under it. `what` says the file in a word or two, and the line
/// names it once: `error SOURCE_NOT_OPENED (defs): definitions
/// 'nosuch.quarb': No such file or directory (os error 2)`. A file
/// that is read and does not parse keeps the words it had.
pub fn file_not_opened(
    site: &str,
    what: &str,
    path: &Path,
    e: impl std::fmt::Display,
) -> anyhow::Error {
    quarb::QuarbError::told(
        quarb::diagnostic::SOURCE_NOT_OPENED,
        site,
        format!("{what} '{}': {e}", path.display()),
    )
    .into()
}

/// The bonds of one `--desm` file, loaded: a file that cannot be
/// opened or read is told by [`file_not_opened`], and one that is
/// read and does not parse in the words it had.
pub fn load_bonds(file: &Path) -> anyhow::Result<syndesmos::Syndesmos> {
    syndesmos::Syndesmos::load(file).map_err(|e| match e.downcast::<std::io::Error>() {
        Ok(io) => file_not_opened("desm", "sentence bond file", file, io),
        Err(e) => anyhow::anyhow!("reading {}: {e}", file.display()),
    })
}

/// Read and parse the `--refs` document into the relational form,
/// `(field, container)` pairs. (The Firebase adapter parses the
/// same file into its own path-shaped form.) Empty when no --refs.
pub fn relational_refs(refs: &Option<PathBuf>) -> anyhow::Result<Vec<(String, String)>> {
    match refs {
        Some(f) => {
            let text = std::fs::read_to_string(f)
                .map_err(|e| file_not_opened("refs", "references document", f, e))?;
            quarb_relational::parse_refs(&text).map_err(|e| anyhow::anyhow!("parsing refs: {e}"))
        }
        None => Ok(Vec::new()),
    }
}

/// Whether the input is a Quarb query file (`.quarb`), to be
/// reflected as a query arbor.
pub fn is_quarb(path: Option<&Path>) -> bool {
    path.and_then(Path::extension)
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("quarb"))
}

/// Whether the input names a PostgreSQL connection rather than a
/// file: a `postgres://` / `postgresql://` URL, or the keyword
/// form (`host=... dbname=...`).
pub fn is_pg_config(s: &str) -> bool {
    s.starts_with("postgres://") || s.starts_with("postgresql://") || s.starts_with("host=")
}

/// Whether the extension belongs to a format the text dispatch
/// owns: the archive/SQLite magic sniffs must not pre-empt these —
/// a CSV whose first cell starts with "PK" is still a CSV.
pub fn known_text_ext(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "quarb"
                | "csv"
                | "tsv"
                | "json"
                | "jsonl"
                | "ndjson"
                | "yaml"
                | "yml"
                | "toml"
                | "md"
                | "markdown"
                | "kaiv"
                | "daiv"
                | "raiv"
                | "atd"
                | "atk"
                | "xml"
                | "fb2"
                | "svg"
                | "xhtml"
                | "html"
                | "htm"
                | "txt"
                | "conllu"
                | "conllup"
        )
    })
}

/// Zip-family or tar archives, by extension or magic bytes. The
/// magic sniff skips extensions the text dispatch owns.
pub fn is_archive(path: &Path) -> bool {
    if let Some(e) = path.extension().and_then(|e| e.to_str())
        && (quarb_archive::archive_extension(e) || quarb_archive::container_extension(e))
    {
        return true;
    }
    if known_text_ext(path) {
        return false;
    }
    // By its first bytes under any other name: the magic of a zip, a
    // compressed stream, a 7z, a RAR, a CHM, or a tar's header block
    // (`backup.dat`).
    let mut buf = [0u8; 512];
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut got = 0;
    while got < buf.len() {
        match std::io::Read::read(&mut f, &mut buf[got..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => got += k,
        }
    }
    quarb_archive::sniff(&buf[..got])
}

/// Whether the input is a SQLite database: by extension
/// (`.db` / `.sqlite` / `.sqlite3`), or by the 16-byte magic (again
/// skipped for extensions the text dispatch owns).
pub fn is_sqlite(path: &Path) -> bool {
    if path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        e.eq_ignore_ascii_case("db")
            || e.eq_ignore_ascii_case("sqlite")
            || e.eq_ignore_ascii_case("sqlite3")
    }) {
        return true;
    }
    if known_text_ext(path) {
        return false;
    }
    let mut buf = [0u8; 16];
    std::fs::File::open(path)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut buf))
        .is_ok()
        && &buf == b"SQLite format 3\0"
}

/// Whether an extension (in lower case) is a workbook's: the
/// spreadsheets, with the macro-enabled, binary and add-in forms.
fn workbook_extension(ext: &str) -> bool {
    matches!(ext, "xlsx" | "xls" | "ods" | "xlsm" | "xlsb" | "xlam")
}

/// Whether a file's name says, by its extension alone, a format
/// that this build reads: what a mount of the name is opened as
/// before a byte of it is read. The lists are the opener's own, the
/// ones its arms decide by. A name with no extension, or with one
/// that no reader keys on, is read by its content and answers
/// false, and so do a SQLite database's own extensions (`.db`,
/// `.sqlite`, `.sqlite3`): under each of those a save writes a
/// SQLite file.
///
/// A tool's save asks it (spec: Adapters, the paragraph on
/// materialization: "a name whose extension belongs to a format
/// that is read and not written, a workbook's among them, is
/// refused"): what it wrote under such a name would not read back.
pub fn read_by_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    let ext = ext.as_str();
    known_text_ext(path)
        || workbook_extension(ext)
        || edition_ext(ext)
        || matches!(ext, "duckdb" | "ddb" | "pdf" | "cbor")
        || is_djvu(path)
        || is_ofd(path)
        || path.to_str().is_some_and(binary_text_name)
        || text_only_kind(path).is_some()
        || quarb_tree_sitter::supported(ext)
        || quarb_archive::archive_extension(ext)
        || quarb_archive::container_extension(ext)
}

/// The CSV field delimiter implied by the file extension: `.csv`
/// (comma) or `.tsv` (tab), else not a CSV file.
pub fn csv_delimiter(path: Option<&Path>) -> Option<u8> {
    let ext = path?.extension()?.to_str()?;
    if ext.eq_ignore_ascii_case("csv") {
        Some(b',')
    } else if ext.eq_ignore_ascii_case("tsv") {
        Some(b'\t')
    } else {
        None
    }
}

/// Whether the input is an atrep document: the first content line
/// (after an optional shebang) is a dialektos declaration in either
/// sigil — `@@@!<id>` or `\\\!<id>`. Extension dispatch handles
/// `.atd`/`.atk`; this sniff catches stdin and unsuffixed files,
/// and cannot collide with the `<`-leading XML/HTML sniffs.
pub fn is_atrep(text: &str) -> bool {
    let mut lines = text.lines();
    let mut first = lines.next().unwrap_or("");
    if first.starts_with("#!") {
        first = lines.next().unwrap_or("");
    }
    let decl = first.trim_start();
    decl.starts_with("@@@!") || decl.starts_with("\\\\\\!")
}

/// The refusal of a USFM file mounted with no reading named: the
/// file, and the mounts that read it (each one run on a gospel
/// before it was written here). `file` is the target as written.
pub fn usfm_wants_a_reading(file: &str) -> String {
    format!(
        "{file}: a USFM file reads under a reading: text:{file}, lit:{file}, koine:{file} or \
         corpus:{file}"
    )
}

/// The refusal of USFM on standard input under `--format usfm`
/// (`notation` as written, `usfm` or `sfm`): the two mounts that
/// read it there.
pub fn usfm_stdin_wants_a_reading(notation: &str) -> String {
    format!(
        "--format {notation}: USFM on standard input reads under a reading: \
         lit:-?format=usfm or koine:-?format=usfm"
    )
}

/// The atrep adapter over the text of the document at `path`: an
/// error names that file, as the readings' own (`text:essay.atd`)
/// do, and not the parser's `<memory>.atd`.
fn atrep_text_of(text: &str, path: &Path) -> anyhow::Result<AtrepAdapter> {
    AtrepAdapter::parse_text_of(text, path)
        .with_context(|| format!("reading {} as an atrep document", path.display()))
}

/// Whether the file's head is plain XML for the stream: no declared
/// encoding but UTF-8, and no vocabulary the koine route reads at the
/// text level.
fn xml_head_is_plain(p: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(p) else {
        return false;
    };
    let mut head = vec![0u8; 8192];
    let Ok(n) = f.read(&mut head) else {
        return false;
    };
    head.truncate(n);
    if let Some(enc) = quarb_xml::declared_encoding(&head)
        && !enc.eq_ignore_ascii_case("utf-8")
        && !enc.eq_ignore_ascii_case("utf8")
    {
        return false;
    }
    let text = String::from_utf8_lossy(&head);
    quarb_text_koine::detect_xml_kind(&text).is_none()
}

/// Whether the input should be parsed as XML: an `.xml`/`.svg`/
/// `.xhtml` extension, or content that begins with the `<?xml`
/// prologue. Checked before HTML, whose generic `<` sniff would
/// otherwise swallow XML.
pub fn is_xml(path: Option<&Path>, text: &str) -> bool {
    let by_ext = path
        .and_then(Path::extension)
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            ["xml", "svg", "xhtml", "fb2"]
                .iter()
                .any(|x| e.eq_ignore_ascii_case(x))
        });
    by_ext || text.trim_start().starts_with("<?xml")
}

/// Whether the input should be parsed as HTML: an `.html`/`.htm`
/// extension, or content that begins with `<`.
pub fn is_html(path: Option<&Path>, text: &str) -> bool {
    let by_ext = path
        .and_then(Path::extension)
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
    by_ext || text.trim_start().starts_with('<')
}

/// An OFD package (GB/T 33190), the fixed-layout reading's text
/// level under `text:`; the plain mount reads the zip's members.
pub fn is_ofd(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("ofd"))
}

/// A DjVu by its extension (`.djvu`, `.djv`): the text layer's
/// reading, at `text:`.
pub fn is_djvu(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("djvu") || e.eq_ignore_ascii_case("djv"))
}

/// The binary text-level producers, by extension: formats whose
/// bytes are a container, not UTF-8. Plain (unprefixed) paths
/// keep their archive reading — `text:` opts into the reader's
/// model.
pub fn binary_text_kind(path: &Path) -> Option<&'static str> {
    // A Lingvo DSL dictionary (`.dsl`, `.dsl.dz`): the koine route's
    // import, under the dictionary vocabulary.
    if quarb_text_koine::is_dsl_path(path) {
        return Some("dsl");
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "docx" => Some("docx"),
        "epub" => Some("epub"),
        // OpenDocument text: the package, the flat XML, and
        // OpenOffice.org 1.0's; `.ods` is a spreadsheet (xlsx's
        // reading), `.odp` a deck, neither a text.
        "odt" | "fodt" | "sxw" => Some("odt"),
        // Hangul Word Processor, the OWPML package; the binary
        // `.hwp` has its own arm below.
        "hwpx" => Some("hwpx"),
        // Uniform Office Format text: UOF 1.0 one XML, UOF 2.0 a
        // package; both by the root `uof:UOF`.
        "uot" | "uof" => std::fs::read(path)
            .ok()
            .filter(|b| quarb_text_uof::is_uof(b))
            .map(|_| "uof"),
        // HWP 5 by its OLE2 magic and FileHeader stream.
        "hwp" => std::fs::read(path)
            .ok()
            .filter(|b| quarb_text_hwpx::is_hwp5(b))
            .map(|_| "hwp"),
        // Word 97–2003 by its OLE2 magic; a plain-text file named
        // `.doc` (the kernel's m68k notes) keeps the plain reading.
        "doc" => std::fs::read(path)
            .ok()
            .filter(|b| quarb_text_doc::is_ole2(b))
            .map(|_| "doc"),
        // A zip under another name whose `mimetype` member
        // declares an OpenDocument text.
        "zip" => std::fs::read(path)
            .ok()
            .filter(|b| quarb_text_odt::declares_text(b))
            .map(|_| "odt"),
        _ => None,
    }
}

/// Whether a name may be a binary document's: every name
/// [`binary_text_kind`] answers for, told by the name alone, for a
/// member of an archive, whose bytes are not unpacked to ask. The
/// kinds told by a file's bytes (`.doc`, `.hwp`, `.uot`) are decided
/// where the bytes lie. A `.zip` is left out: an archive inside an
/// archive is opened as one.
fn binary_text_name(name: &str) -> bool {
    if quarb_text_koine::is_dsl_path(Path::new(name)) {
        return true;
    }
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "docx" | "epub" | "odt" | "fodt" | "sxw" | "hwpx" | "uot" | "uof" | "hwp" | "doc"
            )
        })
}

/// A file with no reading but a text reading's, by its extension,
/// for the refusal of its plain mount: what it is, the model that
/// reads it and that reading's prefix. It is named by the extension
/// alone: a `.doc` may be Word's binary form or a plain text, and
/// `text:` reads both.
///
/// The text model reads a `.tex` and a `.bib` by readers of their
/// own. A reStructuredText, an Org and a Djot file it reads as plain
/// prose (a title with its underline is one paragraph, "Whitewash
/// ========="), where the koine reads their markup, a section and
/// its paragraph: those three are pointed at `koine:`. (They were
/// pointed at `text:`, and a `.bib` at nothing: it answered "parsing
/// JSON: expected value at line 1 column 1". Lang's runs of
/// 2026-12-22.)
fn text_only_kind(path: &Path) -> Option<(&'static str, &'static str, &'static str)> {
    const TEXT: (&str, &str) = ("the text model", "text");
    const KOINE: (&str, &str) = ("the koine", "koine");
    let (what, (model, reading)) = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "doc" => ("a .doc file", TEXT),
        "hwp" => ("an .hwp file", TEXT),
        "rtf" => ("an .rtf file", TEXT),
        // (the marked-up texts that no plain reader takes: each
        // answered "parsing JSON: expected value at line 1 column 1",
        // lang's finding of 2026-12-22)
        "tex" => ("a .tex file", TEXT),
        "bib" => ("a .bib file", TEXT),
        "rst" => ("an .rst file", KOINE),
        "org" => ("an .org file", KOINE),
        "dj" => ("a .dj file", KOINE),
        _ => return None,
    };
    Some((what, model, reading))
}

pub fn binary_text_level(
    kind: &str,
    bytes: &[u8],
    path: &Path,
    ctx: &SourceCtx,
) -> anyhow::Result<quarb_text::TextModel> {
    // (the mount's `?references=` and `?notes=`, as a document read
    // from text takes them: `text:article.docx?references=gost`, the
    // Readings' own example of the option, lowered no reference, on
    // 0.74.0 too, and `text:book.docx?notes=mounted` mounted no note)
    apply_references(binary_text_read(kind, bytes, path, ctx)?, ctx)
}

/// [`binary_text_level`] before the mount's options: the document as
/// its reader reads it.
fn binary_text_read(
    kind: &str,
    bytes: &[u8],
    path: &Path,
    ctx: &SourceCtx,
) -> anyhow::Result<quarb_text::TextModel> {
    match kind {
        "dsl" => quarb_text_koine::parse_dsl_file(path)
            .map_err(|e| anyhow::anyhow!("as a Lingvo DSL dictionary: {e}")),
        "docx" => quarb_text_docx::parse_with_decoding(bytes, &current_decoding(ctx)?)
            .map(|mut m| {
                // Word's sources list lowers under the Latin
                // campi; the census lets ::author answer.
                quarb_text_koine::attach_bib_aliases(&mut m);
                m
            })
            .map_err(|e| anyhow::anyhow!("as Word: {e}")),
        "odt" => quarb_text_odt::parse_with_decoding(bytes, &current_decoding(ctx)?)
            .map_err(|e| anyhow::anyhow!("as OpenDocument: {e}")),
        "hwpx" => quarb_text_hwpx::parse_with_decoding(bytes, &current_decoding(ctx)?)
            .map_err(|e| anyhow::anyhow!("as Hangul Word Processor: {e}")),
        "hwp" => quarb_text_hwpx::parse_hwp_with_decoding(bytes, &current_decoding(ctx)?)
            .map_err(|e| anyhow::anyhow!("as Hangul Word Processor 5: {e}")),
        "uof" => quarb_text_uof::parse_with_decoding(bytes, &current_decoding(ctx)?)
            .map_err(|e| anyhow::anyhow!("as Uniform Office Format: {e}")),
        "doc" => quarb_text_doc::parse(bytes).map_err(|e| anyhow::anyhow!("as Word 97: {e}")),
        _ => quarb_text_epub::parse_with_decoding(bytes, &current_decoding(ctx)?)
            .map_err(|e| anyhow::anyhow!("as EPUB: {e}")),
    }
}

pub enum WebSite {
    Memory(quarb_web::WebAdapter<quarb_web::MemoryStore>),
    /// The store itself: the caller plans before wrapping it.
    Sqlite(quarb_web::db::sqlite::SqliteStore),
    Postgres(quarb_web::db::postgres::PostgresStore),
}

/// `encoding=LABEL` among a reader's own options: validated and
/// set for the reads that follow. Every reader prefix takes it.
pub fn set_encoding_option(label: &str, ctx: &SourceCtx) -> anyhow::Result<()> {
    quarb::source::encoding_for_label(label)
        .ok_or_else(|| mount_string_fault(format!("unknown encoding label {label:?}")))?;
    ctx.set_encoding(label);
    Ok(())
}

/// The source-boundary rule for the mount being opened (its
/// `?encoding=` and the host's declaration reporter), for the
/// layers that read bytes themselves: a directory's grafts, an
/// archive's members, a mailbox, a site's pages.
pub fn current_decoding(ctx: &SourceCtx) -> anyhow::Result<quarb::source::SourceDecoding> {
    let explicit = ctx.encoding();
    quarb_compose::source_decoding(explicit.as_deref()).map_err(|e| anyhow::anyhow!("{e}"))
}

/// The mailbox rule: the mount's option, then the charset a
/// message's own headers declare.
pub fn mail_decoding(ctx: &SourceCtx) -> anyhow::Result<quarb::source::SourceDecoding> {
    let explicit = ctx.encoding();
    quarb::source::SourceDecoding::default()
        .with_declared(|_, b| quarb_maildir::declared_encoding(b))
        .with_option(explicit.as_deref())
        .map_err(|e| anyhow::anyhow!("{e}"))
}

/// A reader prefix with no options of its own (`text:`, `lines:`,
/// `json2:`, `code:`) still takes `?encoding=LABEL`; a path as
/// written is taken as is.
/// A target's options (the review of 2026-11-23, front ends R4: the
/// rule was written out at every place that reads one option, a
/// dozen of them here, in `qua` and in `quai`): the target's path and
/// the text after its FIRST `?`; `None` for a target with no `?`.
///
/// Read by the text alone (the user's ruling of 2026-12-01: the look
/// at the disk goes). The options opened at the LAST `?` unless the
/// whole text named a file, and at an earlier one where the path
/// before it stood on disk and the one before the last did not, so
/// that the same text read one way beside its file and another way
/// away from it. An option's value may hold a `?` of its own (the
/// wildcard of `DIR?include=?ar.txt`): it comes after the first.
/// A target whose path holds a `?` is refused where the mount string
/// is read ([`quarb::read_mount_string`]).
pub fn target_options(target: &str) -> Option<(&str, &str)> {
    // (the first `?` outside double quotes: a quoted path's `?` is
    // its own, and the path comes back in its quotes, which
    // [`own_path`] takes off where it goes to the disk)
    match quarb::target_and_options(target) {
        (path, Some(options)) => Some((path, options)),
        _ => None,
    }
}

/// A target's path as it goes to the disk: the quotes a mount string
/// keeps around a path that holds `?` taken off.
pub fn own_path(path: &str) -> std::borrow::Cow<'_, str> {
    quarb::unquoted_target(path)
}

/// [`own_path`] as a path: what a reader opens for the path its
/// target writes.
fn disk(path: &str) -> PathBuf {
    PathBuf::from(own_path(path).as_ref())
}

/// The name a target with none takes beside other sources: its
/// file's stem, the readings in front and the options set aside.
/// `None` for a URL and for a source's own scheme (`kafka:topic`),
/// which give no file's name: such a mount needs a written one.
pub fn default_mount_name(target: &str) -> Option<String> {
    quarb::target::default_name(target)
}

/// A standing target under other options, in place of whatever it
/// carried after `?` (none where `options` is empty). A database
/// URL's query string is the driver's: the mount's own options
/// (`graft=`, `crosslinks=`) are replaced and the driver's parameters
/// left where they stand (ruling 2026-11-18).
pub fn target_under_options(old: &str, options: &str) -> String {
    if let Some((url, _)) = split_database_url(old) {
        let sep = if url.contains('?') { '&' } else { '?' };
        return if options.is_empty() {
            url
        } else {
            format!("{url}{sep}{options}")
        };
    }
    let bare = match target_options(old) {
        Some((path, _)) => path,
        None => old,
    };
    if options.is_empty() {
        bare.to_string()
    } else {
        format!("{bare}?{options}")
    }
}

/// The pairs of a target's options, `decimal=comma&sci`, the empty
/// ones left out.
pub fn option_pairs(query: &str) -> impl Iterator<Item = &str> {
    query.split('&').filter(|pair| !pair.is_empty())
}

/// Each mount states its own options: a `?references=`, a `?notes=`
/// or a `?scheme=` from an earlier mount does not carry over. Where
/// a reading's mount begins, and nowhere inside it: a reading that
/// hands a file on to another's reader hands its options on too
/// (`text:edition.atd?notes=mounted` reads through the koine route,
/// which cleared them and mounted no note; `?references=` was lost
/// there the same way).
fn reset_reading_options(ctx: &SourceCtx) {
    ctx.set_references(None);
    ctx.set_notes(None);
    ctx.set_scheme(None);
    ctx.set_milestones_inline(false);
}

/// `?encoding=LABEL` on a source that reads bytes of its own and
/// takes no other option, a repository (`git:`) and a mailbox
/// (`mail:`): the label is set for the reads that follow and the
/// path comes back without it. Both crates take a decoding, and
/// their arms passed the one in force; nothing took the option off
/// the target, so `git:repo?encoding=latin1` went to git as the
/// directory's name and was refused. Another option is refused by
/// its name.
fn take_encoding_alone(rest: &str, what: &str, ctx: &SourceCtx) -> anyhow::Result<String> {
    let Some((path, query)) = target_options(rest) else {
        return Ok(rest.to_string());
    };
    for pair in option_pairs(query) {
        // (a refusal names an option and never writes its value)
        let named = quarb::target::option_written(pair);
        match pair.split_once('=') {
            Some(("encoding", label)) => set_encoding_option(label, ctx)?,
            _ => bail_mount!("unknown option '{named}' on {what}:{path}: it takes encoding= alone"),
        }
    }
    Ok(path.to_string())
}

pub fn take_reader_encoding(rest: &str, ctx: &SourceCtx) -> anyhow::Result<String> {
    reset_reading_options(ctx);
    *ctx.format.borrow_mut() = None;
    ctx.set_include(None);
    let Some((path, query)) = target_options(rest) else {
        return Ok(rest.to_string());
    };
    for pair in option_pairs(query) {
        // (a refusal names an option and never writes its value)
        let named = quarb::target::option_written(pair);
        match pair.split_once('=') {
            Some(("encoding", label)) => set_encoding_option(label, ctx)?,
            // `?include=PATTERN`: the files a directory lists (ruling
            // 2026-11-28); a reader that opens no directory leaves it
            // untaken, and the mount is refused
            Some(("include", pattern)) => {
                ensure_mount!(
                    ctx.include.borrow().is_none(),
                    "include= is given once: one pattern names the files"
                );
                // (a pattern that is no pattern is the mount string's
                // own fault, wherever a reader would find it)
                if let Some(fault) = quarb_fs::include_fault(pattern) {
                    bail_mount!("{fault}");
                }
                ctx.set_include(Some(pattern));
            }
            Some(("references", standard)) => set_references_option(standard, ctx)?,
            Some(("notes", how)) => set_notes_option(how, ctx)?,
            Some(("scheme", scheme)) => ctx.set_scheme(Some(scheme)),
            Some(("milestones", how)) => set_milestones_option(how, ctx)?,
            // `?format=NOTATION` names what the bytes are when
            // nothing else does (spec: Grafting): conllu for a
            // treebank on a pipe, usfm for scripture under a name
            // that does not say so (as `lit:` and `koine:` take
            // it), else one of the notations
            Some(("format", notation)) => {
                ensure_mount!(
                    matches!(notation, "conllu" | "usfm" | "sfm")
                        || quarb_compose::is_notation(notation),
                    "format={notation} on {path} names no notation (conllu, usfm, or one of {})",
                    quarb_compose::NOTATIONS.join(", ")
                );
                *ctx.format.borrow_mut() = Some(notation.to_string());
            }
            _ => bail_mount!(
                "unknown option '{named}' on {path} — this reader takes encoding=, references=, \
                 notes=, scheme=, milestones=, format=, and over a directory include="
            ),
        }
    }
    Ok(path.to_string())
}

/// `?notes=mounted` / `?notes=hidden` on a text reading (the user's
/// words of 2026-11-27: "?notes=mounted and ?notes=hidden (for
/// mounted but hidden tokens as we have it now with ?notes=omit)").
/// A note stands outside the tree by default; mounted, each family's
/// notes stand in it under `footnotes` or `endnotes` at the root;
/// hidden, they stand there and hold no tokens. `omit`, the name the
/// second bore through 0.74, is taken as it.
pub const NOTES_OPTIONS: &[&str] = &["mounted", "hidden"];

pub fn set_notes_option(how: &str, ctx: &SourceCtx) -> anyhow::Result<()> {
    notes_option(how, None)?;
    ctx.set_notes(Some(how));
    Ok(())
}

/// The option's value held to its two words (and the old third);
/// the refusal names the reading where the corpus and literary
/// readings' always did.
fn notes_option(how: &str, level: Option<&str>) -> anyhow::Result<()> {
    let level = level.map(|l| format!("{l}: ")).unwrap_or_default();
    ensure_mount!(
        NOTES_OPTIONS.contains(&how) || how == "omit",
        "{level}notes={how} — notes= takes mounted or hidden (a note stands outside the tree \
         by default)"
    );
    Ok(())
}

/// Apply `?notes=` to a model just built, before it is tokenized.
fn mount_notes_as(model: &mut quarb_text::TextModel, how: &str) {
    model.mount_notes();
    if how != "mounted" {
        model.omit_notes(true);
    }
}

/// `?milestones=inline` on a text reading (the user's words of
/// 2026-11-27: "Let's add a ?milestones=inline mount option that
/// simply inserts them into the plain text as "[jhn.3.16]" - that way
/// users can use simple pattern matching to find them"). A milestone
/// stands outside the tree and the prose holds no mark of it by
/// default.
pub fn set_milestones_option(how: &str, ctx: &SourceCtx) -> anyhow::Result<()> {
    ensure_mount!(
        how == "inline",
        "milestones={how} — milestones= takes inline (each milestone written into the prose as \
         its value in square brackets; the prose holds no mark by default)"
    );
    ctx.set_milestones_inline(true);
    Ok(())
}

pub fn set_references_option(standard: &str, ctx: &SourceCtx) -> anyhow::Result<()> {
    ensure_mount!(
        quarb::bibref::STANDARDS.contains(&standard),
        "references={standard} — references= takes {}",
        quarb::bibref::STANDARDS.join(", ")
    );
    ctx.set_references(Some(standard));
    Ok(())
}

/// The readings of a lone string, for `graft(READING:NOTATION)`
/// (spec: Grafting): the string read as `READING:x.NOTATION` would
/// read a source. `text` is the text model of the notation, `corpus`
/// the same with the tokenizer run under the session's bonds,
/// `koine` atrep's importer fed the string, `lit` the literary
/// vocabularies; the options a mount takes (`?conllu=`, `?cast=`)
/// have no place on a string. `None` for a reading this host does
/// not read from a string.
pub fn string_reader(ctx: &SourceCtx) -> quarb_compose::StringReader {
    let ctx = ctx.clone();
    // (a string is no file: what is read from it knows no place in
    // one)
    ctx.source_base.set(None);
    Rc::new(move |reading: &str, notation: &str, text: &str| {
        let ctx = &ctx;
        let err = |e: anyhow::Error| format!("{e:#}");
        // The notation as the extension `text_level` dispatches on.
        let ext = match notation {
            "markdown" => "md",
            "latex" => "tex",
            "text" | "plain" => "txt",
            "tei" => "xml",
            other => other,
        };
        let faux = std::path::PathBuf::from(format!("graft.{ext}"));
        let text_model = || -> anyhow::Result<quarb_text::TextModel> {
            if notation == "conllu" {
                return quarb_text::TextModel::parse_conllu_text(text)
                    .map_err(|e| anyhow::anyhow!("reading CoNLL-U: {e}"));
            }
            text_level(text, Some(&faux), ctx)
        };
        let finish = |m: quarb_text::TextModel, level: &str| {
            finish_corpus(
                m,
                None,
                None,
                None,
                &[],
                None,
                None,
                None,
                None,
                false,
                level,
                ctx,
            )
        };
        Some(match reading {
            "text" => text_model().map_err(err),
            "corpus" => {
                if notation == "conllu" {
                    quarb_text::TextModel::parse_conllu_corpus(text)
                        .map_err(|e| format!("reading CoNLL-U: {e}"))
                } else {
                    text_model().and_then(|m| finish(m, "corpus")).map_err(err)
                }
            }
            "koine" => {
                let k = |r: Result<quarb_text::TextModel, quarb_text_koine::KoineError>| {
                    r.map_err(anyhow::Error::from)
                };
                let imported: anyhow::Result<quarb_text::TextModel> =
                    ctx.cited(|| match notation {
                        "md" | "markdown" => k(quarb_text_koine::parse_markdown(text)),
                        "html" => k(quarb_text_koine::parse_html(text)),
                        "rst" => k(quarb_text_koine::parse_rst(text)),
                        "org" => k(quarb_text_koine::parse_org(text)),
                        "dj" | "djot" => k(quarb_text_koine::parse_djot(text)),
                        "tei" | "docbook" | "jats" | "usx" | "osis" | "fb2" | "rnc"
                        | "opencorpora" | "proiel" => {
                            k(quarb_text_koine::parse_xml_as(text, notation))
                        }
                        "usfm" | "sfm" => k(quarb_text_koine::parse_xml_as(text, "usfm")),
                        "xml" => match quarb_text_koine::detect_xml_kind(text) {
                            Some(kind) => k(quarb_text_koine::parse_xml_as(text, kind)),
                            None => Err(anyhow::anyhow!(
                                "the string declares no XML identity the koine route knows (no \
                             namespace, DOCTYPE, or unambiguous root); name the vocabulary, \
                             graft(koine:tei)"
                            )),
                        },
                        other => Err(anyhow::anyhow!(
                            "no atrep import for {other}; the koine reading takes md, html, rst, \
                         org, djot, tei, docbook, jats, usx, osis, fb2, usfm"
                        )),
                    });
                imported.and_then(|m| apply_references(m, ctx)).map_err(err)
            }
            "lit" => {
                let kind = match notation {
                    "tei" | "usx" | "osis" | "fb2" | "usfm" | "rnc" | "opencorpora" | "proiel" => {
                        Some(notation.to_string())
                    }
                    "sfm" => Some("usfm".to_string()),
                    "xml" => quarb_text_koine::detect_xml_kind(text).map(str::to_string),
                    _ => None,
                };
                let Some(kind) = kind else {
                    return Some(Err(format!(
                        "the literary reading (lit:) reads TEI, USX, OSIS, USFM, FictionBook, RNC, \
                         OpenCorpora and PROIEL, not {notation}"
                    )));
                };
                ctx.cited(|| quarb_text_koine::parse_lit_xml_as_with(text, &kind, None))
                    .map_err(anyhow::Error::from)
                    .and_then(|m| finish(m, "lit"))
                    .map_err(err)
            }
            _ => return None,
        })
    })
}

/// Apply the mount's `?references=` to a model just built (every
/// document of a directory mount alike).
pub fn apply_references(
    mut model: quarb_text::TextModel,
    ctx: &SourceCtx,
) -> anyhow::Result<quarb_text::TextModel> {
    // (where the text read starts in its file: `:::offset` counts
    // the file's bytes, and answers null where the reader was not
    // shown them)
    match ctx.source_base.get() {
        Some(0) => {}
        Some(base) => model.set_source_base(base),
        None => model.forget_source_offsets(),
    }
    if let Some(standard) = ctx.references() {
        model
            .lower_references(&standard)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    // (and its `?notes=`, where the reading took it on the mount)
    if let Some(how) = ctx.notes() {
        mount_notes_as(&mut model, &how);
    }
    Ok(model)
}

/// The web level (`web:`): a directory of built pages or an
/// archive of them (`.tar`, `.tgz`, `.zip`) as one site. Pages
/// join against `?base=<url>`, else the base read off a page's
/// canonical URL.
pub fn web_level(spec: &str, ctx: &SourceCtx) -> anyhow::Result<WebSite> {
    let (path_part, base) = match target_options(spec) {
        Some((p, q)) => {
            let mut base = String::new();
            for pair in q.split('&') {
                // (a refusal names an option and never writes its value)
                let named = quarb::target::option_written(pair);
                match pair.split_once('=') {
                    Some(("base", v)) => base = v.to_string(),
                    Some(("encoding", v)) => set_encoding_option(v, ctx)?,
                    _ => {
                        bail_mount!("unknown web option '{named}' — supported: base=, encoding=")
                    }
                }
            }
            (p, base)
        }
        None => (spec, String::new()),
    };
    if path_part.starts_with("postgres://") || path_part.starts_with("postgresql://") {
        return quarb_web::db::postgres::PostgresStore::open(path_part)
            .map(WebSite::Postgres)
            .map_err(|e| anyhow::anyhow!("opening the site store: {e}"));
    }
    let target = &disk(path_part);
    if target.is_dir() {
        return quarb_web::fs::open_dir_with_decoding(target, &base, current_decoding(ctx)?)
            .map(WebSite::Memory)
            .with_context(|| format!("reading {} as a site", target.display()));
    }
    if is_archive(target) {
        return quarb_web::archive::open_path_with_decoding(target, &base, current_decoding(ctx)?)
            .map(WebSite::Memory)
            .with_context(|| format!("reading {} as a site", target.display()));
    }
    // An index-backed store: a site.db built by quarb-web-ingest.
    if target
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e, "db" | "sqlite" | "sqlite3"))
    {
        return quarb_web::db::sqlite::SqliteStore::open(target)
            .map(WebSite::Sqlite)
            .map_err(|e| anyhow::anyhow!("opening {} as a site store: {e}", target.display()));
    }
    anyhow::bail!(
        "web: takes a directory of pages, an archive of them, or a site.db store, not {}",
        target.display()
    )
}

/// The koine reading (`koine:` — and `text:` on native atrep
/// files): native atrep documents lower directly; Markdown, HTML,
/// reStructuredText, Org, and djot arrive through atrep's
/// endomorphosis importers into their mirror dialects. Anything
/// else refuses by design — no atrep import exists for it yet,
/// and a PDF never will (the print reading is `text:`).
pub fn koine_level(spec: &str, ctx: &SourceCtx) -> anyhow::Result<quarb_text::TextModel> {
    apply_references(koine_level_inner(spec, ctx)?, ctx)
}

pub fn koine_level_inner(spec: &str, ctx: &SourceCtx) -> anyhow::Result<quarb_text::TextModel> {
    // The house ?param syntax: `koine:records.xml?format=jats`
    // forces a format — the third dispatch tier, for stdin-ish,
    // extensionless, or undeclared inputs.
    // (the options are cleared where the `koine:` mount begins: a
    // reading that hands a file on here hands its own on with it)
    let (path_part, format) = match target_options(spec) {
        Some((p, q)) => {
            let mut fmt = None;
            for pair in q.split('&') {
                // (a refusal names an option and never writes its value)
                let named = quarb::target::option_written(pair);
                match pair.split_once('=') {
                    Some(("format", v)) => fmt = Some(v.to_string()),
                    Some(("encoding", v)) => set_encoding_option(v, ctx)?,
                    Some(("references", v)) => set_references_option(v, ctx)?,
                    Some(("notes", v)) => set_notes_option(v, ctx)?,
                    Some(("scheme", v)) => ctx.set_scheme(Some(v)),
                    Some(("milestones", v)) => set_milestones_option(v, ctx)?,
                    _ => bail_mount!(
                        "unknown koine option '{named}' — supported: format=, encoding=, \
                         references=, notes=, scheme=, milestones="
                    ),
                }
            }
            (p, fmt)
        }
        None => (spec, None),
    };
    ctx.cited(|| koine_read(path_part, format, ctx))
}

/// [`koine_level_inner`] past its options: the file read through
/// atrep, by its forced format or its extension.
fn koine_read(
    path_part: &str,
    format: Option<String>,
    ctx: &SourceCtx,
) -> anyhow::Result<quarb_text::TextModel> {
    let target = &disk(path_part);
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    let read = || -> anyhow::Result<String> {
        let text = read_prose(target, ctx)?;
        Ok(match text.strip_prefix('\u{feff}') {
            Some(rest) => rest.to_owned(),
            None => text,
        })
    };
    if let Some(fmt) = format {
        let imported = match fmt.as_str() {
            "atd" | "atk" => {
                return quarb_text_koine::parse_file(target)
                    .with_context(|| format!("reading {} as an atrep document", target.display()));
            }
            "md" | "markdown" => quarb_text_koine::parse_markdown(&read()?),
            "html" => quarb_text_koine::parse_html(&read()?),
            "rst" => quarb_text_koine::parse_rst(&read()?),
            "org" => quarb_text_koine::parse_org(&read()?),
            "dj" | "djot" => quarb_text_koine::parse_djot(&read()?),
            "tei" | "docbook" | "jats" | "usx" | "osis" | "fb2" | "rnc" | "opencorpora"
            | "proiel" => quarb_text_koine::parse_xml_as(&read()?, &fmt),
            "usfm" | "sfm" => quarb_text_koine::parse_xml_as(&read()?, "usfm"),
            // Word through atrep's importer (bytes in): the second
            // route beside the native text:x.docx.
            "docx" => quarb_text_koine::parse_docx(&std::fs::read(target)?),
            // A Lingvo DSL dictionary into lexigramma, lowered under
            // the dictionary vocabulary.
            "dsl" => quarb_text_koine::parse_dsl_file(target),
            // (a value that `format=` does not take here)
            other => bail_mount!(
                "unknown koine format {other:?} — known: md, html, rst, org, djot, tei, docbook, jats, usx, osis, fb2, usfm, docx, dsl, atd"
            ),
        };
        return imported
            .with_context(|| format!("importing {} through atrep as {fmt}", target.display()));
    }
    if quarb_text_koine::is_dsl_path(target) {
        return quarb_text_koine::parse_dsl_file(target)
            .with_context(|| format!("importing {} as a Lingvo DSL dictionary", target.display()));
    }
    let imported = match ext.as_deref() {
        Some("atd" | "atk") => {
            return quarb_text_koine::parse_file(target)
                .with_context(|| format!("reading {} as an atrep document", target.display()));
        }
        Some("docx") => quarb_text_koine::parse_docx(&std::fs::read(target)?),
        Some("usfm" | "sfm") => quarb_text_koine::parse_xml_as(&read()?, "usfm"),
        Some("fb2") => quarb_text_koine::parse_xml_as(&read()?, "fb2"),
        Some("md" | "markdown") => quarb_text_koine::parse_markdown(&read()?),
        Some("html" | "htm") => quarb_text_koine::parse_html(&read()?),
        Some("rst") => quarb_text_koine::parse_rst(&read()?),
        Some("org") => quarb_text_koine::parse_org(&read()?),
        Some("dj" | "djot") => quarb_text_koine::parse_djot(&read()?),
        Some("xml") => {
            // The XML vocabularies dispatch by DECLARED identity:
            // root namespace, DOCTYPE public id, or unambiguous
            // root element — never a statistical guess.
            let text = read()?;
            match quarb_text_koine::detect_xml_kind(&text) {
                Some(kind) => quarb_text_koine::parse_xml_as(&text, kind),
                None => anyhow::bail!(
                    "{} declares no XML identity this route knows (no namespace, DOCTYPE, or unambiguous root) — force one with koine:{}?format=tei|docbook|jats|usx|osis|fb2|rnc|opencorpora|proiel",
                    target.display(),
                    target.display()
                ),
            }
        }
        Some("pdf") => anyhow::bail!(
            "atrep cannot import a PDF — the print reading is text:{}",
            target.display()
        ),
        Some("ofd") => anyhow::bail!(
            "atrep cannot import an OFD — the print reading is text:{}",
            target.display()
        ),
        _ => anyhow::bail!(
            "no atrep import for this format yet — the native reading is text:{}",
            target.display()
        ),
    };
    let told = imported.with_context(|| format!("importing {} through atrep", target.display()));
    // Where the importer refuses a document that a native reader
    // takes, the refusal ends with that reading, as the refusal of a
    // format with no importer does. (An HTML page with an element
    // the importer does not take was told of the element alone:
    // lang's guide review, G1.)
    if matches!(
        ext.as_deref(),
        Some("html" | "htm" | "md" | "markdown" | "docx")
    ) {
        return told.map_err(|e| {
            anyhow::anyhow!("{e:#} — the native reading is text:{}", target.display())
        });
    }
    told
}

/// A document under the property reading (`json2:`, `yaml2:`,
/// `toml2:`, `cbor2:`).
pub enum PropertyDoc {
    Json(JsonAdapter),
    Cbor(quarb_cbor::CborAdapter),
}

/// The prefixes of the property reading, each named for the notation
/// it reads (ruling 2026-11-12: "if we need a second reading on yaml,
/// that should be yaml2, and part of quarb-yaml"; `json2:` is JSON's
/// and JSON lines').
pub const PROPERTY_PREFIXES: [&str; 4] = ["json2", "yaml2", "toml2", "cbor2"];

/// Read `target` under the property reading the prefix names: every
/// one of them the JSON data model with containers as nodes and
/// scalars as properties. The prefix names the notation: `json2:`
/// reads JSON (JSON lines by its extension, or where the text is no
/// one document), `yaml2:` YAML, `toml2:` TOML, `cbor2:` CBOR. A
/// file whose extension names another of the four is refused under
/// `json2:`, naming its own prefix: a user is not made to write
/// `json2:file.yaml`.
pub fn property_reading(
    prefix: &str,
    target: &Path,
    ctx: &SourceCtx,
) -> anyhow::Result<PropertyDoc> {
    use quarb_json::Reading;
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if prefix == "json2" {
        let own = match ext.as_str() {
            "yaml" | "yml" => Some(("YAML", "yaml2")),
            "toml" => Some(("TOML", "toml2")),
            "cbor" => Some(("CBOR", "cbor2")),
            _ => None,
        };
        if let Some((what, right)) = own {
            anyhow::bail!(
                "json2: reads JSON and JSON lines; '{}' is {what}: write '{right}:{}'",
                target.display(),
                target.display()
            );
        }
    }
    if prefix == "cbor2" {
        let bytes =
            std::fs::read(target).with_context(|| format!("reading {}", target.display()))?;
        let a =
            quarb_cbor::CborAdapter::parse_as(&bytes, Reading::Property).context("parsing CBOR")?;
        return Ok(PropertyDoc::Cbor(a));
    }
    let text = read_prose(target, ctx)?;
    let a = match prefix {
        "yaml2" => quarb_yaml::parse_as(&text, Reading::Property).context("parsing YAML")?,
        "toml2" => quarb_toml::parse_as(&text, Reading::Property).context("parsing TOML")?,
        _ if matches!(ext.as_str(), "jsonl" | "ndjson") => {
            JsonAdapter::parse_lines_as(&text, Reading::Property).context("parsing JSONL")?
        }
        _ => match JsonAdapter::parse_as(&text, Reading::Property) {
            Ok(a) => a,
            Err(e) => match JsonAdapter::parse_lines_as(&text, Reading::Property) {
                Ok(a) => a,
                Err(_) => return Err(e).context("parsing JSON"),
            },
        },
    };
    Ok(PropertyDoc::Json(a))
}

/// The corpus reading (`corpus:`): the text-level
/// reading of a document with every prose block's tokens as its
/// children — the tokenizer decided once, at mount. Every source
/// `text:` reads as a prose model qualifies: plain text, HTML,
/// Markdown, LaTeX, atrep, TEI and the other koine dialects,
/// .docx and .epub. An archive of such documents is read member by
/// member where it is mounted ([`archive_member_reader`]), as a
/// directory of them is; this reads one document. A PDF's reading
/// is line geometry, never prose.
pub fn corpus_level(
    rest: &str,
    allow_shell: bool,
    ctx: &SourceCtx,
) -> anyhow::Result<quarb_text::TextModel> {
    // The house ?param syntax: `?conllu=FILE` takes the tokens,
    // sentences and annotation from a CoNLL-U sidecar; `?annotate=CMD`
    // runs a command over the document's prose (stdin) and reads
    // CoNLL-U from its stdout — under the shell gate, like sh().
    // `?format=conllu` names the reading when no extension can
    // (a pipe, an extensionless file). Nothing is sniffed: a file
    // with no ending is read as prose unless the option names it.
    let (rest, conllu, annotate, desm, format, cast, places, modernize, notes, sentences) =
        match target_options(rest) {
            Some((p, q)) => {
                let (
                    mut conllu,
                    mut annotate,
                    mut desm,
                    mut format,
                    mut cast,
                    mut places,
                    mut modernize,
                    mut notes,
                    mut sentences,
                ) = (None, None, Vec::new(), None, None, None, None, None, None);
                for pair in q.split('&') {
                    // (a refusal names an option and never writes its value)
                    let named = quarb::target::option_written(pair);
                    match pair.split_once('=') {
                        Some(("conllu", v)) => conllu = Some(v.to_string()),
                        Some(("sentences", v)) => sentences = Some(v.to_string()),
                        Some(("annotate", v)) => annotate = Some(v.to_string()),
                        Some(("desm", v)) => desm.push(v.to_string()),
                        Some(("cast", v)) => cast = Some(v.to_string()),
                        Some(("places", v)) => places = Some(v.to_string()),
                        Some(("modernize", v)) => modernize = Some(v.to_string()),
                        Some(("notes", v)) => notes = Some(v.to_string()),
                        Some(("scheme", v)) => ctx.set_scheme(Some(v)),
                        Some(("milestones", v)) => set_milestones_option(v, ctx)?,
                        Some(("encoding", v)) => set_encoding_option(v, ctx)?,
                        Some(("format", "conllu")) => format = Some("conllu"),
                        // (scripture under a name that does not say
                        // so, as `lit:` and `koine:` take it)
                        Some(("format", "usfm" | "sfm")) => format = Some("usfm"),
                        Some(("format", v)) => bail_mount!(
                            "corpus: format={v} names nothing this reading takes — format= takes \
                             conllu or usfm"
                        ),
                        _ => bail_mount!(
                            "unknown corpus option '{named}' — supported: conllu=, sentences=, annotate=, desm=, cast=, places=, modernize=, notes=, scheme=, milestones=, format=, encoding="
                        ),
                    }
                }
                (
                    p, conllu, annotate, desm, format, cast, places, modernize, notes, sentences,
                )
            }
            None => (
                rest,
                None,
                None,
                Vec::new(),
                None,
                None,
                None,
                None,
                None,
                None,
            ),
        };
    let target = &disk(rest);
    if is_ofd(target) {
        anyhow::bail!(
            "corpus: needs a prose reading, and an OFD's is line geometry — text:{rest} reads its lines"
        );
    }
    // (a DjVu answered "not valid UTF-8 at byte 24 … say its encoding
    // with ?encoding=LABEL", which names no way through: its bytes
    // are no text in any encoding)
    if is_djvu(target) {
        anyhow::bail!(
            "corpus: needs a prose reading, and a DjVu's is the zones of its pages — text:{rest} reads them"
        );
    }
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    if ext.as_deref() == Some("pdf") {
        anyhow::bail!(
            "corpus: needs a prose reading, and a PDF's is line geometry — text:{rest} reads its lines"
        );
    }
    // A treebank is its own annotation: the file's
    // tokens under its sentences; `conllu=` / `annotate=` do not
    // apply.
    // (an option that the target's kind does not take)
    let own_annotation = || -> anyhow::Result<()> {
        ensure_mount!(
            conllu.is_none() && annotate.is_none(),
            "corpus: {rest} is its own annotation — conllu= and annotate= apply to prose"
        );
        Ok(())
    };
    // A treebank is its own tokens: the cast table and the
    // spelling table still apply.
    let treebank_options = |mut m: quarb_text::TextModel| -> anyhow::Result<quarb_text::TextModel> {
        if let Some(t) = &modernize {
            // (the tables are a list of the build's: a name that is
            // none of them is the mount string's fault)
            m.set_orthography(t)
                .map_err(|e| mount_string_fault(format!("corpus: {e}")))?;
        }
        if let Some(f) = &cast {
            let rows = quarb_text::CastRow::read_csv(f)
                .map_err(|e| anyhow::anyhow!("corpus: reading the cast table {f}: {e}"))?;
            m.apply_cast(&rows);
        }
        if let Some(f) = &places {
            let rows = quarb_text::CastRow::read_csv(f)
                .map_err(|e| anyhow::anyhow!("corpus: reading the places table {f}: {e}"))?;
            m.apply_places(&rows);
        }
        Ok(m)
    };
    if matches!(ext.as_deref(), Some("conllu" | "conllup")) || format == Some("conllu") {
        own_annotation()?;
        let text = read_prose(target, ctx)?;
        let mut m = quarb_text::TextModel::parse_conllu_corpus(&text)
            .map_err(|e| anyhow::anyhow!("reading {rest} as CoNLL-U: {e}"))?;
        m.set_document_path(rest);
        return treebank_options(m);
    }
    // A directory of treebank files — a UD treebank's train / dev /
    // test, a release — reads as one corpus, a section per file.
    if target.is_dir() {
        own_annotation()?;
        let files = quarb_text::read_conllu_dir_with(target, &current_decoding(ctx)?)
            .map_err(|e| anyhow::anyhow!("corpus: over a directory reads its treebank — {e}"))?;
        let refs: Vec<(&str, &str)> = files
            .iter()
            .map(|(n, t)| (n.as_str(), t.as_str()))
            .collect();
        let mut m = quarb_text::TextModel::parse_conllu_corpus_set(&refs)
            .map_err(|e| anyhow::anyhow!("reading {rest} as CoNLL-U: {e}"))?;
        m.set_document_path(rest);
        return treebank_options(m);
    }
    let model = if matches!(ext.as_deref(), Some("atd" | "atk" | "usfm" | "sfm")) {
        koine_level(rest, ctx)?
    } else if let Some(kind) = binary_text_kind(target) {
        let bytes =
            std::fs::read(target).with_context(|| format!("reading {}", target.display()))?;
        binary_text_level(kind, &bytes, target, ctx)
            .with_context(|| format!("reading {}", target.display()))?
    } else {
        let text = read_prose(target, ctx)?;
        if is_xml(Some(target), &text) {
            koine_level(rest, ctx)?
        } else if format == Some("usfm") {
            let mut m = apply_references(
                ctx.cited(|| quarb_text_koine::parse_xml_as(&text, "usfm"))
                    .map_err(|e| anyhow::anyhow!("reading {rest} as USFM: {e}"))?,
                ctx,
            )?;
            m.set_document_path(&target.display().to_string());
            m
        } else if ext.is_none() && format == Some("conllu") {
            // A pipe or an extensionless file carrying CoNLL-U reads
            // as the treebank when `?format=conllu` says so; nothing
            // is sniffed (spec: Grafting).
            own_annotation()?;
            let mut m = quarb_text::TextModel::parse_conllu_corpus(&text)
                .map_err(|e| anyhow::anyhow!("reading {rest} as CoNLL-U: {e}"))?;
            m.set_document_path(rest);
            return treebank_options(m);
        } else {
            let mut m = text_level(&text, Some(target), ctx)?;
            m.set_document_path(&target.display().to_string());
            m
        }
    };
    finish_corpus(
        model,
        conllu,
        sentences,
        annotate,
        &desm,
        cast,
        places,
        modernize,
        notes,
        allow_shell,
        "corpus",
        ctx,
    )
}

/// The corpus reading's second half, shared with `lit:`: the
/// sidecar or command annotation, else the tokenizer with the
/// session's and the mount's sentence bonds.
pub fn finish_corpus(
    mut model: quarb_text::TextModel,
    conllu: Option<String>,
    sentences: Option<String>,
    annotate: Option<String>,
    desm: &[String],
    cast: Option<String>,
    places: Option<String>,
    modernize: Option<String>,
    notes: Option<String>,
    allow_shell: bool,
    level: &str,
    ctx: &SourceCtx,
) -> anyhow::Result<quarb_text::TextModel> {
    if let Some(how) = notes.as_deref() {
        notes_option(how, Some(level))?;
        mount_notes_as(&mut model, how);
    }
    if let Some(table) = &modernize {
        model
            .set_orthography(table)
            .map_err(|e| mount_string_fault(format!("{level}: {e}")))?;
    }
    // A given segmentation: the `.sentences` file replaces the
    // computed tier on this mount; bonds do not apply.
    if let Some(file) = sentences {
        ensure_mount!(
            conllu.is_none() && annotate.is_none(),
            "{level}: sentences= is a given segmentation of its own; it takes neither conllu= nor annotate="
        );
        ensure_mount!(
            desm.is_empty(),
            "{level}: sentences= gives the sentences as they are; desm= does not apply"
        );
        let text = quarb_compose::read_source(Path::new(&file), ctx.encoding().as_deref())
            .with_context(|| format!("reading {file} as sentences"))?
            .map_err(|e| anyhow::anyhow!("reading {file} as sentences: {e}"))?
            .text;
        model
            .tokenize_given(&text)
            .map_err(|e| anyhow::anyhow!("{level}: {file}: {e}"))?;
        return finish_corpus_tables(model, cast, places, level);
    }
    let conllu_text = match (conllu, annotate) {
        (Some(_), Some(_)) => bail_mount!("{level}: takes conllu= or annotate=, not both"),
        (Some(file), None) => Some(
            // A sidecar is a source too; its record stays its own.
            quarb_compose::read_source(Path::new(&file), ctx.encoding().as_deref())
                .with_context(|| format!("reading {file} as CoNLL-U"))?
                .map_err(|e| anyhow::anyhow!("reading {file} as CoNLL-U: {e}"))?
                .text,
        ),
        (None, Some(cmd)) => {
            anyhow::ensure!(
                allow_shell,
                "{level}: annotate= runs a command; mount the shell (sh=shell:) to permit it"
            );
            Some(annotate_with(&cmd, &model.corpus_text())?)
        }
        (None, None) => None,
    };
    match conllu_text {
        Some(text) => model
            .annotate_conllu(&text)
            .map_err(|e| anyhow::anyhow!("{level}: {e}"))?,
        None => {
            // The session's bonds, plus this mount's own `?desm=` files.
            let mut bonds = quarb::sentence_bonds()
                .and_then(|b| b.as_any().downcast_ref::<syndesmos::Syndesmos>().cloned());
            for f in desm {
                let more = syndesmos::Syndesmos::load(f)
                    .map_err(|e| anyhow::anyhow!("reading {f}: {e}"))?;
                bonds
                    .get_or_insert_with(syndesmos::Syndesmos::empty)
                    .extend(more);
            }
            model.tokenize_with(bonds.as_ref());
        }
    }
    finish_corpus_tables(model, cast, places, level)
}

/// The cast and places tables, after the tier is in place.
fn finish_corpus_tables(
    mut model: quarb_text::TextModel,
    cast: Option<String>,
    places: Option<String>,
    level: &str,
) -> anyhow::Result<quarb_text::TextModel> {
    if let Some(file) = cast {
        let rows = quarb_text::CastRow::read_csv(&file)
            .map_err(|e| anyhow::anyhow!("{level}: reading the cast table {file}: {e}"))?;
        model.apply_cast(&rows);
    }
    if let Some(file) = places {
        let rows = quarb_text::CastRow::read_csv(&file)
            .map_err(|e| anyhow::anyhow!("{level}: reading the places table {file}: {e}"))?;
        model.apply_places(&rows);
    }
    Ok(model)
}

/// The literary reading, `lit:` — litogramma, TEI, USX and OSIS
/// through atrep's importers with every inline simmere kept as a
/// node named by its sim, its genoses as traits and its aphanes
/// monosims as properties (`//quotation<said>[::prosopon =
/// "tom"]`), then the corpus reading's tokens beneath, each token
/// answering the spans that cover it. The same `?conllu=`,
/// `?annotate=`, `?desm=` options as `corpus:`; `?format=` names
/// the vocabulary (`tei`, `usx`, `osis`, `atd`) when the file
/// does not.
pub fn lit_level(
    rest: &str,
    allow_shell: bool,
    ctx: &SourceCtx,
) -> anyhow::Result<quarb_text::TextModel> {
    let (rest, conllu, annotate, desm, format, cast, places, scheme, modernize, notes, sentences) =
        match target_options(rest) {
            Some((p, q)) => {
                let (
                    mut conllu,
                    mut annotate,
                    mut desm,
                    mut format,
                    mut cast,
                    mut places,
                    mut scheme,
                    mut modernize,
                    mut notes,
                    mut sentences,
                ) = (
                    None,
                    None,
                    Vec::new(),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                );
                for pair in q.split('&') {
                    // (a refusal names an option and never writes its value)
                    let named = quarb::target::option_written(pair);
                    match pair.split_once('=') {
                        Some(("conllu", v)) => conllu = Some(v.to_string()),
                        Some(("sentences", v)) => sentences = Some(v.to_string()),
                        Some(("annotate", v)) => annotate = Some(v.to_string()),
                        Some(("desm", v)) => desm.push(v.to_string()),
                        Some(("cast", v)) => cast = Some(v.to_string()),
                        Some(("places", v)) => places = Some(v.to_string()),
                        Some(("format", v)) => format = Some(v.to_string()),
                        Some(("scheme", v)) => {
                            ctx.set_scheme(Some(v));
                            scheme = Some(v.to_string());
                        }
                        Some(("milestones", v)) => set_milestones_option(v, ctx)?,
                        Some(("modernize", v)) => modernize = Some(v.to_string()),
                        Some(("notes", v)) => notes = Some(v.to_string()),
                        Some(("encoding", v)) => set_encoding_option(v, ctx)?,
                        _ => bail_mount!(
                            "unknown lit option '{named}' — supported: conllu=, sentences=, annotate=, desm=, cast=, places=, format=, scheme=, milestones=, modernize=, notes=, encoding="
                        ),
                    }
                }
                (
                    p, conllu, annotate, desm, format, cast, places, scheme, modernize, notes,
                    sentences,
                )
            }
            None => (
                rest,
                None,
                None,
                Vec::new(),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            ),
        };
    let target = &disk(rest);
    // A directory that holds a document is the door's, a document a
    // node. One that holds none comes here, and it was read as a
    // file: the refusal was the system's, "reading DIR: Is a
    // directory", where `corpus:` says what it looked for.
    if target.is_dir() {
        anyhow::bail!("{LIT_READS} — the directory {rest} holds no document");
    }
    if is_ofd(target) {
        anyhow::bail!(
            "{LIT_READS} — {rest} is an OFD, a fixed layout whose lines text:{rest} reads"
        );
    }
    // A word-processor file declares no literary vocabulary: its
    // prose reads under corpus:, its structure under text:.
    if let Some(kind) = binary_text_kind(target) {
        if kind == "dsl" {
            anyhow::bail!(
                "{LIT_READS} — {rest} is a dictionary, no literary edition; koine:{rest} reads it (text:{rest} and corpus:{rest} alike)"
            );
        }
        let what = match kind {
            "docx" => "a Word document",
            "doc" => "a Word 97 document",
            "odt" => "an OpenDocument text",
            "hwpx" | "hwp" => "a Hangul Word Processor document",
            "uof" => "a Uniform Office Format text",
            _ => "an EPUB",
        };
        anyhow::bail!(
            "{LIT_READS} — {rest} is {what}, whose prose corpus:{rest} reads (text:{rest} its structure)"
        );
    }
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    let kind = match format.as_deref() {
        Some(k) => k.to_string(),
        None => match ext.as_deref() {
            Some("atd" | "atk") => "atd".to_string(),
            Some("usx") => "usx".to_string(),
            Some("usfm" | "sfm") => "usfm".to_string(),
            Some("fb2") => "fb2".to_string(),
            _ => {
                let text = read_prose(target, ctx)?;
                match quarb_text_koine::detect_xml_kind(&text) {
                    Some(k) => k.to_string(),
                    None if is_xml(Some(target), &text) => anyhow::bail!(
                        "{LIT_READS} — {rest} declares none of them (koine:{rest} reads the other XML vocabularies)"
                    ),
                    None => anyhow::bail!("{LIT_READS} — corpus:{rest} reads plain prose"),
                }
            }
        },
    };
    let mut model = match kind.as_str() {
        "atd" | "atk" => ctx
            .cited(|| quarb_text_koine::parse_lit_file_with(target, scheme.as_deref()))
            .with_context(|| format!("reading {} as an atrep document", target.display()))?,
        "tei" | "usx" | "osis" | "fb2" | "usfm" | "rnc" | "opencorpora" | "proiel" => {
            let text = read_prose(target, ctx)?;
            ctx.cited(|| quarb_text_koine::parse_lit_xml_as_with(&text, &kind, scheme.as_deref()))
                .with_context(|| {
                    format!("reading {} as {}", target.display(), kind.to_uppercase())
                })?
        }
        // (a value that `format=` does not take here is the mount
        // string's fault; a vocabulary that the file itself declares
        // is what the opening shows)
        other if format.is_some() => {
            bail_mount!("{LIT_READS} — not {other} (koine:{rest} reads the other XML vocabularies)")
        }
        other => anyhow::bail!(
            "{LIT_READS} — not {other} (koine:{rest} reads the other XML vocabularies)"
        ),
    };
    model.set_document_path(rest);
    finish_corpus(
        model,
        conllu,
        sentences,
        annotate,
        &desm,
        cast,
        places,
        modernize,
        notes,
        allow_shell,
        "lit",
        ctx,
    )
}

/// Run an annotator command under `sh -c` with `text` on its
/// stdin, returning its stdout — CoNLL-U, by the contract of
/// `corpus:…?annotate=`.
pub fn annotate_with(cmd: &str, text: &str) -> anyhow::Result<String> {
    use std::io::Write;
    let mut child = std::process::Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .with_context(|| format!("running annotator {cmd:?}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .context("feeding the annotator")?;
    }
    let out = child
        .wait_with_output()
        .context("waiting for the annotator")?;
    anyhow::ensure!(
        out.status.success(),
        "annotator {cmd:?} failed: {}",
        out.status
    );
    String::from_utf8(out.stdout).context("annotator output is not UTF-8")
}

/// The scheme of a target that is a URL: a word and `://` in front
/// (`https` of `https://host/x.json`), the word a scheme's, a letter
/// and then letters, digits, `+`, `.` and `-`. `None` for a path.
fn url_scheme(target: &str) -> Option<&str> {
    let (word, _) = target.split_once("://")?;
    let mut chars = word.chars();
    (chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')))
    .then_some(word)
}

/// A prose document's text: the file, or standard input for `-`
/// (`text:-`, `corpus:-` — the pipe reading `text:/dev/stdin`
/// spelled the Unix way), a leading BOM dropped.
/// Read a source's text at the source boundary: `?encoding=` on
/// the target, then a byte-order mark, then what the bytes declare
/// (an XML prologue, an HTML meta charset), then strict UTF-8 —
/// refused, naming the option, when none applies. The record of
/// the decoding waits for `run` / `open_mount` to put it on the
/// root. Standard input (`-`) is a source like any other.
pub fn read_prose(target: &Path, ctx: &SourceCtx) -> anyhow::Result<String> {
    // A URL that no door took is no file's name (spec: Mount Strings,
    // "A word and `://` open a URL, which is taken whole, whatever
    // its scheme"). It was read as the path it spells: the refusal
    // told of a missing file ("reading https://…", "No such file or
    // directory") where the same target under QUARB_OFFLINE=1 is
    // told as a place on the network, and a file at
    // `nosuch:/h/x.json` was opened by `nosuch://h/x.json`. Refused
    // here, where every reading and the plain door read a file. (The
    // review of 2026-12-17, frontends B16.)
    let written = target.to_string_lossy();
    if let Some(scheme) = url_scheme(&written) {
        bail_mount!(
            "{}: a URL, and no source of this build opens at '{scheme}://'; a file whose name \
             opens so is written with './' in front",
            quarb::target::masked(&written)
        );
    }
    const BOM: &[u8] = b"\xEF\xBB\xBF";
    let explicit = ctx.encoding();
    let (decoded, marked) = if target == Path::new("-") {
        let mut bytes = Vec::new();
        std::io::stdin()
            .read_to_end(&mut bytes)
            .context("reading standard input")?;
        let decoded = quarb_compose::source_decoding(explicit.as_deref())
            .and_then(|d| d.decode("-", &bytes))
            .map_err(|e| anyhow::anyhow!("reading standard input: {e}"))?;
        (decoded, bytes.starts_with(BOM))
    } else {
        let decoded = quarb_compose::read_source(target, explicit.as_deref())
            .with_context(|| format!("reading {}", target.display()))?
            .map_err(|e| anyhow::anyhow!("reading {}: {e}", target.display()))?;
        let mut head = [0u8; 3];
        let marked = std::fs::File::open(target)
            .and_then(|mut f| f.read_exact(&mut head))
            .is_ok_and(|_| head == BOM);
        (decoded, marked)
    };
    // The text is the file's own bytes where it is UTF-8 and nothing
    // was replaced, past a byte-order mark where one stands: a
    // reader's positions in it are positions in the file.
    let own_bytes = decoded.encoding.eq_ignore_ascii_case("UTF-8") && decoded.replaced == 0;
    ctx.source_base
        .set(own_bytes.then_some(if marked { 3 } else { 0 }));
    ctx.set_record(decoded.encoding, decoded.replaced);
    Ok(decoded.text)
}

/// The refusal of `?graft` and `?graft=` on a source that grafts
/// nothing.
pub fn refuse_untaken_graft(p: &Path) -> anyhow::Error {
    mount_string_fault(format!(
        "{}: graft asks for the documents a mount holds to be grafted, and graft=READING \
         selects their reading (the leaves of a directory or an archive, the cells of a \
         database); this source is one document and grafts none — read it under the \
         property reading with its prefix, json2:FILE (yaml2:, toml2:)",
        p.display()
    ))
}

/// `?include=` where no directory is listed: the option names the
/// files a directory mount lists (spec: Mounts), and on a single
/// file, on an archive, whose members it does not choose among, or
/// on a directory read as one document it would do nothing. (The
/// sentence named two of the three, and a reading over an archive,
/// `text:east-room.zip?include=*.md`, was told that it is a single
/// file or a directory: lang's note of 2026-12-24.)
pub fn refuse_untaken_include(target: &str) -> anyhow::Error {
    mount_string_fault(format!(
        "{target}: include= names the files a directory mount lists, as in \
         text:DIR?include=*.txt; this target is a single file, an archive, or a directory \
         read as one document (treebank files), and the option chooses nothing there"
    ))
}

/// `include=PATTERN` taken off a reader's directory options
/// ([`document_dir`]): the pattern goes to the context for the
/// directory's walk, and the options left ride to every document.
/// Without it the pattern rode to each document's own reader, which
/// knows no such option.
fn take_include_option(opts: Option<String>, ctx: &SourceCtx) -> anyhow::Result<Option<String>> {
    let Some(query) = opts else {
        return Ok(None);
    };
    let mut rest: Vec<&str> = Vec::new();
    let mut given = false;
    for pair in option_pairs(&query) {
        match pair.split_once('=') {
            Some(("include", pattern)) => {
                ensure_mount!(
                    !given,
                    "include= is given once: one pattern names the files"
                );
                given = true;
                // (a pattern that is no pattern is the mount string's
                // own fault, wherever a reader would find it)
                if let Some(fault) = quarb_fs::include_fault(pattern) {
                    bail_mount!("{fault}");
                }
                ctx.set_include(Some(pattern));
            }
            _ => rest.push(pair),
        }
    }
    Ok((!rest.is_empty()).then(|| rest.join("&")))
}

/// Whether a reader's target writes `include=` among its options.
fn writes_include(rest: &str) -> bool {
    target_options(rest).is_some_and(|(_, query)| {
        option_pairs(query).any(|pair| pair.split_once('=').is_some_and(|(k, _)| k == "include"))
    })
}

/// The options a database mount takes of the engine: the reading
/// of its grafts and the references to hold in memory.
const DATABASE_MOUNT_OPTIONS: [&str; 2] = ["graft", "crosslinks"];

/// Whether `s` is a database reached by a URL, whose query string
/// belongs to the driver. (PostgreSQL's keyword form, `host=…
/// dbname=…`, has no query string and takes the options through
/// the options-alone mount statement.)
pub fn is_database_url(s: &str) -> bool {
    [
        "postgres://",
        "postgresql://",
        "mysql://",
        "mssql://",
        "oracle://",
        "bigquery://",
        "athena:",
    ]
    .iter()
    .any(|scheme| s.starts_with(scheme))
}

/// A database URL without the mount's own options, and those
/// options as written: `postgres://h/shop?sslmode=require&
/// crosslinks=order` is `postgres://h/shop?sslmode=require` and
/// `[("crosslinks", "order")]` (ruling 2026-11-18: the options ride
/// in the URL's query string; the engine takes out the names it
/// knows and passes the rest to the driver). `None` for a target
/// that is no database URL. A pair is the engine's by its key
/// alone, so a driver's own parameter of another name is never
/// touched, and a URL with none of the engine's is returned as it
/// was written.
pub fn split_database_url(s: &str) -> Option<(String, Vec<(&str, &str)>)> {
    if !is_database_url(s) {
        return None;
    }
    let Some((base, query)) = s.split_once('?') else {
        return Some((s.to_string(), Vec::new()));
    };
    let mut options = Vec::new();
    let mut kept = Vec::new();
    for pair in query.split('&') {
        match pair.split_once('=') {
            Some((key, value)) if DATABASE_MOUNT_OPTIONS.contains(&key) => {
                options.push((key, value))
            }
            _ => kept.push(pair),
        }
    }
    if options.is_empty() {
        return Some((s.to_string(), options));
    }
    let url = if kept.iter().all(|p| p.is_empty()) {
        base.to_string()
    } else {
        format!("{base}?{}", kept.join("&"))
    };
    Some((url, options))
}

/// `graft=json2`: the mount's data grafts read under the property
/// reading. `shown` names the source in a refusal (never a URL,
/// which may carry a password).
fn set_graft_option(label: &str, shown: &str, ctx: &SourceCtx) -> anyhow::Result<()> {
    *ctx.graft.borrow_mut() = quarb_compose::DataGraft::parse(label)
        .map_err(|e| mount_string_fault(format!("{shown}: {e}")))?;
    Ok(())
}

/// `crosslinks=order,customer`: the references of these labels are
/// held in memory.
fn set_crosslinks_option(labels: &str, shown: &str, ctx: &SourceCtx) -> anyhow::Result<()> {
    let labels: Vec<String> = labels
        .split(',')
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    if labels.is_empty() {
        bail_mount!(
            "{shown}: crosslinks= names the references to hold in memory by their labels, as \
             in ?crosslinks=order,customer"
        );
    }
    *ctx.crosslinks.borrow_mut() = labels;
    Ok(())
}

/// Take `?encoding=LABEL` off a plain target (one that is not a
/// path as written): the one option a file or directory mount
/// takes. The label is validated here, before anything is read.
/// Prefixed readers (`text:`, `corpus:`, `lit:`, `koine:`) parse
/// the option among their own.
pub fn take_encoding_option(p: &Path, ctx: &SourceCtx) -> anyhow::Result<PathBuf> {
    ctx.clear_encoding();
    *ctx.format.borrow_mut() = None;
    *ctx.graft.borrow_mut() = quarb_compose::DataGraft::default();
    ctx.graft_taken.set(false);
    ctx.grafted.set(false);
    ctx.crosslinks.borrow_mut().clear();
    ctx.crosslinks_taken.set(false);
    *ctx.schema.borrow_mut() = None;
    ctx.schema_taken.set(false);
    ctx.set_include(None);
    ctx.set_csv(quarb_csv::CsvOptions::default());
    ctx.set_header_row(None);
    let Some(s) = p.to_str() else {
        return Ok(p.to_path_buf());
    };
    // A database reached by a URL: its query string is the
    // driver's, and the mount's own options ride in it (ruling
    // 2026-11-18). The names the engine knows come out, the rest
    // goes to the driver as written.
    if let Some((url, options)) = split_database_url(s) {
        for (key, value) in options {
            // each of the engine's options by its name (a catch-all
            // read every name but `graft` as `crosslinks`: a third
            // one added to the list would have been held as
            // crosslinks in silence)
            match key {
                "graft" => set_graft_option(value, "the database", ctx)?,
                "crosslinks" => set_crosslinks_option(value, "the database", ctx)?,
                other => bail_mount!(
                    "the mount option '{other}' of a database has no reader here (the \
                     engine's own: {})",
                    DATABASE_MOUNT_OPTIONS.join(", ")
                ),
            }
        }
        return Ok(PathBuf::from(url));
    }
    // A scheme or reader prefix (`text:`, `imap://`, `lines:`)
    // parses its own options; a path as written is taken as is.
    let prefixed = s.split_once(':').is_some_and(|(pre, _)| {
        !pre.is_empty()
            && pre
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    let Some((path, query)) = target_options(s).filter(|_| !prefixed) else {
        // (a path in its quotes, one that holds a `?`, goes to the
        // disk without them)
        return Ok(if prefixed {
            p.to_path_buf()
        } else {
            PathBuf::from(own_path(s).as_ref())
        });
    };
    for pair in option_pairs(query) {
        // (a refusal names an option and never writes its value)
        let named = quarb::target::option_written(pair);
        match pair.split_once('=') {
            Some(("encoding", label)) => {
                quarb::source::encoding_for_label(label).ok_or_else(|| {
                    mount_string_fault(format!("{}: unknown encoding label {label:?}", p.display()))
                })?;
                ctx.set_encoding(label);
            }
            // `?format=NOTATION`: every leaf beneath the mount reads
            // as the notation (spec: Grafting)
            Some(("format", notation)) => {
                if !quarb_compose::is_notation(notation) {
                    bail_mount!(
                        "{}: format={notation:?} names no notation (one of {})",
                        p.display(),
                        quarb_compose::vocabulary_listed()
                    );
                }
                *ctx.format.borrow_mut() = Some(notation.to_string());
            }
            // `?graft`, the key alone: the mount's documents are
            // grafted, a directory's files opened by what they declare
            // (the user's ruling of 2026-12-01; a mount string could
            // not say it, and a model's directory grafted only where
            // the command line that ran it said `--graft`)
            None if pair == "graft" => ctx.grafted.set(true),
            // `?graft=json2`: the mount's data grafts (a leaf, a
            // member, a cell declared JSON) read under the property
            // reading (ruling 2026-11-17). Naming the reading asks
            // for the grafts (the same ruling; without `--graft` it
            // was refused, in a sentence that called a directory one
            // document)
            Some(("graft", label)) => {
                set_graft_option(label, &p.display().to_string(), ctx)?;
                ctx.grafted.set(true);
            }
            // `?crosslinks=order,customer`: the references of these
            // labels are held in memory (ruling 2026-11-17; a name
            // is the link's label, as in `<-order`)
            Some(("crosslinks", labels)) => {
                set_crosslinks_option(labels, &p.display().to_string(), ctx)?
            }
            // `?schema=archive`: the schema a database file is read
            // in (the user's ruling AS140 (iii) of 2026-12-16)
            Some(("schema", name)) => {
                ensure_mount!(
                    !name.is_empty(),
                    "{}: schema= names a schema, as in ?schema=archive",
                    p.display()
                );
                *ctx.schema.borrow_mut() = Some(name.to_string());
            }
            // `?include=PATTERN`: the files a directory mount lists
            // (ruling 2026-11-28). Refused here on what is no
            // directory: a file opens through a door that asks nothing
            // of the option.
            Some(("include", pattern)) => {
                // (an option that the target's kind does not take)
                if !disk(path).is_dir() {
                    return Err(refuse_untaken_include(s));
                }
                ensure_mount!(
                    ctx.include.borrow().is_none(),
                    "include= is given once: one pattern names the files"
                );
                // (a pattern that is no pattern is the mount string's
                // own fault, wherever a reader would find it)
                if let Some(fault) = quarb_fs::include_fault(pattern) {
                    bail_mount!("{fault}");
                }
                ctx.set_include(Some(pattern));
            }
            Some(("delimiter", label)) => set_csv_option(|c| c.with_delimiter_label(label), ctx)?,
            Some(("decimal", label)) => set_csv_option(|c| c.with_decimal_label(label), ctx)?,
            // `?null=NA,n/a`: the cell texts a CSV reads as null
            // (ruling 2026-11-08)
            Some(("null", label)) => set_csv_option(|c| c.with_null_label(label), ctx)?,
            // `?headerrow=3`: the row that holds a tabular source's
            // header, a delimited file's line or a sheet's row (the
            // user's ruling of 2026-12-22, L107). The key alone names
            // no row, and is told what the option takes.
            // (the refusal names the target without its options: a
            // value is never written)
            Some((key, row)) if key == HEADER_ROW => ctx.set_header_row(Some(
                quarb::adapter::header_row(row)
                    .map_err(|e| mount_string_fault(format!("{path}: {e}")))?,
            )),
            None if pair == HEADER_ROW => {
                let e = quarb::adapter::header_row("").unwrap_err();
                bail_mount!("{path}: {e}")
            }
            _ => bail_mount!(
                "unknown option '{named}' on {path} — a file or directory takes encoding=, \
                 format=, graft=, crosslinks=, schema=, delimiter=, decimal=, null=, \
                 {HEADER_ROW}=, and a directory graft and include="
            ),
        }
    }
    Ok(PathBuf::from(own_path(path).as_ref()))
}

/// `delimiter=` / `decimal=` as read off a target: validated here,
/// before anything is read.
pub fn set_csv_option(
    f: impl FnOnce(quarb_csv::CsvOptions) -> Result<quarb_csv::CsvOptions, quarb_csv::CsvError>,
    ctx: &SourceCtx,
) -> anyhow::Result<()> {
    // (the options as they stand, not as a reader takes them: the
    // header's row is kept beside them, and setting another option
    // takes nothing)
    let held = ctx.csv.borrow().clone();
    let next = f(held).map_err(|e| mount_string_fault(e.to_string()))?;
    ctx.set_csv(next);
    Ok(())
}

/// The delimited-file options in force for the target being
/// opened (`?delimiter=` / `?decimal=`), for a front-end that
/// composes its own adapter with them.
pub fn csv_options(ctx: &SourceCtx) -> quarb_csv::CsvOptions {
    ctx.csv()
}

/// Put the decoding record, if a read made one, on the adapter's
/// root: `:::encoding` and `:::replaced` answer there.
pub fn take_source_record(ctx: &SourceCtx) -> Option<(String, usize)> {
    ctx.take_record()
}

/// `DIR[?options]` when the target is a directory of documents: a
/// directory that holds no treebank. The options ride to every
/// document in it.
pub fn document_dir(rest: &str) -> Option<(PathBuf, Option<String>)> {
    let (path, opts) = match target_options(rest) {
        Some((p, q)) => (p, Some(q.to_string())),
        None => (rest, None),
    };
    let dir = disk(path);
    (dir.is_dir() && !holds_treebank(&dir) && holds_documents(&dir)).then_some((dir, opts))
}

/// Whether a prose document lies anywhere beneath a directory — a
/// directory with neither a treebank nor a document is refused by the
/// treebank reading, naming what it looked for.
pub fn holds_documents(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.filter_map(|e| e.ok().map(|e| e.path())).any(|p| {
        if p.is_dir() {
            return holds_documents(&p);
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        matches!(
            ext.as_deref(),
            Some(
                "md" | "markdown"
                    | "html"
                    | "htm"
                    | "txt"
                    | "tex"
                    | "xml"
                    | "fb2"
                    | "djvu"
                    | "rst"
                    | "org"
                    | "atd"
                    | "atk"
                    | "usfm"
                    | "sfm"
            )
        ) || binary_text_kind(&p).is_some()
    })
}

/// A directory of documents as one arbor: the directory tree, subdirectories
/// walked, each document leaf read by `reader` (or, where it
/// declines, at the text level when the format is one the composed
/// view parses itself).
pub fn document_directory(
    dir: &Path,
    hidden: bool,
    no_ignore: bool,
    reader: quarb_compose::DocumentReader,
    ctx: &SourceCtx,
) -> anyhow::Result<ComposeAdapter<FsAdapter>> {
    let opts = FsOptions {
        hidden,
        respect_ignore: !no_ignore,
    };
    Ok(ComposeAdapter::with_source_paths(
        FsAdapter::with_include(dir, opts, ctx.include().as_deref())?
            .with_decoding(current_decoding(ctx)?),
        |fs, n| Some(fs.path(n)),
    )
    .with_told_paths(|fs, n| Some(fs.written_path(n)))
    .with_document_graft(DocumentGraft::Text)
    .with_document_reader(reader)
    .with_decoding(current_decoding(ctx)?)
    .with_csv_options(ctx.csv())
    .with_data_graft(ctx.data_graft())
    .with_string_reader(string_reader(ctx)))
}

thread_local! {
    /// What a run's readings could not read, for `--explain`: one
    /// line per directory leaf a reading knew but refused.
    static NOTES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Record a line for `--explain`.
pub fn note(line: String) {
    NOTES.with(|n| n.borrow_mut().push(line));
}

/// Take the lines the readings left for `--explain` (the directory
/// leaves a reading refused), clearing them.
pub fn take_notes() -> Vec<String> {
    NOTES.with(|n| std::mem::take(&mut *n.borrow_mut()))
}

/// A directory leaf the reading knows but refuses stays a document:
/// its declared fields answer null, and the refusal rides into
/// `--explain`, so one unreadable file does not refuse the shelf.
/// The same file mounted alone is refused with the reason.
fn refused_leaf(level: &str, path: &Path, e: &anyhow::Error) -> quarb_text::TextModel {
    note(format!(
        "{level}: {} not read, its fields answer null: {}",
        path.display(),
        e.root_cause()
    ));
    let mut m = quarb_text::TextModel::parse_plain("");
    m.set_document_path(&path.display().to_string());
    m
}

/// Whether an extension (in lower case) names a marked-up edition,
/// which every text reading takes by it: atrep's own, USFM,
/// FictionBook.
fn edition_ext(ext: &str) -> bool {
    matches!(ext, "atd" | "atk" | "usfm" | "sfm" | "fb2")
}

/// Whether a reading takes a file by its extension (in lower case),
/// the binary documents aside ([`binary_text_kind`]): the one table
/// the reader of a directory's files and the reader of an archive's
/// members decide by, so that the two take the same files.
fn reading_takes_ext(level: &str, ext: &str) -> bool {
    if edition_ext(ext) {
        return true;
    }
    match level {
        "lit" => ext == "xml",
        // (under `text:`, Markdown, HTML and plain text too, which
        // the composed view reads by itself: read there they took
        // none of the mount's options, and `text:DIR?notes=mounted`
        // or `?references=` passed them by, on 0.74.0 too)
        _ => matches!(
            ext,
            "md" | "markdown" | "html" | "htm" | "txt" | "tex" | "xml" | "rst" | "org" | "rtf"
        ),
    }
}

/// The reader a directory mount hands its document leaves to, by the
/// prefix's reading: `text` (the formats the composed view does not
/// parse itself, and the XML vocabularies by their declared
/// identity), `corpus` (every prose format, with its tokens and
/// sentences), `lit` (the marked-up editions). A file the reading
/// does not take stays a plain leaf; one it takes but cannot read
/// becomes a document with null fields ([`refused_leaf`]).
pub fn directory_reader(
    level: &'static str,
    opts: Option<String>,
    allow_shell: bool,
    ctx: &SourceCtx,
) -> quarb_compose::DocumentReader {
    // The reader outlives the open: it carries its own copy of the
    // boundary (the options are what matter; a leaf's record stays
    // with its graft).
    let ctx = ctx.clone();
    Rc::new(move |path: &Path| {
        let ctx = &ctx;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())?;
        let spec = match &opts {
            Some(q) => format!("{}?{q}", path.display()),
            None => path.display().to_string(),
        };
        let edition = edition_ext(&ext);
        // An `.xml` leaf is the reading's where it declares an
        // identity the koine route knows (TEI, OSIS, DocBook, …);
        // one declaring none is left to the default grafting, its
        // markup as a DOM.
        if ext == "xml" && quarb_text_koine::detect_xml_kind(&read_prose(path, ctx).ok()?).is_none()
        {
            return None;
        }
        let read: Option<anyhow::Result<quarb_text::TextModel>> = match level {
            "corpus" => {
                let prose = reading_takes_ext(level, &ext) || binary_text_kind(path).is_some();
                prose.then(|| corpus_level(&spec, allow_shell, ctx))
            }
            "lit" => reading_takes_ext(level, &ext).then(|| lit_level(&spec, allow_shell, ctx)),
            _ => {
                if edition {
                    Some(koine_level(&spec, ctx))
                } else if let Some(kind) = binary_text_kind(path) {
                    Some(
                        std::fs::read(path)
                            .map_err(anyhow::Error::from)
                            .and_then(|bytes| binary_text_level(kind, &bytes, path, ctx)),
                    )
                } else if reading_takes_ext(level, &ext) {
                    Some(
                        read_prose(path, ctx)
                            .and_then(|text| text_level(&text, Some(path), ctx))
                            .map(|mut m| {
                                m.set_document_path(&path.display().to_string());
                                m
                            }),
                    )
                } else {
                    None
                }
            }
        };
        Some(match read? {
            Ok(m) => m,
            Err(e) => refused_leaf(level, path, &e),
        })
    })
}

/// Whether a reading takes a member of an archive, by the member's
/// name alone: what [`directory_reader`] takes of a directory's files,
/// asked before the member is unpacked, so that a member no reading
/// takes is never written out. A name that passes may still be
/// declined where its bytes lie (an `.xml` that declares no
/// vocabulary, a `.doc` that is no Word file).
fn reading_takes_member(level: &str, name: &str) -> bool {
    // An archive inside the archive is opened as one, as a
    // directory's is before its reader is asked (by its name, as the
    // composed view tells it).
    if quarb_archive::archive_extension(name.rsplit('.').next().unwrap_or("")) {
        return false;
    }
    let by_extension = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| reading_takes_ext(level, &e.to_ascii_lowercase()));
    by_extension || (level != "lit" && binary_text_name(name))
}

/// Whether a member's name is one file's name on this system, and
/// names a place under the directory it is joined to: no separator
/// in it, and neither `.` nor `..`.
fn one_file_name(name: &str) -> bool {
    matches!(
        Path::new(name).components().collect::<Vec<_>>().as_slice(),
        [std::path::Component::Normal(n)] if *n == std::ffi::OsStr::new(name)
    )
}

/// The name a member's bytes are written under in the private
/// directory: its own, where the reader finds the extension it
/// decides by; `member.EXT` where its own would be misread in the
/// target a reader is handed (a `?` opens the options there, and a
/// quote hides one) or is no plain file name.
fn member_file_name(name: &str) -> String {
    let plain = name.len() <= 200 && !name.contains(['?', '#', '"', '\0']) && one_file_name(name);
    if plain {
        return name.to_string();
    }
    // (a dictionary is told by the two extensions, `.dsl.dz`)
    if name.to_ascii_lowercase().ends_with(".dsl.dz") {
        return "member.dsl.dz".to_string();
    }
    match name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()) => {
            format!("member.{ext}")
        }
        _ => "member".to_string(),
    }
}

/// A text that names a member by where its bytes lay while they were
/// read (`file`, in the private directory `dir`), with the member's
/// own name there: its path under the archive's root.
fn member_named(text: &str, file: &Path, dir: &Path, member: &str) -> String {
    let file = file.display().to_string();
    if !text.contains(&file) && !text.contains(&dir.display().to_string()) {
        return text.to_string();
    }
    // (and a file a reader looked for beside it, by the directory the
    // member lies in)
    let beside = member.rsplit_once('/').map_or("", |(parent, _)| parent);
    let dir = dir.display().to_string();
    text.replace(&file, member)
        .replace(
            &format!("{dir}{}", std::path::MAIN_SEPARATOR),
            &format!("{beside}/"),
        )
        .replace(&dir, if beside.is_empty() { "/" } else { beside })
}

/// The reader an archive mount hands its members to, by the prefix's
/// reading: the twin of [`directory_reader`], and the same reader (the
/// user's ruling of 2026-12-21, L26 (a): "A reading that takes a
/// directory takes an archive of it: `corpus:`, `lit:` and `code:`
/// read the members as they read the files"). A member the reading
/// takes by its name is written out under a private directory, read
/// there by the directory's reader, and removed: the two routes are
/// one code, and what one reads the other reads.
///
/// Nothing tells where the bytes lay meanwhile. The model knows the
/// member by its path under the archive's root (`::href`), as the
/// lines left for `--explain` name it. A member is no file, so no
/// node in it knows its place in one, and `:::offset` answers null,
/// as it does on a member the composed view reads by itself. A member
/// the reading takes and whose bytes cannot be had stays a leaf.
pub fn archive_member_reader(
    level: &'static str,
    opts: Option<String>,
    allow_shell: bool,
    ctx: &SourceCtx,
) -> quarb_compose::DocumentNodes<ArchiveAdapter> {
    let read = directory_reader(level, opts, allow_shell, ctx);
    Rc::new(move |archive: &ArchiveAdapter, node: NodeId| {
        let name = archive.name(node)?;
        if !reading_takes_member(level, &name) {
            return None;
        }
        // The member as the mount's own warnings name it (READING):
        // its path under the archive's root, each name as it is.
        let member = quarb::name_path(archive, node);
        let bytes = archive.member_octets(node)?;
        let written = (|| -> std::io::Result<(Unpacked, PathBuf)> {
            let dir = private_dir()?;
            let keep = Unpacked(dir.clone());
            let file = dir.join(member_file_name(&name));
            // a file of this run's own making: never one that stands there
            let mut out = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&file)?;
            std::io::Write::write_all(&mut out, &bytes)?;
            Ok((keep, file))
        })();
        drop(bytes);
        // (the directory and the file in it are removed when `keep`
        // goes, however the read ends)
        let (keep, file) = match written {
            Ok(written) => written,
            Err(e) => {
                note(format!(
                    "{level}: {member} not read, it stays a leaf: its bytes could not be \
                     written out for the reader: {e}"
                ));
                return None;
            }
        };
        let told = NOTES.with(|n| n.borrow().len());
        let model = read(&file);
        // What the read left for `--explain` names the member, not
        // the file it was read from.
        NOTES.with(|n| {
            for line in n.borrow_mut().iter_mut().skip(told) {
                *line = member_named(line, &file, &keep.0, &member);
            }
        });
        let mut model = model?;
        // The one place a text model keeps where it was read from is
        // the base its `::href` answers; a reader that set it set the
        // file's path.
        if let Some(quarb::Value::Str(base)) = model.property(model.root(), "href")
            && base.starts_with(&keep.0.display().to_string())
        {
            model.set_document_path(&member);
        }
        model.forget_source_offsets();
        Some(model)
    })
}

/// `ARCHIVE[?options]` when the target is an archive of documents,
/// the twin of [`document_dir`]: an archive by its name or its bytes
/// that is no one document itself (a `.docx`, an `.epub`:
/// [`binary_text_kind`]) and no OFD (a fixed layout, which `text:`
/// alone reads, as one document). The options ride to every member a
/// reading takes.
fn document_archive(rest: &str) -> Option<(PathBuf, Option<String>)> {
    let (path, opts) = match target_options(rest) {
        Some((p, q)) => (p, Some(q.to_string())),
        None => (rest, None),
    };
    let file = disk(path);
    (is_archive(&file) && binary_text_kind(&file).is_none() && !is_ofd(&file))
        .then_some((file, opts))
}

/// An archive of documents as one arbor, the twin of
/// [`document_directory`]: the members as the archive lists them,
/// each document member read by `reader` (or, where it declines, at
/// the text level when the format is one the composed view parses
/// itself).
fn archive_of_documents(
    archive: ArchiveAdapter,
    reader: quarb_compose::DocumentNodes<ArchiveAdapter>,
    ctx: &SourceCtx,
) -> anyhow::Result<ComposeAdapter<ArchiveAdapter>> {
    Ok(ComposeAdapter::new(archive)
        .with_source_bytes(quarb_compose::archive_member_bytes)
        .with_source_unread(quarb_compose::archive_member_unread)
        .with_document_graft(DocumentGraft::Text)
        // (an archive inside this one hands the same reader to its
        // own members: a tree reads alike at every depth)
        .with_member_documents(reader.clone())
        .with_document_nodes(reader)
        .with_decoding(current_decoding(ctx)?)
        .with_csv_options(ctx.csv())
        .with_data_graft(ctx.data_graft())
        .with_string_reader(string_reader(ctx)))
}

/// The treebank files an archive holds, as
/// [`quarb_text::read_conllu_dir`] finds a directory's: every
/// `.conllu` / `.conllup` member, none under a name that begins with
/// a dot (the directory's reading passes a hidden entry by). Empty
/// where the archive holds no treebank.
fn treebank_members(archive: &ArchiveAdapter) -> Vec<NodeId> {
    fn walk(archive: &ArchiveAdapter, at: NodeId, out: &mut Vec<NodeId>) {
        for child in archive.children(at) {
            let Some(name) = archive.name(child) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            if !archive.children(child).is_empty() {
                walk(archive, child, out);
            } else if archive.traits(child).iter().any(|t| t == "file")
                && Path::new(&name)
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| {
                        e.eq_ignore_ascii_case("conllu") || e.eq_ignore_ascii_case("conllup")
                    })
            {
                out.push(child);
            }
        }
    }
    let mut out = Vec::new();
    walk(archive, archive.root(), &mut out);
    out
}

/// An archive's treebank files written out under a private directory,
/// each at its own path, for the reader of a directory's treebank
/// ([`quarb_text::read_conllu_dir_with`]), which names every file by
/// that path. The directory goes when what comes back is dropped.
fn unpack_treebank(archive: &ArchiveAdapter, members: &[NodeId]) -> anyhow::Result<Unpacked> {
    let dir = private_dir()?;
    let keep = Unpacked(dir.clone());
    for &member in members {
        let entry = archive.entry_path(member);
        let mut at = dir.clone();
        for step in entry.split('/') {
            // (the archive's tree holds no `..` and no empty step;
            // held here too, where the names go to the disk)
            anyhow::ensure!(
                one_file_name(step),
                "the member '{entry}' has a step that is no file's name on this system"
            );
            at.push(step);
        }
        let bytes = archive
            .member_octets(member)
            .ok_or_else(|| anyhow::anyhow!("the archive does not hold the bytes of '{entry}'"))?;
        if let Some(parent) = at.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // a file of this run's own making: never one that stands there
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&at)?;
        std::io::Write::write_all(&mut out, &bytes)?;
    }
    Ok(keep)
}

/// The refusal of a read made in a private directory, told of the
/// source its bytes came from: `private` written as `source`.
fn told_of(e: anyhow::Error, private: &Path, source: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "{}",
        format!("{e:#}").replace(&private.display().to_string(), source)
    )
}

/// Whether a directory holds a treebank — a `.conllu` file anywhere
/// beneath it. `text:DIR` reads the treebank when there is one, and
/// the directory's documents otherwise.
pub fn holds_treebank(dir: &Path) -> bool {
    quarb_text::read_conllu_dir(dir).is_ok_and(|files| !files.is_empty())
}

/// A directory's treebank files as one document (`text:DIR`): the
/// `.conllu` files beneath it, a level-1 section each, without
/// tokens — `corpus:DIR` is the same set with them.
pub fn conllu_dir_text(dir: &Path, ctx: &SourceCtx) -> anyhow::Result<quarb_text::TextModel> {
    let files = quarb_text::read_conllu_dir_with(dir, &current_decoding(ctx)?)
        .map_err(|e| anyhow::anyhow!("text: over a directory reads its treebank — {e}"))?;
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    let mut m = quarb_text::TextModel::parse_conllu_text_set(&refs)
        .map_err(|e| anyhow::anyhow!("reading {} as CoNLL-U: {e}", dir.display()))?;
    m.set_document_path(&dir.display().to_string());
    Ok(m)
}

/// The name that tells the text level a document's notation: one
/// that ends as the notation of `?format=` does, where the mount
/// names one that the text level has a reader for, else the target's
/// own. The Readings have `?format=` as the explicit override of
/// both routes, `text:` and `koine:` (`corpus:` and `lit:` take the
/// option for what they read and refuse another word). It was asked
/// for a treebank and for USFM alone: a
/// document on standard input, `text:-?format=markdown`, and a file
/// with no ending were read as plain prose with nothing said, and
/// `notes.md?format=text` as Markdown.
fn named_for_text_level(target: &Path, ctx: &SourceCtx) -> PathBuf {
    let notation = ctx.format().map(|f| quarb_compose::canonical_notation(&f));
    let ending = match notation.as_deref() {
        Some("markdown") => "md",
        Some("html") => "html",
        Some("text") => "txt",
        Some("xml") => "xml",
        Some("fb2") => "fb2",
        _ => return target.to_path_buf(),
    };
    PathBuf::from(format!("format.{ending}"))
}

/// The text-level reading of a document (`text:` targets and
/// `.txt` files): the producer is chosen by extension, `<` sniffs
/// markup for the rest, plain paragraphs are the fallback.
pub fn text_level(
    text: &str,
    path: Option<&Path>,
    ctx: &SourceCtx,
) -> anyhow::Result<quarb_text::TextModel> {
    apply_references(ctx.cited(|| text_level_inner(text, path))?, ctx)
}

pub fn text_level_inner(text: &str, path: Option<&Path>) -> anyhow::Result<quarb_text::TextModel> {
    let ext = path
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    Ok(match ext.as_deref() {
        // A treebank read as a document: sections,
        // paragraphs and sentences from its comments.
        Some("conllu" | "conllup") => quarb_text::TextModel::parse_conllu_text(text)
            .map_err(|e| anyhow::anyhow!("reading CoNLL-U: {e}"))?,
        Some("html" | "htm") => quarb_text_html::parse(text),
        Some("md" | "markdown") => quarb_text_markdown::parse(text),
        Some("tex" | "latex") => quarb_text_latex::parse(text),
        Some("txt") => quarb_text::TextModel::parse_plain(text),
        // Rich Text: the declared outline levels, lists, tables,
        // notes and fields, its `\'xx` bytes in the code page the
        // header names.
        Some("rtf") => quarb_text_rtf::parse(text.as_bytes())
            .map_err(|e| anyhow::anyhow!("reading RTF: {e}"))?,
        // Scripture in USFM: through atrep's importer, as the
        // koine route reads it.
        Some("usfm" | "sfm") => quarb_text_koine::parse_xml_as(text, "usfm")
            .map_err(|e| anyhow::anyhow!("reading USFM: {e}"))?,
        // FictionBook: by its extension, or an `.xml` declaring the
        // FictionBook namespace — through the koine route.
        Some("fb2") => quarb_text_koine::parse_xml_as(text, "fb2")
            .map_err(|e| anyhow::anyhow!("reading FictionBook: {e}"))?,
        // An XML vocabulary (TEI, DocBook, OSIS, FictionBook, …)
        // reads through the koine route by its declared identity,
        // as `corpus:` and `lit:` read it; a `.xml` declaring none
        // is refused with the pointer rather than read as HTML.
        Some("xml" | "tei") => match quarb_text_koine::detect_xml_kind(text) {
            Some(kind) => quarb_text_koine::parse_xml_as(text, kind)
                .map_err(|e| anyhow::anyhow!("reading {kind} through the koine route: {e}"))?,
            None => anyhow::bail!(
                "the file declares no XML identity the text model knows (no namespace, \
                 DOCTYPE, or unambiguous root) — name the vocabulary with \
                 koine:FILE?format=tei|docbook|jats|usx|osis|fb2|rnc|opencorpora|proiel, \
                 or read the markup itself with xml:FILE"
            ),
        },
        _ if text.trim_start().starts_with('<')
            && let Some(kind) = quarb_text_koine::detect_xml_kind(text) =>
        {
            quarb_text_koine::parse_xml_as(text, kind)
                .map_err(|e| anyhow::anyhow!("reading {kind} through the koine route: {e}"))?
        }
        // a DOCTYPE declares markup; a bare `<` declares nothing
        _ if quarb_compose::self_declared(text) == Some("html") => quarb_text_html::parse(text),
        _ => quarb_text::TextModel::parse_plain(text),
    })
}

/// The words the openers take before a colon beyond the readings
/// ([`quarb::source::READINGS`]): a source's own scheme, with `//`
/// after it or without (`kafka:orders`, `neo4j://host`), and an
/// environment's. One list, so that the mount string's reader can
/// refuse a word that is in neither (the user's ruling of 2026-12-01:
/// an unknown word and a colon is never a file's name). A test holds
/// it against the words the openers test for.
pub const OPENER_WORDS: &[&str] = &[
    "age",
    "arango",
    "arango+s",
    "athena",
    "az",
    "azl",
    "azlogs",
    "bigquery",
    "cfl",
    "cflogs",
    "cloudwatch",
    "cosmos",
    "cwl",
    "datadog",
    "datastore",
    "ddl",
    "dynamodb",
    "falkor",
    "falkors",
    "firebase",
    "firestore",
    "gcl",
    "gcplogs",
    "git",
    "github",
    "gitlab",
    "gs",
    "gsheet",
    "imap",
    "imaps",
    "k8s",
    "kafka",
    "kubernetes",
    "kuzu",
    "ldap",
    "ldaps",
    "mail",
    "memgraph",
    "metatheca",
    "mongodb",
    "mongodb+srv",
    "mssql",
    "mt",
    "mysql",
    "neo4j",
    "neo4j+s",
    "neptune",
    "oracle",
    "postgres",
    "postgresql",
    "redis",
    "rediss",
    "s3",
    "serve",
    "sparql",
    "exec",
    "shell",
    "python",
];

/// Read one mount string as this build's openers take it
/// ([`quarb::read_mount_string`], the openers' words known).
pub fn read_mount_string(text: &str) -> quarb::Result<quarb::MountString> {
    quarb::read_mount_string(text, &|word| OPENER_WORDS.contains(&word))
}

/// A mount string's name and its target, where it has a name:
/// `NAME=TARGET` mounts TARGET as `/NAME`. The name is one a bare
/// path step spells (`lib`, `books.csv`, `достоевский`), and the
/// first `=` alone is asked; the text is read by itself, with no
/// look at the disk, so it reads the same wherever it is written
/// (the user's rulings of 2026-12-01). A path that holds an `=`
/// after such a name is written with `./` in front, or in quotes.
pub fn split_alias(p: &Path) -> Option<(String, PathBuf)> {
    let s = p.to_str()?;
    let (name, target) = s.split_once('=')?;
    if target.is_empty() || !quarb::bare_step_spells(name) {
        return None;
    }
    Some((name.to_string(), PathBuf::from(target)))
}

/// A boxed adapter and its locator renderer, ready to mount.
/// What opening a target yields: the adapter behind the object-safe
/// trait, its locator renderer, and the adapter family it was
/// mounted through (`json`, `text`, `fs`, `sqlite`, `neo4j`, …),
/// the name a trace payload's meta carries.
pub struct Mounted {
    pub adapter: Box<dyn ArborAdapter>,
    pub render: Box<dyn Fn(NodeId) -> String>,
    pub family: &'static str,
    /// The statements door of a relational source mounted alone and
    /// as it is, for a session over it ([`ladder::Statements`]): a
    /// line asks it before the engine runs, and it sends the
    /// statement a one-shot run of the line's query would send
    /// (`SQL-OPTIMIZATION.md`, section 7, item 6). `None` for every
    /// other mount, and for a relational one under a root, the unit
    /// convention, the scientific reading or a decoding record, which
    /// a one-shot run opens as a mount and sends no statement for.
    pub statements: Option<Rc<dyn ladder::Statements>>,
}

impl Mounted {
    /// Share `a` as the mounted adapter; the family is read off the
    /// adapter's type (its crate's name after `quarb-`, the inner
    /// type of a composed adapter).
    pub fn of<A: ArborAdapter + 'static>(
        a: Rc<A>,
        render: Box<dyn Fn(NodeId) -> String>,
    ) -> Mounted {
        // A source with no composing layer of its own gets one that
        // grafts on demand only (spec: Grafting, `graft(NOTATION)`;
        // a `<NOTATION>` trait at a step), its leaves as they were;
        // the layer's locator marks a grafted node, the source's own
        // renders the rest.
        if !a.grafts_on_demand() {
            let composed = Rc::new(
                ComposeAdapter::new(Shared(a))
                    .on_demand_only()
                    .with_string_reader(string_reader(&SourceCtx::default())),
            );
            let c = composed.clone();
            return Mounted {
                adapter: Box::new(Shared(composed)),
                render: Box::new(move |n| c.locator(n, |o| render(o))),
                family: family_of::<A>(),
                statements: None,
            };
        }
        Mounted {
            adapter: Box::new(Shared(a)),
            render,
            family: family_of::<A>(),
            statements: None,
        }
    }
}

/// The adapter family of a concrete adapter type: the last
/// `quarb_*` crate named in its type (so a composed adapter answers
/// for what it wraps), hyphenated, with the property-model readers
/// (YAML, TOML) under `json` as the session has always named them.
pub fn family_of<A: 'static>() -> &'static str {
    let name = std::any::type_name::<A>();
    let last = name
        .rmatch_indices("quarb")
        .next()
        .map(|(i, _)| &name[i..])
        .unwrap_or(name);
    let krate = last.split("::").next().unwrap_or(last);
    match krate {
        "quarb" => "quarb",
        "quarb_yaml" | "quarb_toml" | "quarb_cbor" => "json",
        "quarb_text_pdf" | "quarb_text_koine" | "quarb_text_djvu" | "quarb_text_ofd" => "text",
        other => Box::leak(
            other
                .strip_prefix("quarb_")
                .unwrap_or(other)
                .replace('_', "-")
                .into_boxed_str(),
        ),
    }
}

/// Mount a relational adapter with the same JSON-column graft the
/// single-input flow applies: `run_relational` wraps every
/// relational adapter in `ComposeAdapter`, and a mount must too —
/// otherwise a text column full of JSON navigates as a subtree in
/// one flow and comes back flat in the other. Under --no-graft
/// both flows skip the wrap.
pub fn mounted_relational<A: ArborAdapter + 'static>(
    no_graft: bool,
    graft: quarb_compose::DataGraft,
    inner: A,
    outer_loc: impl Fn(&A, NodeId) -> String + 'static,
) -> Mounted {
    mounted_stated(no_graft, graft, inner, outer_loc, |_, _| None)
}

/// [`mounted_relational`] for a source a session sends statements
/// for: the same mount, with the source's statements door over the
/// adapter that stands (`stand`: the adapter as the mount holds it,
/// and whether the mount's grafts read JSON under the property
/// reading).
fn mounted_stated<A: ArborAdapter + 'static>(
    no_graft: bool,
    graft: quarb_compose::DataGraft,
    inner: A,
    outer_loc: impl Fn(&A, NodeId) -> String + 'static,
    stand: impl FnOnce(ladder::Held<A>, bool) -> Option<Rc<dyn ladder::Statements>>,
) -> Mounted {
    if no_graft {
        let a = Rc::new(inner);
        let r = a.clone();
        let mut m = Mounted::of(a.clone(), Box::new(move |n| outer_loc(&r, n)));
        m.statements = stand(ladder::Held::Bare(a), graft.json);
        return m;
    }
    let a = Rc::new(
        ComposeAdapter::new(inner)
            .with_data_graft(graft)
            .with_string_reader(string_reader(&SourceCtx::default())),
    );
    let r = a.clone();
    let mut m = Mounted::of(
        a.clone(),
        Box::new(move |n| r.locator(n, |o| outer_loc(r.outer(), o))),
    );
    m.statements = stand(ladder::Held::Composed(a), graft.json);
    m
}

/// What opening a target consults — the subset of the CLI's flags
/// every front-end can supply.
#[derive(Default)]
pub struct OpenOpts {
    pub hidden: bool,
    pub no_ignore: bool,
    /// Opt directory mounts into grafting (the CLI's --graft).
    pub graft: bool,
    /// Disable grafting entirely (the CLI's --no-graft).
    pub no_graft: bool,
    pub refs: Option<PathBuf>,
    /// The shell gate (a `shell:` environment mounted): the literary
    /// and corpus readings' `annotate=` runs under it.
    pub allow_shell: bool,
    /// A CSV or TSV file streams (ruling 2026-11-05): the rows are
    /// not held, a row parsed from its offset when a cell is read —
    /// the one-off query's mount (`qua QUERY file.csv`); a session
    /// mounts the file whole and leaves this off.
    pub stream_rows: bool,
    /// The size from which a JSON, JSON lines or XML file streams
    /// ([`streams_document`]): `None` never (a session, `--no-stream`),
    /// `Some(0)` always (`--stream`), [`STREAM_DOCUMENTS_FROM`] by
    /// default.
    pub stream_documents: Option<u64>,
}

/// The size from which a document of elements (a JSON document's
/// array, JSON lines, an XML document's children) streams when
/// nothing says otherwise (the user's ruling, 2026-11-12: "Size
/// threshold"). A stream parses an element when a step reaches it
/// and holds one: it wins where no element is read (a count, a
/// slice: 0.07 s and 72 MB against 0.35 s and 700 MB over 48 MB of
/// JSON) and loses as soon as they are, each step into an element
/// parsing it again and an element alone costing two to three times
/// its share of a whole parse (a three-step path: 2.7 s against
/// 0.86 s). So a file reads whole, as before 0.53, until holding it
/// would cost gigabytes: a whole read takes fifteen to nineteen
/// times the file in memory.
pub const STREAM_DOCUMENTS_FROM: u64 = 128 << 20;

/// Whether a document file of `size` bytes streams under the mount's
/// setting (`from`: [`OpenOpts::stream_documents`]).
pub fn streams_document(size: u64, from: Option<u64>) -> bool {
    from.is_some_and(|least| size >= least)
}

/// Whether the document file at `p` streams: its size against the
/// mount's setting.
fn document_streams(p: &Path, from: Option<u64>) -> bool {
    from.is_some()
        && std::fs::metadata(p)
            .map(|m| streams_document(m.len(), from))
            .unwrap_or(false)
}

/// Entries a directory listing counts before the catalog stops:
/// past this many the count is a lower bound.
pub const LISTING_BUDGET: u64 = 200_000;

/// What `target` holds, said without opening it: an archive's
/// member table ([`quarb_archive::catalog`]), a directory's entries
/// (files and directories) and the files' sizes from a bounded
/// listing, a plain file's size (its node count is the reading's,
/// unknown here). A reading prefix (`text:shelf.tar`,
/// `corpus:books/`) is looked through to its path and a `?option`
/// suffix dropped. `None` for a target that is not a path or is a
/// database file: its own adapter estimates once open. A listing stops at the first entry past
/// `cap` (or past [`LISTING_BUDGET`]) and reports a lower bound:
/// under a budget, a directory of a hundred thousand files costs
/// as many reads as the budget allows, plus one.
///
/// A directory is listed the way its mount walks it
/// ([`quarb_fs::listing`] with the default [`FsOptions`] and the
/// target's `?include=`): hidden entries, the ones an ignore file
/// covers and the files an include pattern does not name are not
/// counted, so the plan prices the files the reader will open and
/// no others.
/// [`catalog_seen`] takes the options a run was given (`--hidden`,
/// `--no-ignore`).
pub fn catalog(target: &str, cap: quarb::Cap) -> Option<quarb::Catalog> {
    catalog_at(target, &[], cap)
}

/// [`catalog`] with the listing options of the run that will open
/// the target: what the mount exposes is what the plan counts.
pub fn catalog_seen(target: &str, cap: quarb::Cap, seen: FsOptions) -> Option<quarb::Catalog> {
    catalog_with(target, &[], cap, &quarb_archive::Sieve::none(), seen)
}

/// [`catalog_at`] for a plan's ask: the path, the cap, and the
/// filters a listing applies before counting (`::size`, `<file>`,
/// `<dir>`) — the ready-made [`quarb::CatalogLookup`] for a path
/// target.
pub fn catalog_for(target: &str, ask: &quarb::Ask<'_>) -> Option<quarb::Catalog> {
    catalog_for_seen(target, ask, FsOptions::default())
}

/// [`catalog_for`] with the listing options of the run.
pub fn catalog_for_seen(
    target: &str,
    ask: &quarb::Ask<'_>,
    seen: FsOptions,
) -> Option<quarb::Catalog> {
    let sieve = quarb_archive::Sieve::of(ask);
    let mut c = catalog_with(target, ask.scope, ask.cap, &sieve, seen)?;
    c.applied = sieve.applied.clone();
    c.traits_applied = sieve.traits_applied;
    Some(c)
}

/// [`catalog`] narrowed to the literal path `scope` names under
/// the target: a directory's own listing, one file's size, one
/// archive member's header. `None` where the path names nothing
/// the catalog can see (a node inside a document, a database).
pub fn catalog_at(target: &str, scope: &[&str], cap: quarb::Cap) -> Option<quarb::Catalog> {
    catalog_with(
        target,
        scope,
        cap,
        &quarb_archive::Sieve::none(),
        FsOptions::default(),
    )
}

fn catalog_with(
    target: &str,
    scope: &[&str],
    cap: quarb::Cap,
    sieve: &quarb_archive::Sieve<'_>,
    seen: FsOptions,
) -> Option<quarb::Catalog> {
    use quarb::{Catalog, Confidence, Latency};
    let t = target.trim();
    // the mount's `?include=PATTERN`: the walk below lists what the
    // mount will, so the plan counts the files the pattern names
    // and no others
    let include: Option<&str> = target_options(t).and_then(|(_, query)| {
        option_pairs(query).find_map(|pair| match pair.split_once('=') {
            Some(("include", pattern)) => Some(pattern),
            _ => None,
        })
    });
    let t = target_options(t).map_or(t, |(p, _)| p);
    let path = match t.split_once(':') {
        Some((prefix, rest))
            if prefix.len() > 1
                && prefix
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
                && !rest.starts_with("//")
                && disk(rest).exists() =>
        {
            disk(rest)
        }
        _ => disk(t),
    };
    let path = path.as_path();
    let md = std::fs::metadata(path).ok()?;
    if md.is_file() {
        if is_archive(path) {
            let mut c = quarb_archive::catalog_for(
                path,
                &quarb::Ask {
                    scope,
                    cap,
                    conjuncts: &[],
                    traits: &[],
                },
            )?;
            // The sieve is the archive's own; re-sieve with ours.
            if !sieve.sizes.is_empty() || !sieve.files || !sieve.dirs {
                c = quarb_archive::catalog_sieved(path, scope, cap, sieve)?;
            }
            return Some(c);
        }
        if !scope.is_empty() {
            return None;
        }
        // A database file is its store's to price (its planner,
        // its statistics), once open.
        if is_sqlite(path)
            || path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("duckdb") || e.eq_ignore_ascii_case("ddb"))
        {
            return None;
        }
        return Some(Catalog::plain(
            (1, u64::MAX),
            Some((md.len(), md.len())),
            Latency::Local,
            Confidence::Bound,
        ));
    }
    if !md.is_dir() {
        return None;
    }
    // Under a directory the path is a path.
    let mut at = path.to_path_buf();
    for name in scope {
        if name.is_empty() || name.contains('/') || *name == ".." {
            return None;
        }
        at.push(name);
    }
    let md = std::fs::metadata(&at).ok()?;
    if md.is_file() {
        return Some(Catalog::plain(
            (1, u64::MAX),
            Some((md.len(), md.len())),
            Latency::Local,
            Confidence::Bound,
        ));
    }
    if !md.is_dir() {
        return None;
    }
    // The mount's own walk: what it will expose is what is counted
    // (an ignored subtree, a hidden file, are never read; under
    // `?include=` the files the pattern names). A pattern the walk
    // refuses has no catalog: the mount says why.
    let (mut count, mut bytes, mut cut) = (0u64, 0u64, false);
    for e in quarb_fs::listing(path, &at, seen, include).ok()?.flatten() {
        if e.depth() == 0 {
            continue;
        }
        let Some(ft) = e.file_type() else {
            continue;
        };
        if ft.is_dir() {
            if !sieve.keeps(false, e.metadata().map(|m| m.len()).unwrap_or(0)) {
                continue;
            }
            count += 1;
        } else if ft.is_file() {
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            if !sieve.keeps(true, size) {
                continue;
            }
            count += 1;
            bytes += size;
        } else if ft.is_symlink() {
            // A link is read as what it names, and is priced so: a
            // file at its target's size. (The walk does not follow
            // links and the entry was passed over, so a directory of
            // links was priced at nothing and passed any budget:
            // `--budget bytes=10` over a link to a file of 37 bytes.
            // The articles' review of 2026-11-26, A8.) A link to a
            // directory lends a subtree this walk does not enter: it
            // is counted, and the bytes are a floor from there on.
            match std::fs::metadata(e.path()) {
                Ok(md) if md.is_file() => {
                    if !sieve.keeps(true, md.len()) {
                        continue;
                    }
                    count += 1;
                    bytes += md.len();
                }
                Ok(md) if md.is_dir() => {
                    count += 1;
                    cut = true;
                }
                _ => continue,
            }
        } else {
            continue;
        }
        if count >= LISTING_BUDGET || cap.past(count, bytes) {
            cut = true;
            break;
        }
    }
    Some(Catalog::plain(
        if cut {
            (count, u64::MAX)
        } else {
            (count, count)
        },
        Some(if cut {
            (bytes, u64::MAX)
        } else {
            (bytes, bytes)
        }),
        Latency::Local,
        if cut {
            Confidence::Bound
        } else {
            Confidence::Exact
        },
    ))
}

/// Open any target qua speaks — filesystem paths, documents, and
/// the full adapter-scheme fleet (`gcl:`, `kafka:`, `neo4j://`,
/// …) — as a boxed adapter plus its locator renderer. The door
/// session tools use to mount what the CLI mounts.
pub fn open_target(target: &str, opts: &OpenOpts) -> anyhow::Result<Mounted> {
    open_mount(Path::new(target), opts)
}

/// An error's chain in one line: the words of each link with a colon
/// and a space between them, as `{e:#}` writes them, with two mends
/// (lang's use of the fourth working pin, 2026-12-23). A link that
/// says again what the link before it ended with is left out: a
/// reader's error that prints its cause, over the cause itself, read
/// "ill-formed document: expected X: expected X", and SQLite's
/// "unable to open database file" three times. And a link of several
/// lines is one line, its lines joined by a space.
pub fn chain_words(e: &anyhow::Error) -> String {
    let mut links: Vec<String> = Vec::new();
    for cause in e.chain() {
        let mut text = cause.to_string();
        if text.contains('\n') {
            text = text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
        }
        if text.is_empty() || links.last().is_some_and(|before| before.ends_with(&text)) {
            continue;
        }
        links.push(text);
    }
    links.join(": ")
}

/// A source that did not open, as the error a host tells under its
/// code (the user's ruling of 2026-12-22, L110: "agreed, (a)"):
/// `error SOURCE_NOT_OPENED (mount): mount 'lib=nosuch.xlsx':
/// opening workbook nosuch.xlsx: …`. The message names the mount as
/// it is written (`written`: its name, where it has one, and its
/// target) and gives the reader's own words after it, each cause in
/// its order. This is the one conversion of what the OPENING shows:
/// a file that is not there, one that cannot be read, one that is
/// not what its name or its reading says, a target pointed at the
/// reading that reads it, a `root=` that names nothing in the
/// source, a driver's own refusal. A host lays it over
/// [`open_mount`] where it knows what the mount was written as, and
/// no `context` of the readers is touched. Through 0.79 the failure
/// printed with no code, as the runtime prints an error, `Error:`
/// and its causes (lang's use case of 2026-12-22: a wrong path in a
/// model of five mounts).
///
/// What the mount string alone shows wrong is raised where it is
/// found, under its own code ([`mount_string_fault`]: `SYNTAX` at
/// the mount), and what has a code keeps it. The offline switch's
/// refusal stays as it is ([`offline::Refused`]). A store refuses
/// an option that its target does not take in its own error type,
/// in the engine's words ([`quarb::target::unknown_option`]): that
/// is a fault of the mount string too, and it is told as one here.
///
/// The words name the target once: where the reader's open with it
/// (`notes.doc: a .doc file reads through …`), the mount has named
/// it already and the repeat is left out
/// ([`without_the_target`]).
pub fn not_opened(written: &str, e: anyhow::Error) -> anyhow::Error {
    if e.chain()
        .any(|cause| cause.is::<quarb::QuarbError>() || cause.is::<offline::Refused>())
    {
        return e;
    }
    let words = chain_words(&e);
    let mut said = format!(
        "mount '{}': {}",
        quarb::target::redact(written),
        without_the_target(&words, written)
    );
    if let Some(pointer) = file_with_a_sign(written) {
        said.push_str(&pointer);
    }
    if let Some(pointer) = name_with_a_slash(written) {
        said.push_str(&pointer);
    }
    if store_refuses_an_option(&e) {
        return quarb::QuarbError::parse(said).with_site("mount").into();
    }
    quarb::QuarbError::told(quarb::diagnostic::SOURCE_NOT_OPENED, "mount", said).into()
}

/// The pointer for a mount string that read as a name and its
/// target and is a file's or a directory's own path, one that holds
/// an equals sign: `year=1615/shelf.json` is the mount `year` of
/// `1615/shelf.json`, which is not there, and the refusal said so
/// with nothing that points at the spelling which reads the file,
/// `./year=1615/shelf.json` (lang's note of 2026-12-22). Said where
/// the whole string, as it is written, names what is there. A
/// string with a colon has such a pointer where it is read.
fn file_with_a_sign(written: &str) -> Option<String> {
    let whole = Path::new(written);
    split_alias(whole)?;
    if whole.is_absolute() || written.starts_with("./") || !whole.exists() {
        return None;
    }
    Some(format!(
        "; '{written}' names a file or a directory that is there, and a path that holds '=' \
         is written with './' in front, './{written}'"
    ))
}

/// The pointer for a mount string that opens with a slash and then
/// reads as a name and its target, `/data=authors.csv`. A string
/// that opens with a slash is a path whole (spec: Mount Strings,
/// "Text before the first = that is no such word is no name"), so
/// the file of that name is asked for, which is not there: a model's
/// `mount /data=authors.csv;` failed with nothing that points at the
/// string to write (lang's note of 2026-12-22, the backlog's WI71).
/// Said for a bare name alone, where the path is not there: a path
/// with steps of its own before the sign is a path.
fn name_with_a_slash(written: &str) -> Option<String> {
    let (name, target) = written.strip_prefix('/')?.split_once('=')?;
    let bare = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-');
    if !bare || target.is_empty() || Path::new(written).exists() {
        return None;
    }
    Some(format!(
        "; a mount's name takes no slash, and a string that opens with one is a path: '{}' \
         mounts the source under the name '{name}'",
        quarb::target::redact(&written[1..])
    ))
}

/// A reader's words without the target at their head, where they
/// open with it: the mount as it is written, its target (what
/// follows `NAME=`), or the target's path without its options, each
/// before a colon and a space. Anywhere else in the words the
/// target stays.
fn without_the_target<'w>(words: &'w str, written: &str) -> &'w str {
    let target = match split_alias(Path::new(written)) {
        Some((_, target)) => target.display().to_string(),
        None => written.to_string(),
    };
    let path = target_options(&target).map_or(target.as_str(), |(path, _)| path);
    let heads = [
        written.to_string(),
        target.clone(),
        path.to_string(),
        own_path(path).into_owned(),
    ];
    heads
        .iter()
        .find_map(|head| words.strip_prefix(&format!("{head}: ")))
        .unwrap_or(words)
}

/// The document on standard input that could not be read, as the
/// error a host tells under the same code (the documents' session's
/// ruling of 2026-12-23; the row names standard input): `error
/// SOURCE_NOT_OPENED (mount): standard input: parsing YAML: …`, the
/// reader's own words, and "standard input" before them where they
/// do not say it. An error that has its code keeps it.
pub fn stdin_not_read(e: anyhow::Error) -> anyhow::Error {
    if e.chain().any(|cause| cause.is::<quarb::QuarbError>()) {
        return e;
    }
    let words = chain_words(&e);
    let said = if words.contains("standard input") {
        words
    } else {
        format!("standard input: {words}")
    };
    quarb::QuarbError::told(quarb::diagnostic::SOURCE_NOT_OPENED, "mount", said).into()
}

/// Whether an opener's failure is a store's refusal of an option
/// that its target does not take. Every store words it with
/// [`quarb::target::unknown_option`] and raises it in an error of
/// its own, so it is known here by those words: `unknown option
/// 'NAME=': the target takes …`, or the same of an option whose name
/// is no name.
fn store_refuses_an_option(e: &anyhow::Error) -> bool {
    let said = e.root_cause().to_string();
    said.contains(": the target takes ")
        && (said.contains("unknown option '") || said.contains("an option whose name is no name"))
}

/// Mount kaiv text in the form its first line declares: `.!kaiv` is
/// a document as it is written (compile + denormalize), `.!daiv`
/// the canonical form, `.!raiv` the relational one (denormalize).
/// The line decides whatever the extension says, and a text whose
/// first line declares none is refused (the user's ruling of
/// 2026-12-05; `quarb_kaiv::KaivAdapter::parse_declared_at`). `ext`
/// is the form the name says, for the refusal's words. The file's
/// directory anchors the resolver, so `.!units` / `.!types` imports
/// (and a sibling `kaiv.kaiv`) resolve exactly as `kaiv build` there
/// would.
pub fn parse_kaiv_ext(
    ext: &str,
    text: &str,
    dir: Option<&Path>,
) -> anyhow::Result<quarb_kaiv::KaivAdapter> {
    quarb_kaiv::KaivAdapter::parse_declared_at(text, dir, ext).map_err(|e| anyhow::anyhow!(e))
}

/// How large the file inside a lone compressed file may be: it is
/// unpacked to a temporary file and read from there, so the bound is
/// on disk, not on memory.
pub const MAX_UNPACKED_BYTES: u64 = 16 << 30;

/// The directory a lone compressed file was unpacked into, removed
/// when the mount that reads it is dropped.
struct Unpacked(PathBuf);

impl Drop for Unpacked {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A new directory under the system's temporary one for what a lone
/// compressed file unpacks to: this user's alone (mode 0700 where the
/// system has modes), under a name nobody can foretell, and made by
/// this call or not at all. (It was `quarb-unpacked-<pid>-<n>`, made
/// with `create_dir_all` under the process's umask: the unpacked text
/// of a private file lay readable by all while the query ran, and a
/// directory another user had made there beforehand was accepted,
/// with whatever link it held for the file's name.)
fn private_dir() -> std::io::Result<PathBuf> {
    use std::hash::{BuildHasher, Hasher};
    let mut last = None;
    for _ in 0..16 {
        // the standard library seeds each `RandomState` from the
        // system's randomness
        let salt = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        let dir = std::env::temp_dir().join(format!("quarb-unpacked-{salt:016x}"));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        // not recursive: a directory that stands there is an error
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("no free name for a temporary directory")))
}

/// A mounted adapter with what it reads from kept beside it.
struct Kept {
    inner: Box<dyn ArborAdapter>,
    _keep: Unpacked,
}

impl ArborAdapter for Kept {
    quarb::forward_arbor_adapter!(inner);
}

/// A compressed file that holds one file and no tar (`notes.json.gz`;
/// also `.xz`, `.bz2`, `.zst`) is the file inside it: unpacked under
/// the file's own name without the compression's extension, and the
/// target rewritten to that file, so a reading prefix and the mount
/// options apply to the inner file as they would to it bare
/// (`text:hymn.md.gz`, `grain.csv.gz?delimiter=semicolon`), and a
/// name that names no notation (`dump.gz`) is read as `dump` would
/// be, as JSON, `?format=` naming another. `None` for any other
/// target: one that is no such file, or a compressed tar, which is
/// an archive.
fn unpack_lone(p: &Path) -> anyhow::Result<Option<(PathBuf, Unpacked)>> {
    let Some(s) = p.to_str() else {
        return Ok(None);
    };
    // the target without its options, by the text alone (it looked
    // at the disk here still, taking a path that exists as it is: the
    // one place the look had been left)
    let (head, query) = match target_options(s) {
        Some((h, q)) => (h, Some(q)),
        None => (s, None),
    };
    // a reading prefix before the file's path
    let (prefix, file) = match head.split_once(':') {
        Some((scheme, rest))
            if !disk(head).is_file()
                && scheme.len() > 1
                && scheme.chars().all(|c| c.is_ascii_alphanumeric())
                && disk(rest).is_file() =>
        {
            (Some(scheme), disk(rest))
        }
        _ => (None, disk(head)),
    };
    let file = file.as_path();
    let compressed = file
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(quarb_archive::compression_extension);
    let Some(inner) = file
        .file_stem()
        .filter(|_| compressed && file.is_file())
        .map(|n| n.to_os_string())
    else {
        return Ok(None);
    };
    let dir = private_dir().with_context(|| format!("unpacking {}", file.display()))?;
    let keep = Unpacked(dir.clone());
    let out_path = dir.join(&inner);
    // a file of this run's own making: never one that stands there
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&out_path)
        .with_context(|| format!("unpacking {}", file.display()))?;
    let lone = quarb_archive::decompress_lone(file, &mut out, MAX_UNPACKED_BYTES)
        .with_context(|| format!("unpacking {}", file.display()))?;
    drop(out);
    if !lone {
        // a tar inside: an archive, opened as one
        return Ok(None);
    }
    let mut target = String::new();
    if let Some(scheme) = prefix {
        target.push_str(scheme);
        target.push(':');
    }
    target.push_str(&out_path.to_string_lossy());
    if let Some(q) = query {
        target.push('?');
        target.push_str(q);
    }
    Ok(Some((PathBuf::from(target), keep)))
}

/// Open one input as a boxed adapter plus its locator renderer, for
/// mounting. Format detection matches the single-input flow. The
/// source boundary is applied here: `?encoding=` comes off the
/// target first, and the decoding record a read leaves goes on the
/// mount's root.
pub fn open_mount(p: &Path, cli: &OpenOpts) -> anyhow::Result<Mounted> {
    // The offline switch (`QUARB_OFFLINE`): a target that would
    // reach the network is refused here, before anything is read.
    if let Some(s) = p.to_str() {
        offline::gate(s)?;
    }
    // a lone compressed file is the file inside it
    let Some((inner, keep)) = unpack_lone(p)? else {
        return open_mount_as_written(p, cli);
    };
    let m = open_mount_as_written(&inner, cli).with_context(|| {
        format!(
            "reading the file inside {} (unpacked to {})",
            target_text(p),
            keep.0.display()
        )
    })?;
    Ok(Mounted {
        adapter: Box::new(Kept {
            inner: m.adapter,
            _keep: keep,
        }),
        render: m.render,
        family: m.family,
        statements: None,
    })
}

/// [`open_mount`] of the target as it is written.
fn open_mount_as_written(p: &Path, cli: &OpenOpts) -> anyhow::Result<Mounted> {
    // `?root=PATH` comes off any target first (spec: Mounts, the
    // root option): the source opens whole, then the subtree at
    // PATH is the tree
    let (p, root) = take_root_option(p);
    // `?autounits` / `?autounit=_km,_g` come off next (spec: Mounts,
    // the autounits option; ruling 2026-11-08): the source opens as
    // it is, and the convention wraps whatever opened
    let (p, suffixes, slugs, units) = take_units_option(&p)?;
    // `?sci` comes off beside them (spec: Quarb Readings, the
    // scientific reading; ruling 2026-11-10): the source opens as it
    // is, and every table the mount builds is read scientifically
    let (p, sci) = take_sci_option(&p)?;
    let ctx = &SourceCtx::default();
    // (the root's first step, for a reader that opens one part of
    // its source under the mount's options: a workbook's one sheet
    // under `?headerrow=`)
    ctx.set_root(root.as_deref());
    let p = take_encoding_option(&p, ctx)?;
    let _ = ctx.take_record();
    let m = open_mount_inner(&p, cli, ctx)?;
    if ctx.graft_untaken() {
        return Err(refuse_untaken_graft(&p));
    }
    if ctx.crosslinks_untaken() {
        bail_mount!(
            "{}: crosslinks= holds the named references of a database in memory; this \
             source declares none",
            p.display()
        );
    }
    if ctx.schema_untaken() {
        return Err(SourceCtx::refuse_untaken_schema(&p.display().to_string()));
    }
    if ctx.include_untaken() {
        return Err(refuse_untaken_include(&p.display().to_string()));
    }
    if ctx.header_row_untaken() {
        return Err(SourceCtx::refuse_untaken_header_row(
            &p.display().to_string(),
        ));
    }
    let m = if sci {
        Mounted {
            adapter: Box::new(quarb::Scientific { inner: m.adapter }),
            render: m.render,
            family: m.family,
            statements: None,
        }
    } else {
        m
    };
    let m = match (suffixes, slugs) {
        (None, None) if units.is_empty() => m,
        (suffixes, slugs) => {
            let family = m.family;
            let inner_render = m.render;
            // `?units=pounds:_lb` alone reads the titles under the
            // override, as `?autounits` does
            let suffixes = suffixes
                .or_else(|| (!units.is_empty()).then_some(quarb::autounits::Suffixes::Known));
            let wrapped = Rc::new(
                quarb::autounits::AutoUnits::with(m.adapter, suffixes, slugs, &target_text(&p))
                    .with_units(units),
            );
            let w = wrapped.clone();
            // the locator spells a renamed member by its new name
            let render: Box<dyn Fn(NodeId) -> String> =
                Box::new(move |n| w.locate(n, &*inner_render));
            let mut m = Mounted::of(wrapped, render);
            m.family = family;
            m
        }
    };
    ctx.clear_encoding();
    let m = match take_source_record(ctx) {
        Some((encoding, replaced)) => Mounted {
            adapter: Box::new(quarb::source::Sourced {
                inner: m.adapter,
                encoding,
                replaced,
            }),
            render: m.render,
            family: m.family,
            statements: None,
        },
        None => m,
    };
    let Some(root) = root else { return Ok(m) };
    let adapter = quarb::rooted::Rooted::at(m.adapter, &root)
        .map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))?;
    // the locator renders relative to the root as the paths do
    let inner_render = m.render;
    let root_loc = inner_render(adapter.root());
    let render: Box<dyn Fn(NodeId) -> String> = Box::new(move |n| {
        let loc = inner_render(n);
        match loc.strip_prefix(root_loc.as_str()) {
            Some("") => "/".to_string(),
            Some(rest) if rest.starts_with('/') => rest.to_string(),
            _ => loc,
        }
    });
    Ok(Mounted {
        adapter: Box::new(adapter),
        render,
        family: m.family,
        statements: None,
    })
}

/// The unit-suffix options off a target's query — `autounits`, the
/// flag, and `autounit=_km,_g`, the list, merged — and the target
/// without them; a path that exists on disk, or one with no query,
/// is taken as is. A malformed option refuses here, naming the target.
fn take_units_option(
    p: &Path,
) -> anyhow::Result<(
    PathBuf,
    Option<quarb::autounits::Suffixes>,
    Option<String>,
    Vec<(String, String)>,
)> {
    let Some(s) = p.to_str() else {
        return Ok((p.to_path_buf(), None, None, Vec::new()));
    };
    let Some((path, query)) = target_options(s) else {
        return Ok((p.to_path_buf(), None, None, Vec::new()));
    };
    let (suffixes, slugs, units, rest) =
        quarb::autounits::take_options_with_units(option_pairs(query))
            .map_err(|e| mount_string_fault(format!("{path}: {e}")))?;
    if suffixes.is_none() && slugs.is_none() && units.is_empty() {
        return Ok((p.to_path_buf(), None, None, Vec::new()));
    }
    let target = if rest.is_empty() {
        path.to_string()
    } else {
        format!("{path}?{}", rest.join("&"))
    };
    Ok((PathBuf::from(target), suffixes, slugs, units))
}

/// The `sci` flag off a target's query, and the target without it;
/// a path that exists on disk, or one with no query, is taken as is.
/// The flag takes no value.
fn take_sci_option(p: &Path) -> anyhow::Result<(PathBuf, bool)> {
    let Some(s) = p.to_str() else {
        return Ok((p.to_path_buf(), false));
    };
    let Some((path, query)) = target_options(s) else {
        return Ok((p.to_path_buf(), false));
    };
    let mut sci = false;
    let mut rest = Vec::new();
    for pair in option_pairs(query) {
        match pair.split_once('=') {
            None if pair == "sci" => sci = true,
            Some(("sci", v)) => {
                bail_mount!(
                    "{path}: sci={v}: sci takes no value (it reads the tables scientifically: \
                     a superscript digit after a number an exponent, K the kelvin)"
                );
            }
            _ => rest.push(pair),
        }
    }
    if !sci {
        return Ok((p.to_path_buf(), false));
    }
    let target = if rest.is_empty() {
        path.to_string()
    } else {
        format!("{path}?{}", rest.join("&"))
    };
    Ok((PathBuf::from(target), true))
}

/// The target as written, without its options: what a message
/// names a mount by.
fn target_text(p: &Path) -> String {
    let s = p.to_string_lossy();
    match target_options(&s) {
        Some((path, _)) => path.to_string(),
        None => s.into_owned(),
    }
}

/// The `root=` option off a target's query, and the target without
/// it; a path that exists on disk, or one with no query, is taken
/// as is.
fn take_root_option(p: &Path) -> (PathBuf, Option<String>) {
    let Some(s) = p.to_str() else {
        return (p.to_path_buf(), None);
    };
    let Some((path, query)) = target_options(s) else {
        return (p.to_path_buf(), None);
    };
    let mut root = None;
    let mut rest = Vec::new();
    for pair in option_pairs(query) {
        match pair.split_once('=') {
            Some(("root", v)) => root = Some(v.to_string()),
            _ => rest.push(pair),
        }
    }
    if root.is_none() {
        return (p.to_path_buf(), None);
    }
    let target = if rest.is_empty() {
        path.to_string()
    } else {
        format!("{path}?{}", rest.join("&"))
    };
    (PathBuf::from(target), root)
}

/// A document's text-level model from a text and what the source
/// says of it (spec: The Corpus Reading): the prose read as
/// paragraphs, every (name, value) a declaration, a field of the
/// document node's record `::head` (`::head:title`).
pub fn document_of(text: &str, path: &str, declared: &[(String, String)]) -> quarb_text::TextModel {
    let mut m = quarb_text::TextModel::parse_plain(text);
    let mut head = m.head_meta().clone();
    for (k, v) in declared {
        head.declare(k, v);
    }
    m.set_head_meta(head);
    m.set_document_path(path);
    m
}

/// The `?doc=PATH` form of a reading prefix over a source that is no
/// directory (spec: The Corpus Reading): `corpus:sqlite:blog.db?doc=
/// posts/*/body` mounts the source, names the leaves the path
/// reaches as documents, each read as prose with its siblings (the
/// row's other columns) riding as its declarations, under the
/// reading's remaining options. None when the target carries no
/// `doc=`; for a directory the document leaf is the file and the
/// option is implied.
fn documents_at(
    level: &'static str,
    rest: &str,
    cli: &OpenOpts,
    ctx: &SourceCtx,
) -> Option<anyhow::Result<Mounted>> {
    let (target, query) = target_options(rest)?;
    let mut doc = None;
    let mut others = Vec::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        match pair.split_once('=') {
            Some(("doc", path)) => doc = Some(path.to_string()),
            _ => others.push(pair.to_string()),
        }
    }
    let doc = doc?;
    Some((|| {
        let inner = if others.is_empty() {
            target.to_string()
        } else {
            format!("{target}?{}", others.join("&"))
        };
        let mounted = open_mount(Path::new(&inner), cli)
            .with_context(|| format!("{level}: opening {inner} for ?doc={doc}"))?;
        // the options the reading keeps (conllu=, annotate=, cast=, …)
        let mut conllu = None;
        let mut sentences = None;
        let mut annotate = None;
        let mut desm = Vec::new();
        let mut cast = None;
        let mut places = None;
        let mut modernize = None;
        let mut notes = None;
        for pair in &others {
            match pair.split_once('=') {
                Some(("conllu", v)) => conllu = Some(v.to_string()),
                Some(("sentences", v)) => sentences = Some(v.to_string()),
                Some(("annotate", v)) => annotate = Some(v.to_string()),
                Some(("desm", v)) => desm.push(v.to_string()),
                Some(("cast", v)) => cast = Some(v.to_string()),
                Some(("places", v)) => places = Some(v.to_string()),
                Some(("modernize", v)) => modernize = Some(v.to_string()),
                Some(("notes", v)) => notes = Some(v.to_string()),
                // the source's own options rode to the mount
                _ => {}
            }
        }
        let path_query = if doc.starts_with('/') {
            doc.clone()
        } else {
            format!("/{doc}")
        };
        let leaves: std::collections::HashSet<NodeId> = match quarb::run(
            &path_query,
            &mounted.adapter,
        )
        .map_err(|e| anyhow::anyhow!("{level}: ?doc={doc}: {e}"))?
        {
            quarb::QueryResult::Nodes(ns) => ns.into_iter().collect(),
            quarb::QueryResult::Values(_) => anyhow::bail!(
                "{level}: ?doc={doc} must name the leaves whose text is the document, not values"
            ),
        };
        if leaves.is_empty() {
            anyhow::bail!("{level}: ?doc={doc} names no leaf in {target}");
        }
        let allow_shell = cli.allow_shell;
        let ctx_owned = ctx.clone();
        let reader: quarb_compose::DocumentNodes<Box<dyn ArborAdapter>> =
            Rc::new(move |a: &Box<dyn ArborAdapter>, n: NodeId| {
                if !leaves.contains(&n) {
                    return None;
                }
                let text = match a.default_value(n)? {
                    quarb::Value::Str(s) => s,
                    other => other.to_string(),
                };
                // the siblings of the leaf (the row's other columns)
                // declare the document under their names
                let mut declared = Vec::new();
                let parent = a.parent(n);
                if let Some(p) = parent {
                    for sib in a.children(p) {
                        if sib == n {
                            continue;
                        }
                        if let (Some(name), Some(v)) = (a.name(sib), a.default_value(sib))
                            && !matches!(v, quarb::Value::Null)
                        {
                            let v = match v {
                                quarb::Value::Str(s) => s,
                                other => other.to_string(),
                            };
                            declared.push((name, v));
                        }
                    }
                }
                let path = match (parent.and_then(|p| a.name(p)), a.name(n)) {
                    (Some(p), Some(l)) => format!("{p}/{l}"),
                    (_, Some(l)) => l,
                    _ => String::new(),
                };
                let model = document_of(&text, &path, &declared);
                if level == "text" {
                    return Some(model);
                }
                match finish_corpus(
                    model,
                    conllu.clone(),
                    sentences.clone(),
                    annotate.clone(),
                    &desm,
                    cast.clone(),
                    places.clone(),
                    modernize.clone(),
                    notes.clone(),
                    allow_shell,
                    level,
                    &ctx_owned,
                ) {
                    Ok(m) => Some(m),
                    Err(e) => {
                        note(format!(
                            "{level}: {path} not read, its fields answer null: {e}"
                        ));
                        Some(document_of(&text, &path, &declared))
                    }
                }
            });
        let render = mounted.render;
        let a = Rc::new(
            ComposeAdapter::new(mounted.adapter)
                .with_document_graft(DocumentGraft::Text)
                .with_document_nodes(reader)
                .with_decoding(current_decoding(ctx)?)
                .with_csv_options(ctx.csv())
                .with_data_graft(ctx.data_graft())
                .with_string_reader(string_reader(ctx)),
        );
        let r = a.clone();
        Ok(Mounted::of(
            a,
            Box::new(move |n| r.locator(n, |o| render(o))),
        ))
    })())
}

pub fn open_mount_inner(p: &Path, cli: &OpenOpts, ctx: &SourceCtx) -> anyhow::Result<Mounted> {
    // `--no-graft` on the command line wins over a mount string's
    // `?graft` (the user's ruling of 2026-12-01): the host said that
    // no boundary of this run opens, and the mount is refused with
    // both named.
    if cli.no_graft && ctx.grafted() {
        return Err(run_refuses_mount(format!(
            "{}: the mount string asks for its documents to be grafted ('?graft'), and \
             --no-graft holds every boundary of this run closed; drop one of the two",
            p.display()
        )));
    }
    if p.is_dir() {
        let opts = FsOptions {
            hidden: cli.hidden,
            respect_ignore: !cli.no_ignore,
        };
        // `--graft` opens the files by what they declare; so does a
        // `?format=NOTATION` on the mount, which declares them all
        // (the user's ruling of 2026-11-29, relayed by lang: the
        // option opens the leaves it covers with or without the
        // flag; without it the option was accepted and the files
        // stayed leaves, in silence)
        // `?include=PATTERN`: the files the directory lists
        let include = ctx.include();
        // (and so does the mount string's own `?graft`)
        if cli.graft || ctx.format().is_some() || ctx.grafted() {
            let a = Rc::new(
                ComposeAdapter::with_source_paths(
                    FsAdapter::with_include(p, opts, include.as_deref())?
                        .with_decoding(current_decoding(ctx)?),
                    |fs, n| Some(fs.path(n)),
                )
                .with_told_paths(|fs, n| Some(fs.written_path(n)))
                .with_decoding(current_decoding(ctx)?)
                .with_csv_options(ctx.csv())
                .with_data_graft(ctx.data_graft())
                .with_default_notation(ctx.format()),
            );
            let r = a.clone();
            return Ok(Mounted::of(
                a,
                Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
            ));
        }
        let a = Rc::new(
            FsAdapter::with_include(p, opts, include.as_deref())?
                .with_decoding(current_decoding(ctx)?),
        );
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && let Some(cmd) = s.strip_prefix("serve:")
    {
        let a = Rc::new(ServeAdapter::spawn(cmd).context("spawning served adapter")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    // A `lines:` prefix mounts line atoms, matching the
    // single-input flow.
    if let Some(s) = p.to_str()
        && let Some(rest) = s.strip_prefix("lines:")
        && !rest.is_empty()
    {
        let rest = &take_reader_encoding(rest, ctx)?;
        let target = &disk(rest);
        // a large file streamed (hash (d) of the columnar round,
        // 2026-11-06): its lines read as a step reaches them
        if cli.stream_rows
            && target.is_file()
            && ctx.encoding().is_none()
            && !has_wide_bom(target)
            && std::fs::metadata(target)
                .map(|m| m.len() >= 256 * 1024)
                .unwrap_or(false)
        {
            match quarb_lines::LinesStream::open(target) {
                Ok(stream) => {
                    let a = Rc::new(stream);
                    let r = a.clone();
                    return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
                }
                // bytes that are no UTF-8: the whole door reads the
                // file by what it declares or refuses it, as it does
                // a smaller file with the same bytes
                Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {}
                Err(e) => return Err(e).context("reading the lines"),
            }
        }
        let text = read_prose(target, ctx)?;
        let a = Rc::new(quarb_lines::LinesAdapter::parse(&text));
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    // A `koine:` prefix takes the koine route, matching the
    // single-input flow.
    if let Some(s) = p.to_str()
        && let Some(rest) = s.strip_prefix("koine:")
        && !rest.is_empty()
    {
        reset_reading_options(ctx);
        let a = Rc::new(koine_level(rest, ctx)?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && let Some(rest) = s.strip_prefix("web:")
        && !rest.is_empty()
    {
        match web_level(rest, ctx)? {
            WebSite::Memory(a) => {
                let a = Rc::new(a);
                let r = a.clone();
                return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
            }
            WebSite::Sqlite(store) => {
                let a = Rc::new(quarb_web::WebAdapter::new(store));
                let r = a.clone();
                return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
            }
            WebSite::Postgres(store) => {
                let a = Rc::new(quarb_web::WebAdapter::new(store));
                let r = a.clone();
                return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
            }
        }
    }
    // The literary reading, matching the single-input flow.
    if let Some(s) = p.to_str()
        && let Some(rest) = s.strip_prefix("lit:")
        && !rest.is_empty()
    {
        reset_reading_options(ctx);
        if let Some(m) = documents_at("lit", rest, cli, ctx) {
            return m;
        }
        ctx.set_include(None);
        if let Some((dir, opts)) = document_dir(rest) {
            // `?include=PATTERN` is the directory's: the other options
            // ride to every document in it
            let opts = take_include_option(opts, ctx)?;
            let a = Rc::new(document_directory(
                &dir,
                cli.hidden,
                cli.no_ignore,
                directory_reader("lit", opts, cli.allow_shell, ctx),
                ctx,
            )?);
            let r = a.clone();
            return Ok(Mounted::of(
                a,
                Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
            ));
        }
        if writes_include(rest) {
            return Err(refuse_untaken_include(&format!("lit:{rest}")));
        }
        // An archive of editions: its members read as a directory's
        // files are (the user's ruling of 2026-12-21, L26 (a)), the
        // options riding to every member the reading takes.
        if let Some((file, opts)) = document_archive(rest) {
            let archive = ArchiveAdapter::open_with_decoding(&file, current_decoding(ctx)?)
                .context("opening archive")?;
            let a = Rc::new(archive_of_documents(
                archive,
                archive_member_reader("lit", opts, cli.allow_shell, ctx),
                ctx,
            )?);
            let r = a.clone();
            return Ok(Mounted::of(
                a,
                Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
            ));
        }
        let a = Rc::new(lit_level(rest, cli.allow_shell, ctx)?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    // The property reading (`json2:`, `yaml2:`, `toml2:`, `cbor2:`),
    // matching the single-input flow.
    if let Some(s) = p.to_str()
        && let Some((prefix, rest)) = PROPERTY_PREFIXES
            .iter()
            .find_map(|pre| Some((*pre, s.strip_prefix(pre)?.strip_prefix(':')?)))
        && !rest.is_empty()
    {
        let rest = &take_reader_encoding(rest, ctx)?;
        return Ok(match property_reading(prefix, &disk(rest), ctx)? {
            PropertyDoc::Json(adapter) => {
                let a = Rc::new(adapter);
                let r = a.clone();
                Mounted::of(a, Box::new(move |n| r.pointer(n)))
            }
            PropertyDoc::Cbor(adapter) => {
                let a = Rc::new(adapter);
                let r = a.clone();
                Mounted::of(a, Box::new(move |n| r.pointer(n)))
            }
        });
    }
    // The corpus reading, matching the single-input flow.
    if let Some(s) = p.to_str()
        && let Some(rest) = s.strip_prefix("corpus:")
        && !rest.is_empty()
    {
        reset_reading_options(ctx);
        if let Some(m) = documents_at("corpus", rest, cli, ctx) {
            return m;
        }
        ctx.set_include(None);
        if let Some((dir, opts)) = document_dir(rest) {
            // `?include=PATTERN` is the directory's: the other options
            // ride to every document in it
            let opts = take_include_option(opts, ctx)?;
            let a = Rc::new(document_directory(
                &dir,
                cli.hidden,
                cli.no_ignore,
                directory_reader("corpus", opts, cli.allow_shell, ctx),
                ctx,
            )?);
            let r = a.clone();
            return Ok(Mounted::of(
                a,
                Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
            ));
        }
        if writes_include(rest) {
            return Err(refuse_untaken_include(&format!("corpus:{rest}")));
        }
        // An archive of documents: its members read as a directory's
        // files are (the user's ruling of 2026-12-21, L26 (a)), the
        // options riding to every member the reading takes.
        if let Some((file, opts)) = document_archive(rest) {
            let archive = ArchiveAdapter::open_with_decoding(&file, current_decoding(ctx)?)
                .context("opening archive")?;
            // An archive that holds a treebank reads as the treebank,
            // one corpus with a section per file, as a directory that
            // holds one does: its treebank files are written out at
            // their own paths and the directory's reading reads them
            // there, under the same options.
            let treebank = treebank_members(&archive);
            if !treebank.is_empty() {
                // the archive as the target writes it
                let written = target_options(rest).map_or(rest, |(path, _)| path);
                let keep = unpack_treebank(&archive, &treebank)
                    .with_context(|| format!("corpus: reading the treebank in {written}"))?;
                let spec = match &opts {
                    Some(q) => format!("{}?{q}", keep.0.display()),
                    None => keep.0.display().to_string(),
                };
                let mut model = corpus_level(&spec, cli.allow_shell, ctx)
                    .map_err(|e| told_of(e, &keep.0, written))?;
                model.set_document_path(written);
                let a = Rc::new(model);
                let r = a.clone();
                return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
            }
            let a = Rc::new(archive_of_documents(
                archive,
                archive_member_reader("corpus", opts, cli.allow_shell, ctx),
                ctx,
            )?);
            let r = a.clone();
            return Ok(Mounted::of(
                a,
                Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
            ));
        }
        let a = Rc::new(corpus_level(rest, cli.allow_shell, ctx)?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    // A `text:` prefix forces the text-level reading, matching the
    // single-input flow.
    if let Some(s) = p.to_str()
        && let Some(rest) = s.strip_prefix("text:")
        && !rest.is_empty()
    {
        if let Some(m) = documents_at("text", rest, cli, ctx) {
            return m;
        }
        let rest = &take_reader_encoding(rest, ctx)?;
        let target = &disk(rest);
        // A directory of documents: the directory tree, each document
        // leaf read at the text level.
        if target.is_dir() && !holds_treebank(target) {
            let a = Rc::new(document_directory(
                target,
                cli.hidden,
                cli.no_ignore,
                directory_reader("text", None, cli.allow_shell, ctx),
                ctx,
            )?);
            let r = a.clone();
            return Ok(Mounted::of(
                a,
                Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
            ));
        }
        // A directory of treebank files: one document, a section
        // per file.
        if target.is_dir() {
            let a = Rc::new(conllu_dir_text(target, ctx)?);
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        // An OFD is a zip too, read as the fixed-layout document it
        // is: its pages' text as lines under the outline.
        if is_ofd(target) {
            let bytes =
                std::fs::read(target).with_context(|| format!("reading {}", target.display()))?;
            let a = Rc::new(
                quarb_text_ofd::parse(&bytes)
                    .with_context(|| format!("reading {} as OFD", target.display()))?,
            );
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        // An archive at the text level, as on the single flow:
        // every marked-up member grafts as the reader's model. A
        // member the reading takes of a directory is read as the
        // file there is (the user's ruling of 2026-12-21, L26 (a)):
        // a Word, OpenDocument or RTF member, a LaTeX one, an
        // edition, each of which was left an empty leaf with nothing
        // said, and the mount's options reach the Markdown, HTML and
        // plain members as they reach a directory's.
        if is_archive(target) && binary_text_kind(target).is_none() {
            let archive = ArchiveAdapter::open_with_decoding(target, current_decoding(ctx)?)
                .context("opening archive")?;
            // An archive that holds a treebank: one document, a
            // section per file, as a directory that holds one reads
            // (its members were mounted, the treebank files leaves).
            let treebank = treebank_members(&archive);
            if !treebank.is_empty() {
                let written = target.display().to_string();
                let keep = unpack_treebank(&archive, &treebank)
                    .with_context(|| format!("text: reading the treebank in {written}"))?;
                let mut model =
                    conllu_dir_text(&keep.0, ctx).map_err(|e| told_of(e, &keep.0, &written))?;
                model.set_document_path(&written);
                let a = Rc::new(model);
                let r = a.clone();
                return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
            }
            let a = Rc::new(archive_of_documents(
                archive,
                archive_member_reader("text", None, cli.allow_shell, ctx),
                ctx,
            )?);
            let r = a.clone();
            return Ok(Mounted::of(
                a,
                Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
            ));
        }
        // Native atrep files converge on the koine route.
        if target
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("atd") || e.eq_ignore_ascii_case("atk"))
        {
            let a = Rc::new(koine_level(rest, ctx)?);
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        if target
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            let bytes =
                std::fs::read(target).with_context(|| format!("reading {}", target.display()))?;
            let a = Rc::new(
                quarb_text_pdf::parse(&bytes)
                    .with_context(|| format!("reading {} as PDF", target.display()))?,
            );
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        if is_djvu(target) {
            let a = Rc::new(
                quarb_text_djvu::parse_file(target)
                    .with_context(|| format!("reading {} as DjVu", target.display()))?,
            );
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        if let Some(kind) = binary_text_kind(target) {
            let bytes =
                std::fs::read(target).with_context(|| format!("reading {}", target.display()))?;
            let a = Rc::new(
                binary_text_level(kind, &bytes, target, ctx)
                    .with_context(|| format!("reading {}", target.display()))?,
            );
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        // BibTeX / BibLaTeX: atrep's importer parses it into
        // bibliogramma, and the entries land as bib blocks.
        if target
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("bib"))
        {
            let text = read_prose(target, ctx)?;
            let a = Rc::new(quarb_text_koine::parse_bibtex(&text).with_context(|| {
                format!(
                    "reading {} as BibTeX through bibliogramma",
                    target.display()
                )
            })?);
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        let text = read_prose(target, ctx)?;
        let text = match text.strip_prefix('\u{feff}') {
            Some(rest) => rest.to_owned(),
            None => text,
        };
        // a treebank on a pipe or an extensionless file, named by
        // ?format=conllu: the document reading of its sentences
        if ctx.format().as_deref() == Some("conllu") {
            let a = Rc::new(
                quarb_text::TextModel::parse_conllu_text(&text)
                    .map_err(|e| anyhow::anyhow!("reading {rest} as CoNLL-U: {e}"))?,
            );
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        // scripture in USFM under a name that does not say so,
        // named by ?format=usfm
        if matches!(ctx.format().as_deref(), Some("usfm" | "sfm")) {
            let a = Rc::new(apply_references(
                ctx.cited(|| quarb_text_koine::parse_xml_as(&text, "usfm"))
                    .map_err(|e| anyhow::anyhow!("reading {rest} as USFM: {e}"))?,
                ctx,
            )?);
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        let a = Rc::new(text_level(
            &text,
            Some(&named_for_text_level(target, ctx)),
            ctx,
        )?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    // A `code:` prefix forces the code-level reading, matching
    // the single-input flow; a directory, and an archive of one,
    // mounts the composed, grafted view with source leaves grafted
    // at the code level.
    if let Some(s) = p.to_str()
        && let Some(rest) = s.strip_prefix("code:")
        && !rest.is_empty()
    {
        let rest = &take_reader_encoding(rest, ctx)?;
        if cli.no_graft {
            return Err(run_refuses_mount(
                "--no-graft refuses the code: prefix: the prefix's whole meaning is the grafted \
                 code-level view"
                    .to_string(),
            ));
        }
        let target = &disk(rest);
        if target.is_dir() {
            let opts = FsOptions {
                hidden: cli.hidden,
                respect_ignore: !cli.no_ignore,
            };
            let a = Rc::new(
                ComposeAdapter::with_source_paths(
                    FsAdapter::with_include(target, opts, ctx.include().as_deref())?
                        .with_decoding(current_decoding(ctx)?),
                    |fs, n| Some(fs.path(n)),
                )
                .with_told_paths(|fs, n| Some(fs.written_path(n)))
                .with_source_graft(SourceGraft::Code)
                .with_decoding(current_decoding(ctx)?)
                .with_csv_options(ctx.csv())
                .with_data_graft(ctx.data_graft()),
            );
            let r = a.clone();
            return Ok(Mounted::of(
                a,
                Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
            ));
        }
        // An archive of source files: the composed view over its
        // members, the source ones grafted at the code level as a
        // directory's are (the user's ruling of 2026-12-21, L26 (a)).
        // A member arrives as its text. The archive was taken for one
        // source file, and refused in words about its encoding.
        if is_archive(target) && binary_text_kind(target).is_none() {
            let a = Rc::new(
                ComposeAdapter::new(
                    ArchiveAdapter::open_with_decoding(target, current_decoding(ctx)?)
                        .context("opening archive")?,
                )
                .with_source_bytes(quarb_compose::archive_member_bytes)
                .with_source_unread(quarb_compose::archive_member_unread)
                .with_source_graft(SourceGraft::Code)
                .with_decoding(current_decoding(ctx)?)
                .with_csv_options(ctx.csv())
                .with_data_graft(ctx.data_graft()),
            );
            let r = a.clone();
            return Ok(Mounted::of(
                a,
                Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
            ));
        }
        let a = Rc::new(
            quarb_code::CodeModel::open_with_decoding(target, &current_decoding(ctx)?)
                .with_context(|| format!("parsing {} through the code model", target.display()))?,
        );
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && s.starts_with("firestore://")
    {
        let a = Rc::new(FirestoreAdapter::connect(s).context("connecting to Firestore")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && s.starts_with("datastore://")
    {
        let a = Rc::new(DatastoreAdapter::connect(s).context("connecting to Datastore")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    #[cfg(feature = "heavy")]
    if let Some(s) = p.to_str()
        && s.starts_with("mssql://")
    {
        let mut a = MssqlAdapter::connect(s).context("connecting to SQL Server")?;
        a.hold_crosslinks(&ctx.crosslinks())
            .map_err(|e| anyhow::anyhow!("the database: {e}"))?;
        return Ok(mounted_stated(
            cli.no_graft,
            ctx.data_graft(),
            a,
            |a, n| a.locator(n),
            |held, json2| Some(ladder::stand_mssql(s, held, json2)),
        ));
    }
    #[cfg(feature = "heavy")]
    if let Some(s) = p.to_str()
        && s.starts_with("oracle://")
    {
        let mut a = OracleAdapter::connect(s).context("connecting to Oracle")?;
        a.hold_crosslinks(&ctx.crosslinks())
            .map_err(|e| anyhow::anyhow!("the database: {e}"))?;
        return Ok(mounted_stated(
            cli.no_graft,
            ctx.data_graft(),
            a,
            |a, n| a.locator(n),
            |held, json2| Some(ladder::stand_oracle(s, held, json2)),
        ));
    }
    if let Some(s) = p.to_str()
        && (s.starts_with("ldap://") || s.starts_with("ldaps://"))
    {
        let a = Rc::new(LdapAdapter::connect(s).context("connecting to LDAP")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && s.starts_with("github:")
    {
        let a = Rc::new(GithubAdapter::connect(s).context("connecting to GitHub")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && s.starts_with("gitlab:")
    {
        let a = Rc::new(GitlabAdapter::connect(s).context("connecting to GitLab")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && (s.starts_with("k8s:") || s.starts_with("kubernetes:"))
    {
        let a = Rc::new(KubernetesAdapter::connect(s).context("connecting to Kubernetes")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && (s.starts_with("gcl:") || s.starts_with("gcplogs:"))
    {
        let a = Rc::new(GclAdapter::open(s).context("reading Cloud Logging")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && (s.starts_with("cwl:") || s.starts_with("cloudwatch:"))
    {
        let a = Rc::new(CwlAdapter::open(s).context("reading CloudWatch Logs")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && (s.starts_with("ddl:") || s.starts_with("datadog:"))
    {
        let a = Rc::new(DdlAdapter::open(s).context("reading Datadog Logs")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && (s.starts_with("azl:") || s.starts_with("azlogs:"))
    {
        let a = Rc::new(AzlAdapter::open(s).context("reading Azure Monitor Logs")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && (s.starts_with("cfl:") || s.starts_with("cflogs:"))
    {
        let a = Rc::new(CflAdapter::open(s).context("reading Cloudflare logs")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    #[cfg(feature = "heavy")]
    if let Some(s) = p.to_str()
        && (s.starts_with("mongodb://") || s.starts_with("mongodb+srv://"))
    {
        let a = Rc::new(MongodbAdapter::connect(s).context("connecting to MongoDB")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    // (each graph store's TLS scheme opens as its plain one does:
    // the crates parsed `neo4j+s://`, `falkors://` and `arango+s://`
    // and the door knew none of the three, so each was read as a
    // file's name)
    if let Some(s) = p.to_str()
        && (s.starts_with("neo4j://") || s.starts_with("neo4j+s://"))
    {
        let a = Rc::new(Neo4jAdapter::connect(s).context("connecting to Neo4j")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && s.starts_with("dynamodb:")
    {
        let a = Rc::new(DynamodbAdapter::connect(s).context("connecting to DynamoDB")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && s.starts_with("neptune://")
    {
        let a = Rc::new(NeptuneAdapter::connect(s).context("connecting to Neptune")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && s.starts_with("redis://")
    {
        let a = Rc::new(RedisAdapter::connect(s).context("connecting to Redis")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && s.starts_with("rediss://")
    {
        let a = Rc::new(RedisAdapter::connect(s).context("connecting to Redis")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && (s.starts_with("falkor://") || s.starts_with("falkors://"))
    {
        let a = Rc::new(FalkorAdapter::connect(s).context("connecting to FalkorDB")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && s.starts_with("memgraph://")
    {
        let a = Rc::new(MemgraphAdapter::connect(s).context("connecting to Memgraph")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && (s.starts_with("arango://") || s.starts_with("arango+s://"))
    {
        let a = Rc::new(ArangoAdapter::connect(s).context("connecting to ArangoDB")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && s.starts_with("sparql:")
    {
        let a = Rc::new(SparqlAdapter::connect(s).context("connecting to the SPARQL endpoint")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && s.starts_with("age://")
    {
        let a = Rc::new(AgeAdapter::connect(s).context("connecting to AGE")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    #[cfg(feature = "kuzu")]
    if let Some(s) = p.to_str()
        && s.starts_with("kuzu:")
    {
        let a = Rc::new(KuzuAdapter::open(s).context("opening Kuzu database")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && s.starts_with("kafka:")
    {
        let a = Rc::new(KafkaAdapter::connect(s).context("connecting to Kafka")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(s) = p.to_str()
        && s.starts_with("cosmos://")
    {
        let a = Rc::new(CosmosAdapter::connect(s).context("connecting to Cosmos DB")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    #[cfg(feature = "heavy")]
    if let Some(s) = p.to_str()
        && s.starts_with("athena:")
    {
        let mut a = AthenaAdapter::connect(s).context("connecting to Athena")?;
        a.hold_crosslinks(&ctx.crosslinks())
            .map_err(|e| anyhow::anyhow!("the database: {e}"))?;
        return Ok(mounted_relational(
            cli.no_graft,
            ctx.data_graft(),
            a,
            |a, n| a.locator(n),
        ));
    }
    if let Some(s) = p.to_str()
        && let Some(repo) = s.strip_prefix("git:")
    {
        let repo = take_encoding_alone(repo, "git", ctx)?;
        // `--graft` opens the blobs by what their names declare, as it
        // opens the files of a directory (the user's ruling of
        // 2026-12-22, IM109: a blob "opens under `--graft`"). A blob
        // arrives as its text, and an archive stored in a tree as its
        // bytes. Without the option the mount grafts on demand only,
        // as before. (The option opened nothing here and said
        // nothing.)
        if cli.graft {
            let a = Rc::new(
                ComposeAdapter::new(
                    GitAdapter::open_with_decoding(&disk(&repo), current_decoding(ctx)?)
                        .context("opening git repository")?,
                )
                .with_source_bytes(|git, n| git.blob_octets(n))
                .with_source_unread(|git, n| git.blob_unread(n).map(quarb_compose::Unread::Why))
                .with_decoding(current_decoding(ctx)?)
                .with_csv_options(ctx.csv())
                .with_data_graft(ctx.data_graft()),
            );
            let r = a.clone();
            return Ok(Mounted::of(
                a,
                Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
            ));
        }
        let a = Rc::new(
            GitAdapter::open_with_decoding(&disk(&repo), current_decoding(ctx)?)
                .context("opening git repository")?,
        );
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    #[cfg(unix)]
    if let Some(s) = p.to_str()
        && let Some(vault) = s
            .strip_prefix("metatheca:")
            .or_else(|| s.strip_prefix("mt:"))
    {
        let a = Rc::new(
            MetathecaAdapter::open_with_decoding(
                std::path::Path::new(vault),
                current_decoding(ctx)?,
            )
            .context("opening metatheca vault")?,
        );
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    #[cfg(not(unix))]
    if let Some(s) = p.to_str()
        && (s.starts_with("metatheca:") || s.starts_with("mt:"))
    {
        anyhow::bail!(
            "metatheca vaults open on unix only (their storage layer locks files the unix way)"
        );
    }
    if let Some(s) = p.to_str()
        && s.starts_with("firebase://")
    {
        let adapter = match &cli.refs {
            Some(f) => {
                let text = std::fs::read_to_string(f)
                    .with_context(|| format!("reading refs file {}", f.display()))?;
                let refs = quarb_firebase::parse_refs(&text).context("parsing refs")?;
                FirebaseAdapter::connect_with_refs(s, refs)
            }
            None => FirebaseAdapter::connect(s),
        }
        .context("connecting to Firebase")?;
        let a = Rc::new(adapter);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    #[cfg(feature = "heavy")]
    if let Some(s) = p.to_str()
        && s.starts_with("bigquery://")
    {
        let mut a = BigqueryAdapter::connect(s).context("connecting to BigQuery")?;
        a.hold_crosslinks(&ctx.crosslinks())
            .map_err(|e| anyhow::anyhow!("the database: {e}"))?;
        return Ok(mounted_relational(
            cli.no_graft,
            ctx.data_graft(),
            a,
            |a, n| a.locator(n),
        ));
    }
    #[cfg(feature = "heavy")]
    if let Some(s) = p.to_str()
        && s.starts_with("mysql://")
    {
        let mut a = MysqlAdapter::connect(s).context("connecting to MySQL")?;
        a.hold_crosslinks(&ctx.crosslinks())
            .map_err(|e| anyhow::anyhow!("the database: {e}"))?;
        return Ok(mounted_stated(
            cli.no_graft,
            ctx.data_graft(),
            a,
            |a, n| a.locator(n),
            |held, json2| Some(ladder::stand_mysql(s, held, json2)),
        ));
    }
    if let Some(s) = p.to_str()
        && is_pg_config(s)
    {
        let mut a = PostgresAdapter::connect(s).context("connecting to PostgreSQL")?;
        a.hold_crosslinks(&ctx.crosslinks())
            .map_err(|e| anyhow::anyhow!("the database: {e}"))?;
        return Ok(mounted_stated(
            cli.no_graft,
            ctx.data_graft(),
            a,
            |a, n| a.locator(n),
            |held, json2| Some(ladder::stand_postgres(s, held, json2)),
        ));
    }
    if let Some(t) = p.to_str()
        && let Some(mb) = t.strip_prefix("mail:")
    {
        let mb = take_encoding_alone(mb, "mail", ctx)?;
        let a = Rc::new(
            MaildirAdapter::open_with_decoding(&disk(&mb), mail_decoding(ctx)?)
                .context("opening mailbox")?,
        );
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(t) = p.to_str()
        && t.starts_with("gsheet://")
    {
        let a = Rc::new(GsheetAdapter::connect(t).context("connecting to Google Sheets")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(t) = p.to_str()
        && (t.starts_with("gs://") || t.starts_with("s3://") || t.starts_with("az://"))
    {
        if cli.no_graft {
            let a = Rc::new(ObjstoreAdapter::connect(t).context("connecting to bucket")?);
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        let a = Rc::new(
            ComposeAdapter::new(ObjstoreAdapter::connect(t).context("connecting to bucket")?)
                .with_decoding(current_decoding(ctx)?)
                .with_csv_options(ctx.csv())
                .with_data_graft(ctx.data_graft())
                .with_string_reader(string_reader(ctx)),
        );
        let r = a.clone();
        return Ok(Mounted::of(
            a,
            Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
        ));
    }
    if let Some(t) = p.to_str()
        && (t.starts_with("imap://") || t.starts_with("imaps://"))
    {
        let a = Rc::new(
            ImapAdapter::connect_with_decoding(t, mail_decoding(ctx)?)
                .context("connecting to IMAP")?,
        );
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    // Source code: files with a tree-sitter grammar parse into
    // their syntax tree, matching the single-input flow.
    if p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| quarb_tree_sitter::supported(&e.to_ascii_lowercase()))
    {
        let a = Rc::new(
            TreeSitterAdapter::open(p)
                .with_context(|| format!("parsing source file {}", p.display()))?,
        );
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    // Spreadsheets before the archive check — .xlsx/.ods ARE zips (PK
    // magic), but the sheets are the point, not the raw XML entries.
    // The macro-enabled, binary and add-in workbooks (.xlsm, .xlsb,
    // .xlam) are workbooks too: they once fell to the archive check.
    if let Some(ext) = p.extension().and_then(|e| e.to_str())
        && workbook_extension(&ext.to_ascii_lowercase())
    {
        // (the file is named: under a model's mount the chain said
        // "opening workbook" and the library's "I/O error", neither
        // the file nor the mount, where a JSON or a CSV file that is
        // not there is named. Lang's use case of 2026-12-22.)
        // Where the mount names one sheet as its root and a header's
        // row, the row is that sheet's alone (spec: Mounts, "where
        // the mount names one sheet as its root (`?root=`) it is that
        // sheet's alone"): the reader builds that sheet and looks at
        // no other. `titled.xlsx?root=scrolls&headerrow=5` was
        // refused for the sheet `loans`, which has four rows. A root
        // that names no sheet leaves the workbook with none, and is
        // refused where the root is resolved, as before. Without a
        // root the option holds for every sheet.
        // And the mount holds that sheet alone whether or not it names
        // a row: what the reader tells of a sheet at the mount, a
        // column it renamed, a sheet it could not read, is told of the
        // sheet that is mounted (`titled.xlsx?root=loans` warned of
        // the columns of `scrolls`; lang's use case of 2026-12-23).
        let header_row = ctx.header_row();
        let opened = match ctx.root_step() {
            Some(sheet) => XlsxAdapter::open_sheet_at(p, header_row, &sheet),
            None => XlsxAdapter::open_at(p, header_row),
        };
        let a = Rc::new(opened.with_context(|| format!("opening workbook {}", p.display()))?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    // DuckDB databases, by extension.
    #[cfg(feature = "heavy")]
    if p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("duckdb") || e.eq_ignore_ascii_case("ddb"))
    {
        let schema = ctx.schema();
        let mut a =
            DuckdbAdapter::open_in(p, schema.as_deref()).context("opening DuckDB database")?;
        a.hold_crosslinks(&ctx.crosslinks())
            .map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))?;
        return Ok(mounted_stated(
            cli.no_graft,
            ctx.data_graft(),
            a,
            |a, n| a.locator(n),
            |held, json2| Some(ladder::stand_duckdb(p, schema, held, json2)),
        ));
    }
    if is_djvu(p) {
        anyhow::bail!(
            "{}: a DjVu reads through the text model — text:{}",
            p.display(),
            p.display()
        );
    }
    // The other formats that the text model alone reads are refused
    // the same way. Their plain mount went on to the readers of
    // text: a `.doc` or an `.hwp` answered "not valid UTF-8 at byte
    // 0 … say its encoding with ?encoding=LABEL" and an `.rtf`
    // "parsing JSON", and neither names a way through. A
    // `?format=` says what the bytes are and is taken at its word.
    if ctx.format().is_none()
        && p.is_file()
        && let Some((what, model, reading)) = text_only_kind(p)
    {
        anyhow::bail!(
            "{}: {what} reads through {model} — {reading}:{}",
            p.display(),
            p.display()
        );
    }
    if p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
    {
        let bytes = std::fs::read(p).with_context(|| format!("reading {}", p.display()))?;
        let a = Rc::new(
            quarb_pdf::PdfAdapter::load(&bytes)
                .with_context(|| format!("reading {} as PDF", p.display()))?,
        );
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if is_archive(p) {
        if cli.no_graft {
            let a = Rc::new(
                ArchiveAdapter::open_with_decoding(p, current_decoding(ctx)?)
                    .context("opening archive")?,
            );
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        let a = Rc::new(
            ComposeAdapter::new(
                ArchiveAdapter::open_with_decoding(p, current_decoding(ctx)?)
                    .context("opening archive")?,
            )
            .with_source_bytes(quarb_compose::archive_member_bytes)
            .with_source_unread(quarb_compose::archive_member_unread)
            .with_decoding(current_decoding(ctx)?)
            .with_csv_options(ctx.csv())
            .with_data_graft(ctx.data_graft())
            // (`?format=NOTATION` declares every member, as it
            // declares every file of a directory)
            .with_default_notation(ctx.format())
            .with_string_reader(string_reader(ctx)),
        );
        let r = a.clone();
        return Ok(Mounted::of(
            a,
            Box::new(move |n| r.locator(n, |o| r.outer().locator(o))),
        ));
    }
    // CBOR is binary: dispatch on the extension before the text
    // read, matching the single-input flow.
    if p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cbor"))
    {
        let bytes = std::fs::read(p).with_context(|| format!("reading {}", p.display()))?;
        let a = Rc::new(quarb_cbor::CborAdapter::parse(&bytes).context("parsing CBOR")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.pointer(n))));
    }
    if is_sqlite(p) {
        let refs = relational_refs(&cli.refs)?;
        let mut a = SqliteAdapter::open_with_refs(p, &refs).context("opening SQLite database")?;
        a.hold_crosslinks(&ctx.crosslinks())
            .map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))?;
        return Ok(mounted_stated(
            cli.no_graft,
            ctx.data_graft(),
            a,
            |a, n| a.locator(n),
            |held, json2| Some(ladder::stand_sqlite(p, &cli.refs, held, json2)),
        ));
    }
    // A CSV streamed (ruling 2026-11-05): the file not held, the
    // rows read by offset as the query reaches them. A declared
    // encoding is decoded whole, as before: the stream reads UTF-8.
    if cli.stream_rows
        && p.is_file()
        && ctx.encoding().is_none()
        && ctx.format().is_none()
        && !has_wide_bom(p)
        && let Some(delim) = csv_delimiter(Some(p))
    {
        let a = Rc::new(quarb_csv::CsvStream::open(p, delim, ctx.csv()).context("parsing CSV")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    // A large JSON document with one array streamed (hash (d) of the
    // columnar round, 2026-11-06; from a size since 2026-11-12,
    // `STREAM_DOCUMENTS_FROM`, or under `--stream`): the array at the
    // root or under a root key, its elements parsed into their own
    // arbors when a step reaches them, the rest of the document
    // parsed whole; a document with no such array, or a smaller
    // one, reads whole.
    if p.is_file()
        && document_streams(p, cli.stream_documents)
        && ctx.encoding().is_none()
        && ctx.format().is_none()
        && p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        && !has_wide_bom(p)
        && let Some(a) =
            quarb_json::JsonArray::open(p, quarb_json::Reading::Node).context("parsing JSON")?
    {
        let a = Rc::new(a);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.pointer(n))));
    }
    // An XML document with one repeated child streamed (hash (d) of
    // the columnar round, 2026-11-06): the document element's children
    // parsed into their own arbors when a step reaches them, the
    // element itself and the prologue parsed whole; a vocabulary the
    // koine route knows (TEI, DocBook, …) reads at the text level as
    // before, and a document of another shape reads whole.
    if p.is_file()
        && document_streams(p, cli.stream_documents)
        && ctx.encoding().is_none()
        && ctx.format().is_none()
        && p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
        && xml_head_is_plain(p)
        && let Some(a) = quarb_xml::XmlStream::open(p).context("parsing XML")?
    {
        let a = Rc::new(a);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    // A large JSONL file streamed the same way (ruling 2026-11-05;
    // from the same size since 2026-11-12): a line parsed into its
    // own arbor when a node of it is reached.
    if p.is_file()
        && document_streams(p, cli.stream_documents)
        && ctx.encoding().is_none()
        && ctx.format().is_none()
        && p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("jsonl") || e.eq_ignore_ascii_case("ndjson"))
        && !has_wide_bom(p)
    {
        let a = Rc::new(
            quarb_json::JsonLines::open(p, quarb_json::Reading::Node).context("parsing JSONL")?,
        );
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.pointer(n))));
    }
    let text = read_prose(p, ctx)?;
    // Strip a leading UTF-8 BOM, as the single-input flow does: it
    // breaks JSON parsing and slips past the XML/HTML sniffers.
    let text = match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_owned(),
        None => text,
    };
    let path = Some(p);
    // `?format=NOTATION` on a file declares its notation where its
    // name does not, or says otherwise (`notes.txt?format=csv`,
    // `dump?format=text`): the notation's reader takes the text. The
    // option was accepted on a file and not acted on; the file read
    // by its name all the same.
    if let Some(notation) = ctx.format() {
        return open_text_as(&notation, &text, ctx);
    }
    if is_quarb(path) {
        let a = Rc::new(quarb::reflect::QueryArbor::parse(&text).context("parsing Quarb query")?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(ext) = path.and_then(|p| p.extension()).and_then(|e| e.to_str())
        && matches!(ext.to_ascii_lowercase().as_str(), "daiv" | "kaiv" | "raiv")
    {
        let dir = path.and_then(|p| p.parent());
        let a = Rc::new(parse_kaiv_ext(&ext.to_ascii_lowercase(), &text, dir)?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    // YAML/TOML/Markdown are extension-only, matching the single-input
    // flow (YAML/TOML share the JSON pointer model; Markdown locates).
    if let Some(ext) = path.and_then(|p| p.extension()).and_then(|e| e.to_str()) {
        let ext = ext.to_ascii_lowercase();
        let ext = ext.as_str();
        if matches!(ext, "yaml" | "yml") {
            let a = Rc::new(quarb_yaml::parse(&text).context("parsing YAML")?);
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.pointer(n))));
        }
        if ext == "toml" {
            let a = Rc::new(quarb_toml::parse(&text).context("parsing TOML")?);
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.pointer(n))));
        }
        if matches!(ext, "md" | "markdown") {
            let a = Rc::new(quarb_markdown::parse(&text));
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        // Plain text mounts at the text level, matching the
        // single-input flow.
        if ext == "txt" {
            let a = Rc::new(quarb_text::TextModel::parse_plain(&text));
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        if matches!(ext, "conllu" | "conllup") {
            let a = Rc::new(
                quarb_text::TextModel::parse_conllu_text(&text)
                    .map_err(|e| anyhow::anyhow!("reading CoNLL-U: {e}"))?,
            );
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
        if matches!(ext, "jsonl" | "ndjson") {
            let a = Rc::new(JsonAdapter::parse_lines(&text).context("parsing JSONL")?);
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.pointer(n))));
        }
        if matches!(ext, "atd" | "atk" | "usfm" | "sfm") {
            // USFM with no reading named: this door has the native
            // atrep parser alone, which told a `.usfm` file of a
            // missing dialektos declaration in `<memory>.atd`. The
            // refusal stands (what a plain USFM mount opens as is
            // not ruled); it names the file and the mounts that
            // read it.
            if matches!(ext, "usfm" | "sfm") && !is_atrep(&text) {
                anyhow::bail!(usfm_wants_a_reading(&p.display().to_string()));
            }
            let a = Rc::new(atrep_text_of(&text, p)?);
            let r = a.clone();
            return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
        }
    }
    if is_atrep(&text) {
        let a = Rc::new(atrep_text_of(&text, p)?);
        let r = a.clone();
        return Ok(Mounted::of(a, Box::new(move |n| r.locator(n))));
    }
    if let Some(delim) = csv_delimiter(path) {
        let a =
            Rc::new(CsvAdapter::parse_declared(&text, delim, ctx.csv()).context("parsing CSV")?);
        let r = a.clone();
        Ok(Mounted::of(a, Box::new(move |n| r.locator(n))))
    } else if is_xml(path, &text) {
        let a = Rc::new(XmlAdapter::parse(&text).context("parsing XML")?);
        let r = a.clone();
        Ok(Mounted::of(a, Box::new(move |n| r.locator(n))))
    } else if is_html(path, &text) {
        let a = Rc::new(HtmlAdapter::parse(&text));
        let r = a.clone();
        Ok(Mounted::of(a, Box::new(move |n| r.locator(n))))
    } else {
        // Whole-document JSON first, per-line (JSONL) second —
        // matching the single-input flow.
        let a = match JsonAdapter::parse(&text) {
            Ok(a) => Rc::new(a),
            Err(e) => match JsonAdapter::parse_lines(&text) {
                Ok(a) => Rc::new(a),
                Err(_) => return Err(e).context("parsing JSON"),
            },
        };
        let r = a.clone();
        Ok(Mounted::of(a, Box::new(move |n| r.pointer(n))))
    }
}

/// A file's text under the notation its mount declares
/// (`?format=NOTATION`): the reader the notation's own extension
/// would have chosen.
fn open_text_as(written: &str, text: &str, ctx: &SourceCtx) -> anyhow::Result<Mounted> {
    let notation = quarb_compose::canonical_notation(written);
    match notation.as_str() {
        "json" => {
            let a = Rc::new(JsonAdapter::parse(text).context("parsing JSON")?);
            let r = a.clone();
            Ok(Mounted::of(a, Box::new(move |n| r.pointer(n))))
        }
        "jsonl" => {
            let a = Rc::new(JsonAdapter::parse_lines(text).context("parsing JSONL")?);
            let r = a.clone();
            Ok(Mounted::of(a, Box::new(move |n| r.pointer(n))))
        }
        "yaml" => {
            let a = Rc::new(quarb_yaml::parse(text).context("parsing YAML")?);
            let r = a.clone();
            Ok(Mounted::of(a, Box::new(move |n| r.pointer(n))))
        }
        "toml" => {
            let a = Rc::new(quarb_toml::parse(text).context("parsing TOML")?);
            let r = a.clone();
            Ok(Mounted::of(a, Box::new(move |n| r.pointer(n))))
        }
        "xml" => {
            let a = Rc::new(XmlAdapter::parse(text).context("parsing XML")?);
            let r = a.clone();
            Ok(Mounted::of(a, Box::new(move |n| r.locator(n))))
        }
        "html" => {
            let a = Rc::new(HtmlAdapter::parse(text));
            let r = a.clone();
            Ok(Mounted::of(a, Box::new(move |n| r.locator(n))))
        }
        "markdown" => {
            let a = Rc::new(quarb_markdown::parse(text));
            let r = a.clone();
            Ok(Mounted::of(a, Box::new(move |n| r.locator(n))))
        }
        "text" => {
            let a = Rc::new(quarb_text::TextModel::parse_plain(text));
            let r = a.clone();
            Ok(Mounted::of(a, Box::new(move |n| r.locator(n))))
        }
        "csv" | "tsv" => {
            let delim = if notation == "tsv" { b'\t' } else { b',' };
            let a =
                Rc::new(CsvAdapter::parse_declared(text, delim, ctx.csv()).context("parsing CSV")?);
            let r = a.clone();
            Ok(Mounted::of(a, Box::new(move |n| r.locator(n))))
        }
        "fb2" => {
            let a = Rc::new(
                quarb_text_koine::parse_xml_as(text, "fb2").context("reading FictionBook")?,
            );
            let r = a.clone();
            Ok(Mounted::of(a, Box::new(move |n| r.locator(n))))
        }
        // a source language: its reader goes by the file's name
        // (the word as it was written: a long name was told back as
        // its extension)
        _ => bail_mount!(
            "format={written} names a source language, which a file is read as by its \
             extension; format= on a file takes one of {}",
            quarb_compose::NOTATIONS.join(", ")
        ),
    }
}

/// Whether the file opens with a UTF-16 byte-order mark. The whole
/// reader decodes such a file; a stream reads UTF-8 alone and would
/// refuse what the whole reading answers, so the file takes the
/// whole door.
fn has_wide_bom(p: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 2];
    std::fs::File::open(p)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && matches!(head, [0xFF, 0xFE] | [0xFE, 0xFF])
}

#[cfg(test)]
mod stream_threshold_tests {
    use super::{STREAM_DOCUMENTS_FROM, streams_document};

    /// A document of elements streams from a size, always under
    /// `--stream`, never under `--no-stream` or in a session.
    #[test]
    fn a_document_streams_from_a_size() {
        let default = Some(STREAM_DOCUMENTS_FROM);
        assert_eq!(STREAM_DOCUMENTS_FROM, 128 * 1024 * 1024);
        // the file of the article (48 MB) and anything smaller: whole
        for size in [0, 300 * 1024, 48 << 20, STREAM_DOCUMENTS_FROM - 1] {
            assert!(!streams_document(size, default), "{size}");
        }
        for size in [STREAM_DOCUMENTS_FROM, 5 << 30] {
            assert!(streams_document(size, default), "{size}");
        }
        // `--stream`: whatever the size
        for size in [0, 10, 48 << 20, 5 << 30] {
            assert!(streams_document(size, Some(0)), "{size}");
        }
        // `--no-stream`, a session: never
        for size in [0, 48 << 20, 5 << 30] {
            assert!(!streams_document(size, None), "{size}");
        }
    }
}

#[cfg(test)]
mod private_dir_tests {
    use super::private_dir;

    /// The directory a lone compressed file unpacks into is made by
    /// the call, differs from call to call, does not carry the
    /// process id, and is the user's alone.
    #[test]
    fn it_is_new_unforetold_and_the_users_alone() {
        let a = private_dir().unwrap();
        let b = private_dir().unwrap();
        assert_ne!(a, b);
        for dir in [&a, &b] {
            assert!(dir.is_dir());
            let name = dir.file_name().unwrap().to_string_lossy().to_string();
            let salt = name.strip_prefix("quarb-unpacked-").expect("the prefix");
            assert_eq!(salt.len(), 16, "{name}");
            assert!(salt.chars().all(|c| c.is_ascii_hexdigit()), "{name}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(dir).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o700, "{name}");
            }
            std::fs::remove_dir(dir).unwrap();
        }
    }
}

#[cfg(test)]
mod read_by_extension_tests {
    use super::read_by_extension;
    use std::path::Path;

    /// The extensions that say a format this build reads, in any
    /// case: a text format's, a workbook's, a document's, a source
    /// file's, an archive's. A database's own, one that no reader
    /// keys on, and a name with none answer false; a dot that opens
    /// the name begins no extension.
    #[test]
    fn a_name_says_a_format_by_its_extension() {
        for name in [
            "out.json",
            "out.csv",
            "out.txt",
            "out.yaml",
            "out.yml",
            "out.xml",
            "out.md",
            "out.jsonl",
            "out.xlsx",
            "OUT.XLSX",
            "out.ods",
            "out.duckdb",
            "out.docx",
            "out.rtf",
            "out.pdf",
            "out.djvu",
            "out.cbor",
            "out.usfm",
            "out.kaiv",
            "out.py",
            "out.rs",
            "out.zip",
            "out.7z",
            "out.gz",
            "dir/out.epub",
        ] {
            assert!(read_by_extension(Path::new(name)), "{name}");
        }
        for name in [
            "out",
            "out.db",
            "out.sqlite",
            "out.sqlite3",
            "o.xyz",
            "out.prov",
            ".json",
        ] {
            assert!(!read_by_extension(Path::new(name)), "{name}");
        }
    }
}
