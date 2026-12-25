//! `qua` — a structure-aware query tool.
//!
//! Runs a Quarb query against a filesystem directory, a JSON, XML,
//! HTML, or CSV document, or a SQLite database, printing each
//! result one per line. The
//! input format is chosen from the argument: a directory is queried
//! with the filesystem adapter; a `.csv`/`.tsv` file as a table; a
//! file (or piped stdin) is parsed as XML if its name ends in
//! `.xml`/`.svg`/`.xhtml` or its content starts with `<?xml`, as
//! HTML if its name ends in `.html`/`.htm` or its content starts
//! with `<`, otherwise as JSON.

use anyhow::Context;
use clap::Parser;
use quarb::{ArborAdapter, NodeId, QueryResult, Value};
#[cfg(feature = "adapters")]
use quarb_atrep::AtrepAdapter;
#[cfg(feature = "adapters")]
use quarb_compose::ComposeAdapter;
#[cfg(feature = "adapters")]
use quarb_csv::CsvAdapter;
#[cfg(feature = "adapters")]
use quarb_html::HtmlAdapter;
#[cfg(feature = "adapters")]
use quarb_json::JsonAdapter;
#[cfg(feature = "adapters")]
use quarb_mount::{Latent, Mount, MountAdapter};
#[cfg(feature = "adapters")]
use quarb_open::ladder::{
    AthenaSource, BigquerySource, Climbed, DuckdbSource, MssqlSource, MysqlSource, OracleSource,
    PostgresSource, SqlSource, SqliteSource,
};
#[cfg(feature = "adapters")]
use quarb_open::*;
#[cfg(feature = "adapters")]
pub use quarb_open::{
    Mounted, OPENER_WORDS, OpenOpts, SourceCtx, default_mount_name, file_not_opened, load_bonds,
    open_target, read_mount_string, split_database_url, target_options, target_under_options,
};
#[cfg(feature = "adapters")]
use quarb_xml::XmlAdapter;
#[cfg(feature = "adapters")]
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
#[cfg(feature = "adapters")]
use std::rc::Rc;

mod invocation;
pub use invocation::Invocation;

/// Query a filesystem tree, a JSON, XML, HTML, or CSV document.
#[derive(Parser, Default)]
#[command(
    version,
    about,
    after_help = "The manual: `man` as the first argument lists the commands, `man NAME` prints a \
                  command's page, `man '<=>'` a glyph's (a pipe, a sigil, an operator), by its \
                  marks or by its name (`man star unit`), `man syntax [KIND]` lists the glyphs; \
                  `--ru` for Russian. The build: `version` as the only argument says what this \
                  program is and has."
)]
struct Cli {
    /// Quarb query, e.g. '//*.rs', '/users/*/name::', or '//a::href'.
    query: String,

    /// Directories (filesystem) and/or `.json`/`.xml`/`.html`/`.csv`
    /// files. One argument queries it directly; several are mounted
    /// as named children of one root (file stem = mount name), so a
    /// single query — including a `<=>` join — spans them all.
    /// `NAME=TARGET` picks the mount name explicitly (`ga=events.json`
    /// mounts as `/ga`) — the way to a clean name when the target is
    /// a URL with a query string. If omitted, reads one document
    /// from stdin.
    paths: Vec<PathBuf>,

    /// The mounts a `--model` file states, by the input each was
    /// injected as: the name as the statement gives it. A mount
    /// name is an identifier, which admits a dot (`mount
    /// library.json: …`); the command line's `NAME=TARGET` reading
    /// is narrower, so that `a=b.json` can be a file, and must not
    /// read a statement's name back.
    #[arg(skip)]
    #[cfg_attr(not(feature = "adapters"), allow(dead_code))]
    stated: std::collections::HashMap<PathBuf, (String, PathBuf)>,

    /// The query as the command line gave it, before a translator, a
    /// definitions file or a model put anything in its place or in
    /// front of it: the argument a resident session's note leaves
    /// out.
    #[arg(skip)]
    written_query: String,

    /// The calculator's: one thread per line of the input, the line
    /// as its topic (`seq 5 | qc -l '$_ * 2'`); sugar for
    /// `$_ | lines |` at the head. Its `-l` is the calculator's
    /// alone, given where the calculator's command line is built:
    /// on this tool's the letter is `--locale`.
    #[arg(long = "lines", hide = true)]
    lines: bool,

    /// Mount the subtree at PATH as the tree (`?root=PATH` on the
    /// one source): paths print relative to it, `//` sweeps it, and
    /// what lies above or beside it is not mounted at all.
    #[arg(long, value_name = "PATH")]
    root: Option<String>,

    /// Include hidden entries (filesystem only).
    #[arg(long)]
    hidden: bool,

    /// Do not respect `.gitignore` / `.ignore` (filesystem only).
    #[arg(long = "no-ignore")]
    no_ignore: bool,

    /// Interpret the query as XPath 1.0 and translate it to Quarb
    /// before running (semantic notes go to stderr).
    #[arg(long)]
    xpath: bool,

    /// Interpret the query as a jq filter and translate it to Quarb
    /// before running (semantic notes go to stderr).
    #[arg(long, conflicts_with = "xpath")]
    jq: bool,

    /// Interpret the query as a SQL SELECT statement and translate
    /// it to Quarb before running (semantic notes go to stderr).
    #[arg(long, conflicts_with_all = ["xpath", "jq"])]
    sql: bool,

    /// With --jq, --xpath or --sql: translate a construct that has
    /// no exact Quarb counterpart to the nearest one, and warn of
    /// each place the result can differ from the source language's
    /// (LENIENT_TRANSLATION). Without it such a construct is
    /// refused, and the refusal names this flag. The lenient forms
    /// today: in jq, sort_by, min_by, max_by, unique_by, and
    /// group_by(KEY) | map(length); in XPath, a relative path (read
    /// from the document root) and node() (the elements). A query
    /// that needs no leniency translates as it does without the
    /// flag.
    #[arg(long)]
    lenient: bool,

    /// Emit results as canonical kaiv: one typed leaf per value
    /// under /@results/N, with provenance recording the source
    /// document and each value's origin node.
    #[arg(long)]
    kaiv: bool,

    /// The provenance layer of the run beside its result: where each
    /// value of the result was read. Under each value a line a
    /// field with the locators it was read from; with --json, one
    /// document of four members, `results` (the result as --json
    /// prints it), `provenance` (the lists of entries in the
    /// result's shape), `mounts` (what each source's name stands
    /// for) and `diagnostics`. The result itself is the same with
    /// the switch and without it.
    ///
    /// With a file, `--prov=FILE`, the result is printed as without
    /// the switch, in whatever output form is asked, and the
    /// provenance layer is written to FILE in the result's own
    /// format and shape, each value replaced by its provenance: the
    /// list of its entries where the format holds structure, its
    /// line where a cell is a text (`--csv`, `--pretty`). A query
    /// that reads a datum in the result reads its provenance in
    /// FILE. FILE may be a descriptor's path:
    /// `--prov=/dev/fd/3 … 3> prov.csv`.
    ///
    /// Beside `--save` the provenance layer is saved beside the
    /// result, in the form the result is saved in, under the saved
    /// file's name with `.prov` before its extension:
    /// `--save out.json --prov` writes `out.prov.json` beside
    /// `out.json`. `--prov=FILE` names the provenance layer's file
    /// there.
    #[arg(
        long,
        value_name = "FILE",
        num_args = 0..=1,
        require_equals = true,
        conflicts_with = "kaiv"
    )]
    prov: Option<Option<PathBuf>>,

    // (The user's rulings of 2026-12-07, AS131 and AS134. A doc
    // comment here is the switch's help, which says what the switch
    // does: a ruling's date and number stand in a comment like this
    // one. The review of 2026-12-17, frontends T1.)
    /// Where the table of mounts and the run's settings are written
    /// for a provenance layer written apart: a small JSON file of
    /// what it stands on, `mounts` (what each source's name stands
    /// for), `query`,
    /// `engine`, `instant`, `origins`, `reproducible`, `model`
    /// and `seed` where one is set, and the digests: `file-digests`
    /// (the SHA-256 of the bytes of each source that is a file),
    /// `model-digest`, `tree-digests` under `--tree-digest`,
    /// and the digests of the files the run wrote:
    /// `provenance-digest`, and `result-digest` where the result was
    /// saved to a file.
    /// Beside `--prov=FILE` it is
    /// written as FILE.meta.json without being asked; this switch
    /// names it elsewhere, and is the only way to have it where the
    /// provenance layer goes to a descriptor (`--prov=/dev/fd/3`).
    #[arg(long, value_name = "FILE")]
    prov_meta: Option<PathBuf>,

    // (The user's ruling of 2026-12-07, AS130.)
    /// The provenance layer written to a descriptor that the caller
    /// opened, in the result's own format and shape: the third
    /// channel of a run, beside its result and its diagnostics.
    /// `qua --csv --prov-fd=3 QUERY … > data.csv 3> prov.csv`. It is
    /// `--prov=FILE` with a descriptor for the file: the result is
    /// printed as without the switch. A descriptor has no name for a
    /// second file to stand beside, so the table of mounts is written
    /// where `--prov-meta=FILE` names a file for it.
    #[arg(
        long,
        value_name = "N",
        conflicts_with_all = ["prov", "kaiv", "save", "resident"]
    )]
    prov_fd: Option<u32>,

    // (The user's rulings of 2026-12-23: "Yes, the full digest gets
    // --source-digest.", and then, of the name: "I would propose a
    // fourth option: --tree-digest - the subtree of root is the whole
    // tree.", "yes, tree digest is ruled". Through the working pins
    // of 0.80 the switch was --subtree-digest, his word of
    // 2026-12-22, which now asks for an entry's own.)
    /// Beside a provenance layer written apart or saved: the tree
    /// digest of each source, the subtree digest of its root, written
    /// with the table of mounts as `tree-digests`, a digest under
    /// each source's name. It is taken over every node of the
    /// source, so it is written where this switch asks for it. The file digest of each
    /// source that is a file is written there without being asked,
    /// as `file-digests`, and the model's as `model-digest`. The
    /// switch goes where that file is written: beside `--prov=FILE`,
    /// beside `--save FILE` with a provenance layer, and beside
    /// `--prov-fd=N` with `--prov-meta=FILE`.
    #[arg(long, conflicts_with = "kaiv")]
    tree_digest: bool,

    // (The user's ruling of 2026-12-23: "--prov writes no digest; we
    // should have separate --ancestor-digest, --node-digest, and
    // --subtree-digest", and "ancestry-digest everywhere". And: "So
    // whether it's digest-only or not, it goes in the same layer".)
    /// Each entry of the provenance layer bears the node digest of
    /// the node it names, after `*`: the digest of the node's own
    /// record. Alone, with no `--prov`, the run has a provenance
    /// layer of digests: each entry is its instant and the digests
    /// asked for, shown where the provenance layer is shown, under
    /// each result, in the `--json` document, or beside a saved
    /// result, and written to the descriptor that `--prov-fd=N`
    /// names. With `--kaiv` each line of the export bears it.
    #[arg(long)]
    node_digest: bool,

    /// As `--node-digest`, for the ancestry digest, after `**`: the
    /// digest of the records of the node and of every node above
    /// it.
    #[arg(long)]
    ancestry_digest: bool,

    /// As `--node-digest`, for the subtree digest, after `***`: the
    /// digest of the node and every node below it, so it is taken
    /// over each of them. (The digest of each source's whole is
    /// `--tree-digest`.)
    #[arg(long)]
    subtree_digest: bool,

    /// The notation of the document on standard input, which is
    /// read as JSON by default and never sniffed: one of json jsonl
    /// yaml toml xml html markdown text csv tsv fb2 conllu kaiv quarb,
    /// an atrep extension (atd atk usfm), or a source language's word
    /// (rs or rust, py or python, js or javascript, c, …). The flags
    /// --yaml --toml --xml --html
    /// --markdown --text --fb2 name the common ones directly.
    #[arg(long = "format", value_name = "NOTATION")]
    stdin_format: Option<String>,
    #[arg(long = "yaml", conflicts_with = "stdin_format")]
    in_yaml: bool,
    #[arg(long = "toml", conflicts_with = "stdin_format")]
    in_toml: bool,
    #[arg(long = "xml", conflicts_with = "stdin_format")]
    in_xml: bool,
    #[arg(long = "html", conflicts_with = "stdin_format")]
    in_html: bool,
    #[arg(long = "markdown", conflicts_with = "stdin_format")]
    in_markdown: bool,
    #[arg(long = "text", conflicts_with = "stdin_format")]
    in_text: bool,
    #[arg(long = "fb2", conflicts_with = "stdin_format")]
    in_fb2: bool,

    /// With --kaiv: how many origins a value's provenance lists by
    /// name before the rest collapse into the elision marker
    /// (`;+N`). A sum over a thousand rows names 8 and says +992.
    #[arg(long, value_name = "N", default_value_t = 8, requires = "kaiv")]
    kaiv_origins: usize,

    /// Reproducible provenance: answer and export only the instants
    /// the data itself recorded, holding back a source's
    /// modification time and the moment of reading, so the same
    /// source gives the same output run after run.
    #[arg(long)]
    reproducible: bool,

    /// How many origins a value keeps by name: a number, or `all`.
    /// Eight where the switch is not given. Past the bound a value
    /// keeps, for each source it was read from, the count of its
    /// data points there, and its provenance names the source and
    /// the count, with the path its data points share
    /// (`?big:/row×10000`).
    #[arg(long, value_name = "N|all", value_parser = parse_origins)]
    origins: Option<usize>,

    /// Print the results as one JSON document — an array of the
    /// values, records as objects. (The default prints the Quarb
    /// form: `%(k = v; …)` for a record, `@(a; b)` for a list.)
    #[arg(long, conflicts_with_all = ["jsonl", "kaiv"])]
    json: bool,

    /// Print the results as JSON Lines: one JSON document per line.
    #[arg(long, conflicts_with_all = ["json", "kaiv"])]
    jsonl: bool,

    /// Print the results as an aligned text table: each record a
    /// row, its fields the columns (the union of the records'
    /// fields, in first-seen order), scalars a `value` column;
    /// widths count grapheme clusters, so stressed words align.
    #[arg(long = "pretty", conflicts_with_all = ["json", "jsonl", "kaiv", "csv"])]
    table: bool,

    /// Retired: the aligned text table is `--pretty` (an alias
    /// through 0.37; refused with the pointer since).
    #[arg(long = "table", hide = true)]
    retired_table: bool,

    /// Print the results as CSV (RFC 4180), a header row first; the
    /// same columns as --pretty.
    #[arg(long, conflicts_with_all = ["json", "jsonl", "kaiv", "table"])]
    csv: bool,

    /// Load fragment definitions (`def &name(params): body;`) from a
    /// file before parsing the query; inline defs extend them.
    #[arg(long, value_name = "FILE")]
    defs: Option<PathBuf>,

    /// Expand the query's fragments and print the resulting
    /// canonical query text instead of running it (macroexpand).
    #[arg(long)]
    expand: bool,

    /// Expand each directly-invoked macro ONE step and print its
    /// generated text before re-expansion, one line per invocation
    /// (macroexpand-1); run the printed text again to take the
    /// next step, --expand for the fixed point.
    #[arg(long = "expand-1", conflicts_with = "expand")]
    expand_1: bool,

    /// Disable SQL pushdown for database inputs (always evaluate
    /// through the adapter's scan path).
    #[arg(long = "no-pushdown")]
    no_pushdown: bool,
    /// Mount a file whole instead of streaming it. A one-off query
    /// streams a CSV or TSV file (a row parsed when a cell of it is
    /// read), and a JSON, JSON lines or XML file of 128 MiB and more
    /// (an element parsed when a step reaches it); a query that
    /// walks the rows or the elements many times may prefer the file
    /// held.
    #[arg(long = "no-stream", conflicts_with = "stream")]
    no_stream: bool,
    /// Stream a JSON, JSON lines or XML file whatever its size (they
    /// stream from 128 MiB by themselves): the file is not held, an
    /// element is parsed when a step reaches it. It costs little
    /// memory, answers a count or a slice at once, and is slower
    /// than the whole read for a query that reads into the elements.
    #[arg(long = "stream")]
    stream: bool,

    /// The diagnostics shown on stderr beside a query's result:
    /// error (the refusals and syntax errors alone), warning (the
    /// default), info (every note the run raised: what was pushed
    /// to a source, what was delegated, the locale in force), or
    /// debug (what the evaluation did on the way, round by round).
    /// The level changes what is shown, never what is raised. Beside
    /// the specification's codes the tool raises two of its own:
    /// UNRESOLVED (an external reference the run left unresolved)
    /// and READING (a reading a mount declined), both infos.
    #[arg(long, value_name = "LEVEL", default_value = "warning")]
    diagnostics: String,

    /// `--diagnostics=info`, shorter: the infos too (the pushdown's
    /// account, what was delegated, the locale in force).
    #[arg(long, conflicts_with_all = ["diagnostics", "debug"])]
    info: bool,

    /// `--diagnostics=debug`, shorter: everything the evaluation
    /// raised, round by round.
    #[arg(long, conflicts_with = "diagnostics")]
    debug: bool,

    /// End with status 3 where the run answered and raised a
    /// warning. The result is printed whole and the warnings beside
    /// it, as ever: the status alone says there were some, where 0
    /// is a result with none and 1 an error. A warning counts as
    /// raised whatever `--diagnostics` shows.
    #[arg(long)]
    fail_on_warning: bool,

    /// Colour on stderr: the severity word of a diagnostic (error
    /// red, warning yellow, info green, debug blue) and the `Error` of
    /// a refusal. `auto` (the default) colours only when stderr is a
    /// terminal, NO_COLOR is unset and TERM is not dumb; `always`
    /// and `never` decide outright. The text itself never changes,
    /// so a captured stderr reads the same whatever the colour.
    #[arg(long, value_name = "WHEN", default_value = "auto")]
    color: ColorMode,

    /// Print the static plan (what the query will touch, step by
    /// step, with each adapter's estimate) as a kaiv document and
    /// stop, running nothing.
    // (nothing is run, so no layer is written: `--plan --prov=FILE`
    // printed the plan and wrote no file)
    #[arg(long, conflicts_with_all = ["prov", "prov_fd", "prov_meta"])]
    plan: bool,

    /// Hold the run to a budget, refusing before running when the
    /// plan's estimate exceeds it: `nodes=N`, `bytes=N`,
    /// `requests=N`, comma-separated, and `strict` to refuse an
    /// unknown estimate too.
    #[arg(long, value_name = "BOUNDS")]
    budget: Option<String>,

    /// The output locale: how results are rendered (the decimal
    /// mark and grouping of numbers, the form of instants, csv's
    /// delimiter, sort's collation), never what they are. Layers,
    /// nearest wins: this flag, QUARB_LOCALE, ~/.quarb/config.toml
    /// ([output] locale = "…"), the system locale (LC_ALL, LANG),
    /// else the canonical form (C). A tag no table covers is
    /// reported and renders canonically.
    // (`-l`, bundled as the shell bundles, `-gl hr-HR`: the user's
    // words of 2026-12-23, "Make sure --grouping and --locale have
    // short opts -g and -l", as the documents read them for the run.
    // The calculator keeps its `-l` for `--lines` and has this one
    // long.)
    #[arg(short = 'l', long, value_name = "TAG")]
    locale: Option<String>,

    /// Group digits as the output locale does (1 234 567,5). Off by
    /// default: a locale sets the decimal mark, and a year or an id
    /// prints as written. Also QUARB_GROUPING=1, or `grouping =
    /// true` under [output] in the config file.
    #[arg(short = 'g', long)]
    grouping: bool,

    /// Hidden: read query lines on stdin and write each back as
    /// syntax-highlighted HTML (the playground's span classes) —
    /// the hook documentation builds use to color transcripts.
    #[arg(long = "highlight-html", hide = true)]
    highlight_html: bool,

    /// Save the result instead of printing it, in the form the name
    /// asks for: `.json` writes a JSON array, `.csv` a delimited
    /// file in the canonical form (`.tsv` the same with a tab), an
    /// archive's name (`.tar`, `.tar.gz`, `.tgz`, `.zip`) or a
    /// directory's (one that ends in a slash) the result's files,
    /// and a name whose extension belongs to no format, or that has
    /// none, a SQLite table (each record a row, its fields the
    /// columns) — first-class inputs for later queries. A name whose
    /// extension belongs to a format that is read and not written,
    /// a workbook's among them, is refused. So is a name that
    /// stands, unless `--overwrite` is given.
    // (not beside a switch that prints something else and stops, or
    // prints the export: the file asked for by name was not written
    // and the run ended with status 0. The review of 2026-12-17,
    // frontends B15.)
    #[arg(
        long,
        value_name = "FILE",
        conflicts_with_all = ["kaiv", "plan", "expand", "expand_1"]
    )]
    save: Option<PathBuf>,

    /// The table name for --save into SQLite (default: result).
    #[arg(long = "as", value_name = "NAME", default_value = "result")]
    save_as: String,

    /// Replace what stands under the name `--save` is given: the
    /// file or the archive, and in a SQLite file the table that
    /// `--as` names, the rest of the database standing. A directory
    /// is never replaced: take it away to save there. Without the
    /// option a save to a name that stands is refused.
    #[arg(long, requires = "save")]
    overwrite: bool,

    /// Opt a directory mount into grafting (composition): a
    /// parseable leaf's — .json/.xml/.html/.csv/source — parsed
    /// tree becomes its children. Archives, buckets, and text
    /// columns graft by default.
    #[arg(long)]
    graft: bool,

    /// Disable grafting entirely: no boundary is crossed —
    /// archive members, bucket objects, and JSON text columns
    /// stay opaque leaves, so listings agree with find/tar and
    /// the server's own column types. Refused with the code:
    /// prefix, whose meaning is the grafted view.
    // A future parameterized form (--graft=MOUNT,
    // --no-graft=PATTERN) narrows these; the bare spellings keep
    // meaning all-mounts / all-boundaries. The conflict below
    // then relaxes to "both bare".
    #[arg(long = "no-graft", conflicts_with = "graft")]
    no_graft: bool,

    /// A declared-references document: '{"refs": {"field":
    /// "container", ...}}' — the edges the substrate's own catalog
    /// does not hold. On a SQLite database each declared property gains
    /// the full crosslink fabric ('-->', '->', '<-', '<--') into the
    /// target container (a table, or a view — e.g. a SELECT DISTINCT
    /// dimension view); a property may be scoped as 'table.column'. On
    /// Firebase, bare '-->' and '->' work for the declared properties.
    #[arg(long, value_name = "FILE")]
    refs: Option<PathBuf>,

    /// A model file declaring derived arbor structure over the
    /// source(s): 'node /ips/ip: query;' derives a container whose
    /// children play the role 'ip', 'ref /path/*::f --> C;' a scoped
    /// reference, 'rel A -> B[cond];' a relation no value carries,
    /// 'edge /path/*: ::a -- ::b;' pair edges, 'mount NAME=t;' a
    /// source the model opens itself. Every step is named for the role
    /// it lands on. The graph the data only implies, made navigable —
    /// over any adapter.
    #[arg(long, value_name = "FILE")]
    model: Option<PathBuf>,
    /// Sentence bonds: a .desm file (repeatable) — abbreviations a
    /// sentence may end in without ending, and /regex/ lines whose
    /// match straddles a UAX #29 break — loaded for the session, so
    /// the corpus: reading, `sentences` and `sc` agree on "Dr.
    /// Smith". `corpus:x?desm=FILE` adds one for a single mount
    #[arg(long, value_name = "FILE")]
    desm: Vec<PathBuf>,

    /// Override the quantifier bound N_max: the depth to which the
    /// open-ended path quantifiers (+, *, {m;}) expand. A ceiling
    /// that the query writes, {m;n}, stands as written, above the
    /// bound too. Default: adapter-provided (typically 32).
    #[arg(long, value_name = "N")]
    quantifier_bound: Option<usize>,

    /// Override the frontier bound: the most expansion paths one
    /// round of a quantified walk may hold in flight (a walk that
    /// pushes or marks keeps one path per route). Default: 100000.
    #[arg(long, value_name = "N")]
    frontier_bound: Option<usize>,

    /// Override the graph bound: the most cost units a graph library
    /// command may compute over, a node or an edge of the induced
    /// subgraph each (their product for betweenness). Default:
    /// 10000000.
    #[arg(long, value_name = "N")]
    graph_bound: Option<usize>,

    /// Retired: the shell joins a query only as an environment
    /// mount, `sh=shell:` among the inputs, its programs the
    /// commands `sh:tr(a-z; A-Z)`; the switch refuses, naming it.
    #[arg(long, hide = true)]
    allow_shell: bool,

    /// Pin the invocation instant now() denotes (ISO-8601, e.g.
    /// '2026-07-12T09:00:00Z'). Default: the clock, read once at
    /// startup — evaluation itself never reads a clock, so a
    /// pinned run replays exactly.
    #[arg(long, value_name = "ISO")]
    now: Option<String>,

    /// Pin the seed of the session's random values (`rnd`, `sample`,
    /// `shuffle`): a whole number from 0. A run with a seed answers
    /// the same on every machine and in every release, so a pinned
    /// run replays exactly; a `session(--seed=n)` in the query moves
    /// it. Default: a seed drawn at startup, which the run names in
    /// an info (--info) so that it can be repeated.
    #[arg(long, value_name = "N")]
    seed: Option<u64>,

    /// Resident session: reuse (or start) a background qua that
    /// keeps the materialized inputs alive, so repeated queries
    /// skip the parse. The first query pays materialization; later
    /// ones answer from the standing arbor. Sessions are keyed by
    /// the canonical target set plus the semantics-affecting flags,
    /// and exit after --resident-ttl idle seconds. The session
    /// serves the inputs as they were when it started: edits to
    /// the files (or to --refs/--defs content) are not seen until
    /// the session expires or is killed. A git repository is the
    /// exception: the session looks at its refs before each query
    /// and answers the repository as it stands (a new commit, a
    /// moved branch, a new tag); what it has read of the commits
    /// themselves it keeps.
    #[arg(long)]
    resident: bool,

    /// Idle seconds before a resident session exits. Fixed when
    /// the session starts; later clients of the same session
    /// inherit it (as they do --diagnostics and the other flags the
    /// session was started with).
    #[arg(long, value_name = "SECS", default_value_t = 1800)]
    resident_ttl: u64,

    /// Internal: serve a resident session (spawned by --resident).
    #[arg(long, hide = true)]
    resident_serve: bool,

    /// Print the query with ANSI syntax highlighting and exit — the
    /// terminal counterpart of the JupyterLab highlighter, coloring
    /// paths, sigils, operators, strings, numbers, and stdlib
    /// keywords. Honors NO_COLOR; forces color even off a TTY (so a
    /// pipe into `less -R` works).
    #[arg(long)]
    highlight: bool,

    /// Cache parsed syntax trees for code inputs (.rs/.py/.js/.c…):
    /// the first query over a file parses and caches its AST; later
    /// queries load it and skip the parse. Content-addressed under
    /// ~/.quarb/cache (override with --cache-dir or $QUARB_CACHE_DIR;
    /// remove that directory to clear it). A stale or corrupt entry
    /// is silently ignored and reparsed, so the cache can never
    /// change a result.
    #[arg(long)]
    cache: bool,

    /// The AST cache directory (implies --cache). Default:
    /// $QUARB_CACHE_DIR, else ~/.quarb/cache.
    #[arg(long, value_name = "DIR")]
    cache_dir: Option<PathBuf>,
}

/// How a result line is written: the Quarb form by
/// default, JSON on request.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Output {
    Quarb,
    Json,
    Jsonl,
    Table,
    Csv,
}

/// Everything that shapes how a query's result comes out, decided
/// once from the command line and carried to the run chain — no
/// thread-local, so a resident session can build one per query (the
/// output command is each query's own; the instant too unless --now
/// pinned it) and nothing of one query leaks into the next.
#[derive(Clone)]
struct OutputCtx {
    /// The --json / --jsonl / --pretty / --csv choice.
    output: Output,
    /// --expand / --expand-1 with a target: print the expansion.
    expand: bool,
    expand_1: bool,
    /// --kaiv-origins: the bound on named origins per kaiv leaf.
    kaiv_origins: usize,
    /// --kaiv: the run's answer is the kaiv export.
    kaiv: bool,
    /// --prov=FILE: the layer is written apart, to this file, in the
    /// answer's own format and shape, and the answer is printed as
    /// without the switch.
    prov_file: Option<PathBuf>,
    /// --prov-meta=FILE: the sidecar's own place.
    prov_meta: Option<PathBuf>,
    /// --prov-fd=N: the layer goes to this descriptor (`prov_file` is
    /// then its path, `/dev/fd/N`).
    prov_fd: Option<u32>,
    /// The descriptor the layer is written to, taken when the command
    /// line was read (`--prov-fd=N`, or `--prov` with a descriptor's
    /// path): written through as it is.
    prov_out: Option<std::sync::Arc<std::fs::File>>,
    /// --model, as the switch names the file: the sidecar says it.
    model_name: Option<String>,
    /// --tree-digest: the sidecar holds the subtree digest of
    /// each source's root.
    tree_digest: bool,
    /// --node-digest, --ancestry-digest, --subtree-digest, as the
    /// command line gave them: the export's lines bear them. (A
    /// layer's entries bear what the session asks as the run starts,
    /// which these opened.)
    digests: quarb::EntryDigests,
    /// No source was named, on the command line or by the model:
    /// what the run reads is standard input, which is no file and
    /// has no file digest, whatever stands in the working directory
    /// under the word the table of mounts has for it.
    no_inputs: bool,
    /// --save: (file, table name).
    save: Option<(PathBuf, String)>,
    /// --overwrite: the save replaces what stands under its name.
    overwrite: bool,
    /// --quantifier-bound.
    quant_bound: Option<usize>,
    /// --frontier-bound.
    front_bound: Option<usize>,
    graph_bound: Option<usize>,
    allow_shell: bool,
    /// The session memory (`| ,name`, `$,name`, `%,`): for a one-shot
    /// run the run itself, for the REPL the whole session.
    session: quarb::SessionMemory,
    /// The environments mounted from the command line
    /// (`go=exec:~/go/bin`, `sh=shell:`, `py=python:./helpers.py`).
    environments: Vec<quarb::Environment>,
    /// The command libraries this build links (`morph:` under the
    /// `morph` feature), reached by their prefix with no mount, and
    /// the Python modules mounted as environments, bound as
    /// libraries under their aliases.
    libraries: Vec<std::sync::Arc<dyn quarb::CommandLibrary>>,
    /// --origins: the bound of the origins a value keeps by name
    /// (`usize::MAX` for all), `None` for the default.
    origins: Option<usize>,
    /// When the file of the apex mount was last modified: the run's
    /// one source where it is a file and has no name
    /// (`quarb::Run::apex_modified`).
    apex_modified: Option<(i64, u32)>,
    /// The name a provenance gives the run's one source where it is
    /// mounted alone (`quarb::Run::apex_source`).
    apex_source: Option<String>,
    /// The invocation instant now() denotes: --now, or the clock
    /// read once at startup (per query in an unpinned resident
    /// session), so evaluation never reads a clock.
    now: (i64, u32),
    /// --plan: print the static plan and stop.
    plan: bool,
    /// The calculator's input: its pipe, read as one text, the topic
    /// the expression head's thread opens with (`None` at a terminal).
    /// The calculator profile: the run goes through the engine's
    /// calculator entry, no arbor.
    calc: bool,
    topic: Option<Value>,
    /// --budget, parsed.
    budget: Option<quarb::plan::Budget>,
    /// The --model file, parsed.
    model: Option<quarb_model::Model>,
    /// The output locale in force, with the layer that set it.
    locale: Option<(quarb::locale::OutputLocale, &'static str)>,
    /// Resident-serve mode: the socket, the idle TTL, and whether
    /// --now pinned the instant.
    #[cfg(feature = "adapters")]
    resident: Option<(PathBuf, u64, bool)>,
    /// `@| encoding(LABEL)` taken off the end of the query.
    encoding: Option<(String, quarb::source::Escape)>,
    /// `| copy` taken off the end of the query (spec: The
    /// clipboard): the output goes to the clipboard instead of the
    /// screen, this its rendering's name for the diagnostic.
    copy: Option<&'static str>,
}

/// Split a scheme-prefixed query (`github:/torvalds/…`) into
/// its target scheme and the root-anchored query. Only schemes
/// whose bare form is a complete target qualify — schemes that
/// carry a payload (`git:PATH`, `mongodb://HOST/DB`) keep the
/// two-argument form, where the split would be ambiguous.
#[cfg(feature = "adapters")]
fn split_scheme_query(q: &str) -> Option<(&'static str, &str)> {
    for scheme in ["github:", "gitlab:", "k8s:", "kubernetes:"] {
        if let Some(rest) = q.strip_prefix(scheme)
            && rest.starts_with('/')
        {
            return Some((scheme, rest));
        }
    }
    None
}

#[cfg(feature = "adapters")]
impl From<&Cli> for OpenOpts {
    fn from(cli: &Cli) -> Self {
        OpenOpts {
            hidden: cli.hidden,
            no_ignore: cli.no_ignore,
            graft: cli.graft,
            no_graft: cli.no_graft,
            refs: cli.refs.clone(),
            allow_shell: cli.allow_shell,
            // the one-off query streams a CSV (ruling 2026-11-05);
            // a run that keeps the arbor — the kaiv emission, a save,
            // a resident server — mounts it whole
            stream_rows: !cli.no_stream
                && !cli.kaiv
                && cli.save.is_none()
                && !cli.resident
                && !cli.resident_serve,
            // a document of elements streams from a size, or where
            // `--stream` asks (the user's ruling, 2026-11-12); never
            // in a run that keeps the arbor
            stream_documents: if cli.no_stream
                || cli.kaiv
                || cli.save.is_some()
                || cli.resident
                || cli.resident_serve
            {
                None
            } else if cli.stream {
                Some(0)
            } else {
                Some(quarb_open::STREAM_DOCUMENTS_FROM)
            },
        }
    }
}

/// Whether a target is written with a reader prefix or an adapter
/// scheme (`text:…`, `imap://…`, `neo4j://…`) rather than as a
/// path; a one-letter prefix is a Windows drive, a path.
#[cfg(feature = "adapters")]
fn is_prefixed_target(s: &str) -> bool {
    s.split_once(':').is_some_and(|(pre, _)| {
        pre.len() > 1
            && pre
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    })
}

/// The relational targets the single flow keeps typed, for pushdown.
#[cfg(feature = "adapters")]
fn is_relational_target(s: &str) -> bool {
    s.starts_with("mssql://")
        || s.starts_with("oracle://")
        || s.starts_with("bigquery://")
        || s.starts_with("athena:")
        || s.starts_with("mysql://")
        || is_pg_config(s)
}

/// Which command runs: `qua`, with every source it can open, or
/// `qc`, the calculator — the same code, the adapters compiled out
/// and a query that would need one refused by name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile {
    Qua,
    Calc,
}

/// `qua`'s entry point, the complete command line (the `qua` binary
/// is a thin shim over this).
pub fn cli_main() -> anyhow::Result<()> {
    let r = cli_main_with(Profile::Qua);
    #[cfg(feature = "alloc-stats")]
    alloc_stats::report();
    report_top_error(r)?;
    fail_on_warning();
    Ok(())
}

/// `qua` hosted (the `quarb-full` wheel: a console script whose
/// Python loads the engine as an extension module; see
/// [`Invocation`]). The host names the invocation, the command runs
/// as it does as a program, and the answer is the exit status the
/// program would end with: 0, 1 for an error that is told (the
/// teller ends the process itself, as it does in the program, and so
/// does the 3 of `--fail-on-warning`), 101 for a panic, whose
/// message the runtime has printed. What the
/// command wrote is flushed before the host has the status back,
/// since the host's own exit does not flush this library's buffers.
pub fn cli_main_hosted(invocation: Invocation) -> i32 {
    use std::io::Write as _;
    invocation::host(invocation);
    let status = match std::panic::catch_unwind(cli_main) {
        Ok(Ok(())) => 0,
        Ok(Err(_)) => 1,
        Err(_) => 101,
    };
    std::io::stdout().flush().ok();
    std::io::stderr().flush().ok();
    status
}

/// The refusal that ends a run, on stderr, the word painted when
/// colour is on; the exit status stays 1.
///
/// An error the engine raises is its diagnostic's own line, as every
/// host prints the record (rulings 2026-11-18: "qua and quai should
/// get the same line - that was the whole point for introducing
/// error codes, so that users can look them up"): `error CODE
/// (site): MESSAGE`, the message as it always read (`refused: …`,
/// `parse error: … (at character 9)`), then the door to the code's
/// remedy where it has one (`Give a bound: qua man
/// QUANTIFIER_BOUND`). Until 0.72 it was the bare `Error: MESSAGE`.
/// Under a host's context (a definitions file, the expansion) the
/// context opens the message. A source that does not open (a file
/// that is missing, one that does not parse, a database that does
/// not answer, a document on standard input that is not what it is
/// read as) is told under its code since 0.80, `error
/// SOURCE_NOT_OPENED (mount): mount '…': …` with the reader's own
/// words (the user's ruling of 2026-12-22, L110), and what the
/// mount string alone shows wrong under `SYNTAX` at the mount. A
/// failure that is no engine error (a model or a definitions file
/// that is missing, the offline switch's refusal) has no code and
/// prints as the runtime would, `Error: …` with its causes.
fn report_top_error(r: anyhow::Result<()>) -> anyhow::Result<()> {
    let Err(e) = r else {
        return Ok(());
    };
    let (pre, post) = paint(quarb::Severity::Error);
    let coded = |line: &str| {
        let rest = line.strip_prefix("error").unwrap_or(line);
        format!("{pre}error{post}{rest}")
    };
    // Whatever is told passes through the mask once more here, each
    // of the three ways alike: an engine's error is masked where it
    // is made, and the context a host lays in front of it, a line a
    // host told itself and the words of an adapter's driver are not.
    // (The mask stood on the third way alone, and a coded line with
    // a target in its context printed the password.)
    if let Some(Told(line)) = e.downcast_ref::<Told>() {
        // a translator's refusal is told the same way
        eprintln!("{}", coded(&quarb::target::masked(line)));
    } else if let Some(line) = engine_told(&e) {
        // the engine's error, alone or under a host's context: its
        // one line, the context in front of the message (it was laid
        // out as `Error: CONTEXT` with the line under `Caused by:`)
        eprintln!("{}", coded(&quarb::target::masked(&line)));
        // the stack, when it was asked for by name
        // (RUST_LIB_BACKTRACE): after the refusal, as the runtime
        // lays it out
        let b = e.backtrace();
        if b.status() == std::backtrace::BacktraceStatus::Captured {
            eprintln!("\nStack backtrace:\n{b}");
        }
    } else {
        // (a target quoted by an error that did not know it for
        // one keeps no password)
        let said = format!("{e:?}");
        eprintln!("{pre}Error{post}: {}", quarb::target::masked(&said));
    }
    std::process::exit(1)
}

/// A refusal that ends the run and is told as a diagnostic's line,
/// code and site and the door to its remedy, in place of the bare
/// `Error: …`: a translator's refusal of a construct it has a word
/// for (`error SORT_NOT_TRANSLATED (jq): … Or pass --lenient: qua
/// man SORT_NOT_TRANSLATED`; ruling 2026-11-17).
#[derive(Debug)]
struct Told(String);

/// One mount of a model as the tool's input.
#[cfg(feature = "adapters")]
pub struct ModelInput {
    /// The input as the tool takes it: `NAME=TARGET`, or the target
    /// alone for a mount with no name.
    pub input: String,
    /// The name the model states, where it states one.
    pub name: Option<String>,
    /// The target, a relative one resolved against the model file's
    /// directory.
    pub target: String,
}

/// A model's mounts as the tool's inputs, in the order the model
/// states them (the user's rulings of 2026-12-01). A mount with a
/// name stands under it; one with no name is handed over as its
/// target alone, so that it is the model's apex mount where it is the
/// only source and takes its file's name beside others, as on a
/// command line. Each target is read as a mount string by this
/// build's openers: a word before a colon that is no reading and no
/// source the build opens is refused here, never taken for a file.
/// An environment is refused: a model mounts sources, never code.
///
/// The name an input with none takes among several: its file's stem.
/// A mount no name can be had for is named by its place among the
/// inputs, from one (ruling 2026-11-14). A path in its quotes, one
/// that holds a `?`, is named by the path inside them.
#[cfg(feature = "adapters")]
fn input_name(p: &Path, i: usize) -> String {
    // The opener's one rule: the file's stem, the readings in front
    // and the options set aside, a path in its quotes named by the
    // path inside them (spec: Mounting, "a default the tool takes
    // from its reference syntax (a file's name without its
    // extension)"; "the place a source is mounted at is a name").
    // The stem was taken of the whole mount string unless it opened
    // with a quote, so `text:proem.txt` was mounted at `/text:proem`,
    // a name no bare step spells, and `t.csv?null=N.A` at
    // `/t.csv?null=N`, where a session's mount line names them
    // `/proem` and `/t`. (The review of 2026-12-17, frontends B6.)
    // A URL and a source's own scheme give no file's name by that
    // rule and keep the name they had here.
    if let Some(name) = p.to_str().and_then(quarb_open::default_mount_name) {
        return name;
    }
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| format!("doc{}", i + 1))
}

/// A model's apex mount stands alone: where the model's one mount has
/// no name and the command line gives a source beside it (`given`),
/// the run is refused naming both. The model's statements are written
/// from that root, and the source beside it would move it under a
/// name behind the author's back.
#[cfg(feature = "adapters")]
pub fn model_inputs(
    model: &quarb_model::Model,
    model_path: &Path,
    given: &[String],
) -> anyhow::Result<Vec<ModelInput>> {
    let base_dir = model_path.parent();
    if let [apex] = model.mounts.as_slice()
        && apex.name.is_empty()
        && let Some(beside) = given.first()
    {
        return Err(quarb::QuarbError::told(
            quarb::diagnostic::APEX_NOT_ALONE,
            "mount",
            format!(
                "model {} mounts '{}' at the root (its apex mount), and '{beside}' is given \
                 beside it: an apex mount stands alone; give the model's source a name \
                 ('mount NAME={};') to mount others beside it",
                model_path.display(),
                apex.target,
                apex.target
            ),
        )
        .into());
    }
    let mut inputs = Vec::new();
    for m in &model.mounts {
        let target = quarb_model::resolve_mount_target(m.target.raw(), base_dir);
        let target = quarb_model::resolve_option_files(&target, base_dir);
        if quarb::Environment::is_environment_target(&target) {
            anyhow::bail!(
                "model {}: mount '{}' names an environment ({target}); environments are \
                 mounted from the command line only",
                model_path.display(),
                if m.name.is_empty() {
                    m.target.masked()
                } else {
                    m.name.clone()
                }
            );
        }
        // what stands before a colon is a reading or a source this
        // build opens, or the mount is refused
        quarb_open::read_mount_string(&target).map_err(|e| {
            anyhow::Error::new(e.with_site("mount"))
                .context(format!("model {}", model_path.display()))
        })?;
        inputs.push(if m.name.is_empty() {
            ModelInput {
                input: target.clone(),
                name: None,
                target,
            }
        } else {
            ModelInput {
                input: format!("{}={target}", m.name),
                name: Some(m.name.clone()),
                target,
            }
        });
    }
    Ok(inputs)
}

/// A model's refusal as the tool's error (the user's rulings of
/// 2026-12-01, the family of the model's codes): where it bears a
/// code, the engine's error under that code and the statement as its
/// site, `context` in front of the sentence (`error DECLARED_TWICE
/// (mount): parsing model lib.model: mount 'x' is already declared
/// …`); where it bears none (a file that cannot be read), a plain
/// failure, as a source that will not open is.
pub fn model_refusal(context: impl Into<String>, e: quarb_model::Refusal) -> anyhow::Error {
    let context = context.into();
    match e.code() {
        // (a model that cannot be opened names itself: the line is
        // the code's own, with nothing in front of it)
        Some(quarb::diagnostic::SOURCE_NOT_OPENED) => anyhow::Error::new(e.into_error()),
        Some(_) => anyhow::Error::new(e.into_error()).context(context),
        None => anyhow::anyhow!("{context}: {e}"),
    }
}

impl std::fmt::Display for Told {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Told {}

thread_local! {
    /// How many characters the tool put in front of the query as it
    /// was written: the definitions of a `--defs` file and of a
    /// model, each with the line break after it.
    static BEFORE_QUERY: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Note text put in front of the query, with the line break after it.
fn put_before_query(text: &str) {
    BEFORE_QUERY.with(|b| b.set(b.get() + text.chars().count() + 1));
}

/// An engine error's diagnostic, its position told in the query as
/// it was written: with a definitions file the position counted the
/// file (`/works/*::title | foo` was refused "at character 19" alone
/// and "at character 63" with `--defs`).
fn engine_diagnostic(q: &quarb::QuarbError) -> quarb::Diagnostic {
    q.clone()
        .in_text_after(BEFORE_QUERY.with(|b| b.get()))
        .diagnostic()
}

/// A failure as the one line the engine's error is told by, wherever
/// it stands in the chain ([`quarb::diagnostic::told`]), its position
/// counted in the query as written.
fn engine_told(e: &anyhow::Error) -> Option<String> {
    quarb::diagnostic::told_as(e.as_ref(), engine_diagnostic)
}

/// The notes raised with no run to report them under (a lenient
/// translation's warnings, what a mount told), told at the level the
/// command line asks for, where the tool answers without a run:
/// `--expand`, `--expand-1`, `--highlight`. Those returned before the
/// output context that tells the notes existed, and the warnings of
/// a lenient translation were lost exactly where a reader looks at
/// the translation.
fn tell_notes_early(cli: &Cli) {
    // A warning told here counts as one raised, as a run's does:
    // "End with status 3 where the run answered and raised a
    // warning", "whatever `--diagnostics` shows" (the switch's
    // help). The tool answers here before the switch is stored for
    // a run, and the notes were printed uncounted, so one command
    // line ended with 0 or with 3 by whether a file it does not read
    // was named after the query: `--jq --lenient --fail-on-warning
    // --expand '.works | sort_by(.books)'` printed its warning and
    // ended with 0. (The review of 2026-12-17, frontends W4.)
    FAIL_ON_WARNING.store(cli.fail_on_warning, std::sync::atomic::Ordering::Relaxed);
    let level =
        level_asked(&cli.diagnostics, cli.info, cli.debug).unwrap_or(quarb::Severity::Warning);
    for d in quarb::take_at_mount().into_iter().chain(take_notes()) {
        raised(&d);
        if d.severity.shown_at(level) {
            eprintln!("{}", painted_line(&d));
        }
    }
}

/// A failed run as the one line the tool prints for it, where it
/// has one: a told refusal's line, an engine error's diagnostic
/// line. `None` for a failure with no code (a file that is missing),
/// which is told with its causes.
#[cfg(feature = "adapters")]
fn told_line(e: &anyhow::Error) -> Option<String> {
    if let Some(Told(line)) = e.downcast_ref::<Told>() {
        return Some(line.clone());
    }
    engine_told(e)
}

/// A translator's error as the run's refusal: its one line where it
/// has a word (`worded`: the code, the reason, whether the lenient
/// translator takes the construct), else the error under the
/// bridge's name.
#[cfg(feature = "adapters")]
fn translator_error<E>(
    bridge: &'static str,
    worded: Option<(&'static str, String, bool)>,
    lenient: bool,
    e: E,
) -> anyhow::Error
where
    E: std::error::Error + Send + Sync + 'static,
{
    let line = worded.map(|(code, reason, takes)| {
        quarb::diagnostic::translator_refusal(bridge, code, &reason, takes, lenient)
    });
    match line {
        Some(line) => anyhow::Error::new(Told(line)),
        None => anyhow::Error::new(e).context(match bridge {
            "xpath" => "translating XPath",
            "jq" => "translating jq",
            _ => "translating SQL",
        }),
    }
}

/// `qc`'s entry point: the calculator. The query runs as `qua` runs
/// it after the expression head `=`; the `=` is accepted and not
/// required, and anything that needs an input, a mount or a path
/// from a node is refused, pointing at `qua`.
pub fn calc_main() -> anyhow::Result<()> {
    let r = cli_main_with(Profile::Calc);
    #[cfg(feature = "alloc-stats")]
    alloc_stats::report();
    report_top_error(r)?;
    fail_on_warning();
    Ok(())
}

/// `--color=auto|always|never`, qua's and quai's alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum ColorMode {
    #[default]
    Auto,
    Always,
    Never,
}

/// Colour on one output stream, decided once: the severity word of
/// a diagnostic (error bold red, warning yellow, info green, debug
/// blue) and the `error` of a refusal, and nothing else, so a
/// captured stream reads the same text whatever a terminal would
/// have shown. The tools share it: qua paints stderr, quai its
/// stdout (where its diagnostics go) and its stderr.
#[derive(Debug, Clone, Copy)]
pub struct Paint {
    on: bool,
}

impl Paint {
    /// The decision for a stream: `always` and `never` outright;
    /// `auto` paints only when the stream is a terminal, `NO_COLOR`
    /// is unset (no-color.org) and `TERM` is set and not `dumb`.
    pub fn decide(mode: ColorMode, stream_is_terminal: bool) -> Paint {
        let on = match mode {
            ColorMode::Always => true,
            ColorMode::Never => false,
            ColorMode::Auto => {
                stream_is_terminal
                    && std::env::var_os("NO_COLOR").is_none()
                    && std::env::var_os("TERM").is_some_and(|t| t != "dumb")
            }
        };
        Paint { on }
    }

    /// The escape sequences around a severity word, empty when
    /// colour is off.
    pub fn word(&self, severity: quarb::Severity) -> (&'static str, &'static str) {
        if !self.on {
            return ("", "");
        }
        let pre = match severity {
            quarb::Severity::Error => "\x1b[1;31m",
            quarb::Severity::Warning => "\x1b[33m",
            quarb::Severity::Info => "\x1b[32m",
            quarb::Severity::Debug => "\x1b[34m",
        };
        (pre, "\x1b[0m")
    }

    /// A diagnostic's line (`severity CODE (site): message`, and
    /// the tail of a code that has a remedy), the severity word
    /// alone painted.
    pub fn line(&self, d: &quarb::Diagnostic) -> String {
        let (pre, post) = self.word(d.severity);
        let line = d.line();
        // the line opens with the severity word
        let word = d.severity.word();
        format!("{pre}{word}{post}{}", &line[word.len()..])
    }

    /// The word `text` painted as an error (the `Error` of a
    /// refusal).
    pub fn error_word(&self, text: &str) -> String {
        let (pre, post) = self.word(quarb::Severity::Error);
        format!("{pre}{text}{post}")
    }
}

/// qua's stderr paint, decided once from `--color`; before the flag
/// is read (a usage error) the automatic rule holds.
static STDERR_PAINT: std::sync::OnceLock<Paint> = std::sync::OnceLock::new();

fn set_color(mode: ColorMode) {
    use std::io::IsTerminal;
    let _ = STDERR_PAINT.set(Paint::decide(mode, std::io::stderr().is_terminal()));
}

fn stderr_paint() -> Paint {
    use std::io::IsTerminal;
    *STDERR_PAINT.get_or_init(|| Paint::decide(ColorMode::Auto, std::io::stderr().is_terminal()))
}

fn paint(severity: quarb::Severity) -> (&'static str, &'static str) {
    stderr_paint().word(severity)
}

fn painted_line(d: &quarb::Diagnostic) -> String {
    stderr_paint().line(d)
}

/// The benchmark harness's allocation counter (feature
/// `alloc-stats`, never on in a shipped binary): a global allocator
/// that counts every allocation and reallocation, the bytes they
/// requested, and the peak heap in use, and reports the three on
/// stderr at exit. Relaxed atomics: the counts are totals, not an
/// ordering, and a thread's increments need no synchronization
/// with another's.
#[cfg(feature = "alloc-stats")]
mod alloc_stats {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    static COUNT: AtomicU64 = AtomicU64::new(0);
    static BYTES: AtomicU64 = AtomicU64::new(0);
    static LIVE: AtomicU64 = AtomicU64::new(0);
    static PEAK: AtomicU64 = AtomicU64::new(0);

    struct Counting;

    fn note(size: usize) {
        COUNT.fetch_add(1, Relaxed);
        BYTES.fetch_add(size as u64, Relaxed);
        let live = LIVE.fetch_add(size as u64, Relaxed) + size as u64;
        PEAK.fetch_max(live, Relaxed);
    }

    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            note(l.size());
            unsafe { System.alloc(l) }
        }
        unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
            note(l.size());
            unsafe { System.alloc_zeroed(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            LIVE.fetch_sub(l.size() as u64, Relaxed);
            unsafe { System.dealloc(p, l) }
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, new_size: usize) -> *mut u8 {
            LIVE.fetch_sub(l.size() as u64, Relaxed);
            note(new_size);
            unsafe { System.realloc(p, l, new_size) }
        }
    }

    #[global_allocator]
    static COUNTING: Counting = Counting;

    pub fn report() {
        eprintln!(
            "alloc-stats: allocations {} bytes {} peak-heap {}",
            COUNT.load(Relaxed),
            BYTES.load(Relaxed),
            PEAK.load(Relaxed)
        );
    }
}

/// The commit a dev build was made at (build.rs); none in a release
/// build and in a build outside a repository.
pub const BUILD_COMMIT: Option<&str> = option_env!("QUARB_BUILD_COMMIT");

/// The level of diagnostics a command line asks for: `--debug`, else
/// `--info`, else the word `--diagnostics` names. One reading for
/// qua and quai (it was written out three times).
pub fn level_asked(diagnostics: &str, info: bool, debug: bool) -> anyhow::Result<quarb::Severity> {
    if debug {
        return Ok(quarb::Severity::Debug);
    }
    if info {
        return Ok(quarb::Severity::Info);
    }
    diagnostics
        .parse::<quarb::Severity>()
        .map_err(|e| anyhow::anyhow!("--diagnostics: {e}"))
}

/// A refusal is a message, not a crash: unless it is asked for by its
/// own name (`RUST_LIB_BACKTRACE=1`), an error captures no stack,
/// whatever `RUST_BACKTRACE` says for a panic. Called first in a
/// program, single-threaded and before the first error is made.
pub fn errors_without_stacks() {
    if std::env::var_os("RUST_LIB_BACKTRACE").is_none() {
        unsafe {
            std::env::set_var("RUST_LIB_BACKTRACE", "0");
        }
    }
}

/// What this build has compiled in, as the root word `version`
/// lists it: the adapters and the Python command libraries, the two
/// things a build of this source may have or lack.
pub fn compiled_in() -> Vec<(&'static str, String)> {
    let adapters = if !cfg!(feature = "adapters") {
        "none (the calculator)"
    } else if cfg!(feature = "kuzu") {
        "all, and Kuzu"
    } else {
        "all"
    };
    let mut libraries: Vec<&str> = Vec::new();
    if cfg!(feature = "morph") {
        libraries.push("morph:");
    }
    if cfg!(feature = "numpy") {
        libraries.push("np:");
    }
    if cfg!(feature = "pandas") {
        libraries.push("pd:");
    }
    if cfg!(feature = "sklearn") {
        libraries.push("sklearn:");
    }
    if cfg!(feature = "scipy") {
        libraries.push("sp:");
    }
    let mut python = if libraries.is_empty() {
        "none".to_string()
    } else {
        libraries.join(" ")
    };
    if cfg!(feature = "python") {
        python = if libraries.is_empty() {
            "python: mounts".to_string()
        } else {
            format!("{python}, and python: mounts")
        };
    }
    vec![
        ("adapters", adapters.to_string()),
        ("Python libraries", python),
    ]
}

fn cli_main_with(profile: Profile) -> anyhow::Result<()> {
    // The build, for the root word `version`.
    quarb::man::set_build(quarb::man::Build {
        name: match profile {
            Profile::Qua => "qua",
            Profile::Calc => "qc",
        },
        version: env!("CARGO_PKG_VERSION"),
        commit: BUILD_COMMIT,
        has: compiled_in(),
    });
    // the door a diagnostic's tail names: the calculator's own (it
    // installs without `qua`, and its lines ended `qua man CODE`)
    if profile == Profile::Calc {
        quarb::diagnostic::set_manual_door("qc man");
    }
    // Restore the default SIGPIPE disposition. Rust ignores
    // SIGPIPE at startup, which turns a closed downstream pipe
    // (`qua ... | head`) into a panic on the next write; a Unix
    // filter should instead die quietly by the signal.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    // A query engine never fetches over the network by surprise:
    // kaiv `.!units` / `.!types` registry imports resolve from the
    // frozen built-in set, local `.!registry` bases, or the warm
    // kaiv cache — not f.kaiv.io. `KAIV_OFFLINE=0` re-enables the
    // fetch explicitly (single-threaded here, so set_var is safe).
    if std::env::var_os("KAIV_OFFLINE").is_none() {
        unsafe {
            std::env::set_var("KAIV_OFFLINE", "1");
        }
    }

    // A refused query is a message, not a crash: under
    // `RUST_BACKTRACE=1` every error captured a stack and the
    // refusal printed it after its causes. The variable keeps its
    // meaning for a panic; the stack of an error is asked for by
    // its own name, `RUST_LIB_BACKTRACE=1` (single-threaded here,
    // and before the first error is made).
    errors_without_stacks();

    // `qua man [--ru] [NAME | GLYPH | syntax]` and `qc man`: the command
    // inventory, before the query grammar sees the words (`man` is
    // reserved as a first argument); `--commands` lists the
    // registry as TSV for the documentation gate. `qua version` and
    // `qc version`: the build, the other root word, alone on the
    // line.
    let argv: Vec<String> = invocation::args();
    match argv.get(1).map(String::as_str) {
        Some("version") if argv.len() == 2 => {
            println!("{}", quarb::man::version());
            return Ok(());
        }
        Some("man") => {
            let args: Vec<&str> = argv[2..].iter().map(String::as_str).collect();
            // a linked library and its commands, which the language's
            // inventory does not list
            if let Some(page) = library_page(&args) {
                return match page {
                    Ok(text) => {
                        println!("{text}");
                        Ok(())
                    }
                    Err(e) => Err(anyhow::anyhow!("{e}")),
                };
            }
            return match quarb::man::man(&args) {
                Ok(text) => {
                    println!("{text}");
                    Ok(())
                }
                Err(e) => Err(anyhow::anyhow!("{e}")),
            };
        }
        Some("--commands") => {
            print!("{}", quarb::man::registry_tsv());
            return Ok(());
        }
        _ => {}
    }
    let mut cli = match profile {
        // The command is `qua` whatever started it: clap would take
        // the name from the first argument, a file's name in a
        // program of its own and what the host passed in the wheel.
        Profile::Qua => {
            use clap::{CommandFactory, FromArgMatches};
            let mut matches = Cli::command()
                .bin_name("qua")
                .get_matches_from(invocation::args_os());
            match Cli::from_arg_matches_mut(&mut matches) {
                Ok(cli) => cli,
                Err(e) => e.format(&mut Cli::command().bin_name("qua")).exit(),
            }
        }
        // The calculator's help names it, and says what it is.
        Profile::Calc => {
            use clap::{CommandFactory, FromArgMatches};
            let cmd = Cli::command()
                .name("qc")
                .about("The Quarb calculator: qua after the expression head, with every adapter off")
                .override_usage("qc [OPTIONS] <EXPRESSION>...")
                // The calculator takes no input, so every positional
                // argument is expression text: the words are joined
                // with spaces, and `qc 3 + 5` needs no quotes. A
                // leading negative number is a value, not an option.
                .mut_arg("query", |a| {
                    a.value_name("EXPRESSION")
                        .allow_negative_numbers(true)
                        .help("The expression, e.g. '2 + 3 * 4' or '@(1; 2) ++ 3'; the head `=` is accepted and not required")
                })
                .mut_arg("paths", |a| {
                    a.value_name("WORD")
                        .allow_negative_numbers(true)
                        .help("The rest of the expression: the arguments are joined with spaces, so quotes are needed only around what the shell would take (| * ; ( ) $ \")")
                })
                // (the calculator's `-l` is its lines, as the
                // specification has it, "A lines option, spelled -l
                // or --lines": the letter is the locale's on qua's
                // command line, and here the locale stays long)
                .mut_arg("lines", |a| a.short('l').hide(false))
                .mut_arg("locale", |a| a.short(None::<char>));
            Cli::from_arg_matches(&cmd.get_matches_from(invocation::args_os()))?
        }
    };
    // The colour of every line this run prints, a refusal of the
    // arguments, of a translator or of a mount included: it was set
    // after them, so `--color=always` did not paint those refusals
    // and `--color=never` at a terminal did not unpaint them.
    set_color(cli.color);
    // The descriptor a provenance layer goes to is taken here, before
    // the tool opens a file of its own (see `adopt_descriptor`).
    let prov_out = match cli.prov_fd {
        Some(n) => Some(adopt_descriptor(n, &format!("--prov-fd={n}"))?),
        None => match cli.prov.as_ref().and_then(|file| file.as_deref()) {
            Some(file) => match descriptor_of(file) {
                Some(n) => Some(adopt_descriptor(n, &format!("--prov={}", file.display()))?),
                None => None,
            },
            None => None,
        },
    };
    cli.written_query = cli.query.clone();
    // Environment mounts (`ALIAS=SCHEME:TARGET` with an environment
    // scheme) are taken off the inputs here, from the command line
    // only: mounting one is the opt-in that lets `ALIAS:name(…)`
    // run code outside the query.
    if cli.retired_table {
        anyhow::bail!("'--table' is retired: the aligned text table is '--pretty'");
    }
    // `--prov-meta` names the sidecar of a layer written apart, and
    // is refused where the command line asks for none: it was passed
    // over in silence unless the query itself asked the layer. Nor
    // does it name the provenance layer's own file or the saved result's: the
    // sidecar was written last, over the layer (`--prov=d.txt
    // --prov-meta d.txt`) and over the answer the same run had saved
    // (`--save d.json --prov --prov-meta d.json`), where a save
    // refuses to write over a file that stands. (The review of
    // 2026-12-17, frontends B15.)
    if let Some(meta) = &cli.prov_meta {
        let apart = matches!(cli.prov, Some(Some(_)))
            || cli.prov_fd.is_some()
            || (cli.save.is_some() && layer_switch(&cli));
        anyhow::ensure!(
            apart,
            "--prov-meta names the file of the table of mounts and the run's settings, which \
             are written beside a provenance layer written apart: give the provenance layer \
             its file or its descriptor too, --prov=FILE or --prov-fd=N (the --json document \
             of the bare --prov holds the table of mounts itself)"
        );
        let layer = match (&cli.prov, &cli.save) {
            (Some(Some(file)), _) => Some(file.clone()),
            (_, Some(saved)) if layer_switch(&cli) => prov_beside(saved).ok(),
            _ => None,
        };
        for (taken, what) in [
            (layer.as_ref(), "the provenance layer's own"),
            (cli.save.as_ref(), "the saved result's"),
        ] {
            anyhow::ensure!(
                taken != Some(meta),
                "--prov-meta={}: the file is {what}: name another for the table of mounts",
                meta.display()
            );
        }
    }
    // `--tree-digest` goes where the layer's meta is written, the
    // file of the table of mounts, and is refused where none is (the
    // user's ruling of 2026-12-22, AT3, of the switch under its
    // first name: "goes where a meta is written and is refused where
    // none is"): a layer shown under the results has none, and a
    // layer that goes to a descriptor has one where `--prov-meta`
    // names it.
    if cli.tree_digest {
        let named = matches!(&cli.prov, Some(Some(file)) if !names_a_descriptor(file));
        let saved = cli.save.is_some() && layer_switch(&cli);
        anyhow::ensure!(
            named || saved || (layer_switch(&cli) && cli.prov_meta.is_some()),
            "--tree-digest writes the tree digest of each source into the file of \
             the table of mounts, which stands beside a provenance layer written apart, and \
             this run writes none: give the provenance layer a file, --prov=FILE, or save \
             the result with it, --save FILE --prov (beside --prov-fd=N, or --prov with a \
             descriptor's path, name the file itself, --prov-meta=FILE)"
        );
    }
    // The form a save writes is its name's (spec: Adapters, the
    // paragraph on materialization). A name of a format that is read
    // and not written is refused here, before a source is opened and
    // the query run, and so is such a name given to the layer beside
    // a save.
    if let Some(saved) = &cli.save {
        save_form(saved, "--save ")?;
        if let Some(Some(layer)) = &cli.prov {
            save_form(layer, "--prov=")?;
        }
    }
    let (environments, mounted) = take_environments(&mut cli)?;
    let locale = set_output_locale(&cli)?;
    let mut piped = if profile == Profile::Calc {
        calc_check_options(&mut cli)?
    } else {
        None
    };
    let output = if cli.json {
        Output::Json
    } else if cli.jsonl {
        Output::Jsonl
    } else if cli.table {
        Output::Table
    } else if cli.csv {
        Output::Csv
    } else {
        Output::Quarb
    };

    // The highlight filter: no query, no target — a pure lexer
    // pass, line in, HTML line out.
    if cli.highlight_html {
        use std::io::BufRead;
        for line in std::io::stdin().lock().lines() {
            println!("{}", quarb::highlight::highlight_html(&line?));
        }
        return Ok(());
    }

    // A target may ride the query as a scheme prefix —
    // `qua 'github:/torvalds/linux::stars'` is
    // `qua '/torvalds/linux::stars' github:`. Recognized for
    // targets whose bare scheme is a complete target; the first
    // `/` begins the root-anchored query. The two-argument form
    // stays supported.
    #[cfg(feature = "adapters")]
    if cli.paths.is_empty()
        && let Some((scheme, query)) = split_scheme_query(&cli.query)
    {
        cli.paths.push(PathBuf::from(scheme));
        cli.query = query.to_string();
    }
    #[cfg(feature = "adapters")]
    format_flag_to_readings(&mut cli)?;

    // `--lenient` is the translators' switch (the ruling of
    // 2026-11-17): alone it has nothing to be lenient about.
    if cli.lenient && !(cli.xpath || cli.jq || cli.sql) {
        anyhow::bail!(
            "--lenient goes with a translator (--jq, --xpath or --sql): it lets the \
             translation take the nearest Quarb construct where there is no exact one, \
             and warns of the difference"
        );
    }
    #[cfg(feature = "adapters")]
    if cli.xpath {
        let translation = if cli.lenient {
            quarb_xpath::translate_lenient(&cli.query)
        } else {
            quarb_xpath::translate(&cli.query)
        }
        .map_err(|e| {
            let worded = e.not_translated().map(|(c, r, t)| (c, r.to_string(), t));
            translator_error("xpath", worded, cli.lenient, e)
        })?;
        for warning in &translation.warnings {
            note_warning(LENIENT_TRANSLATION, "xpath", warning.clone());
        }
        for note in &translation.notes {
            eprintln!("note: {note}");
        }
        cli.query = translation.query;
    }
    #[cfg(feature = "adapters")]
    if cli.jq {
        let translation = if cli.lenient {
            quarb_jq::translate_lenient(&cli.query)
        } else {
            quarb_jq::translate(&cli.query)
        }
        .map_err(|e| {
            let worded = e.not_translated().map(|(c, r, t)| (c, r.to_string(), t));
            translator_error("jq", worded, cli.lenient, e)
        })?;
        // What the lenient translation gave up, one warning each.
        for warning in &translation.warnings {
            note_warning(LENIENT_TRANSLATION, "jq", warning.clone());
        }
        for note in &translation.notes {
            eprintln!("note: {note}");
        }
        cli.query = translation.query;
    }
    #[cfg(feature = "adapters")]
    if cli.sql {
        let translation = quarb_sql::translate(&cli.query).map_err(|e| {
            let worded = e.not_translated().map(|(c, r, t)| (c, r.to_string(), t));
            translator_error("sql", worded, cli.lenient, e)
        })?;
        for note in &translation.notes {
            eprintln!("note: {note}");
        }
        cli.query = translation.query;
    }

    if cli.highlight {
        // Explicit --highlight forces color (the query is the
        // deliverable), but NO_COLOR still wins.
        if std::env::var_os("NO_COLOR").is_some() {
            println!("{}", cli.query);
        } else {
            println!("{}", quarb::highlight::highlight_ansi(&cli.query));
        }
        tell_notes_early(&cli);
        return Ok(());
    }

    // A --defs file holds definitions only; validate it as such,
    // then let its statements precede the query, where inline defs
    // (and duplicate detection) already work. Prepended stripped of
    // `#` comment lines — the query lexer has no comment syntax.
    if let Some(defs_path) = &cli.defs {
        // A definitions file that cannot be opened or read is told
        // as a model's is, at its own site (L114, "(a)"). It printed
        // "Error: reading nosuch.quarb" and the cause under it.
        // (in the engine's own call: the tool is built without its
        // adapters too, where the opener's wrapper is not)
        let text = std::fs::read_to_string(defs_path).map_err(|e| {
            quarb::QuarbError::told(
                quarb::diagnostic::SOURCE_NOT_OPENED,
                "defs",
                format!("definitions '{}': {e}", defs_path.display()),
            )
        })?;
        // Strip a leading UTF-8 BOM, as the document readers do.
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
        quarb::parse_defs(&text)
            .with_context(|| format!("parsing definitions in {}", defs_path.display()))?;
        let before = quarb::strip_defs_comments(&text);
        put_before_query(&before);
        cli.query = format!("{before}\n{}", cli.query);
    }
    // The calculator reads its query once the definitions are in
    // front of it, so a fragment a --defs file supplies is known.
    if profile == Profile::Calc {
        calc_check_query(&cli)?;
    }

    // --expand: print the fragment-expanded canonical query and
    // stop. Without an input, expansion is pure; with one, the
    // dispatch in `execute` opens it and `run` expands against it,
    // so data-aware macros (&name!) can read the data.
    if cli.expand {
        // (a model brings its own mounts and definitions: its
        // expansion waits until the model is read, below)
        if cli.paths.is_empty() && cli.model.is_none() {
            println!("{}", quarb::expand(&cli.query, &quarb::Defs::default())?);
            tell_notes_early(&cli);
            return Ok(());
        }
    }
    // --expand-1: one ledger step, printed and stop (macroexpand-1).
    if cli.expand_1 {
        // (a model's definitions are in scope once it is read, below,
        // as for `--expand`: this guard did not ask for the model,
        // and `--expand-1` of a model's fragment was "unknown")
        if cli.paths.is_empty() && cli.model.is_none() {
            for t in quarb::expand_first(&cli.query, &quarb::Defs::default())? {
                println!("{t}");
            }
            tell_notes_early(&cli);
            return Ok(());
        }
    }

    if let Some(n) = cli.quantifier_bound {
        anyhow::ensure!(n >= 1, "--quantifier-bound must be at least 1");
    }
    if let Some(n) = cli.frontier_bound {
        anyhow::ensure!(n >= 1, "--frontier-bound must be at least 1");
    }
    if let Some(n) = cli.graph_bound {
        anyhow::ensure!(n >= 1, "--graph-bound must be at least 1");
    }
    // Bind the invocation instant: --now pins it; otherwise the
    // clock, read exactly once, here — never during evaluation.
    let now = match &cli.now {
        Some(text) => {
            let (secs, nanos, _) = quarb::temporal::parse_iso(text)
                .ok_or_else(|| anyhow::anyhow!("--now needs an ISO-8601 instant, got '{text}'"))?;
            (secs, nanos)
        }
        None => {
            let since = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            (since.as_secs() as i64, since.subsec_nanos())
        }
    };
    // Adapters resolving a relative window (`since=30m`) read the
    // same instant, so a mount is as reproducible as the query.
    quarb::set_invocation_instant(now.0, now.1);

    // A references document that cannot be opened is told whatever
    // answers the query. It is read where a source is scanned, so a
    // query that a statement answered whole read none: `--refs
    // nosuch.json '/works/* @| count' works.db` answered 6 and said
    // nothing of the file, since 0.79.0 at the least.
    #[cfg(feature = "adapters")]
    if let Some(f) = &cli.refs {
        std::fs::File::open(f).map_err(|e| file_not_opened("refs", "references document", f, e))?;
    }
    // The session's sentence bonds, from every --desm file.
    #[cfg(feature = "adapters")]
    if !cli.desm.is_empty() {
        let mut bonds = syndesmos::Syndesmos::empty();
        for f in &cli.desm {
            bonds.extend(load_bonds(f)?);
        }
        quarb::set_sentence_bonds(Some(Rc::new(bonds)));
    }

    // The sources the command line names, before a model adds its
    // own: what a query that reads no source is told of below.
    let typed: Vec<String> = cli.paths.iter().map(|p| p.display().to_string()).collect();
    // A --model file declares derived arbor structure; parse it once
    // and `run` wraps every mounted source in the enrichment layer.
    let mut parsed_model: Option<quarb_model::Model> = None;
    if let Some(model_path) = &cli.model {
        let model = quarb_model::parse_model_file(model_path)
            .map_err(|e| model_refusal(format!("parsing model {}", model_path.display()), e))?;
        // The calculator reads a model for what holds with no source,
        // its unit statements and its definitions (the user's ruling
        // of 2026-12-01: "qua and qc should read the model file for
        // unit definitions regardless of the source"). It opens no
        // source, so a model that mounts one is qua's.
        if profile == Profile::Calc && !model.mounts.is_empty() {
            anyhow::bail!(
                "qc is the calculator: model {} mounts a source ('mount {}'), which qc does \
                 not open; run it with qua, or give qc a model of unit statements",
                model_path.display(),
                model.mounts[0].target
            );
        }
        // A model's `mount` statements name sources it opens itself:
        // inject them as `NAME=TARGET` inputs, resolving relative
        // targets against the model file's directory. They lead, so
        // any positional CLI targets merge after (a collision under
        // the multi-mount root is refused there).
        // In the order the model states them: each is put in front
        // of the inputs, so they are taken last first. (They were
        // taken first first, and `qua --model two.model '/*'`
        // answered the model's second mount before its first, where a
        // session answers them as stated.) The files a mount's
        // options name are resolved as the target is.
        #[cfg(feature = "adapters")]
        {
            let given: Vec<String> = cli.paths.iter().map(|p| p.display().to_string()).collect();
            for m in model_inputs(&model, model_path, &given)?.into_iter().rev() {
                let input = PathBuf::from(&m.input);
                if let Some(name) = m.name {
                    cli.stated
                        .insert(input.clone(), (name, PathBuf::from(&m.target)));
                }
                cli.paths.insert(0, input);
            }
        }
        // A model's `def`/`macro` statements are its domain's
        // vocabulary: in scope for the query too, ahead of any
        // --defs file (prepended after it, so they read first).
        if !model.defs_text.trim().is_empty() {
            quarb::parse_defs(&model.defs_text)
                // (the model's text as it was written: its comment
                // lines are gone from the definitions it handed on)
                .map_err(|e| match std::fs::read_to_string(model_path) {
                    Ok(written) => quarb::sigil_advised(e, &written),
                    Err(_) => e,
                })
                .with_context(|| format!("parsing definitions in {}", model_path.display()))?;
            put_before_query(&model.defs_text);
            cli.query = format!("{}\n{}", model.defs_text, cli.query);
        }
        parsed_model = Some(model);
        // --expand with a model that mounts nothing: the pure
        // expansion, now with the model's definitions in scope.
        if cli.expand && cli.paths.is_empty() {
            println!("{}", quarb::expand(&cli.query, &quarb::Defs::default())?);
            tell_notes_early(&cli);
            return Ok(());
        }
        // --expand-1 likewise: one ledger step, the model's
        // definitions in scope
        if cli.expand_1 && cli.paths.is_empty() {
            for t in quarb::expand_first(&cli.query, &quarb::Defs::default())? {
                println!("{t}");
            }
            tell_notes_early(&cli);
            return Ok(());
        }
    }

    // Enable the AST cache before dispatch, so both a normal run and
    // a resident daemon's per-query parses consult it.
    #[cfg(feature = "adapters")]
    if cli.cache || cli.cache_dir.is_some() {
        let dir = cli
            .cache_dir
            .clone()
            .unwrap_or_else(quarb_tree_sitter::Cache::default_dir);
        quarb_tree_sitter::set_cache(Some(quarb_tree_sitter::Cache::new(dir)));
    }

    FAIL_ON_WARNING.store(cli.fail_on_warning, std::sync::atomic::Ordering::Relaxed);
    if cli.resident || cli.resident_serve {
        anyhow::ensure!(
            !cli.kaiv && cli.save.is_none() && !cli.expand && !cli.expand_1,
            "--resident does not combine with --kaiv/--save/--expand"
        );
        // the warnings are raised in the session's process, and the
        // status is the client's
        anyhow::ensure!(
            !cli.fail_on_warning,
            "--resident does not combine with --fail-on-warning"
        );
        anyhow::ensure!(
            !cli.paths.is_empty(),
            "--resident needs file/directory inputs (stdin has no session identity)"
        );
        #[cfg(not(unix))]
        anyhow::bail!("--resident needs Unix domain sockets (unavailable on this platform)");
    }
    #[cfg_attr(not(feature = "adapters"), allow(unused_mut))]
    // A descriptor is the caller's own. A resident session runs the
    // query in a process of its own, whose descriptors are its own:
    // a descriptor's path there would name one of those (its socket,
    // its log). `--prov-fd` is refused beside `--resident` by the
    // switch itself.
    if cli.resident
        && cli
            .prov
            .as_ref()
            .and_then(|file| file.as_deref())
            .is_some_and(names_a_descriptor)
    {
        anyhow::bail!(
            "--prov with a descriptor's path beside --resident: a resident session runs \
             the query in a process of its own, where that path names another descriptor; \
             give the provenance layer a file's name"
        );
    }
    let mut oc = OutputCtx {
        output,
        expand: cli.expand,
        expand_1: cli.expand_1,
        kaiv_origins: cli.kaiv_origins,
        kaiv: cli.kaiv,
        prov_file: cli
            .prov
            .clone()
            .flatten()
            .or_else(|| cli.prov_fd.map(|n| PathBuf::from(format!("/dev/fd/{n}")))),
        prov_meta: cli.prov_meta.clone(),
        prov_fd: cli.prov_fd,
        prov_out,
        model_name: cli.model.as_ref().map(|m| m.display().to_string()),
        tree_digest: cli.tree_digest,
        digests: digest_switches(&cli),
        no_inputs: cli.paths.is_empty(),
        save: cli.save.as_ref().map(|p| (p.clone(), cli.save_as.clone())),
        overwrite: cli.overwrite,
        quant_bound: cli.quantifier_bound,
        front_bound: cli.frontier_bound,
        graph_bound: cli.graph_bound,
        allow_shell: cli.allow_shell,
        session: {
            // The switch seeds the session's level; `session(…)` in a
            // query may move it.
            let memory = quarb::session_memory();
            let level = level_asked(&cli.diagnostics, cli.info, cli.debug)?;
            memory.borrow_mut().diagnostics = level;
            // --seed pins the seed of the session's random values;
            // `session(--seed=n)` in a query may move it
            memory.borrow_mut().seed = cli.seed;
            // --prov (with its file or its descriptor), --origins and
            // --reproducible give the settings of the same names as
            // the session opens (spec: Session Settings, "the switch
            // gives the setting as the session opens. The command
            // sets it from there on, and the record answers what
            // stands when it is read"), as --diagnostics and --seed
            // do above. Until 0.78's candidate the three stood
            // beside the session: `qua --prov 'session'` answered a
            // record with no `prov`, and `session(--prov=off)` after
            // the switch could not stop it (lang's findings of
            // 2026-12-07).
            {
                let mut opening = memory.borrow_mut();
                // (the place by `--prov` in each of its forms, and by
                // a descriptor that no digest's switch stands
                // beside; a digest by its own switch. The export
                // writes its digests on its lines, and has no layer.)
                opening.prov = place_switch(&cli);
                if !cli.kaiv {
                    opening.digests = digest_switches(&cli);
                }
                opening.origins = cli.origins;
                opening.reproducible = cli.reproducible;
            }
            // the debug licence: debug notes are raised only when
            // the level asks for them
            DEBUG_NOTES.with(|d| d.set(level == quarb::Severity::Debug));
            memory
        },
        environments: environments.clone(),
        libraries: {
            let mut libraries = linked_libraries();
            libraries.extend(mounted.iter().cloned());
            libraries
        },
        origins: cli.origins,
        // (one source with no name is the apex mount: several, or one
        // under a name, are named mounts, and the mount layer
        // supplies each its own file's time)
        apex_modified: apex_modified(&cli),
        apex_source: apex_source(&cli),
        now,
        plan: cli.plan,
        calc: profile == Profile::Calc,
        topic: None,
        budget: cli.budget.as_deref().map(parse_budget).transpose()?,
        model: parsed_model,
        locale,
        #[cfg(feature = "adapters")]
        resident: None,
        encoding: None,
        copy: None,
    };
    // The calculator's input: a pipe is read whole, as one text, the
    // topic the expression head's thread opens with; nothing is
    // parsed (a document on a pipe is qua's). At a terminal the
    // topic stays null.
    if profile == Profile::Calc {
        if let Some(text) = piped.take() {
            oc.topic = Some(Value::Str(text));
        }
    } else if cli.lines {
        anyhow::bail!("--lines is the calculator's: pipe the text to qc");
    }
    #[cfg(all(unix, feature = "adapters"))]
    {
        if cli.resident && !cli.resident_serve {
            return resident_client(&cli, &oc);
        }
        if cli.resident_serve {
            let sock = resident_socket(&cli, &oc)?;
            RESIDENT_NOTE.with(|n| *n.borrow_mut() = Some(resident_note(&cli)));
            oc.resident = Some((sock, cli.resident_ttl, cli.now.is_some()));
        }
    }
    if profile == Profile::Calc {
        let r = calc_execute(&cli.query, cli.kaiv, &oc);
        oc.flush_notes();
        return r;
    }
    #[cfg(feature = "adapters")]
    {
        // A query that opens with an expression head reads no source
        // (the user's ruling of 2026-12-22: "If qua sees a query
        // starting with = and a source provided, it should raise a
        // warning that the source is ignored"). Told once for the
        // run, of the sources the command line names: a model's own
        // mounts and a document on the pipe were named by no one,
        // and an environment is no source.
        if !typed.is_empty() && quarb::opens_with_head(&cli.query) {
            let names: Vec<String> = typed
                .iter()
                .map(|t| format!("'{}'", quarb::target::masked(t)))
                .collect();
            let (names, are) = match names.as_slice() {
                [one] => (one.clone(), "is"),
                many => (many.join(", "), "are"),
            };
            note_warning(
                quarb::diagnostic::SOURCE_UNREAD,
                "source",
                format!(
                    "{names} {are} ignored: a query that opens with an expression head, \
                     '= ...', reads no source"
                ),
            );
        }
        // a run the engine never saw (a plan answered by the source)
        // reports the notes the tool raised around it
        let r = execute(&cli, &cli.query, &oc);
        oc.flush_notes();
        return r;
    }
    #[cfg(not(feature = "adapters"))]
    unreachable!("the adapters are compiled out: this build is the calculator")
}

/// The calculator's checks on the command line: no input, no mount,
/// none of the options that open or translate one; the expression
/// head supplied where the query lacks it.
fn calc_check_options(cli: &mut Cli) -> anyhow::Result<Option<String>> {
    // Every positional argument is expression text: `qc 3 + 5` is
    // the expression `3 + 5`. The arguments stay in `paths` so that
    // a query which fails to parse can name an existing file among
    // them as the likely cause.
    if !cli.paths.is_empty() {
        let mut words = vec![cli.query.clone()];
        words.extend(cli.paths.iter().map(|p| p.to_string_lossy().into_owned()));
        cli.query = words.join(" ");
    }
    for (on, flag) in [
        (!cli.desm.is_empty(), "--desm"),
        (cli.resident || cli.resident_serve, "--resident"),
        (cli.cache || cli.cache_dir.is_some(), "--cache"),
        (cli.xpath, "--xpath"),
        (cli.jq, "--jq"),
        (cli.sql, "--sql"),
    ] {
        if on {
            anyhow::bail!(
                "qc is the calculator: {flag} opens or translates a source — run it with qua"
            );
        }
    }
    // The switches that say how a source is read, which the
    // calculator has none of: each was taken and did nothing (`qc
    // --yaml '1 + 2'`, `qc --refs nosuch.json '1 + 2'` with no such
    // file, `qc --root /a --hidden --graft '1 + 2'` each answered 3).
    // (The review of 2026-12-17, frontends B15.)
    for (on, flag) in [
        (cli.root.is_some(), "--root"),
        (cli.hidden, "--hidden"),
        (cli.no_ignore, "--no-ignore"),
        (cli.graft, "--graft"),
        (cli.no_graft, "--no-graft"),
        (cli.no_pushdown, "--no-pushdown"),
        (cli.stream, "--stream"),
        (cli.no_stream, "--no-stream"),
        (cli.refs.is_some(), "--refs"),
        (cli.stdin_format.is_some(), "--format"),
        (cli.in_yaml, "--yaml"),
        (cli.in_toml, "--toml"),
        (cli.in_xml, "--xml"),
        (cli.in_html, "--html"),
        (cli.in_markdown, "--markdown"),
        (cli.in_text, "--text"),
        (cli.in_fb2, "--fb2"),
    ] {
        if on {
            anyhow::bail!(
                "qc is the calculator: {flag} says how a source is read, and qc opens none — \
                 run it with qua"
            );
        }
    }
    let q = cli.query.trim_start();
    let body = q.strip_prefix('=').unwrap_or(q).trim_start();
    // `-l`: one thread per line of the input — the head's text topic
    // split by `lines`, the query running over the lines as after
    // a map pipe. A body that opens with a pipe joins as it
    // stands; any other body is a command of its own.
    // A body that opens with a pipe stands for `$_ | …`: the topic
    // (the input) is what it pipes from.
    let opens_with_pipe = ["|", "@|", "__", "@__"].iter().any(|p| body.starts_with(p));
    // The piped text, read here so the query's shape is judged
    // against it: a query that opens with a pipe continues the piped
    // text (`echo a b c | qc '| words @| count'`); with nothing piped
    // there is nothing to continue, and the leading pipe is the
    // fragment qua refuses (draft 171). At a terminal the text is
    // none and the topic stays null. (`--expand` runs nothing: the
    // lens shows the sugar as it stands.)
    let piped = if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        None
    } else {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin().lock(), &mut text)
            .context("reading standard input")?;
        Some(text)
    };
    if opens_with_pipe
        && !cli.lines
        && !cli.expand
        && piped.as_deref().is_none_or(|t| t.trim().is_empty())
    {
        anyhow::bail!(
            "a leading pipe continues the piped text, and nothing is piped: a query without \
             input opens the root thread with '= .f(0) | …' or '^ | .f(0) | …' (a leading \
             pipe is a fragment)"
        );
    }
    cli.query = match (cli.lines, opens_with_pipe) {
        (true, true) => format!("= $_ | lines {body}"),
        (true, false) => format!("= $_ | lines | {body}"),
        (false, true) => format!("= $_ {body}"),
        // `^ | cmd` opens the root thread as in qua: no head before it
        (false, false) if body.starts_with('^') => body.to_string(),
        (false, false) => format!("= {body}"),
    };
    Ok(piped)
}

/// A word that is no command, refused where the calculator was given
/// `-l` and the word is a locale's tag: `qc -gl hr-HR 1234567.5`. On
/// qua's command line `-l` is `--locale`, and on the calculator's it
/// is the lines option, so the tag is the first word of the
/// expression and the line said "'hr-HR' is not a command", which
/// tells nothing of what went wrong. The line keeps its code and its
/// words, and says after them what the letter is here and how a
/// locale is given. Nothing is guessed: `--lines` is set, no
/// `--locale` is, the word refused is the one the expression opens
/// with, and the locale's own tables take it for a tag.
fn lines_before_a_locale(cli: &Cli, e: quarb::QuarbError) -> quarb::QuarbError {
    if !cli.lines || cli.locale.is_some() {
        return e;
    }
    let written = cli.written_query.trim_start();
    let body = written.strip_prefix('=').unwrap_or(written);
    let Some(word) = body.split_whitespace().next() else {
        return e;
    };
    if !e
        .message()
        .starts_with(&format!("'{word}' is not a command"))
        || quarb::locale::for_tag(word).is_none()
    {
        return e;
    }
    let said = e.hint().unwrap_or_default().to_string();
    e.with_hint(format!(
        "{said}; on the calculator '-l' is '--lines', one thread per line of the input: a locale \
         is given there as '--locale {word}'"
    ))
}

/// The calculator's check on the query, its definitions in front:
/// one that navigates, or whose operand reads a document, is
/// refused by name.
fn calc_check_query(cli: &Cli) -> anyhow::Result<()> {
    if !quarb::is_calculator(&cli.query) {
        // A query that fails to parse says so, and when one of the
        // arguments joined into it is a file on disk, the likely
        // cause is an input the calculator does not take; one that
        // parses but navigates is refused by what it needs.
        if let Err(e) = quarb::expand(&cli.query, &quarb::Defs::default()) {
            if let Some(p) = cli.paths.iter().find(|p| p.exists()) {
                anyhow::bail!(
                    "qc is the calculator and takes no input: '{}' names a file (an unquoted * or ? expands to the files of the directory: quote the expression) — a query over files runs with qua",
                    p.display()
                );
            }
            return Err(lines_before_a_locale(cli, e).into());
        }
        anyhow::bail!(
            "qc is the calculator: this query navigates (a path from a node, or a mount) — run it with qua"
        );
    }
    if let Some(path) = quarb::calculator_reads(&cli.query) {
        anyhow::bail!(
            "qc is the calculator: '{path}' reads a document — run the query with qua over an input"
        );
    }
    Ok(())
}

/// A calculator query, run against the bare root: what `qua` runs
/// for an expression head without an input, and what `qc` runs for
/// everything — one path, so the two print the same bytes.
/// The parse of a query that is given no source, for what it has to
/// say before the tool says that an input is missing: a fault with
/// its place, as beside a source (the parse under the bare root says
/// it), and a data-aware macro by name, having no dataset (the parse
/// without data says that). Under the bare root alone such a macro
/// expanded over nothing, and the line read "macro '&m' expanded to
/// nothing. Correct the definition", the remedy for a definition
/// that was right (lang's finding of 2026-12-22; 0.79 said "it
/// needs an input").
fn parse_with_no_source(query: &str) -> anyhow::Result<()> {
    let without_data = quarb::expand(query, &quarb::Defs::default());
    match (
        quarb::Query::parse(query, &quarb::adapter::Bare),
        without_data,
    ) {
        (Ok(_), Ok(_)) => Ok(()),
        (Err(placed), Err(plain))
            if placed.code() == quarb::diagnostic::EXPANSION
                && plain.code() != quarb::diagnostic::EXPANSION =>
        {
            Err(plain.into())
        }
        (Err(placed), _) => Err(placed.into()),
        (Ok(_), Err(plain)) => Err(plain.into()),
    }
}

fn calc_execute(query: &str, kaiv: bool, oc: &OutputCtx) -> anyhow::Result<()> {
    // The bare root carries the composing layer too where the
    // readers are linked, so `= "…" | graft(json) | /a/*::` grafts a
    // literal or a program's output with no file behind it; the
    // calculator build, with no readers, keeps the bare root.
    #[cfg(feature = "adapters")]
    {
        let adapter = ComposeAdapter::new(quarb::adapter::Bare)
            .on_demand_only()
            .with_string_reader(quarb_open::string_reader(&SourceCtx::default()));
        // A model given with no source (the user's ruling of
        // 2026-12-01: "qua and qc should read the model file for unit
        // definitions regardless of the source"): its statements hold
        // for the expression, its units among them. The model was
        // passed over on this path, so `qua --model rack.model '= 3U +
        // 2in'` answered null where the same line beside a source
        // answered `4.14…_U`. A statement that needs a source (a
        // `node`, a `ref`) is refused by the model's own check, as it
        // is over a source that lacks what it names.
        if let Some(model) = oc.model.clone() {
            let enriched = quarb_model::ModelAdapter::new(quarb_model::Borrowed(&adapter), model);
            enriched
                .check()
                .map_err(|e| model_refusal("reading the model", e))?;
            return run_wrapped(
                query,
                &enriched,
                |n| enriched.locator(n, |o| adapter.locator(o, |_| String::new())),
                kaiv.then_some(NOTHING_READ),
                oc,
            );
        }
        return run_wrapped(
            query,
            &adapter,
            |n| adapter.locator(n, |_| String::new()),
            kaiv.then_some(NOTHING_READ),
            oc,
        );
    }
    #[cfg(not(feature = "adapters"))]
    {
        let adapter = quarb::adapter::Bare;
        // (a model's unit statements hold here too: `qc --model`)
        if let Some(model) = oc.model.clone() {
            let enriched = quarb_model::ModelAdapter::new(quarb_model::Borrowed(&adapter), model);
            enriched
                .check()
                .map_err(|e| model_refusal("reading the model", e))?;
            return run_wrapped(
                query,
                &enriched,
                |n| enriched.locator(n, |_| String::new()),
                kaiv.then_some(NOTHING_READ),
                oc,
            );
        }
        run_wrapped(
            query,
            &adapter,
            |_| String::new(),
            kaiv.then_some(NOTHING_READ),
            oc,
        )
    }
}

// ---------------------------------------------------------------------------
// Resident sessions: a background qua keeps the materialized
// adapter alive; clients send queries over a Unix socket and read
// framed results. The protocol is deliberately tiny:
//   client → "Q <len>\n" + <len bytes of query text>
//   server → "R <len> <status>\n" + <len bytes>  (status 0 = ok)
// ---------------------------------------------------------------------------

/// The session socket: keyed by the canonical target set plus every
/// flag that changes query semantics, so different views of the
/// same tree get different sessions.
#[cfg(unix)]
#[cfg(feature = "adapters")]
fn resident_socket(cli: &Cli, oc: &OutputCtx) -> anyhow::Result<PathBuf> {
    use std::hash::{Hash, Hasher};
    // Every option of the command line is named here once: in the
    // key, or among those that change no answer of a session. One
    // added later does not compile until it is put in one of the
    // two. (The key was a list kept by hand, and options were found
    // missing from it four times: the root, the environments, the
    // seed with the plan and the budget, and, when they were all
    // written out here, the diagnostics level and `--reproducible`.)
    let Cli {
        // what a client sends, or what is done to its query before a
        // session is reached (a translation, the definitions in front)
        query: _,
        written_query: _,
        xpath: _,
        jq: _,
        sql: _,
        lenient: _,
        // the inputs' own table of stated targets rides the paths
        stated: _,
        // refused beside `--resident`, read from standard input (a
        // session has none), or run without a session
        lines: _,
        kaiv_origins: _,
        // the layer is asked of the run before it starts: a
        // session's client that asks is not answered by one that
        // does not (the key takes the asking, below)
        prov,
        // (where its sidecar goes is the client's, sent with the
        // query as the provenance layer's own file is)
        prov_meta,
        // refused beside `--resident`: a descriptor is the client's,
        // and the session that runs the query has its own
        prov_fd: _,
        // (what a session's layer holds is asked as its run starts)
        node_digest,
        ancestry_digest,
        stdin_format: _,
        in_yaml: _,
        in_toml: _,
        in_xml: _,
        in_html: _,
        in_markdown: _,
        in_text: _,
        in_fb2: _,
        retired_table: _,
        // (`--fail-on-warning`: the warnings are raised in the
        // session's process and the status is the client's)
        fail_on_warning: _,
        expand: _,
        expand_1: _,
        highlight: _,
        highlight_html: _,
        save: _,
        save_as: _,
        overwrite: _,
        // how a session is kept and how its rows are read, not what
        // it answers
        resident: _,
        resident_ttl: _,
        resident_serve: _,
        cache: _,
        cache_dir: _,
        no_stream: _,
        stream: _,
        // the locale as it was resolved is the context's, below
        locale: _,
        // the colour is the client's: a session tells its lines plain
        // and each client paints them for its own terminal
        color: _,
        // the key
        paths,
        root,
        hidden,
        no_ignore,
        graft,
        no_graft,
        allow_shell,
        quantifier_bound,
        frontier_bound,
        graph_bound,
        now,
        refs,
        defs,
        model,
        desm,
        no_pushdown,
        seed,
        plan,
        budget,
        reproducible,
        origins,
        subtree_digest,
        tree_digest,
        diagnostics,
        info,
        debug,
        json,
        jsonl,
        csv,
        table,
        kaiv,
        grouping,
    } = cli;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for p in paths {
        std::fs::canonicalize(p)
            .unwrap_or_else(|_| p.clone())
            .hash(&mut h);
    }
    (graft, no_graft, hidden, no_ignore, no_pushdown).hash(&mut h);
    (now, refs, defs, model, desm).hash(&mut h);
    // The key hashes `allow_shell` and the environments mounted so
    // that a client is never answered by a session with more reach
    // than it asked for: the mounts are taken out of the paths before
    // the paths are hashed, and a client that mounted nothing reached
    // a session started with `bin=exec:/bin` and ran `bin:cat` in it,
    // for the session's half hour.
    allow_shell.hash(&mut h);
    for e in &oc.environments {
        (&e.alias, std::mem::discriminant(&e.kind), &e.target).hash(&mut h);
    }
    // The root the tree is opened at and the three bounds (a session
    // opened at `--root /a` answered a client that named no root).
    (root, quantifier_bound, frontier_bound, graph_bound).hash(&mut h);
    // The seed, the plan, the budget and the mappings a session was
    // started with are how it answers: a client that asked for
    // another seed was given the session's order, one that asked for
    // the plan was given rows, and one that set a budget, its guard
    // against a costly run, was answered past it. `--reproducible`
    // is how its provenance reads.
    // `--origins` is how much of a value's provenance it keeps by
    // name.
    // The layer: whether one is asked, and whether it is written
    // apart. The files' names are no part of what a session is, the
    // layer's or its sidecar's: a client sends them with its query
    // ([`resident_client`]). They were hashed, so `--prov=a.csv` and
    // `--prov=b.csv` over one tree started two sessions and read the
    // inputs twice. (The review of 2026-12-17, frontends W6.)
    let layer_apart = prov.as_ref().map(|file| file.is_some());
    let _ = prov_meta;
    (seed, plan, budget, reproducible, origins, layer_apart).hash(&mut h);
    // What a session's layer holds and what it writes beside one: a
    // client that asks for a digest is answered by a session that
    // takes it.
    (node_digest, ancestry_digest, subtree_digest, tree_digest).hash(&mut h);
    // What a session tells beside its rows: the level of its
    // diagnostics is decided where the session runs, so a client
    // that asked for `--debug` was answered at the level of whoever
    // started the session.
    (diagnostics, info, debug).hash(&mut h);
    // A session renders as it was started: its output form, its
    // grouping and its locale are part of its identity, so a --json
    // session never answers a plain client. A relative source
    // (`t.txt`, `text:t.txt`) names a different file from each
    // directory.
    (json, jsonl, csv, table, kaiv, grouping).hash(&mut h);
    // The grouping IN FORCE beside the locale's tag: the switch, or
    // `QUARB_GROUPING`, or the configuration's word, as the locale
    // resolved it. (The switch alone was hashed, and what the
    // environment sets is no option of the command line: a session
    // started under `QUARB_GROUPING=1` answered every client with
    // grouped digits, and a client that set it was answered
    // ungrouped by a session started without it. The review of
    // 2026-12-17, frontends B11.)
    oc.locale.map(|(l, _)| (l.tag, l.grouping)).hash(&mut h);
    // The offline switch, for the reason `allow_shell` is hashed: a
    // client that set `QUARB_OFFLINE` must not be answered by a
    // session started without it, which reaches the network for it.
    #[cfg(feature = "adapters")]
    quarb_open::offline::word().hash(&mut h);
    std::env::current_dir().ok().hash(&mut h);
    // The engine that answers. A session is a process of one build,
    // and its key named the inputs and the options only: a client of
    // another build over the same inputs connected to it and was
    // answered by that engine. After an upgrade a standing session
    // went on answering with the old engine for as long as it was
    // used, and a timing of a new build measured the old one.
    engine_build().hash(&mut h);
    let dir = resident_dir()?;
    Ok(dir.join(format!("quarb-{:016x}.sock", h.finish())))
}

/// The build of the engine this process is, as a session's key and
/// its note carry it: the version, and eight hex digits of the
/// binary's own identity (its path, its size and when it was
/// written), which tell two builds of one version apart.
#[cfg(unix)]
#[cfg(feature = "adapters")]
fn engine_build() -> String {
    engine_build_of(env!("CARGO_PKG_VERSION"), invocation::identity().as_deref())
}

#[cfg(unix)]
#[cfg(feature = "adapters")]
fn engine_build_of(version: &str, exe: Option<&std::path::Path>) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    version.hash(&mut h);
    if let Some(exe) = exe {
        exe.hash(&mut h);
        if let Ok(m) = std::fs::metadata(exe) {
            m.len().hash(&mut h);
            m.modified().ok().hash(&mut h);
        }
    }
    format!("{version} {:08x}", h.finish() as u32)
}

/// The directory holding session sockets. $XDG_RUNTIME_DIR is
/// per-user and 0700; without it, fall back to a per-uid 0700
/// subdirectory of the temp dir — never a world-writable directory
/// directly, where the predictable socket name could be squatted
/// by another local user. The fallback dir is verified to be ours
/// (owned by this uid, mode 0700, not a symlink): a pre-created
/// impostor directory would let its owner remove or replace live
/// sockets, so an unverifiable dir is a hard error rather than a
/// quiet risk.
#[cfg(unix)]
#[cfg(feature = "adapters")]
fn resident_dir() -> anyhow::Result<PathBuf> {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    if let Some(d) = std::env::var_os("XDG_RUNTIME_DIR") {
        return Ok(PathBuf::from(d));
    }
    let uid = unsafe { libc::getuid() };
    let d = std::env::temp_dir().join(format!("quarb-{uid}"));
    let _ = std::fs::create_dir(&d);
    let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    let ok = std::fs::symlink_metadata(&d).is_ok_and(|m| {
        m.file_type().is_dir() && m.uid() == uid && m.permissions().mode() & 0o777 == 0o700
    });
    anyhow::ensure!(
        ok,
        "{} is not a private directory owned by this user \
         (another user may have created it); remove it or set \
         XDG_RUNTIME_DIR to use resident sessions",
        d.display()
    );
    Ok(d)
}

/// The inputs a session stands over, apart from how it reads them:
/// each target as the file system names it, or as written beside the
/// directory where it names no file (a source with a reading prefix,
/// a URL). Two sessions with this key in common hold the same inputs
/// twice.
#[cfg(unix)]
#[cfg(feature = "adapters")]
fn resident_inputs_key(cli: &Cli) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for p in &cli.paths {
        match std::fs::canonicalize(p) {
            Ok(real) => real.hash(&mut h),
            Err(_) => (std::env::current_dir().ok(), p).hash(&mut h),
        }
    }
    h.finish()
}

/// What a session says of itself beside its socket (the file
/// `quarb-KEY.session`): the key of its inputs, its process, the
/// directory it was started in, its arguments without the query and
/// the build of the engine it is.
/// A client about to start another session over the same inputs
/// reads it ([`warn_of_standing_sessions`]).
#[cfg(unix)]
#[cfg(feature = "adapters")]
fn resident_note(cli: &Cli) -> String {
    let quoted = |arg: &std::ffi::OsStr| -> String {
        // (a word of the command line may be a target: the note
        // says how the inputs are read, and what is secret in a
        // target is no part of that. The note is a file, and it is
        // printed to the next client that finds the session
        // standing.)
        let arg = quarb::target::redact(&arg.to_string_lossy());
        let plain = !arg.is_empty()
            && arg
                .chars()
                .all(|c| c.is_alphanumeric() || "-_./=:,+@%".contains(c));
        if plain {
            arg
        } else {
            format!("'{}'", arg.replace('\'', "'\\''"))
        }
    };
    // the arguments as the first client wrote them: the serve flag
    // and the query are no part of how the inputs are read
    let mut query_seen = false;
    let args: Vec<String> = invocation::args_os()
        .into_iter()
        .skip(1)
        .filter(|a| a != "--resident-serve")
        .filter(|a| {
            // (as the command line gave it: with `--defs` the
            // definitions stand in front of `cli.query`, no argument
            // equalled it, and the query stayed in the note)
            let is_query = !query_seen && a.to_string_lossy() == cli.written_query;
            query_seen |= is_query;
            !is_query
        })
        .map(|a| quoted(&a))
        .collect();
    format!(
        "inputs {:016x}\npid {}\ncwd {}\nargs {}\nengine {}\n",
        resident_inputs_key(cli),
        std::process::id(),
        std::env::current_dir()
            .map(|d| d.display().to_string())
            .unwrap_or_default(),
        args.join(" "),
        engine_build()
    )
}

#[cfg(unix)]
#[cfg(feature = "adapters")]
thread_local! {
    /// A serving session's note of itself, written beside its socket
    /// once the socket is bound and removed with it.
    static RESIDENT_NOTE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Before a client starts a session: every other session that stands
/// over the same inputs is named on standard error (the user,
/// 2026-11-16). A session is keyed by its inputs AND by every option
/// that changes what a query answers, the output form and the
/// directory, so the same tree asked under another flag, or from
/// another directory, is materialized a second time beside the
/// first: two sessions over the Linux tree, 36 GB each, on a machine
/// of 62 GB. The second still starts: it may be what is meant.
#[cfg(unix)]
#[cfg(feature = "adapters")]
fn warn_of_standing_sessions(cli: &Cli, sock: &std::path::Path) {
    let Ok(dir) = resident_dir() else { return };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let ours = format!("{:016x}", resident_inputs_key(cli));
    let own_note = sock.with_extension("session");
    for entry in entries.flatten() {
        let path = entry.path();
        let named = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("quarb-") && n.ends_with(".session"));
        if !named || path == own_note {
            continue;
        }
        let Ok(note) = std::fs::read_to_string(&path) else {
            continue;
        };
        let field = |name: &str| -> &str {
            note.lines()
                .find_map(|l| l.strip_prefix(name)?.strip_prefix(' '))
                .unwrap_or("")
        };
        let Ok(pid) = field("pid").parse::<i32>() else {
            continue;
        };
        // a session that is gone left its note behind (killed, or
        // the machine went down): not standing, and the note goes
        let alive = unsafe { libc::kill(pid, 0) } == 0 && path.with_extension("sock").exists();
        if !alive {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        if field("inputs") != ours {
            continue;
        }
        // A session of another build is never this client's: say
        // so, the reason it stands beside the new one (a session of
        // an engine before 0.67 wrote no build into its note).
        let ours_build = engine_build();
        let why = match field("engine") {
            theirs if theirs == ours_build => {
                "a session is reused under the same options and from the same directory".to_string()
            }
            "" => format!(
                "that session is an earlier build of the engine (this client is \
                 {ours_build}), and a session answers the clients of its own build"
            ),
            theirs => format!(
                "that session is another build of the engine ({theirs}; this client is \
                 {ours_build}), and a session answers the clients of its own build"
            ),
        };
        eprintln!(
            "resident session: another one already stands over the same inputs (pid {pid}, \
             started in {} as: qua {}). This run starts a second, which reads the inputs \
             again; {why}. To end the first: kill {pid}",
            field("cwd"),
            field("args")
        );
    }
}

/// Client side: connect to the session (starting it if needed),
/// send the query, stream the result.
#[cfg(unix)]
#[cfg(feature = "adapters")]
fn resident_client(cli: &Cli, oc: &OutputCtx) -> anyhow::Result<()> {
    use std::io::Write as _;
    let sock = resident_socket(cli, oc)?;
    let mut stream = match std::os::unix::net::UnixStream::connect(&sock) {
        Ok(s) => s,
        // No live session. The server owns stale-socket cleanup
        // (removing here would race a concurrent client into
        // orphaning a daemon that just bound).
        Err(_) => {
            warn_of_standing_sessions(cli, &sock);
            spawn_resident(&sock)?
        }
    };
    // a client that speaks for a standing session names it (quai's
    // daemon executor): the server keeps that session's memory
    if let Some(name) = std::env::var("QUARB_RESIDENT_SESSION")
        .ok()
        .filter(|n| !n.is_empty() && n.len() <= 64 && !n.contains('\n'))
    {
        stream.write_all(format!("S {name}\n").as_bytes())?;
    }
    // Where this client's layer and its sidecar go: the files are
    // the client's, and the session it shares with another client
    // was started with that one's names, or with none.
    for (frame, file) in [
        ("P", cli.prov.as_ref().and_then(|file| file.as_deref())),
        ("M", cli.prov_meta.as_deref()),
    ] {
        if let Some(file) = file {
            let name = std::os::unix::ffi::OsStrExt::as_bytes(file.as_os_str());
            stream.write_all(format!("{frame} {}\n", name.len()).as_bytes())?;
            stream.write_all(name)?;
        }
    }
    let q = cli.query.as_bytes();
    stream.write_all(format!("Q {}\n", q.len()).as_bytes())?;
    stream.write_all(q)?;
    stream.flush()?;
    let mut reader = std::io::BufReader::new(stream);
    let mut header = String::new();
    std::io::BufRead::read_line(&mut reader, &mut header)?;
    let mut parts = header.trim_end().split(' ');
    anyhow::ensure!(
        parts.next() == Some("R"),
        "bad session response: {header:?}"
    );
    let len: usize = parts
        .next()
        .and_then(|s| s.parse().ok())
        .context("bad session response length")?;
    let status: u8 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .context("bad session response status")?;
    // The diagnostics, when the server sent any (a fourth field).
    let dlen: usize = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut body = vec![0u8; len];
    std::io::Read::read_exact(&mut reader, &mut body)?;
    let mut diag = vec![0u8; dlen];
    if dlen > 0 {
        std::io::Read::read_exact(&mut reader, &mut diag)?;
    }
    // what the session told, painted here: the colour is this
    // client's, by its terminal and its `--color`
    let diag = painted_told(&diag);
    if status == 0 {
        std::io::stdout().write_all(&body)?;
        if dlen > 0 {
            std::io::stderr().write_all(&diag)?;
        }
        Ok(())
    } else {
        // what the session's run told before it failed
        if dlen > 0 {
            std::io::stderr().write_all(&diag)?;
        }
        // a refusal's own line is told as the one-off run tells it
        let text = String::from_utf8_lossy(&body).into_owned();
        if text.starts_with("error ") {
            return Err(Told(text).into());
        }
        anyhow::bail!("{text}");
    }
}

/// The lines a session told, their severity words painted as this
/// process paints its own diagnostics. A session sends its lines
/// plain, since it writes to no terminal, and they were printed as
/// they came: `--color=always` through a session painted nothing.
#[cfg(unix)]
#[cfg(feature = "adapters")]
fn painted_told(told: &[u8]) -> Vec<u8> {
    let paint = stderr_paint();
    if !paint.on {
        return told.to_vec();
    }
    let text = String::from_utf8_lossy(told);
    let mut out = String::with_capacity(text.len() + 16);
    for line in text.split_inclusive('\n') {
        let painted = [
            quarb::Severity::Error,
            quarb::Severity::Warning,
            quarb::Severity::Info,
            quarb::Severity::Debug,
        ]
        .into_iter()
        .find_map(|severity| {
            let word = severity.word();
            let rest = line.strip_prefix(word).filter(|r| r.starts_with(' '))?;
            let (pre, post) = paint.word(severity);
            Some(format!("{pre}{word}{post}{rest}"))
        });
        out.push_str(painted.as_deref().unwrap_or(line));
    }
    out.into_bytes()
}

/// Start the session daemon (this binary, same arguments, plus the
/// internal serve flag), detach it from the terminal, and wait for
/// its socket — the wait covers materialization, which for a large
/// tree is exactly the cost the session exists to amortize.
#[cfg(unix)]
#[cfg(feature = "adapters")]
fn spawn_resident(sock: &std::path::Path) -> anyhow::Result<std::os::unix::net::UnixStream> {
    use std::os::unix::process::CommandExt as _;
    let log = sock.with_extension("log");
    let logfile =
        std::fs::File::create(&log).with_context(|| format!("creating {}", log.display()))?;
    // The command as it starts again: its own file, or under a host
    // the host's program and what stands before the command's
    // arguments (`python -m quarb_full`).
    let (exe, before) = invocation::relaunch().context("resolving qua binary")?;
    let mut cmd = std::process::Command::new(exe);
    cmd.args(before);
    // The flag goes first: after a `--` in the user's arguments it
    // would be a path, and the child would be a client spawning its
    // own child, without end. The marker is the second lock.
    if std::env::var_os("QUARB_RESIDENT_CHILD").is_some() {
        anyhow::bail!("a resident session does not spawn a session of its own");
    }
    cmd.arg("--resident-serve")
        .args(invocation::args_os().into_iter().skip(1))
        .env("QUARB_RESIDENT_CHILD", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::from(logfile));
    // A session of its own: survives this client and its terminal.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn().context("starting resident session")?;
    eprintln!(
        "resident session starting (first query pays materialization; \
         log: {})",
        log.display()
    );
    let started = std::time::Instant::now();
    let mut last_note = 0u64;
    // The socket is looked for at short intervals first, doubling up
    // to 200 ms: a session over a small input stands within
    // milliseconds, and a flat 200 ms was most of its first answer.
    let mut nap = std::time::Duration::from_millis(2);
    loop {
        if let Ok(s) = std::os::unix::net::UnixStream::connect(sock) {
            return Ok(s);
        }
        if let Some(status) = child.try_wait()? {
            // A clean exit can mean our spawn lost a race and
            // deferred to an already-live session — connect to it.
            if let Ok(s) = std::os::unix::net::UnixStream::connect(sock) {
                return Ok(s);
            }
            let tail = std::fs::read_to_string(&log).unwrap_or_default();
            let tail = tail.lines().rev().take(5).collect::<Vec<_>>();
            anyhow::bail!(
                "resident session exited ({status}) before binding its socket:\n{}",
                tail.into_iter().rev().collect::<Vec<_>>().join("\n")
            );
        }
        let elapsed = started.elapsed().as_secs();
        if elapsed >= last_note + 15 {
            eprintln!("  … materializing ({elapsed}s)");
            last_note = elapsed;
        }
        std::thread::sleep(nap);
        nap = (nap * 2).min(std::time::Duration::from_millis(200));
    }
}

/// Wait until a client knocks at the session's socket, or until
/// `at_most` has passed (a second at the longest, so the idle time
/// is looked at again). The wait is the kernel's: a client is
/// accepted the moment it connects. (The loop napped 200 ms between
/// two looks at the socket, so a query that followed another waited
/// out the nap: every answer of a session took 0.2 s, whatever the
/// question, and a small input answered slower than with no session
/// at all.)
#[cfg(unix)]
#[cfg(feature = "adapters")]
fn wait_for_client(listener: &std::os::unix::net::UnixListener, at_most: std::time::Duration) {
    use std::os::fd::AsRawFd as _;
    let mut fd = libc::pollfd {
        fd: listener.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let ms = at_most.as_millis().clamp(1, 1000) as libc::c_int;
    // A signal that interrupts the wait, or an error, is the caller's
    // next look at the socket; an error that persists must not spin.
    if unsafe { libc::poll(&mut fd, 1, ms) } < 0
        && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted
    {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// The largest query frame a session accepts. Query text is typed
/// by a person; the cap only exists so a garbled length header
/// cannot make the daemon allocate gigabytes.
#[cfg(unix)]
#[cfg(feature = "adapters")]
const RESIDENT_MAX_QUERY: usize = 1 << 20;

/// The longest name of a file a client sends a session (a layer's,
/// a sidecar's): the longest path the system takes, and room beside.
#[cfg(unix)]
#[cfg(feature = "adapters")]
const RESIDENT_MAX_NAME: usize = 1 << 16;

/// Server side: bind the socket and answer queries against the
/// standing adapter until the idle TTL expires. Queries run
/// serially; each failure answers that client and the session
/// lives on.
#[cfg(unix)]
#[cfg(feature = "adapters")]
fn resident_serve_loop<A: ArborAdapter>(
    adapter: &A,
    render: impl Fn(NodeId) -> String,
    sock: &std::path::Path,
    ttl: u64,
    now_pinned: bool,
    sources: Option<&str>,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    use std::io::Write as _;
    // Clients can vanish mid-response (Ctrl-C, a closed pipe on
    // their stdout): the write then raises SIGPIPE, and the SIG_DFL
    // disposition cli_main restores (right for the one-shot filter)
    // would kill the whole session — and its materialization — with
    // it. Ignore it here; the write fails with EPIPE instead, which
    // the per-client `let _ =` absorbs.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
    // Exclusive bind. When the path is taken, probe it: a live
    // daemon answering means another spawn won the race — defer to
    // it and exit, instead of unbinding it and idling as an
    // unreachable copy of the (possibly huge) materialization.
    // Only a dead socket (connect refused) is stale and removable.
    let listener = match std::os::unix::net::UnixListener::bind(sock) {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            if std::os::unix::net::UnixStream::connect(sock).is_ok() {
                eprintln!("resident session already live; deferring to it");
                return Ok(());
            }
            let _ = std::fs::remove_file(sock);
            std::os::unix::net::UnixListener::bind(sock)
                .with_context(|| format!("binding {}", sock.display()))?
        }
        Err(e) => return Err(e).with_context(|| format!("binding {}", sock.display())),
    };
    // Belt over the 0700 directory: the socket itself is private.
    let _ = std::fs::set_permissions(sock, {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::Permissions::from_mode(0o600)
    });
    // What this session is, for a client about to start another over
    // the same inputs.
    let note = sock.with_extension("session");
    if let Some(text) = RESIDENT_NOTE.with(|n| n.borrow_mut().take()) {
        let _ = std::fs::write(&note, text);
        let _ = std::fs::set_permissions(&note, {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::Permissions::from_mode(0o600)
        });
    }
    listener.set_nonblocking(true)?;
    let mut idle = std::time::Instant::now();
    // The settings and the memory a client's session begins with:
    // the session's own as it was started. One store served every
    // client, so one client's `session(--pretty=always)` or
    // `| ,name` reached the next for the session's half hour (ruling
    // 2026-11-23: each client a session of its own, the loaded data
    // shared; a client that names itself keeps one memory).
    let started = oc.session.borrow().clone();
    let mut named: std::collections::HashMap<String, quarb::SessionMemory> =
        std::collections::HashMap::new();
    loop {
        match listener.accept() {
            Ok((mut conn, _)) => {
                idle = std::time::Instant::now();
                conn.set_nonblocking(false)?;
                // A stalled client (stopped, wedged) must not hang
                // the serial loop past the TTL's reach.
                let _ = conn.set_read_timeout(Some(std::time::Duration::from_secs(30)));
                let _ = conn.set_write_timeout(Some(std::time::Duration::from_secs(30)));
                let mut reader = std::io::BufReader::new(conn.try_clone()?);
                let mut header = String::new();
                if std::io::BufRead::read_line(&mut reader, &mut header).is_err() {
                    continue;
                }
                // `S NAME`: the client names the session it speaks
                // for, and keeps that session's memory from line to
                // line; a client that names none has a session of
                // its own for this one query.
                let client = match header.trim_end().strip_prefix("S ") {
                    Some(name) if !name.is_empty() && name.len() <= 64 => {
                        let name = name.to_string();
                        header.clear();
                        if std::io::BufRead::read_line(&mut reader, &mut header).is_err() {
                            continue;
                        }
                        Some(name)
                    }
                    _ => None,
                };
                let session = match client {
                    Some(name) => named
                        .entry(name)
                        .or_insert_with(|| {
                            std::rc::Rc::new(std::cell::RefCell::new(started.clone()))
                        })
                        .clone(),
                    None => std::rc::Rc::new(std::cell::RefCell::new(started.clone())),
                };
                // `P LEN` and `M LEN`, each with a name of that
                // many bytes after its line: the files this client's
                // layer and its sidecar are written to.
                let mut files: [Option<PathBuf>; 2] = [None, None];
                let mut framed = true;
                loop {
                    let line = header.trim_end();
                    let (slot, len) = match (line.strip_prefix("P "), line.strip_prefix("M ")) {
                        (Some(len), _) => (0, len),
                        (_, Some(len)) => (1, len),
                        _ => break,
                    };
                    let Some(len) = len
                        .parse::<usize>()
                        .ok()
                        .filter(|n| *n <= RESIDENT_MAX_NAME)
                    else {
                        framed = false;
                        break;
                    };
                    let mut name = vec![0u8; len];
                    if std::io::Read::read_exact(&mut reader, &mut name).is_err() {
                        framed = false;
                        break;
                    }
                    files[slot] = Some(PathBuf::from(
                        <std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(name),
                    ));
                    header.clear();
                    if std::io::BufRead::read_line(&mut reader, &mut header).is_err() {
                        framed = false;
                        break;
                    }
                }
                if !framed {
                    continue;
                }
                let [prov_file, prov_meta] = files;
                let len: usize = match header
                    .trim_end()
                    .strip_prefix("Q ")
                    .and_then(|s| s.parse().ok())
                {
                    Some(n) if n <= RESIDENT_MAX_QUERY => n,
                    Some(_) => {
                        let msg = b"query exceeds the resident frame limit";
                        let _ = conn.write_all(format!("R {} 1\n", msg.len()).as_bytes());
                        let _ = conn.write_all(msg);
                        continue;
                    }
                    None => continue,
                };
                let mut qbytes = vec![0u8; len];
                if std::io::Read::read_exact(&mut reader, &mut qbytes).is_err() {
                    continue;
                }
                let query = String::from_utf8_lossy(&qbytes).into_owned();
                // The output command is each query's own: taken off
                // and reset here, never inherited from the last.
                let (query, copy) = take_copy(&query);
                let (query, encoding) = match take_output_encoding(&query) {
                    Ok(q) => q,
                    Err(e) => {
                        // (as the line the one-off run prints for
                        // it, the refusal below: this return sent
                        // the bare message, and the client printed
                        // `Error: parse error: encoding: …` with no
                        // code. The review of 2026-12-17, frontends
                        // B10.)
                        let body = told_line(&e)
                            .unwrap_or_else(|| format!("{e:#}"))
                            .into_bytes();
                        let _ = conn.write_all(format!("R {} 1\n", body.len()).as_bytes());
                        let _ = conn.write_all(&body);
                        continue;
                    }
                };
                // A source that can move under the session looks
                // again before each query (a git repository at its
                // refs): the query answers it as it stands.
                adapter.refresh();
                // Each query is its own invocation instant unless
                // the session was pinned with --now.
                let mut now = oc.now;
                if !now_pinned {
                    let since = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default();
                    now = (since.as_secs() as i64, since.subsec_nanos());
                    quarb::set_invocation_instant(now.0, now.1);
                }
                let per_query = OutputCtx {
                    encoding,
                    copy,
                    now,
                    session,
                    // the files this client named, and none where
                    // it named none: the session's own are those of
                    // the client that started it
                    prov_file,
                    prov_meta,
                    ..oc.clone()
                };
                DIAG_SINK.with(|s| *s.borrow_mut() = Some(Vec::new()));
                let (result, output) = with_stdout_capture(|| {
                    // (with the sources' text, as the one-off run
                    // is handed it: every query ran with none, so a
                    // layer written through a session had an empty
                    // table of mounts beside entries that name a
                    // mount, `"source": "x"` and `"mounts": {}`. The
                    // review of 2026-12-17, frontends B10.)
                    let r = run_wrapped(&query, adapter, &render, sources, &per_query);
                    per_query.flush_notes();
                    r
                });
                let diag_lines = DIAG_SINK
                    .with(|s| s.borrow_mut().take())
                    .unwrap_or_default();
                // A refusal is sent as the line the one-off run
                // prints for it, the code, the site and the door to
                // its remedy (the bare message was sent, and the
                // client printed `Error: parse error: …`).
                let (status, body) = match result {
                    Ok(()) => (0u8, output),
                    Err(e) => (
                        1u8,
                        told_line(&e)
                            .unwrap_or_else(|| format!("{e:#}"))
                            .into_bytes(),
                    ),
                };
                // The diagnostics follow the body, their length a
                // fourth field of the header (absent = none).
                let diag: Vec<u8> = diag_lines
                    .iter()
                    .flat_map(|l| format!("{l}\n").into_bytes())
                    .collect();
                let _ = conn
                    .write_all(format!("R {} {} {}\n", body.len(), status, diag.len()).as_bytes());
                let _ = conn.write_all(&body);
                let _ = conn.write_all(&diag);
                let _ = conn.flush();
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if idle.elapsed().as_secs() >= ttl {
                    break;
                }
                let left = std::time::Duration::from_secs(ttl).saturating_sub(idle.elapsed());
                wait_for_client(&listener, left);
            }
            Err(e) => {
                eprintln!("resident session accept error: {e}");
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
    }
    let _ = std::fs::remove_file(sock);
    let _ = std::fs::remove_file(&note);
    Ok(())
}

#[cfg(feature = "adapters")]
use quarb::diagnostic::{DELEGATED, LENIENT_TRANSLATION, PLAN, PUSHED};
/// The codes the tool itself raises, named in the engine's list
/// with every other (`quarb::diagnostic`): the planner's account
/// (what was pushed to a source, what a source answered natively;
/// what stayed with the engine goes under the word of its reason,
/// `SORT_NOT_PUSHED` and its kin), the locale in force and a locale
/// tag without rules, an external reference the run left
/// unresolved, a reading a mount declined, a lenient translation,
/// and the debug codes of the plan a source was handed and the
/// mount a query ran over.
use quarb::diagnostic::{LOCALE, LOCALE_UNKNOWN, MOUNT, READING, UNRESOLVED};

thread_local! {
    /// The diagnostics the tool itself raises around a run — the
    /// planner's infos, the locale layer's — kept until the run's
    /// report drains them in front of the engine's own, or the
    /// flush after a run the engine never saw (a plan answered by
    /// the source).
    static NOTES: std::cell::RefCell<Vec<quarb::Diagnostic>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Whether debug notes are raised at all: the level asked for
    /// them (spec: Diagnostics, the debug licence).
    static DEBUG_NOTES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `--fail-on-warning` (the user's ruling of 2026-11-25: a switch
/// that makes a warning a failing exit status): whether the switch
/// is on, and whether a warning was raised, noted where the
/// diagnostics are reported ([`raised`]) whatever level shows them.
static FAIL_ON_WARNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A diagnostic the tool is about to report was raised.
fn raised(d: &quarb::Diagnostic) {
    if matches!(d.severity, quarb::Severity::Warning) {
        WARNED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// The end of a run that answered, under `--fail-on-warning`: status
/// 3 where a warning was raised. What the run wrote is flushed
/// first, the program ending itself as the teller of an error does.
fn fail_on_warning() {
    use std::io::Write as _;
    use std::sync::atomic::Ordering::Relaxed;
    if FAIL_ON_WARNING.load(Relaxed) && WARNED.load(Relaxed) {
        std::io::stdout().flush().ok();
        std::io::stderr().flush().ok();
        std::process::exit(3);
    }
}

fn note(d: quarb::Diagnostic) {
    NOTES.with(|n| n.borrow_mut().push(d));
}

fn note_info(code: &str, site: impl Into<String>, message: impl Into<String>) {
    note(quarb::Diagnostic::info(code, site, message));
}

fn note_warning(code: &str, site: impl Into<String>, message: impl Into<String>) {
    note(quarb::Diagnostic::warning(code, site, message));
}

/// A debug note, its message built only when the level asks.
fn note_debug(code: &str, site: impl Into<String>, message: impl FnOnce() -> String) {
    if DEBUG_NOTES.with(|d| d.get()) {
        note(quarb::Diagnostic::new(
            quarb::Severity::Debug,
            code,
            site,
            message(),
        ));
    }
}

fn take_notes() -> Vec<quarb::Diagnostic> {
    NOTES.with(|n| std::mem::take(&mut *n.borrow_mut()))
}

thread_local! {
    /// The resident server's diagnostics sink: while set, a run's
    /// diagnostics collect here (as the lines a terminal would
    /// print) instead of going to the server's stderr, and ride the
    /// reply to the client, which prints them on its own stderr.
    static DIAG_SINK: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// Run `f` with stdout captured to a byte buffer (fd-level, so the
/// existing print-based output paths need no plumbing, and
/// non-UTF-8 output survives verbatim). Queries in a session run
/// serially, which keeps the fd dance safe.
#[cfg(unix)]
#[cfg(feature = "adapters")]
fn with_stdout_capture<R>(f: impl FnOnce() -> R) -> (R, Vec<u8>) {
    use std::io::{Read as _, Seek as _, Write as _};
    use std::os::fd::AsRawFd as _;
    let _ = std::io::stdout().flush();
    let mut tmp = match tempfile_in_temp() {
        Ok(t) => t,
        Err(_) => return (f(), Vec::new()),
    };
    let saved = unsafe { libc::dup(1) };
    if saved < 0 {
        return (f(), Vec::new());
    }
    unsafe { libc::dup2(tmp.as_raw_fd(), 1) };
    let r = f();
    let _ = std::io::stdout().flush();
    unsafe {
        libc::dup2(saved, 1);
        libc::close(saved);
    }
    let mut out = Vec::new();
    let _ = tmp.seek(std::io::SeekFrom::Start(0));
    let _ = tmp.read_to_end(&mut out);
    (r, out)
}

/// An anonymous scratch file for the capture (unlinked at once).
#[cfg(unix)]
#[cfg(feature = "adapters")]
fn tempfile_in_temp() -> std::io::Result<std::fs::File> {
    let path = std::env::temp_dir().join(format!(
        "quarb-capture-{}-{:x}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0)
    ));
    let f = std::fs::OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&path)?;
    let _ = std::fs::remove_file(&path);
    Ok(f)
}

#[cfg(feature = "adapters")]
impl Cli {
    /// An input's mount name and target, where it has a name: the
    /// name a model's statement gave it, as written, else the
    /// command line's `NAME=TARGET`.
    fn alias(&self, p: &Path) -> Option<(String, PathBuf)> {
        self.stated
            .get(p)
            .cloned()
            .or_else(|| quarb_open::split_alias(p))
    }
}

/// The plan against the inputs' catalogs, before any is opened:
/// printed under --plan (`true`: handled); refused under a --budget
/// it exceeds; else `false`, and the inputs open as usual (the run
/// checks the budget again on the opened adapters' own estimates).
/// `false` too when an input has no catalog — a database, a
/// service — since its plan is the opened adapter's to price.
#[cfg(feature = "adapters")]
fn preflight(cli: &Cli, query: &str, oc: &OutputCtx) -> anyhow::Result<bool> {
    let split_alias = |p: &Path| cli.alias(p);
    let cap = oc.budget.as_ref().map_or(quarb::Cap::NONE, |b| b.cap());
    // A directory is priced as the run will walk it: the same hidden
    // and ignore rules, so the plan counts the files the mount
    // exposes and no others.
    let seen = quarb_fs::FsOptions {
        hidden: cli.hidden,
        respect_ignore: !cli.no_ignore,
    };
    let mut catalogs = Vec::new();
    for (i, p) in cli.paths.iter().enumerate() {
        let (name, target) = match split_alias(p) {
            Some(alias) => alias,
            None => (input_name(p, i), p.clone()),
        };
        let t = target.to_string_lossy().into_owned();
        if quarb_open::catalog_seen(&t, cap, seen).is_none() {
            return Ok(false);
        }
        let lookup: quarb::CatalogLookup =
            Box::new(move |ask| quarb_open::catalog_for_seen(&t, ask, seen));
        catalogs.push((name, target.display().to_string(), lookup));
    }
    if catalogs.is_empty() {
        return Ok(false);
    }
    let run = oc.run_opts();
    let defs = quarb::Defs::default();
    let plan = if catalogs.len() >= 2 || cli.paths.iter().any(|p| split_alias(p).is_some()) {
        let mut m = MountAdapter::new(Vec::new());
        for (name, target, lookup) in catalogs {
            m.declare(Latent {
                name,
                target: Some(target),
                opener: Box::new(|| Err("planned, not opened".into())),
                catalog: Some(lookup),
            })
            .map_err(|e| anyhow::anyhow!("mount: {e}"))?;
        }
        let q = quarb::Query::parse_with(query, &defs, &m, &run)?;
        match &oc.budget {
            Some(b) => q.plan_within(&m, b),
            None => q.plan(&m),
        }
    } else {
        let a = quarb::Unopened(catalogs.pop().expect("one input").2);
        let q = quarb::Query::parse_with(query, &defs, &a, &run)?;
        match &oc.budget {
            Some(b) => q.plan_within(&a, b),
            None => q.plan(&a),
        }
    };
    if oc.plan {
        print!("{}", plan.to_kaiv(query));
        return Ok(true);
    }
    // A definite excess refuses here; what the catalogs leave
    // unknown or unbounded is the opened adapters' to price, so a
    // strict budget names the bound the walk reached, as a lenient
    // one does.
    if let Some(budget) = &oc.budget
        && let Some(why) = budget.exceeded_before_opening(&plan)
    {
        return Err(quarb::QuarbError::refused(why).into());
    }
    Ok(false)
}

/// `man LIB` and `man LIB:name` for a command library linked into
/// this binary: the library's requirement and the commands it
/// declares, or one command's signature with what its operands and
/// options say of themselves (a wrapped package's defaults among
/// them). `None` where the word names no linked library, or the
/// language's inventory has the page (the graph library's rows).
///
/// The commands of a library that wraps a package showed their
/// signature only through a refusal and their defaults nowhere:
/// `man sp:describe` was "no command 'sp:describe'; the nearest:
/// describe" (the articles' review of 2026-11-26, A33).
fn library_page(args: &[&str]) -> Option<Result<String, String>> {
    use quarb::library::Pipe;
    let words: Vec<&str> = args.iter().copied().filter(|a| *a != "--ru").collect();
    let [word] = words.as_slice() else {
        return None;
    };
    let (prefix, name) = match word.split_once(':') {
        Some((prefix, name)) => (prefix, Some(name)),
        None => (*word, None),
    };
    let libraries = linked_libraries();
    let lib = libraries.iter().find(|l| l.prefix() == prefix)?;
    // the inventory's own page wins where it has one
    if quarb::man::man(&[word]).is_ok() {
        return None;
    }
    let requires = match lib.requirements() {
        [] => String::new(),
        packages => format!(" (requires {})", packages.join(", ")),
    };
    let row = |s: &mut String, label: &str, text: &str| {
        if !text.is_empty() {
            s.push_str(&format!("  {label:<9} {text}\n"));
        }
    };
    let Some(name) = name else {
        let mut s = format!("{prefix} — a command library{requires}\n");
        let declared = lib.commands();
        let width = declared.iter().map(|c| c.name.len()).max().unwrap_or(0) + prefix.len() + 1;
        for c in declared {
            let written = format!("{prefix}:{}", c.name);
            s.push_str(&format!("  {written:<width$}  {}\n", c.doc));
        }
        row(
            &mut s,
            "note",
            &match lib.wraps() {
                Some(package) => format!(
                    "'man {prefix}:NAME' prints a command's page; every other function of \
                     the package {package} is a command under its own name, and its page is \
                     the signature the package declares"
                ),
                None => format!("'man {prefix}:NAME' prints a command's page"),
            },
        );
        return Some(Ok(s.trim_end().to_string()));
    };
    if let Err(why) = lib.available() {
        return Some(Err(format!("library '{prefix}' is not usable here: {why}")));
    }
    let syn = match lib.resolve(name) {
        Ok(syn) => syn,
        Err(why) => return Some(Err(why)),
    };
    let line = if syn.doc.is_empty() {
        format!("a command of the library '{prefix}'")
    } else {
        syn.doc.to_string()
    };
    let mut s = format!("{prefix}:{name} — {line}\n");
    row(&mut s, "synopsis", &syn.render(prefix));
    row(
        &mut s,
        "pipes",
        match syn.pipes {
            Pipe::Plain => "|",
            Pipe::Agg => "@|",
            Pipe::Both => "| @|",
        },
    );
    let said = |name: &str, doc: &str| match doc {
        "" => name.to_string(),
        doc => format!("{name}: {doc}"),
    };
    let operands: Vec<String> = syn
        .operands
        .iter()
        .filter(|o| o.name != "...")
        .map(|o| said(o.name, o.doc))
        .collect();
    row(&mut s, "operands", &operands.join("; "));
    let options: Vec<String> = syn
        .options
        .iter()
        .filter(|o| o.long != "*")
        .map(|o| said(&format!("--{}", o.long), o.doc))
        .collect();
    row(&mut s, "options", &options.join("; "));
    row(&mut s, "library", &format!("{prefix}{requires}"));
    Some(Ok(s.trim_end().to_string()))
}

/// The command libraries compiled into this binary, by feature.
pub fn linked_libraries() -> Vec<std::sync::Arc<dyn quarb::CommandLibrary>> {
    #[allow(unused_mut)]
    let mut libraries: Vec<std::sync::Arc<dyn quarb::CommandLibrary>> = Vec::new();
    #[cfg(feature = "morph")]
    libraries.push(std::sync::Arc::new(quarb_lib_morph::Morph));
    #[cfg(feature = "scipy")]
    libraries.push(std::sync::Arc::new(quarb_lib_scipy::Scipy));
    #[cfg(feature = "sklearn")]
    libraries.push(std::sync::Arc::new(quarb_lib_sklearn::Sklearn));
    #[cfg(feature = "numpy")]
    libraries.push(std::sync::Arc::new(quarb_lib_numpy::Numpy));
    #[cfg(feature = "pandas")]
    libraries.push(std::sync::Arc::new(quarb_lib_pandas::Pandas));
    libraries
}

type BoundModules = Vec<std::sync::Arc<dyn quarb::CommandLibrary>>;

/// The command libraries a session runs with: the linked ones, and
/// every `python:` mount bound as one under its alias (the module
/// imported now, so one that does not import refuses before any
/// query). An alias that is a linked library's prefix refuses. The
/// one binding qua and quai share.
pub fn session_libraries(
    environments: &[quarb::Environment],
) -> anyhow::Result<Vec<std::sync::Arc<dyn quarb::CommandLibrary>>> {
    let mut libraries = linked_libraries();
    for e in environments {
        if libraries.iter().any(|l| l.prefix() == e.alias) {
            anyhow::bail!(
                "'{}' is the prefix of a linked command library; an environment takes \
                 another alias",
                e.alias
            );
        }
        if e.kind == quarb::EnvKind::Python {
            libraries.push(python_environment(e)?);
        }
    }
    Ok(libraries)
}

/// Take the environment mounts off the inputs: `go=exec:~/go/bin`,
/// `sh=shell:`, `py=python:./helpers.py`. A `shell:` mount opens the
/// shell gate (`--allow-shell`, retired, refuses naming it). Two
/// environments may not share an alias. A
/// `python:` mount imports its module here and binds it as a
/// command library under the alias, the second value.
fn take_environments(cli: &mut Cli) -> anyhow::Result<(Vec<quarb::Environment>, BoundModules)> {
    let mut environments: Vec<quarb::Environment> = Vec::new();
    let mut kept = Vec::new();
    for p in std::mem::take(&mut cli.paths) {
        match quarb::Environment::parse_mount(&p.to_string_lossy()) {
            // a source: `NAME=TARGET` under a name no bare path step
            // spells is refused here, by name (it mounted, and
            // `/a--b/…` never reached it)
            None => {
                // a path that is no text (bytes no encoding reads)
                // is a path and nothing else
                let Some(written) = p.to_str() else {
                    kept.push(p);
                    continue;
                };
                if let Some(e) = quarb::refused_mount_name(written) {
                    return Err(e.with_site("mount").into());
                }
                // the mount string is read once, here, by its text
                // alone, and handed on in the form that reads back
                // as it was read
                // (the calculator's build opens no source, and has
                // no opener to ask what stands before a colon)
                #[cfg(feature = "adapters")]
                kept.push(PathBuf::from(
                    quarb_open::read_mount_string(written)?.raw_text(),
                ));
                #[cfg(not(feature = "adapters"))]
                kept.push(PathBuf::from(written));
            }
            Some(Ok(e)) => {
                if environments.iter().any(|x| x.alias == e.alias) {
                    anyhow::bail!(
                        "two environments mounted as '{}'; give each its own alias",
                        e.alias
                    );
                }
                environments.push(e);
            }
            // the engine's refusal of the argument keeps its type on
            // the way up, so it is told under its code, at the site
            // it is raised for: `error SYNTAX (mount): …`
            Some(Err(e)) => return Err(e.with_site("mount").into()),
        }
    }
    // The python: mounts bound as libraries, beside the linked ones.
    let mounted: BoundModules = session_libraries(&environments)?
        .into_iter()
        .filter(|l| environments.iter().any(|e| e.alias == l.prefix()))
        .collect();
    cli.paths = kept;
    if cli.allow_shell {
        anyhow::bail!(
            "--allow-shell is retired: mount the shell, sh=shell:, and write sh:tr(a-z; A-Z)"
        );
    }
    // The shell gate (a corpus mount's `annotate=`) is the mount.
    if environments.iter().any(|e| e.kind == quarb::EnvKind::Shell) {
        cli.allow_shell = true;
    }
    Ok((environments, mounted))
}

/// A `python:` mount bound as a command library: the module
/// imported now, so a module that does not import refuses at the
/// mount, before any query.
#[cfg(feature = "python")]
fn python_environment(
    e: &quarb::Environment,
) -> anyhow::Result<std::sync::Arc<dyn quarb::CommandLibrary>> {
    let module = quarb_pyvalue::ModuleEnvironment::mount(&e.alias, &e.target)
        .map_err(|m| anyhow::anyhow!("{m}"))?;
    Ok(std::sync::Arc::new(module))
}

#[cfg(not(feature = "python"))]
fn python_environment(
    e: &quarb::Environment,
) -> anyhow::Result<std::sync::Arc<dyn quarb::CommandLibrary>> {
    anyhow::bail!(
        "'{}=python:{}': this build is without the python feature; build qua or quai with \
         `--features python` to mount a Python module",
        e.alias,
        e.target
    )
}

/// What an opener answered for a source of the command line or of a
/// model. Here the opener's error meets the tool: a source that
/// could not be opened, or could not be read as what its name or its
/// reading says, is told under its code, the mount named as it is
/// written, `error SOURCE_NOT_OPENED (mount): mount 'lib=nosuch.xlsx':
/// opening workbook nosuch.xlsx: …` ([`quarb_open::not_opened`]; the
/// user's ruling of 2026-12-22, L110: "agreed, (a)"). No query runs.
#[cfg(feature = "adapters")]
fn opened<T>(written: &Path, answered: anyhow::Result<T>) -> anyhow::Result<T> {
    answered.map_err(|e| quarb_open::not_opened(&written.display().to_string(), e))
}

/// What a reader answered for the document on standard input: one
/// that could not be read, or is not what it is read as, is a source
/// that could not be read, told under the same code, `error
/// SOURCE_NOT_OPENED (mount): standard input: parsing YAML: …`
/// ([`quarb_open::stdin_not_read`]; the documents' session's ruling
/// of 2026-12-23, the row naming standard input). It printed as the
/// plain `Error:` with its causes.
#[cfg(feature = "adapters")]
fn from_stdin<T>(answered: anyhow::Result<T>) -> anyhow::Result<T> {
    answered.map_err(quarb_open::stdin_not_read)
}

/// Run one query text against the CLI's inputs, printing results —
/// the whole adapter dispatch.
#[cfg(feature = "adapters")]
fn execute(cli: &Cli, query: &str, oc: &OutputCtx) -> anyhow::Result<()> {
    let split_alias = |p: &Path| cli.alias(p);
    // The offline switch (`QUARB_OFFLINE`), before anything is
    // opened or priced: the opener holds every mount to it, and the
    // doors this function opens itself (the relational stores, for
    // pushdown; the web level) are held to it here.
    for p in &cli.paths {
        if let Some(s) = p.to_str() {
            quarb_open::offline::gate(s)?;
        }
        if let Some((_, target)) = split_alias(p)
            && let Some(s) = target.to_str()
        {
            quarb_open::offline::gate(s)?;
        }
    }
    // The source boundary of this invocation's one target.
    let ctx = &SourceCtx::default();
    // `--expand` shows the query whole; otherwise the output command
    // comes off the end here, for the sink to apply.
    let (query, copy, encoding) = if cli.expand || cli.expand_1 {
        (query.to_string(), None, None)
    } else {
        let (query, copy) = take_copy(query);
        let (query, encoding) = take_output_encoding(&query)?;
        (query, copy, encoding)
    };
    let query = &query;
    let oc = &OutputCtx {
        encoding,
        copy,
        ..oc.clone()
    };
    // A refs document only means something to an adapter that
    // consumes it; passing one alongside targets that all ignore it
    // deserves a loud note, not silence.
    if cli.refs.is_some() {
        let consumes = |p: &PathBuf| {
            let target = split_alias(p).map(|(_, t)| t).unwrap_or_else(|| p.clone());
            is_sqlite(&target)
                || target
                    .to_str()
                    .is_some_and(|s| s.starts_with("firebase://"))
        };
        if !cli.paths.iter().any(consumes) {
            eprintln!(
                "qua: --refs: no target consumes a declared-references document \
                 (SQLite databases and firebase:// do); ignoring it"
            );
        }
    }
    // --plan and --budget price the inputs before paying to open
    // them, when each has a catalog (a file, an archive, a
    // directory). Anything else is priced once open, by its own
    // adapter.
    if (oc.plan || oc.budget.is_some()) && preflight(cli, query, oc)? {
        return Ok(());
    }
    // `--root PATH` is the sugar for one source (spec: Mounts, the
    // root option); several carry `?root=PATH` each.
    if cli.root.is_some() && cli.paths.len() != 1 {
        anyhow::bail!(
            "--root takes one mounted source; with several, write ?root=PATH on each target"
        );
    }
    // Several inputs are mounted as named children of one root; a
    // single `NAME=TARGET` input mounts too, so its name is real.
    if cli.paths.len() >= 2 || cli.paths.iter().any(|p| split_alias(p).is_some()) {
        let mut mounts: Vec<Mount> = Vec::new();
        let mut renders: Vec<Box<dyn Fn(NodeId) -> String>> = Vec::new();
        for (i, p) in cli.paths.iter().enumerate() {
            let (name, target) = match split_alias(p) {
                Some(alias) => alias,
                None => (input_name(p, i), p.clone()),
            };
            // Mounts are addressed by name, so two inputs sharing one
            // would silently union under it with no way to target
            // either — refuse rather than merge distinct sources.
            if let Some(at) = mounts.iter().position(|m| m.name == name) {
                let earlier = &cli.paths[at];
                return Err(quarb::mount_name_taken(
                    &p.display().to_string(),
                    &name,
                    &earlier.display().to_string(),
                    cli.stated.contains_key(earlier),
                )
                .into());
            }
            let Mounted {
                adapter, render, ..
            } = opened(p, open_mount(&target, &OpenOpts::from(cli)))?;
            mounts.push(Mount {
                name,
                target: Some(target.display().to_string()),
                adapter,
            });
            renders.push(render);
        }
        // (one mount string a line: the export declares each as
        // the source it names)
        let sources = cli
            .paths
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let adapter = MountAdapter::try_new(mounts).map_err(|e| anyhow::anyhow!("mount: {e}"))?;
        return run(
            query,
            &adapter,
            |n| match adapter.decode(n) {
                None => "/".to_string(),
                Some((m, inner)) => {
                    quarb_mount::mounted_locator(adapter.mount_name(m), &renders[m](inner))
                }
            },
            told_sources(cli, query, sources.as_str()),
            ctx,
            oc,
        );
    }
    // `--root PATH`, or `?root=PATH` on the one source: the subtree
    // mounted as the tree, through the mount path whatever the
    // source's kind (spec: Mounts, the root option). `?autounits` and
    // `?autounit=` take the same door (the convention wraps a mount).
    if let Some(p) = cli.paths.first()
        && let Some(target) = rooted_target(p, cli.root.as_deref()).or_else(|| units_target(p))
    {
        let src = target.display().to_string();
        let m = opened(p, open_mount(&target, &OpenOpts::from(cli)))?;
        return run(
            query,
            &m.adapter,
            |n| (m.render)(n),
            told_sources(cli, query, src.as_str()),
            ctx,
            oc,
        );
    }
    let path = match cli.paths.first() {
        Some(p) => Some(opened(p, take_encoding_option(p, ctx))?),
        None => None,
    };

    // A reader prefix or an adapter scheme that is not one of the
    // relational doors below opens through quarb-open, as every
    // front-end does; the relational doors stay typed for pushdown.
    if let Some(s) = path.as_ref().and_then(|p| p.to_str())
        && is_prefixed_target(s)
        && !is_relational_target(s)
        && !s.starts_with("web:")
    {
        let src = written_source(cli);
        let p = cli.paths.first().expect("a target");
        let m = opened(p, open_mount(p, &OpenOpts::from(cli)))?;
        return run(
            query,
            &m.adapter,
            |n| (m.render)(n),
            told_sources(cli, query, src.as_str()),
            ctx,
            oc,
        );
    }

    // The web level: a site — a directory of built pages or an
    // archive of them — as `/sites/<host>/pages/…`, each page
    // grafted at the text level on entry.
    if let Some(p) = &path
        && let Some(rest) = p.to_str().and_then(|s| s.strip_prefix("web:"))
        && !rest.is_empty()
    {
        let src = written_source(cli);
        let written = cli.paths.first().expect("a target");
        return match opened(written, web_level(rest, ctx))? {
            WebSite::Memory(adapter) => run(
                query,
                &adapter,
                |n| adapter.locator(n),
                told_sources(cli, query, src.as_str()),
                ctx,
                oc,
            ),
            WebSite::Sqlite(store) => run_web_store(cli, query, store, &src, ctx, oc),
            WebSite::Postgres(store) => run_web_store(cli, query, store, &src, ctx, oc),
        };
    }
    // A SQL Server database: mssql://USER:PASS@HOST[:PORT]/DB.
    // (The attribute of a Kùzu block removed on 2026-10-08 stood on
    // this statement, so the door was compiled only in a build with
    // Kùzu: in every other build `mssql://` fell to the last door
    // and answered by a scan of whole tables, with no plan, no
    // prefilter and no account.)
    if let Some(s) = path.as_ref().and_then(|p| p.to_str())
        && s.starts_with("mssql://")
    {
        return run_sql_source(&MssqlSource(s), cli, query, ctx, oc);
    }

    // An Oracle database: oracle://USER:PASS@HOST[:PORT]/SERVICE.
    if let Some(s) = path.as_ref().and_then(|p| p.to_str())
        && s.starts_with("oracle://")
    {
        return run_sql_source(&OracleSource(s), cli, query, ctx, oc);
    }

    // A BigQuery target connects and introspects the dataset.
    if let Some(s) = path.as_ref().and_then(|p| p.to_str())
        && s.starts_with("bigquery://")
    {
        return run_sql_source(&BigquerySource(s), cli, query, ctx, oc);
    }

    // Athena: the S3 datalake's query layer. Billed by bytes
    // scanned, so the same ladder as BigQuery: full pushdown,
    // else a filtered fetch, else the lazy scan.
    if let Some(s) = path.as_ref().and_then(|p| p.to_str())
        && s.starts_with("athena:")
    {
        return run_sql_source(&AthenaSource(s), cli, query, ctx, oc);
    }

    // A MySQL/MariaDB URL connects and introspects the database.
    if let Some(s) = path.as_ref().and_then(|p| p.to_str())
        && s.starts_with("mysql://")
    {
        return run_sql_source(&MysqlSource(s), cli, query, ctx, oc);
    }

    // A PostgreSQL connection string connects and materializes the
    // public schema (postgres:// / postgresql:// URL, or the
    // keyword form starting with host=).
    if let Some(s) = path.as_ref().and_then(|p| p.to_str())
        && is_pg_config(s)
    {
        return run_sql_source(&PostgresSource(s), cli, query, ctx, oc);
    }

    // DuckDB databases, by extension.
    if let Some(p) = &path
        && p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("duckdb") || e.eq_ignore_ascii_case("ddb"))
    {
        // (a database has no header's row: see the next door)
        if ctx.header_row_untaken() {
            return Err(SourceCtx::refuse_untaken_header_row(
                &p.display().to_string(),
            ));
        }
        let source = DuckdbSource {
            path: p,
            schema: ctx.schema(),
        };
        return run_sql_source(&source, cli, query, ctx, oc);
    }

    // SQLite databases are binary: dispatch before the text read
    // (by extension, or the 16-byte magic).
    if let Some(p) = &path
        && is_sqlite(p)
    {
        // (a SQLite file is one schema)
        if ctx.schema_untaken() {
            return Err(SourceCtx::refuse_untaken_schema(&p.display().to_string()));
        }
        // A database has no header's row, and `?headerrow=` on its
        // file is refused here as the opener refuses it for a source
        // under a name. The tool's own doors for a database's file
        // asked nothing of the option, so `fk.db?headerrow=2` was
        // answered and the option passed over, where `erp=fk.db?
        // headerrow=2` was refused (the tabular round's finding of
        // 2026-12-23).
        if ctx.header_row_untaken() {
            return Err(SourceCtx::refuse_untaken_header_row(
                &p.display().to_string(),
            ));
        }
        return run_sql_source(
            &SqliteSource {
                path: p,
                refs: &cli.refs,
            },
            cli,
            query,
            ctx,
            oc,
        );
    }

    // Everything else — a directory, a document by extension or
    // content, an archive, a workbook, source code, a kaiv file —
    // opens through quarb-open, the same door every front-end
    // mounts through.
    if path.is_some() {
        let src = written_source(cli);
        let p = cli.paths.first().expect("a target");
        let m = opened(p, open_mount(p, &OpenOpts::from(cli)))?;
        return run(
            query,
            &m.adapter,
            |n| (m.render)(n),
            told_sources(cli, query, src.as_str()),
            ctx,
            oc,
        );
    }

    // No target: the document comes down the pipe (or, with none,
    // an expression head runs as a calculator).
    let text = match &path {
        Some(_) => unreachable!("a target opened above"),
        // No target and no pipe: an expression-headed query runs as
        // a calculator against a bare root; anything that navigates
        // is refused loudly (silent emptiness would read as data).
        None if std::io::stdin().is_terminal() => {
            if !quarb::is_calculator(&cli.query) {
                // A query that fails to parse should say so — not
                // masquerade as a missing target — and say where, as
                // it does beside a source. (The place was dropped
                // here: `qua '= 3.7 | round >3'` ended at "unexpected
                // trailing input at '>'" with no source named and at
                // "(at character 15)" with one, and a query that
                // opens with an expression head is run with none.)
                parse_with_no_source(&cli.query)?;
                anyhow::bail!(
                    "no input: give a directory, a file, or pipe a document to \
                     stdin — an expression head '= expr' runs without one; a \
                     --model file opens its own sources with `mount NAME=TARGET;`"
                );
            }
            // The calculator: the bare root, the path `qc` runs.
            return calc_execute(query, cli.kaiv, oc);
        }
        None => from_stdin(read_prose(Path::new("-"), ctx))?,
    };
    // Strip a leading UTF-8 BOM (RFC 8259 permits ignoring it): it
    // otherwise breaks JSON parsing, since U+FEFF is not whitespace
    // so `trim_start` leaves it in place.
    let text = match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_owned(),
        None => text,
    };
    let kaiv = told_sources(cli, query, "stdin");
    // An empty pipe is no input: an expression head runs as the
    // calculator against the bare root, anything that navigates is
    // refused as with no input at all.
    if text.trim().is_empty() {
        if quarb::is_calculator(&cli.query) {
            return calc_execute(query, cli.kaiv, oc);
        }
        parse_with_no_source(&cli.query)?;
        anyhow::bail!(
            "no input: standard input is empty — give a directory, a file, or pipe a document; \
             an expression head '= expr' runs without one"
        );
    }
    // Standard input is read as JSON by default and never sniffed
    // (spec: Grafting; the qua chapter): a notation flag names
    // anything else.
    let notation = stdin_notation(cli)?;
    stdin_dispatch(&notation, &text, query, kaiv, ctx, oc)
}

/// `--format NAME`, or a flag that names a notation, beside a text
/// reading of standard input, `text:-` or `koine:-`: the flag says
/// what the document on standard input is, and the reading takes it
/// as its target's `?format=` where the mount string names none.
/// (`--markdown` beside `text:-` changed nothing, and the document
/// was read as plain prose.) `corpus:` and `lit:` take `format=` for
/// what they read alone and are handed none.
#[cfg(feature = "adapters")]
fn format_flag_to_readings(cli: &mut Cli) -> anyhow::Result<()> {
    let flagged = cli.stdin_format.is_some()
        || cli.in_yaml
        || cli.in_toml
        || cli.in_xml
        || cli.in_html
        || cli.in_markdown
        || cli.in_text
        || cli.in_fb2;
    if !flagged {
        return Ok(());
    }
    let notation = stdin_notation(cli)?;
    for p in &mut cli.paths {
        if let Some(with) = p
            .to_str()
            .and_then(|written| reading_of_stdin_with_format(written, &notation))
        {
            *p = PathBuf::from(with);
        }
    }
    Ok(())
}

/// A mount string that reads standard input under a text reading,
/// `text:-` or `t=koine:-?notes=mounted`, with `format=NOTATION`
/// among its options. `None` for a string that names a format
/// itself, and for any other target.
#[cfg(feature = "adapters")]
fn reading_of_stdin_with_format(written: &str, notation: &str) -> Option<String> {
    let (opening, rest) = written.split_once(':')?;
    let reading = opening.rsplit('=').next()?;
    if !matches!(reading, "text" | "koine") {
        return None;
    }
    let (target, options) = match rest.split_once('?') {
        Some((target, options)) => (target, Some(options)),
        None => (rest, None),
    };
    if target != "-" {
        return None;
    }
    let names_one = |options: &str| {
        options
            .split('&')
            .any(|pair| pair == "format" || pair.starts_with("format="))
    };
    Some(match options {
        Some(options) if names_one(options) => return None,
        Some("") => format!("{written}format={notation}"),
        Some(_) => format!("{written}&format={notation}"),
        None => format!("{written}?format={notation}"),
    })
}

/// The notation the flags name for standard input: `--format NAME`
/// or one of the direct flags, JSON without any; two at once are
/// refused.
#[cfg(feature = "adapters")]
fn stdin_notation(cli: &Cli) -> anyhow::Result<String> {
    let direct: Vec<&str> = [
        (cli.in_yaml, "yaml"),
        (cli.in_toml, "toml"),
        (cli.in_xml, "xml"),
        (cli.in_html, "html"),
        (cli.in_markdown, "markdown"),
        (cli.in_text, "text"),
        (cli.in_fb2, "fb2"),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, n)| n)
    .collect();
    anyhow::ensure!(
        direct.len() <= 1,
        "standard input has one notation: --{} and --{} name two",
        direct[0],
        direct[1]
    );
    Ok(match (&cli.stdin_format, direct.first()) {
        // the extension synonyms read as their notation (the
        // calculator profile has no compose crate to ask)
        (Some(f), _) => match f.trim().to_ascii_lowercase().as_str() {
            "yml" => "yaml".to_string(),
            "md" => "markdown".to_string(),
            "ndjson" => "jsonl".to_string(),
            "txt" | "plain" => "text".to_string(),
            "htm" => "html".to_string(),
            // a source language's long name is its word
            "rust" => "rs".to_string(),
            "python" => "py".to_string(),
            "javascript" => "js".to_string(),
            other => other.to_string(),
        },
        (None, Some(n)) => n.to_string(),
        (None, None) => "json".to_string(),
    })
}

/// Run `query` over standard input read as `notation`.
#[cfg(feature = "adapters")]
fn stdin_dispatch(
    notation: &str,
    text: &str,
    query: &str,
    kaiv: Option<&str>,
    ctx: &SourceCtx,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    match notation {
        "json" => {
            let adapter = from_stdin(JsonAdapter::parse(text).with_context(|| {
                "parsing standard input as JSON (its default notation; --format NAME or \
                 --yaml, --xml, --html, --text … name another)"
            }))?;
            run(query, &adapter, |n| adapter.pointer(n), kaiv, ctx, oc)
        }
        "jsonl" => {
            let adapter = from_stdin(JsonAdapter::parse_lines(text).context("parsing JSON Lines"))?;
            run(query, &adapter, |n| adapter.pointer(n), kaiv, ctx, oc)
        }
        "yaml" => {
            let adapter = from_stdin(quarb_yaml::parse(text).context("parsing YAML"))?;
            run(query, &adapter, |n| adapter.pointer(n), kaiv, ctx, oc)
        }
        "toml" => {
            let adapter = from_stdin(quarb_toml::parse(text).context("parsing TOML"))?;
            run(query, &adapter, |n| adapter.pointer(n), kaiv, ctx, oc)
        }
        "xml" => {
            let adapter = from_stdin(XmlAdapter::parse(text).context("parsing XML"))?;
            run(query, &adapter, |n| adapter.locator(n), kaiv, ctx, oc)
        }
        "html" => {
            let adapter = HtmlAdapter::parse(text);
            run(query, &adapter, |n| adapter.locator(n), kaiv, ctx, oc)
        }
        "markdown" => {
            let adapter = quarb_markdown::parse(text);
            run(query, &adapter, |n| adapter.locator(n), kaiv, ctx, oc)
        }
        "text" => {
            let adapter = quarb_text::TextModel::parse_plain(text);
            run(query, &adapter, |n| adapter.locator(n), kaiv, ctx, oc)
        }
        "csv" | "tsv" => {
            let delim = if notation == "csv" { b',' } else { b'\t' };
            let adapter = from_stdin(
                CsvAdapter::parse_declared(text, delim, ctx.csv()).context("parsing CSV"),
            )?;
            run(query, &adapter, |n| adapter.locator(n), kaiv, ctx, oc)
        }
        "fb2" => {
            let adapter = from_stdin(
                quarb_text_koine::parse_xml_as(text, "fb2")
                    .map_err(|e| anyhow::anyhow!("reading FictionBook: {e}")),
            )?;
            run(query, &adapter, |n| adapter.locator(n), kaiv, ctx, oc)
        }
        "conllu" | "conllup" => {
            let adapter = from_stdin(
                quarb_text::TextModel::parse_conllu_text(text)
                    .map_err(|e| anyhow::anyhow!("reading CoNLL-U: {e}")),
            )?;
            run(query, &adapter, |n| adapter.locator(n), kaiv, ctx, oc)
        }
        "quarb" => {
            let adapter = quarb::reflect::QueryArbor::parse(text).context("parsing Quarb query")?;
            run(query, &adapter, |n| adapter.locator(n), kaiv, ctx, oc)
        }
        "kaiv" | "daiv" | "raiv" => {
            let adapter = from_stdin(parse_kaiv_ext(notation, text, None))?;
            run(query, &adapter, |n| adapter.locator(n), kaiv, ctx, oc)
        }
        "atd" | "atk" | "usfm" | "sfm" | "atrep" => {
            // (USFM text here met the native atrep parser and was
            // told of a dialektos declaration in `<memory>.atd`)
            // (pointed at the reading that reads it, as a file is)
            if matches!(notation, "usfm" | "sfm") && !quarb_open::is_atrep(text) {
                return from_stdin(Err(anyhow::anyhow!(
                    quarb_open::usfm_stdin_wants_a_reading(notation)
                )));
            }
            let adapter = from_stdin(
                AtrepAdapter::parse_str(text, Path::new(".")).context("parsing atrep document"),
            )?;
            run(query, &adapter, |n| adapter.locator(n), kaiv, ctx, oc)
        }
        ext if quarb_tree_sitter::supported(ext) => {
            let adapter = from_stdin(
                quarb_tree_sitter::TreeSitterAdapter::parse(text, ext)
                    .map_err(|e| anyhow::anyhow!("parsing {ext} source: {e}")),
            )?;
            run(query, &adapter, |n| adapter.locator(n), kaiv, ctx, oc)
        }
        other => anyhow::bail!(
            "--format {other}: no such notation; standard input reads as one of {}, conllu, \
             kaiv, quarb, an atrep extension (atd atk usfm) or a source language's word ({})",
            quarb_compose::NOTATIONS.join(", "),
            quarb_compose::source_words_listed()
        ),
    }
}

/// What keeps the run from pushing anything to its source, as the
/// user wrote it: the option a refusal names (`OPTION_NOT_PUSHED`).
/// `None` where pushdown applies.
///
/// A planned or budgeted run goes through the engine, whose run
/// prices the query against the store's estimator and prints or
/// refuses before anything is read: a pushdown would execute the SQL
/// outright and drop both flags. A model enriches the arbor (derived
/// containers, references, edges, weights) and is checked at load:
/// the SQL plan sees the bare source. A run that hands provenance
/// (`--kaiv`, `--prov`) needs the node behind each value, which a
/// whole plan's rows do not have (the prefilter keeps them:
/// `partial_plan_with`). A resident daemon must reach the serve loop
/// with the unfiltered adapter: a first-query full pushdown would
/// answer and exit before binding the socket, and a partial pushdown
/// would bake its WHERE into the standing arbor every later query
/// reuses.
#[cfg(feature = "adapters")]
fn pushdown_off(cli: &Cli) -> Option<&'static str> {
    if cli.no_pushdown {
        Some("--no-pushdown")
    } else if cli.model.is_some() {
        Some("--model")
    } else if cli.plan {
        Some("--plan")
    } else if cli.budget.is_some() {
        Some("--budget")
    } else if cli.kaiv {
        Some("--kaiv")
    } else if layer_switch(cli) {
        Some(layer_option(cli))
    } else if cli.expand || cli.expand_1 {
        Some("--expand")
    } else if cli.save.is_some() {
        Some("--save")
    } else if cli.resident || cli.resident_serve {
        Some("--resident")
    } else {
        None
    }
}

/// Whether the target's grafts read JSON under the property reading
/// (`?graft=json2` on the first target, a path as written taken as
/// is, as `take_encoding_option` takes it).
#[cfg(feature = "adapters")]
fn target_grafts_json2(cli: &Cli) -> bool {
    let Some(p) = cli.paths.first() else {
        return false;
    };
    p.to_str()
        .and_then(quarb_open::target_options)
        .is_some_and(|(_, query)| {
            quarb_open::option_pairs(query)
                .filter_map(|pair| pair.strip_prefix("graft="))
                .any(|label| quarb_compose::DataGraft::parse(label).is_ok_and(|g| g.json))
        })
}

/// One relational source as `execute` drives it: the ladder is the
/// opener's ([`quarb_open::ladder::climb`]: the whole plan where the
/// query has one and the door's checks hold, else the leading
/// conditions ahead of a scan, else the scan), and the tool prints
/// what it answers. A whole plan's values go out as the engine's
/// would; a scan's adapter is run as any relational source is. The
/// ladder's account joins the tool's notes in front of either. (The
/// ladder stood here and printed as it went, so nothing but the tool
/// could ask it: `SQL-OPTIMIZATION.md`, section 7, item 6.)
#[cfg(feature = "adapters")]
fn run_sql_source<S: SqlSource>(
    source: &S,
    cli: &Cli,
    query: &str,
    ctx: &SourceCtx,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    // (the source as the command line writes it: where it does not
    // open, the mount is named so)
    let written = cli.paths.first().map_or(Path::new(""), PathBuf::as_path);
    let opts = quarb_open::ladder::Opts {
        off: pushdown_off(cli),
        grafts_json2: target_grafts_json2(cli),
        debug: DEBUG_NOTES.with(|d| d.get()),
    };
    let climbed =
        quarb_open::ladder::climb(source, &opts, query, ctx, &written.display().to_string());
    for told in quarb_open::ladder::take_account() {
        note(told);
    }
    match climbed? {
        Climbed::Answered { values, told_after } => {
            print_raw(values, oc)?;
            for told in told_after {
                note(told);
            }
            Ok(())
        }
        Climbed::Scan(adapter) => {
            let target = written_source(cli);
            run_relational(
                adapter,
                cli.no_graft,
                query,
                |a, n| S::locator(a, n),
                told_sources(cli, query, target.as_str()),
                ctx,
                oc,
            )
        }
    }
}

/// Print a pushed-down result the way the engine would: the values
/// the ladder made of the plan's rows
/// ([`quarb_open::ladder::plan_values`]).
/// Buffered: one flush at the end, not a syscall per line.
#[cfg(feature = "adapters")]
fn print_raw(values: Vec<Value>, oc: &OutputCtx) -> anyhow::Result<()> {
    // The same printer as the scan path, so --json / --jsonl /
    // --pretty / --csv hold whether or not the plan was pushed down.
    let mut out = OutSink::new(oc.encoding.clone(), oc.copy);
    emit_values(&mut out, values, oc.output, oc)?;
    out.finish()
}

/// Where a result goes: standard output, buffered — or, under
/// `@| encoding(LABEL)`, a buffer encoded as one text when the
/// query is done, so the bytes land as the encoding has them and
/// a character the encoding cannot represent refuses the whole
/// output (nothing half-written).
struct OutSink {
    buf: Vec<u8>,
    encoding: Option<(String, quarb::source::Escape)>,
    /// `| copy`: the buffer goes to the clipboard, not the screen,
    /// and one diagnostic line says so (spec: The clipboard).
    copy: Option<&'static str>,
}

impl OutSink {
    fn new(encoding: OutputEncoding, copy: Option<&'static str>) -> Self {
        OutSink {
            buf: Vec::new(),
            encoding,
            copy,
        }
    }

    fn finish(self) -> anyhow::Result<()> {
        use std::io::Write as _;
        if let Some(rendering) = self.copy {
            // the encoding is the screen's boundary; the clipboard
            // takes text
            let text = String::from_utf8(self.buf).context("the output is not UTF-8")?;
            return copy_to_clipboard(&text, rendering);
        }
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        match self.encoding {
            Some((label, escape)) => {
                let text = String::from_utf8(self.buf).context("the output is not UTF-8")?;
                let bytes = quarb::source::encode_with(&text, &label, escape)
                    .map_err(|e| anyhow::anyhow!("encoding({label}): {e}"))?;
                out.write_all(&bytes)?;
            }
            None => out.write_all(&self.buf)?,
        }
        out.flush()?;
        Ok(())
    }
}

/// Past this many bytes the terminal's clipboard (OSC 52) is no
/// longer the way: emulators and tmux cap the sequence, so a local
/// tool is preferred and the diagnostic becomes a warning pointing
/// at the redirection, the terminal user's tool.
const COPY_THRESHOLD: usize = 100_000;

/// `| copy` (spec: Output Commands, "The clipboard"): the rendered
/// output to the clipboard instead of the screen. The terminal's
/// own clipboard through OSC 52 (right through SSH and tmux) up to
/// the threshold, a local tool past it or where there is no
/// terminal (`wl-copy`, `xclip`, `xsel`, `pbcopy`, `clip.exe`), the
/// terminal's again when no tool exists; and always one diagnostic
/// in the output's place, shown at every level since it stands for
/// the output: an info `copied 1.2 MB as JSON`, a warning past the
/// threshold naming the redirection.
fn copy_to_clipboard(text: &str, rendering: &str) -> anyhow::Result<()> {
    let size = text.len();
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let small = size <= COPY_THRESHOLD;
    let route = if small && tty {
        osc52(text).map(|_| "the terminal's clipboard")
    } else {
        match clipboard_tool(text) {
            Ok(tool) => Ok(tool),
            Err(tool_error) if tty => osc52(text)
                .map(|_| "the terminal's clipboard (no clipboard tool; the terminal may cap a text this large)")
                .map_err(|e| anyhow::anyhow!("{tool_error}; {e}")),
            Err(e) => Err(e),
        }
    };
    let route = route.with_context(|| {
        format!(
            "copy: the output ({}) reached no clipboard; redirect it instead: qua … > file",
            human_size(size)
        )
    })?;
    let (severity, hint) = if small {
        (quarb::Severity::Info, String::new())
    } else {
        (
            quarb::Severity::Warning,
            "; in a terminal prefer the redirection, qua … > file".to_string(),
        )
    };
    let d = quarb::Diagnostic::new(
        severity,
        quarb::diagnostic::COPIED,
        "copy",
        format!(
            "copied {} as {rendering} to {route}{hint}",
            human_size(size)
        ),
    );
    raised(&d);
    // the output's stand-in: shown whatever the diagnostics level,
    // through the resident server's sink when one is set
    let sunk = DIAG_SINK.with(|s| {
        if let Some(v) = s.borrow_mut().as_mut() {
            v.push(d.to_string());
            true
        } else {
            false
        }
    });
    if !sunk {
        eprintln!("{}", painted_line(&d));
    }
    Ok(())
}

/// A byte count as people read it.
fn human_size(n: usize) -> String {
    if n < 1000 {
        format!("{n} B")
    } else if n < 1_000_000 {
        format!("{:.1} kB", n as f64 / 1000.0)
    } else {
        format!("{:.1} MB", n as f64 / 1_000_000.0)
    }
}

/// OSC 52: the text, base64, to the terminal's clipboard selection
/// (`c`), written to the controlling terminal so a redirected stdout
/// never carries it.
fn osc52(text: &str) -> anyhow::Result<()> {
    use std::io::Write as _;
    let payload = quarb::base64(text.as_bytes());
    let seq = format!("\x1b]52;c;{payload}\x07");
    let mut tty = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/tty")
        .context("no controlling terminal for OSC 52")?;
    tty.write_all(seq.as_bytes())?;
    tty.flush()?;
    Ok(())
}

/// The first clipboard tool that takes the text on its stdin:
/// `wl-copy` under Wayland, `xclip -selection clipboard` or `xsel
/// --clipboard --input` under X11, `pbcopy` on macOS, `clip.exe`
/// under WSL. The system clipboard every application pastes from,
/// never the X11 primary selection.
fn clipboard_tool(text: &str) -> anyhow::Result<&'static str> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let mut candidates: Vec<(&'static str, &'static [&'static str])> = Vec::new();
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        candidates.push(("wl-copy", &[]));
    }
    candidates.push(("xclip", &["-selection", "clipboard"]));
    candidates.push(("xsel", &["--clipboard", "--input"]));
    candidates.push(("pbcopy", &[]));
    candidates.push(("clip.exe", &[]));
    candidates.push(("wl-copy", &[]));
    for (tool, args) in candidates {
        let Ok(mut child) = Command::new(tool)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        // A tool that exits before it has read everything (no display,
        // a wrapper that fails) closes the pipe. Under the default
        // SIGPIPE disposition `cli_main` restores, that write killed
        // qua: exit 141, no message, the next tool never tried. The
        // signal is ignored for the write, which then fails with EPIPE.
        #[cfg(unix)]
        let previous = unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
        let wrote = match child.stdin.take() {
            Some(mut stdin) => stdin.write_all(text.as_bytes()).is_ok(),
            None => true,
        };
        #[cfg(unix)]
        unsafe {
            libc::signal(libc::SIGPIPE, previous);
        }
        let finished = child.wait().map(|st| st.success()).unwrap_or(false);
        if wrote && finished {
            return Ok(tool);
        }
    }
    Err(anyhow::anyhow!(
        "no clipboard tool found (wl-copy, xclip, xsel, pbcopy, clip.exe)"
    ))
}

/// Take `| copy` off the end of a query (spec: The clipboard): the
/// output boundary is the tool's, so the host that prints applies
/// it; the engine's [`quarb::take_copy`] knows the spelling and the
/// rendering's name.
#[cfg(feature = "adapters")]
fn take_copy(query: &str) -> (String, Option<&'static str>) {
    match quarb::take_copy(query) {
        Some((rest, rendering)) => (rest, Some(rendering)),
        None => (query.to_string(), None),
    }
}

impl std::io::Write for OutSink {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

type OutputEncoding = Option<(String, quarb::source::Escape)>;

/// Take `@| encoding(LABEL)` off the end of a query: the output
/// boundary is the tool's, not the engine's (it has no byte
/// value). The command anywhere else reaches the executor and is
/// refused there. The command before it decides what a character
/// the encoding lacks becomes: after `@| json` / `@| jsonl` the
/// format's `\u` escape; after anything else the output is
/// refused at the first such character.
#[cfg(feature = "adapters")]
fn take_output_encoding(query: &str) -> anyhow::Result<(String, OutputEncoding)> {
    let trimmed = query.trim_end();
    let Some(head) = trimmed.strip_suffix(')') else {
        return Ok((query.to_string(), None));
    };
    let Some(open) = head.rfind('(') else {
        return Ok((query.to_string(), None));
    };
    let (before, label) = head.split_at(open);
    let before = before.trim_end();
    let Some(rest) = before.strip_suffix("encoding") else {
        return Ok((query.to_string(), None));
    };
    let rest = rest.trim_end();
    let Some(rest) = rest.strip_suffix("@|") else {
        return Ok((query.to_string(), None));
    };
    let label = label[1..].trim().trim_matches('"');
    // (the engine's parse error, so the tool prints it as every
    // refusal of a query: its code and its place. It was a bare
    // "Error:", where the same label after the plain pipe is
    // "error SYNTAX (query): parse error: encoding: unknown label";
    // lang's finding of 2026-11-29.)
    quarb::source::encoding_for_label(label).ok_or_else(|| {
        quarb::QuarbError::parse(format!(
            "encoding: unknown label {label:?} (labels are the Encoding Standard's: utf-8, \
             windows-1251, koi8-r, iso-8859-2, …)"
        ))
    })?;
    let rest = rest.trim_end();
    let escape = match rest.rsplit("@|").next().map(str::trim) {
        Some(command)
            if command == "json" || command == "jsonl" || command.starts_with("json(") =>
        {
            quarb::source::Escape::Json
        }
        _ => quarb::source::Escape::Refuse,
    };
    Ok((rest.to_string(), Some((label.to_string(), escape))))
}

/// Run a query over an index-backed site store: the planner first
/// — a count outright, a candidate set the engine re-verifies, or
/// nothing (the scan) — with the pushdown account among the infos on stderr.
#[cfg(feature = "adapters")]
fn run_web_store<S: quarb_web::db::SqlStore + 'static>(
    cli: &Cli,
    query: &str,
    store: S,
    src: &str,
    ctx: &SourceCtx,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    use quarb_web::plan::{Plan, Rung};
    let model = oc.model.is_some();
    let plan = match pushdown_off(cli) {
        None => quarb_web::plan::plan(query, store.dialect(), model),
        Some(option) => Plan {
            rung: Rung::Scan,
            code: Some(quarb::diagnostic::OPTION_NOT_PUSHED),
            where_sql: String::new(),
            params: Vec::new(),
            reason: format!("nothing is pushed under {option}"),
            unverified: Vec::new(),
            limit: None,
        },
    };
    // A scan is told under the word of what stopped the push; one
    // with nothing refused (no predicate to push, a query that does
    // not parse: the engine's error says that) tells nothing.
    match (plan.rung == Rung::Scan, plan.code) {
        (true, Some(code)) => note_info(code, "web", format!("{}; scanning", plan.reason)),
        (true, None) => {}
        (false, _) => note_info(
            PUSHED,
            "web",
            format!("web: {} — {}", web_rung_name(&plan.rung), plan.reason),
        ),
    }
    if plan.rung != Rung::Scan {
        note_info(PUSHED, "web", format!("web: WHERE {}", plan.where_sql));
        note_debug(PLAN, "web", || {
            format!(
                "web: plan {}",
                store
                    .estimate_where(&plan.where_sql, &plan.params)
                    .map_or_else(|| "unknown".to_string(), |e| e.to_string())
            )
        });
    }
    match plan.rung {
        Rung::Full => {
            let n = store.count_where(&plan.where_sql, &plan.params);
            note_info(DELEGATED, "web", "web: the count answered by the store");
            println!("{n}");
            Ok(())
        }
        Rung::Prefilter => {
            let keys = match &plan.limit {
                Some(l) => store.keys_where_top(
                    &plan.where_sql,
                    &plan.params,
                    &l.column,
                    l.descending,
                    l.n,
                ),
                None => store.keys_where(&plan.where_sql, &plan.params),
            };
            note_info(
                DELEGATED,
                "web",
                format!("web: {} candidate(s)", keys.len()),
            );
            let adapter = quarb_web::WebAdapter::new(store).with_scope(keys);
            run(
                query,
                &adapter,
                |n| adapter.locator(n),
                told_sources(cli, query, src),
                ctx,
                oc,
            )
        }
        Rung::Scan => {
            let adapter = quarb_web::WebAdapter::new(store);
            run(
                query,
                &adapter,
                |n| adapter.locator(n),
                told_sources(cli, query, src),
                ctx,
                oc,
            )
        }
    }
}

/// The target as written when it carries the unit-suffix options
/// (`?autounits`, `?autounit=_km`), which open through the mount
/// path; None otherwise.
#[cfg(feature = "adapters")]
fn units_target(p: &Path) -> Option<PathBuf> {
    let (_, query) = quarb_open::target_options(p.to_str()?)?;
    quarb_open::option_pairs(query)
        .any(|pair| {
            pair == "autounits"
                || pair == "autounit"
                || pair.starts_with("autounit=")
                || pair.starts_with("autounits=")
                || pair == "slugs"
                || pair.starts_with("slugs=")
                || pair.starts_with("units=")
                || pair == "sci"
                || pair.starts_with("sci=")
        })
        .then(|| p.to_path_buf())
}

/// The target with its root: `--root PATH` appended as `?root=PATH`,
/// or the target as written when it carries the option itself; None
/// when neither.
#[cfg(feature = "adapters")]
fn rooted_target(p: &Path, flag: Option<&str>) -> Option<PathBuf> {
    let s = p.to_str()?;
    if let Some(root) = flag {
        let sep = if s.contains('?') { '&' } else { '?' };
        return Some(PathBuf::from(format!("{s}{sep}root={root}")));
    }
    let (_, query) = quarb_open::target_options(s)?;
    quarb_open::option_pairs(query)
        .any(|pair| pair.starts_with("root="))
        .then(|| p.to_path_buf())
}

#[cfg(feature = "adapters")]
fn web_rung_name(r: &quarb_web::plan::Rung) -> &'static str {
    match r {
        quarb_web::plan::Rung::Full => "full",
        quarb_web::plan::Rung::Prefilter => "prefilter",
        quarb_web::plan::Rung::Scan => "scan",
    }
}

/// Run a relational query with JSON-column grafting: the adapter
/// is wrapped in `ComposeAdapter`, so a text column whose value
/// parses as JSON grafts an inner arbor navigable in place
/// (`/orders/*/data/user/age`). `outer_loc` is the wrapped
/// adapter's own locator, threaded through the bang-locator.
/// Under --no-graft the wrap is skipped: a text column stays the
/// server's own scalar.
#[cfg(feature = "adapters")]
fn run_relational<A: ArborAdapter>(
    inner: A,
    no_graft: bool,
    query: &str,
    outer_loc: impl Fn(&A, NodeId) -> String,
    kaiv_source: Option<&str>,
    ctx: &SourceCtx,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    if no_graft {
        return run(
            query,
            &inner,
            |n| outer_loc(&inner, n),
            kaiv_source,
            ctx,
            oc,
        );
    }
    let adapter = ComposeAdapter::new(inner)
        .with_decoding(current_decoding(ctx)?)
        .with_csv_options(ctx.csv())
        .with_data_graft(ctx.data_graft())
        .with_string_reader(quarb_open::string_reader(ctx));
    run(
        query,
        &adapter,
        |n| adapter.locator(n, |o| outer_loc(adapter.outer(), o)),
        kaiv_source,
        ctx,
        oc,
    )
}

/// Run `query` against `adapter`, printing node locations (via
/// `render`) or projected values, one per line.
#[cfg(feature = "adapters")]
fn run<A: ArborAdapter>(
    query: &str,
    adapter: &A,
    render: impl Fn(NodeId) -> String,
    kaiv_source: Option<&str>,
    ctx: &SourceCtx,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    // The source boundary's record (the single-input flow read one
    // source) answers `:::encoding` / `:::replaced` on the root.
    if let Some((encoding, replaced)) = ctx.take_record() {
        let sourced = quarb::source::Sourced {
            inner: quarb_model::Borrowed(adapter),
            encoding,
            replaced,
        };
        return run_modelled(query, &sourced, render, kaiv_source, oc);
    }
    run_modelled(query, adapter, render, kaiv_source, oc)
}

#[cfg(feature = "adapters")]
fn run_modelled<A: ArborAdapter>(
    query: &str,
    adapter: &A,
    render: impl Fn(NodeId) -> String,
    kaiv_source: Option<&str>,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    // A --model file enriches every source with derived structure,
    // and its derived nodes render through the composed locator.
    if let Some(model) = oc.model.clone() {
        let documents = model.nodes.iter().any(|n| n.trait_name == "document");
        let enriched = quarb_model::ModelAdapter::new(quarb_model::Borrowed(adapter), model);
        enriched
            .check()
            .map_err(|e| model_refusal("reading the model", e))?;
        let base_render = &render;
        if documents {
            // a node constructor whose role wears the trait
            // `document` declares a corpus (spec: The Corpus
            // Reading): each member's text is read as prose, its
            // other keys declared, and the member serves the corpus
            // commands like a mounted document
            let reader: quarb_compose::DocumentNodes<
                quarb_model::ModelAdapter<quarb_model::Borrowed<'_>>,
            > = std::rc::Rc::new(|m, n| {
                let (text, declared) = m.document_member(n)?;
                let path = m.locator(n, |_| String::new());
                let doc = quarb_open::document_of(&text, &path, &declared);
                let ctx = SourceCtx::default();
                Some(
                    quarb_open::finish_corpus(
                        doc,
                        None,
                        None,
                        None,
                        &[],
                        None,
                        None,
                        None,
                        None,
                        false,
                        "corpus",
                        &ctx,
                    )
                    .unwrap_or_else(|_| quarb_open::document_of(&text, &path, &declared)),
                )
            });
            let composed = ComposeAdapter::new(enriched)
                .with_document_graft(quarb_compose::DocumentGraft::Text)
                .with_document_nodes(reader)
                .with_string_reader(quarb_open::string_reader(&SourceCtx::default()));
            let model_render =
                |n: NodeId| composed.locator(n, |o| composed.outer().locator(o, base_render));
            return run_dispatch(query, &composed, model_render, kaiv_source, oc);
        }
        let model_render = |n: NodeId| enriched.locator(n, base_render);
        return run_dispatch(query, &enriched, model_render, kaiv_source, oc);
    }
    run_dispatch(query, adapter, render, kaiv_source, oc)
}

/// The resident check and wrap chain, shared by the plain and
/// model-enriched paths.
#[cfg(feature = "adapters")]
fn run_dispatch<A: ArborAdapter>(
    query: &str,
    adapter: &A,
    render: impl Fn(NodeId) -> String,
    kaiv_source: Option<&str>,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    // Every adapter dispatch funnels through here — which makes it
    // the one place a resident session takes over: the adapter is
    // built and materialized, so instead of answering once and
    // exiting, serve queries against it until the TTL.
    #[cfg(all(unix, feature = "adapters"))]
    if let Some((sock, ttl, pinned)) = oc.resident.clone() {
        return resident_serve_loop(adapter, render, &sock, ttl, pinned, kaiv_source, oc);
    }
    run_wrapped(query, adapter, &render, kaiv_source, oc)
}

impl OutputCtx {
    /// The options one query runs under: the flags (--quantifier-bound,
    /// --frontier-bound, --reproducible), the invocation instant
    /// (always bound in the CLI: --now, or one startup clock read),
    /// the output locale's collation, the session's sentence bonds.
    fn run_opts(&self) -> quarb::Run {
        quarb::Run {
            now: Some(self.now),
            allow_shell: self.allow_shell,
            session: Some(self.session.clone()),
            environments: self.environments.clone(),
            libraries: self.libraries.clone(),
            quantifier_bound: self.quant_bound,
            frontier_bound: self.front_bound,
            graph_bound: self.graph_bound,
            debug: self.session.borrow().diagnostics == quarb::Severity::Debug,
            // (the session's setting, which --reproducible gave as
            // the session opened and a statement may have set since:
            // the engine reads it where a provenance is resolved)
            reproducible: false,
            apex_modified: self.apex_modified,
            apex_source: self.apex_source.clone(),
            origins: self.origins,
            collation: self.locale.map(|(l, _)| l.tag.to_string()),
            budget: self.budget.clone(),
            plan: self.plan,
            topic: self.topic.clone(),
            ..quarb::Run::ambient()
        }
    }

    /// The diagnostics a run raised beside its answer, on stderr,
    /// down to the level in force (`--diagnostics`; `session(--diagnostics=…)`
    /// shows the infos as well), in raising order, each on its own
    /// line as `SEVERITY CODE (site): message`.
    fn report_diagnostics(&self, diagnostics: &[quarb::Diagnostic]) {
        // The level: the session's setting (`session(--diagnostics=…)`
        // in the query sets it; the switch seeded it). The
        // diagnostics are the one channel: `--diagnostics=info` shows
        // the pushdown's account where `--explain` once did.
        let level = self.session.borrow().diagnostics;
        // the tool's own notes around the run come first: the
        // planner's account, the locale in force
        // and before them what the mounts raised (a sheet a workbook
        // could not read), told with the first run reported
        let shown: Vec<quarb::Diagnostic> = quarb::take_at_mount()
            .into_iter()
            .chain(take_notes())
            .chain(diagnostics.iter().cloned())
            // (raised, whatever the level shows: `--fail-on-warning`)
            .inspect(raised)
            .filter(|d| d.severity.shown_at(level))
            .collect();
        if shown.is_empty() {
            return;
        }
        // Under the resident server the lines are sent to the client
        // with the answer, plain (the client's stderr decides its
        // own colour); otherwise they go to stderr here, the
        // severity word painted when colour is on.
        let sunk = DIAG_SINK.with(|s| {
            if let Some(v) = s.borrow_mut().as_mut() {
                v.extend(shown.iter().map(|d| d.to_string()));
                true
            } else {
                false
            }
        });
        if !sunk {
            for d in &shown {
                eprintln!("{}", painted_line(d));
            }
        }
    }

    /// The notes the tool raised with no run to report them under,
    /// and what the mounts raised that no run of the engine told (a
    /// plan the source answered opens none).
    fn flush_notes(&self) {
        for d in quarb::take_at_mount() {
            note(d);
        }
        if NOTES.with(|n| n.borrow().is_empty()) {
            return;
        }
        self.report_diagnostics(&[]);
    }

    /// The unresolved references a run left, and the directory leaves
    /// a reading refused (they answer null): infos, reported with
    /// the run's diagnostics.
    fn explain_refs(&self, refs: &[String]) {
        #[cfg(feature = "adapters")]
        let notes = quarb_open::take_notes();
        #[cfg(not(feature = "adapters"))]
        let notes: Vec<String> = Vec::new();
        for r in refs {
            note_info(
                UNRESOLVED,
                "query",
                format!("unresolved external reference: {r} (mount it, or declare a tree for it)"),
            );
        }
        for n in notes {
            note_info(READING, "mount", n);
        }
    }
}

/// When the file of the apex mount was last modified: the run's one
/// source, where it has no name and is a file
/// (`quarb::Run::apex_modified`). Several sources, or one under a
/// name, are named mounts, and the mount layer supplies each its own
/// file's time. A build with no adapter mounts nothing.
#[cfg(feature = "adapters")]
fn apex_modified(cli: &Cli) -> Option<(i64, u32)> {
    match cli.paths.as_slice() {
        [one] if split_alias(one).is_none() => quarb::source_modified(&one.display().to_string()),
        _ => None,
    }
}

#[cfg(not(feature = "adapters"))]
fn apex_modified(_: &Cli) -> Option<(i64, u32)> {
    None
}

/// The name a provenance gives the run's one source where it is
/// mounted alone (`quarb::Run::apex_source`; the user's ruling of
/// 2026-12-23: "For apex mounts, it still needs to record the mount
/// string, and I would use the same mount name for the provenance
/// string"): the name it would take beside others, `stdin` for
/// standard input, seven characters of the SHA-256 of its mount
/// string where it has no such name (`quarb::target::source_name`).
/// Several sources, or one under a name, are named mounts, and the
/// mount layer names each. A run with a model and no source on the
/// command line reads what the model mounts, under the model's names.
#[cfg(feature = "adapters")]
fn apex_source(cli: &Cli) -> Option<String> {
    match cli.paths.as_slice() {
        [one] if split_alias(one).is_none() => {
            Some(quarb::target::source_name(&one.display().to_string()))
        }
        [] if cli.model.is_none() => Some(quarb::target::source_name("-")),
        _ => None,
    }
}

#[cfg(not(feature = "adapters"))]
fn apex_source(_: &Cli) -> Option<String> {
    None
}

/// `--origins N|all`: the bound of the origins a value keeps by
/// name, every origin for `all`.
fn parse_origins(text: &str) -> Result<usize, String> {
    match text {
        "all" => Ok(usize::MAX),
        n => n
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("'{text}' is no bound: a number from one up, or `all`")),
    }
}

/// `--budget nodes=N,bytes=N,requests=N[,strict]`.
fn parse_budget(text: &str) -> anyhow::Result<quarb::plan::Budget> {
    quarb::plan::Budget::parse(text).map_err(|e| anyhow::anyhow!("--{e}"))
}

/// Execution for one query under the run's options — `run` for the
/// one-shot path, and per-query inside a resident session.
fn run_wrapped<A: ArborAdapter>(
    query: &str,
    adapter: &A,
    render: impl Fn(NodeId) -> String,
    kaiv_source: Option<&str>,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    note_debug(MOUNT, kaiv_source.unwrap_or("input"), || {
        format!("mounted through {}", std::any::type_name::<A>())
    });
    let run = oc.run_opts();
    // --expand with an input: expansion with the dataset at hand,
    // so data-aware macros (&name!) can read it.
    if oc.expand_1 {
        for t in quarb::expand_first_with(query, &quarb::Defs::default(), adapter, &run)? {
            println!("{t}");
        }
        return Ok(());
    }
    if oc.expand {
        println!(
            "{}",
            quarb::expand_with(query, &quarb::Defs::default(), adapter, &run)?
        );
        return Ok(());
    }
    let parsed = quarb::Query::parse_with(query, &quarb::Defs::default(), adapter, &run)?;
    if oc.plan {
        print!("{}", parsed.plan(adapter).to_kaiv(query));
        return Ok(());
    }
    // The digests an entry of a provenance bears in this run: what
    // the session asks as the run starts, which the switches gave as
    // the session opened, with what a session statement at the
    // query's head says of each (the user's ruling of 2026-12-23:
    // "--prov writes no digest; we should have separate
    // --ancestor-digest, --node-digest, and --subtree-digest"). The
    // export writes its own on its lines.
    let asked = if oc.kaiv {
        quarb::EntryDigests::default()
    } else {
        parsed.asks_digests(oc.session.borrow().digests)
    };
    let run = quarb::Run {
        entry_digests: asked,
        ..run
    };
    let run_query = |q: &quarb::Query| -> anyhow::Result<quarb::Outcome> {
        // The calculator runs with no arbor at all. A model gives it
        // its units (`qc --model rack.model '3U + 2in'`), read from
        // the model's layer over the bare root, and nothing else:
        // the run and its refusals stay the calculator's own.
        Ok(if oc.calc && oc.model.is_some() {
            quarb::with_units_of(adapter, || q.run_calc(&run))?
        } else if oc.calc {
            q.run_calc(&run)?
        } else {
            q.run(adapter, &run)?
        })
    };
    // The layer is asked by the session's setting as the run starts,
    // which the switch gave as the session opened, and by the session
    // statement that heads the query (`session(--prov) | …`, and
    // `--prov=off` stops asking): a one-shot run is its own session.
    // The export is a form of its own and holds its provenance
    // already.
    //
    // A digest is asked in the same two ways, and it is one layer
    // whatever was asked ("whether it's digest-only or not, it goes
    // in the same layer"): `place` is the asking for the source, the
    // path and the identifier, and a run that asks for a digest and
    // not for them has a layer of digests.
    let place = !oc.kaiv && parsed.asks_layer(oc.session.borrow().prov);
    let layer = place || asked.any();
    if layer {
        // The provenance layer (spec: The Provenance Layer): the
        // traced run hands each value with its provenance, and the
        // tool shows the layer beside the answer, which is the same
        // with the switch and without it.
        //
        // Where the layer is written apart (`--prov=FILE`) the answer
        // is printed as a plain run prints it: under the plain form a
        // closing `@| csv` or `@| pretty` is then the tool's to draw,
        // as there.
        let mirror = oc.prov_file.as_deref();
        if mirror.is_none() && oc.save.is_none() && oc.prov_meta.is_some() {
            anyhow::bail!(
                "--prov-meta names the file of the table of mounts and the run's settings, \
                 which are written beside a provenance layer written apart: give the \
                 provenance layer its file or its descriptor too, --prov=FILE or --prov-fd=N \
                 (the --json document of the bare --prov holds the table of mounts itself)"
            );
        }
        let parsed = match mirror {
            Some(_) if oc.output == Output::Quarb => parsed.for_rendering(),
            _ => parsed,
        };
        let (rows, refs, mut diagnostics) = if oc.calc {
            let (rows, diagnostics) = if oc.model.is_some() {
                quarb::with_units_of(adapter, || parsed.run_traced_told_calc(&run))?
            } else {
                parsed.run_traced_told_calc(&run)?
            };
            (rows, Vec::new(), diagnostics)
        } else {
            parsed.run_traced_told(adapter, &run)?
        };
        // (one reading for the whole of the results: every entry
        // bears the digests of its node that the run asked for, and
        // the digest of a node that several entries stand under, a
        // source's root first of all, is taken once)
        let (layers, untold) = quarb::provenance_layers(adapter, &rows);
        tell_no_digest(&mut diagnostics, untold);
        // (a digest asked for and a value that stands for more
        // origins than it keeps: told once, in a run that makes a
        // provenance layer and in no other)
        diagnostics.extend(quarb::origins_bound(&layers, asked));
        let layers: Vec<quarb::Layer> = if place {
            layers
        } else {
            layers
                .into_iter()
                .map(quarb::Layer::digests_alone)
                .collect()
        };
        // `--tree-digest`: the subtree digest of each source's
        // root, for the file of the table of mounts. It is taken
        // over every node of each source, so it is taken where a
        // layer is written apart or saved, the two places that have
        // that file, and nowhere else.
        let subtrees = if oc.tree_digest && (mirror.is_some() || oc.save.is_some()) {
            let (digests, untold) = quarb::source_subtree_digests(adapter);
            tell_no_digest(&mut diagnostics, untold);
            Some(digests)
        } else {
            None
        };
        // `--save` under the layer: the answer saved as a plain run
        // saves it, and the layer beside it (the user's ruling of
        // 2026-12-07, AS133)
        if let Some((path, table)) = oc.save.clone() {
            oc.explain_refs(&refs);
            oc.report_diagnostics(&diagnostics);
            return save_with_layer(
                rows,
                layers,
                &path,
                &table,
                query,
                kaiv_source.unwrap_or(NOTHING_READ),
                &diagnostics,
                subtrees.as_deref(),
                &render,
                oc,
            );
        }
        let printed = match mirror {
            // (the files' digests first: a file that cannot be read
            // for its digest fails the run before the layer is
            // written)
            Some(file) => take_file_digests(file, kaiv_source.unwrap_or(NOTHING_READ), oc)
                .and_then(|taken| {
                    emit_mirror(rows, layers, parsed.closing(), file, &render, oc)?;
                    write_sidecar(
                        file,
                        query,
                        kaiv_source.unwrap_or(NOTHING_READ),
                        &diagnostics,
                        subtrees.as_deref(),
                        taken,
                        None,
                        oc,
                    )
                }),
            None => emit_prov(
                rows,
                layers,
                place,
                kaiv_source.unwrap_or(NOTHING_READ),
                &render,
                &diagnostics,
                oc,
            ),
        };
        oc.explain_refs(&refs);
        oc.report_diagnostics(&diagnostics);
        return printed;
    }
    if oc.kaiv
        && let Some(source) = kaiv_source
    {
        // what the run left beside its rows is told as a plain
        // run's is: under `--kaiv` every warning was lost
        let (rows, refs, diagnostics) = if oc.calc {
            let (rows, diagnostics) = if oc.model.is_some() {
                quarb::with_units_of(adapter, || parsed.run_traced_told_calc(&run))?
            } else {
                parsed.run_traced_told_calc(&run)?
            };
            (rows, Vec::new(), diagnostics)
        } else {
            parsed.run_traced_told(adapter, &run)?
        };
        // `--node-digest`, `--ancestry-digest`, `--subtree-digest`:
        // the digests of every node a line of the export may be read
        // from, as a line writes them, taken in one reading; without
        // a switch none is taken and none is written.
        let mut diagnostics = diagnostics;
        // (a calculation reads no node)
        let digests: std::collections::HashMap<NodeId, String> = if oc.digests.any() && !oc.calc {
            let nodes = exported_nodes(&rows);
            let (taken, untold) = quarb::digests_written(adapter, &nodes, oc.digests);
            tell_no_digest(&mut diagnostics, untold);
            nodes
                .into_iter()
                .zip(taken)
                .filter(|(_, written)| !written.is_empty())
                .collect()
        } else {
            Default::default()
        };
        oc.explain_refs(&refs);
        oc.report_diagnostics(&diagnostics);
        print!(
            "{}",
            emit_kaiv(
                &rows,
                source,
                &render,
                |n| quarb::resolved_provenance(adapter, n),
                oc.kaiv_origins,
                oc.digests.any().then_some(&digests),
            )?
        );
        return Ok(());
    }
    let save = oc.save.clone();
    if let Some((path, table)) = save {
        // (told to replace an answer whose layer stands beside it,
        // the save is refused before the query is run)
        if oc.overwrite
            && let Some(why) = layer_left_behind(&path, &table, save_form(&path, "--save ")?, None)
        {
            return Err(save_refused(why));
        }
        let out = run_query(&parsed)?;
        oc.explain_refs(&out.refs);
        oc.report_diagnostics(&out.diagnostics);
        let values = match out.result {
            QueryResult::Values(vs) => vs,
            QueryResult::Nodes(ns) => ns.into_iter().map(|n| Value::Str(render(n))).collect(),
        };
        // A table is saved as its rows, as every printed form but the
        // plain one writes it (the help: "each record a row, its
        // fields the columns"). (It was saved as ONE row: in SQLite a
        // cell holding the table's Quarb text, in a .json file an
        // array inside the array, and the line said "saved 1 row(s)".
        // The review of 2026-12-17, frontends B7.) A save of files
        // reads its records as they are.
        let values = if names_files(&path.as_os_str().to_string_lossy()) {
            values
        } else {
            spread_rows(values)
        };
        let n = values.len();
        // files are stamped with the run's instant, and with the
        // epoch under a reproducible run
        let stamp = if oc.session.borrow().reproducible {
            0
        } else {
            u64::try_from(oc.now.0).unwrap_or(0)
        };
        let what = save_result(&path, &table, values, stamp, oc.overwrite)?;
        eprintln!("saved {n} {what} to {}", path.display());
        return Ok(());
    }
    // Buffered: one flush at the end, not a syscall per line.
    let out = OutSink::new(oc.encoding.clone(), oc.copy);
    let mode = oc.output;
    // A closing `@| csv` / `@| pretty` is the tool's to draw: the rows
    // come back as they stand before it, and the tool tabulates them,
    // in its locale's cells where it prints under one. (Without a
    // locale the engine drew the table, and could name a bare node
    // only by its reference's own text, `/row` for the tool's
    // `/row[1]`: the command and the flag then differed on a CSV and
    // on a directory. One drawing for both, in every case.)
    let outcome = if mode == Output::Quarb {
        run_query(&parsed.for_rendering())?
    } else {
        run_query(&parsed)?
    };
    let quarb::Outcome {
        result,
        closing,
        refs,
        diagnostics,
        ..
    } = outcome;
    // The unresolved references and the diagnostics follow the
    // result (the sink flushes first), as the transcripts read them.
    let printed = print_result(out, result, closing, render, oc);
    oc.explain_refs(&refs);
    oc.report_diagnostics(&diagnostics);
    printed
}

/// The table a closing `@| csv` or `@| pretty` draws of `rows`, in the
/// tool's locale: the answer's, and the same drawing of its mirror.
fn closing_text(rows: &[Value], t: &quarb::ClosingTable, oc: &OutputCtx) -> String {
    // The grid's own locale where the command names one,
    // `@| pretty(--locale=tag)`, with the grouping asked beside it;
    // else the run's (the user's ruling of 2026-12-23, L117; spec:
    // Output Commands, "Under a locale, the grid's own by
    // pretty(--locale=tag) or the run's, a number of the grid is
    // written in the locale's form").
    let own = t.own_locale();
    let locale = t.locale_under(oc.locale.map(|(l, _)| l));
    let cell: Box<dyn Fn(&Value) -> String + '_> = match &locale {
        Some(l) => Box::new(|v: &Value| l.cell(v)),
        None => Box::new(plain_cell),
    };
    let delimiter = t
        .delimiter
        .unwrap_or(locale.as_ref().map_or(b',', |l| l.csv_delimiter));
    let columns = (!t.columns.is_empty()).then_some(t.columns.as_slice());
    match (t.pretty, &own) {
        // `@| pretty`: floats to the digits, numeric columns
        // right-aligned (spec: Output Commands, draft 166). Under
        // the grid's own locale a text that writes a number in the
        // locale's form stands as a number does; under the run's
        // with no option of the grid's, and with no locale, no text
        // is taken for a number ("The grid reads a text there, and
        // a command that reads text takes its locale from its
        // operand alone").
        (Some(precision), Some(l)) => quarb::tabulate_pretty_under(rows, columns, l, precision),
        // (under the run's locale a column of instants is set field
        // under field, as under the grid's own)
        (Some(precision), None) => match &locale {
            Some(l) => quarb::tabulate_pretty_in(rows, columns, l, precision),
            None => quarb::tabulate_pretty(rows, columns, delimiter, &*cell, precision),
        },
        (None, _) => quarb::tabulate_in(rows, columns, t.csv, delimiter, &*cell),
    }
}

fn print_result(
    mut out: OutSink,
    result: QueryResult,
    closing: Option<quarb::ClosingTable>,
    render: impl Fn(NodeId) -> String,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    use std::io::Write as _;
    let mode = oc.output;
    if let Some(t) = &closing {
        let rows: Vec<Value> = match result {
            // (a bare node under the closing command is its locator,
            // as a node among the plain values is)
            QueryResult::Values(values) => values
                .into_iter()
                .map(|v| match v {
                    Value::Node(n) => Value::Str(render(NodeId(n.id))),
                    v => v,
                })
                .collect(),
            QueryResult::Nodes(nodes) => nodes.into_iter().map(|n| Value::Str(render(n))).collect(),
        };
        writeln!(out, "{}", closing_text(&rows, t, oc))?;
        return out.finish();
    }
    let values = match result {
        QueryResult::Nodes(nodes) => {
            if mode == Output::Quarb {
                for node in nodes {
                    writeln!(out, "{}", render(node))?;
                }
                return out.finish();
            }
            nodes.into_iter().map(|n| Value::Str(render(n))).collect()
        }
        // a node among the values (a union's branch without a
        // projector) prints as a node does
        QueryResult::Values(values) => values
            .into_iter()
            .map(|v| match v {
                Value::Node(n) => Value::Str(render(NodeId(n.id))),
                v => v,
            })
            .collect(),
    };
    emit_values(&mut out, values, mode, oc)?;
    out.finish()
}

/// Write the values in the chosen output form.
/// A result's values as the rows that are written: a table's rows
/// and a library value's, each a value of the output, and any other
/// value itself. Every output form but the plain one serializes
/// these, and a save writes them, "each record a row".
fn spread_rows(values: Vec<Value>) -> Vec<Value> {
    let mut rows = Vec::with_capacity(values.len());
    for v in values {
        match v {
            Value::Foreign(f) => match f.rows() {
                Ok(Value::List(items)) => rows.extend(items.iter().cloned()),
                Ok(other) => rows.push(other),
                Err(_) => rows.push(Value::Str(f.display())),
            },
            Value::Table(t) => match t.rows_value() {
                Value::List(items) => rows.extend(items.iter().cloned()),
                other => rows.push(other),
            },
            other => rows.push(other),
        }
    }
    rows
}

fn emit_values(
    out: &mut impl std::io::Write,
    values: Vec<Value>,
    mode: Output,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    // A result that is one table prints under the table's own
    // columns in the grid and in CSV: with no rows there is nothing
    // else to take them from, and the one column `value` was printed
    // (lang's finding T1 of 2026-12-08, 0.77.0 too).
    let own_columns: Option<Vec<String>> = match (mode, values.as_slice()) {
        (Output::Table | Output::Csv, [Value::Table(t)]) => quarb::table_keys(t),
        _ => None,
    };
    // A library value prints as its own text; every other output
    // form serializes its rows, each a value of the output.
    let values = match mode {
        Output::Quarb => values,
        _ => spread_rows(values),
    };
    match mode {
        // The Quarb form: a scalar bare, a record `%(k = v; …)`, a
        // list `@(a; b)` — text that reads back as a query; under
        // an output locale, rendered in its numbers and dates.
        Output::Quarb => {
            let locale = oc.locale.map(|(l, _)| l);
            // the session's setting: `session(--pretty=always)` prints
            // every result through pretty, `structures` the lists,
            // records and tables (draft 166)
            let (mode, precision) = {
                let s = oc.session.borrow();
                (s.pretty, s.precision)
            };
            for value in values {
                if mode.applies(&value) {
                    writeln!(out, "{}", quarb::pretty_value(&value, precision))?;
                    continue;
                }
                match &locale {
                    Some(l) => writeln!(out, "{}", l.display(&value))?,
                    None => writeln!(out, "{}", value.display_form())?,
                }
            }
        }
        // One JSON document: the values as an array.
        Output::Json => {
            let items: Vec<String> = values.iter().map(Value::to_json).collect();
            writeln!(out, "[{}]", items.join(", "))?;
        }
        // JSON Lines: one document per line.
        Output::Jsonl => {
            for value in values {
                writeln!(out, "{}", value.to_json())?;
            }
        }
        // An aligned table, or CSV: records as columns.
        Output::Table => write_table(out, &values, own_columns.as_deref(), false, oc)?,
        Output::Csv => write_table(out, &values, own_columns.as_deref(), true, oc)?,
    }
    Ok(())
}

/// A cell of a table drawn with no output locale, as the engine's
/// own grid writes it: null empty, a text bare, anything else in its
/// Quarb form.
fn plain_cell(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Str(s) => s.clone(),
        other => other.display_form(),
    }
}

/// Records as columns, as the `@| pretty` and `@| csv` commands print
/// them: `--pretty` and `--csv` are the query with the command appended.
fn write_table(
    out: &mut impl std::io::Write,
    values: &[Value],
    named: Option<&[String]>,
    csv: bool,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    // `--pretty` prints what `@| pretty` prints (the user's ruling of
    // 2026-11-26, "the flag follows the command"; spec: Output
    // Commands): a float to the session's digits, a numeric column
    // right-aligned on its decimal point, a text column left. It
    // drew the plain grid, every column left, so a column of numbers
    // read differently under the flag and after the command.
    let precision = oc.session.borrow().precision;
    let plain = plain_cell;
    let text = match (oc.locale.map(|(l, _)| l), csv) {
        (Some(l), true) => quarb::tabulate_in(values, named, true, l.csv_delimiter, &|v| l.cell(v)),
        // (the run's locale writes the numbers and reads no text:
        // a text stands as a number under the grid's own locale
        // alone, `@| pretty(--locale=tag)`, the user's ruling of
        // 2026-12-23, L117)
        (Some(l), false) => quarb::tabulate_pretty_in(values, named, &l, precision),
        (None, true) => quarb::tabulate(values, named, true),
        (None, false) => quarb::tabulate_pretty(values, named, b',', &plain, precision),
    };
    writeln!(out, "{text}")?;
    Ok(())
}

/// Decide the output locale by its layers, nearest first: --locale,
/// QUARB_LOCALE, the config file, the system locale (LC_ALL, then
/// LANG; C and POSIX are canonical), else canonical. A tag no table
/// covers is reported on stderr and renders canonically.
fn set_output_locale(
    cli: &Cli,
) -> anyhow::Result<Option<(quarb::locale::OutputLocale, &'static str)>> {
    let layers: [(&'static str, Option<String>); 4] = [
        ("--locale", cli.locale.clone()),
        ("QUARB_LOCALE", std::env::var("QUARB_LOCALE").ok()),
        ("config", config_locale()),
        (
            "system",
            std::env::var("LC_ALL")
                .ok()
                .filter(|v| !v.is_empty())
                .or_else(|| std::env::var("LANG").ok()),
        ),
    ];
    let chosen = layers
        .iter()
        .find_map(|(layer, tag)| tag.as_deref().map(|t| (*layer, t.to_string())));
    let Some((layer, tag)) = chosen else {
        return Ok(None);
    };
    if quarb::locale::is_canonical(&tag) {
        return Ok(None);
    }
    match quarb::locale::for_tag(&tag) {
        Some(mut l) => {
            l.grouping = cli.grouping
                || std::env::var("QUARB_GROUPING").is_ok_and(|v| v == "1" || v == "true")
                || config_output("grouping").is_some_and(|v| v.as_bool() == Some(true));
            note_info(LOCALE, layer, format!("locale: {tag} (from {layer})"));
            return Ok(Some((l, layer)));
        }
        // a tag without rules is replaced by the canonical form,
        // warned about whatever layer named it (spec: Diagnostics)
        None => {
            note_warning(
                LOCALE_UNKNOWN,
                layer,
                format!(
                    "locale: {tag} (from {layer}) has no rendering rules; canonical (shipped: {}; C is the canonical form)",
                    quarb::locale::SHIPPED.join(", ")
                ),
            );
        }
    }
    Ok(None)
}

/// `[output] locale = "…"` in ~/.quarb/config.toml (QUARB_CONFIG
/// names another file).
fn config_locale() -> Option<String> {
    config_output("locale")?.as_str().map(str::to_string)
}

/// One key of the config file's `[output]` table.
fn config_output(key: &str) -> Option<toml::Value> {
    let path = match std::env::var_os("QUARB_CONFIG") {
        Some(p) => PathBuf::from(p),
        None => std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".quarb/config.toml"))?,
    };
    let text = std::fs::read_to_string(path).ok()?;
    let doc: toml::Table = toml::from_str(&text).ok()?;
    doc.get("output")?.get(key).cloned()
}

/// A save's refusal, as the error the tool tells it by, `error
/// REFUSED (save): …`, the words as they were (the engine's item
/// WI115; lang's reading under the user's ruling L110 of 2026-12-22,
/// and its ruling of 2026-12-23 for the rest): of a name that
/// stands, of a name whose form a save does not write, of a record
/// that is no file, and of a layer that cannot be saved beside the
/// answer as it is named. Through 0.79 each printed with no code,
/// as the plain `Error:`. A failure of the disk under a save
/// ("creating …", "writing …") is no refusal and stays plain.
fn save_refused(why: impl Into<String>) -> anyhow::Error {
    quarb::QuarbError::refused(why).with_site("save").into()
}

/// The words of a save to a name that stands, with the option that
/// lets it through: the reader who meets the refusal wants that word
/// (lang's note on the fourth working pin, 2026-12-23; the ruling of
/// L106 gave `--overwrite`). A directory is never replaced, with the
/// option as without it (the user's ruling of 2026-12-23 on L113:
/// "(b) as recommended - --overwrite only replaces files, not whole
/// directories"), and its line says what the option does replace and
/// what lets the save through.
fn name_stands_said(path: &Path) -> String {
    if path.is_dir() {
        return format!(
            "{} is a directory, and a directory is never replaced: --overwrite replaces a \
             file, an archive or a table; take the directory away to save there",
            path.display()
        );
    }
    format!("{} already exists: --overwrite replaces it", path.display())
}

/// The same of a table that stands in a database, where `--as` saves
/// the answer under another name beside it.
fn table_stands_said(table: &str, path: &Path) -> String {
    format!(
        "table '{table}' already exists in {}: --overwrite replaces it, and --as NAME saves \
         beside it",
        path.display()
    )
}

/// The refusal of a save to a file, an archive or a directory that
/// stands.
fn already_exists(path: &Path) -> anyhow::Error {
    save_refused(name_stands_said(path))
}

/// The form a save writes, taken from the name it is given (spec:
/// Adapters, the paragraph on materialization; the user's ruling of
/// 2026-12-22, L106: "agreed: 1(a) and 2(a)").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SaveForm {
    /// `.json`: a JSON document, an array of the rows.
    Json,
    /// `.csv`: a delimited file in the canonical form, a comma
    /// between cells and a point in a number under every output
    /// locale, "so that it reads back as what was saved". `.tsv` is
    /// the same with a tab, which the writer has (the specification
    /// names `.csv` alone). The delimiter.
    Delimited(u8),
    /// `.tar`, `.tar.gz`, `.tgz` and `.zip`, an archive, and a name
    /// that ends in a slash, a directory: one file a record.
    Files,
    /// A name whose extension belongs to no format, or that has
    /// none: a table of a SQLite file.
    Sqlite,
}

/// The forms that a save writes, as a refusal names them.
const SAVE_FORMS: &str = ".json (a JSON document), .csv and .tsv (a delimited file), .tar, \
                          .tar.gz, .tgz and .zip (an archive of files), a name that ends in a \
                          slash (a directory of files), and a name whose extension belongs to no \
                          format, or that has none (a SQLite database)";

/// The form of a save under `path`. A name whose extension belongs
/// to a format that is read and not written, a workbook's among
/// them, is refused with the forms that are written: "under such a
/// name the artifact would not re-enter the model". Through 0.79 a
/// SQLite database was written under such a name, and under `.csv`
/// too, which no mount of the name read back (lang's use case of
/// 2026-12-22). `switch` is the switch that gave the name, as the
/// refusal writes it: `--save ` or `--prov=`.
fn save_form(path: &Path, switch: &str) -> anyhow::Result<SaveForm> {
    let name = path.as_os_str().to_string_lossy();
    if names_files(&name) {
        return Ok(SaveForm::Files);
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "json" => Ok(SaveForm::Json),
        "csv" => Ok(SaveForm::Delimited(b',')),
        "tsv" => Ok(SaveForm::Delimited(b'\t')),
        _ if read_by_its_name(path) => Err(save_refused(format!(
            "{switch}{name}: a .{ext} file is read and not written; a save writes {SAVE_FORMS}"
        ))),
        _ => Ok(SaveForm::Sqlite),
    }
}

/// Whether a name's extension belongs to a format that this build
/// reads by it, the opener's own lists
/// ([`quarb_open::read_by_extension`]).
#[cfg(feature = "adapters")]
fn read_by_its_name(path: &Path) -> bool {
    quarb_open::read_by_extension(path)
}

/// The calculator profile opens no source, so no extension belongs
/// to a format that it reads: every other name is a database's, as
/// it was.
#[cfg(not(feature = "adapters"))]
fn read_by_its_name(_: &Path) -> bool {
    false
}

/// Whether `--save`'s name asks for files: an archive by its
/// extension (`.tar.gz`, `.tgz`, `.tar`, `.zip`), or a directory by the
/// `/` it ends in.
fn names_files(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name.ends_with('/')
        || name.ends_with(std::path::MAIN_SEPARATOR)
        || [".tar.gz", ".tgz", ".tar", ".zip"]
            .iter()
            .any(|ext| lower.ends_with(ext))
}

/// Write a saved file whole: a JSON document, a delimited file, an
/// archive. A name that stands is refused, unless the save is told
/// to replace what stands there (`overwrite`). Without it the
/// existence check and the create are one atomic open, so a
/// concurrent writer cannot slip between.
fn write_saved(path: &Path, bytes: &[u8], overwrite: bool) -> anyhow::Result<()> {
    use std::io::Write as _;
    // (a directory under the name is never replaced: told as the
    // save's refusal, where the open's own error was the system's)
    if path.is_dir() {
        return Err(already_exists(path));
    }
    let mut open = std::fs::OpenOptions::new();
    open.write(true);
    if overwrite {
        open.create(true).truncate(true);
    } else {
        open.create_new(true);
    }
    let mut file = match open.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(already_exists(path));
        }
        Err(e) => return Err(e).with_context(|| format!("creating {}", path.display())),
    };
    file.write_all(bytes)
        .with_context(|| format!("writing {}", path.display()))
}

/// Write a result's files (the user's ruling of 2026-12-03): one
/// file for each record with the fields `path` and `content`, into
/// the archive the name asks for by its extension, or under the
/// directory a name ending in `/` names. The records are checked
/// before anything is written, and neither the archive nor the
/// directory may exist, unless the save is told to replace what
/// stands under the name (`overwrite`). Until 0.76.0 `--save
/// site.tar.gz` wrote a SQLite database under that name.
#[cfg(feature = "adapters")]
fn save_files(
    path: &Path,
    name: &str,
    values: &[Value],
    stamp: u64,
    overwrite: bool,
) -> anyhow::Result<()> {
    use quarb_archive::pack::{Packing, files, pack};
    use std::io::Write as _;
    let files = files(values).map_err(|why| save_refused(format!("--save {name}: {why}")))?;
    let Some(packing) = Packing::of_name(name) else {
        // a directory: made here, so nothing in it is another's.
        // One that stands is never replaced, with `--overwrite` as
        // without it (L113, (b)): through the fourth working pin the
        // option took the directory away whole, with the files of
        // the save before and whatever else stood in it.
        if path.exists() {
            return Err(already_exists(path));
        }
        std::fs::create_dir_all(path).with_context(|| format!("creating {}", path.display()))?;
        for f in &files {
            let at = path.join(&f.path);
            if let Some(parent) = at.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("creating {}", parent.display()))?;
            }
            std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&at)
                .and_then(|mut file| file.write_all(&f.bytes))
                .with_context(|| format!("writing {}", at.display()))?;
        }
        return Ok(());
    };
    let bytes = pack(&files, packing, stamp)
        .map_err(|why| save_refused(format!("--save {name}: {why}")))?;
    write_saved(path, &bytes, overwrite)
}

/// The calculator profile links no archive writer.
#[cfg(not(feature = "adapters"))]
fn save_files(_: &Path, name: &str, _: &[Value], _: u64, _: bool) -> anyhow::Result<()> {
    Err(save_refused(format!(
        "--save {name}: an archive or a directory of files is written by qua; this build writes \
         .json, .csv, .tsv and SQLite"
    )))
}

/// Materialize a result in the form its name asks for
/// ([`SaveForm`]): `.json` writes a JSON array (records as objects,
/// the shape the JSON adapter reads back); `.csv` and `.tsv` a
/// delimited file, a header of the records' fields and a row a
/// record, scalars a `value` column, in the canonical form whatever
/// the output locale; an archive's name or a directory's the
/// result's files ([`save_files`]); and a name of no format a SQLite
/// table ([`save_table`]). What stands under the name is not
/// replaced unless the save is told to (`overwrite`): a file, an
/// archive or a directory that exists, and in a SQLite file a table
/// of the same name, refuse the save. Answers what it saved,
/// "row(s)" or "file(s)", for the tool's line.
fn save_result(
    path: &Path,
    table: &str,
    values: Vec<Value>,
    stamp: u64,
    overwrite: bool,
) -> anyhow::Result<&'static str> {
    let name = path.as_os_str().to_string_lossy();
    match save_form(path, "--save ")? {
        SaveForm::Files => {
            save_files(path, &name, &values, stamp, overwrite)?;
            Ok("file(s)")
        }
        SaveForm::Json => {
            let items: Vec<String> = values.iter().map(|v| v.to_json()).collect();
            let text = format!("[{}]\n", items.join(",\n "));
            write_saved(path, text.as_bytes(), overwrite)?;
            Ok("row(s)")
        }
        SaveForm::Delimited(delimiter) => {
            // the engine's writer of `@| csv` with the canonical cell,
            // whatever locale the run prints under: a point in a
            // number, so that the file reads back as what was saved
            let text = quarb::tabulate_with(&values, None, true, delimiter);
            write_saved(path, format!("{text}\n").as_bytes(), overwrite)?;
            Ok("row(s)")
        }
        SaveForm::Sqlite => {
            save_table(path, table, values, overwrite)?;
            Ok("row(s)")
        }
    }
}

/// A result as a table of a SQLite file: the records' fields are the
/// columns (first-appearance union), scalars a single `value`
/// column. A table of the same name refuses the save, unless it is
/// told to replace it (`overwrite`): the table is then dropped and
/// made anew in the one transaction, and the rest of the database
/// stands.
fn save_table(path: &Path, table: &str, values: Vec<Value>, overwrite: bool) -> anyhow::Result<()> {
    let mut conn =
        rusqlite::Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name = ?1",
        [table],
        |r| r.get(0),
    )?;
    if exists > 0 && !overwrite {
        return Err(save_refused(table_stands_said(table, path)));
    }
    let mut columns: Vec<String> = Vec::new();
    let all_records = values.iter().all(|v| matches!(v, Value::Record(_)));
    if all_records {
        for v in &values {
            if let Value::Record(fields) = v {
                for (k, _) in fields {
                    if !columns.contains(k) {
                        columns.push(k.clone());
                    }
                }
            }
        }
    }
    if columns.is_empty() {
        columns.push("value".to_string());
    }
    // Identifiers come from the data (record field names can be
    // arbitrary document keys): escape embedded quotes rather than
    // letting them break — or rewrite — the statement.
    let ident = |name: &str| format!("\"{}\"", name.replace('"', "\"\""));
    let decl: Vec<String> = columns.iter().map(|c| ident(c)).collect();
    // One transaction for the whole save: per-row implicit
    // transactions would fsync every insert.
    let tx = conn.transaction()?;
    if exists > 0 {
        tx.execute(&format!("DROP TABLE {}", ident(table)), [])?;
    }
    tx.execute(
        &format!("CREATE TABLE {} ({})", ident(table), decl.join(", ")),
        [],
    )?;
    let placeholders: Vec<String> = (1..=columns.len()).map(|i| format!("?{i}")).collect();
    {
        let mut stmt = tx.prepare(&format!(
            "INSERT INTO {} ({}) VALUES ({})",
            ident(table),
            decl.join(", "),
            placeholders.join(", ")
        ))?;
        for v in values {
            let row: Vec<rusqlite::types::Value> = if all_records {
                let Value::Record(fields) = &v else {
                    unreachable!()
                };
                columns
                    .iter()
                    .map(|c| {
                        fields
                            .iter()
                            .find(|(k, _)| k == c)
                            .map(|(_, v)| sqlite_value(v))
                            .unwrap_or(rusqlite::types::Value::Null)
                    })
                    .collect()
            } else {
                vec![sqlite_value(&v)]
            };
            stmt.execute(rusqlite::params_from_iter(row))?;
        }
    }
    tx.commit()?;
    Ok(())
}

fn sqlite_value(v: &Value) -> rusqlite::types::Value {
    match v {
        Value::Null => rusqlite::types::Value::Null,
        Value::Bool(b) => rusqlite::types::Value::Integer(*b as i64),
        Value::Int(n) => rusqlite::types::Value::Integer(*n),
        Value::Float(f) => rusqlite::types::Value::Real(*f),
        // bytes are a blob (spec: Bytes), read back as bytes
        Value::Bytes(b) => rusqlite::types::Value::Blob(b.to_vec()),
        other => rusqlite::types::Value::Text(other.to_string()),
    }
}

/// The export's source for a run that reads nothing (an expression
/// head with no input): none is declared.
const NOTHING_READ: &str = "";

/// The sources a run was given, as the export's header declares
/// them (`.?q`): each as the source it names, the file or the store
/// and nothing of how it is read ([`quarb::target_source`]), under
/// its mount's name where it was given one. `sources` holds one
/// mount string a line. Until 0.78 the header held them as written,
/// a store's user and password with them (lang's finding S26 of
/// 2026-12-04).
fn declared_sources(sources: &str) -> String {
    sources
        .lines()
        .map(|one| match written_mount(one) {
            (Some(name), target) => format!("{name}={}", quarb::target_source(&target)),
            (None, target) => quarb::target_source(&target),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A mount string of the run as its name, where it has one, and its
/// target as written.
fn written_mount(one: &str) -> (Option<String>, String) {
    #[cfg(feature = "adapters")]
    if let Some((name, target)) = quarb_open::split_alias(Path::new(one)) {
        return (Some(name), target.display().to_string());
    }
    (None, one.to_string())
}

/// A source as the export declares it (`.?srcN`). A mount answers
/// its NAME for its nodes (the user's ruling of 2026-12-05, D19),
/// and the export declares what that name stands for in this run:
/// the store or the file the mount's target names, with no userinfo
/// and no option. A source that is no mount's name of this run is
/// declared as it stands. (Until 0.80 a node that a model elevated
/// answered such a source, a derivation; it answers the sources of
/// its value since.)
fn declared_source(sources: &str, source: &str) -> String {
    sources
        .lines()
        .enumerate()
        .map(|(i, one)| (i, written_mount(one)))
        .find(|(i, (name, target))| match name {
            Some(name) => name == source,
            None => default_name(target, *i).as_deref() == Some(source),
        })
        .map_or_else(
            || source.to_string(),
            |(_, (_, target))| quarb::target_source(&target),
        )
}

/// The name the run gave a mount string with none, the `i`th of its
/// sources, beside the others ([`input_name`]).
fn default_name(target: &str, i: usize) -> Option<String> {
    #[cfg(feature = "adapters")]
    return Some(input_name(Path::new(target), i));
    #[cfg(not(feature = "adapters"))]
    {
        let _ = (target, i);
        None
    }
}

/// The one source's mount string as the command line wrote it, for
/// the table of mounts (spec: The Provenance Layer, "its mount string
/// … without the credentials a target carries": the readings, the
/// path and every other option stay, since they say how the source
/// is read). The export's header names the file or the store alone
/// ([`quarb::target_source`]) whatever is written here.
///
/// (Each door handed the run the path after its options were taken
/// off, the web level what follows `web:` and a database its file,
/// so the table of an apex mount lost a file's options, the `web:`
/// reading and a path's quotes: `notes.txt?format=yaml` read from the
/// table was JSON, `semi.csv` had one column and `site` was a
/// directory. A source under a name was written whole. The review of
/// 2026-12-17, frontends B9.)
fn written_source(cli: &Cli) -> String {
    cli.paths
        .first()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

/// The sources' text for a run that may tell where its values were
/// read: the export (`--kaiv`), the layer by the switch (`--prov`),
/// and a query that names the session's setting (`session(--prov)`,
/// which the parsed query decides: [`quarb::Query::asks_layer`]).
/// Any other run is handed none.
fn told_sources<'a>(cli: &Cli, query: &str, sources: &'a str) -> Option<&'a str> {
    // (a resident session serves queries it has not seen yet, and
    // one of them may name the session's setting: it holds the text)
    (cli.kaiv
        || layer_switch(cli)
        || query.contains("--prov")
        || query.contains("-digest")
        || cli.resident_serve)
        .then_some(sources)
}

/// Whether the command line asks for the provenance layer: `--prov`,
/// alone or with its file, `--prov-fd`, or a digest's switch outside
/// the export (the user's words of 2026-12-23: "whether it's
/// digest-only or not, it goes in the same layer").
fn layer_switch(cli: &Cli) -> bool {
    cli.prov.is_some() || cli.prov_fd.is_some() || (!cli.kaiv && digest_switches(cli).any())
}

/// The digests the command line asks for, each by its switch.
fn digest_switches(cli: &Cli) -> quarb::EntryDigests {
    quarb::EntryDigests {
        node: cli.node_digest,
        ancestry: cli.ancestry_digest,
        subtree: cli.subtree_digest,
    }
}

/// Whether the command line asks for the place in its layer, the
/// source, the path and the identifier of each entry: `--prov` in
/// each of its forms asks for it. `--prov-fd` is a place to write and
/// asks for nothing by itself: beside a digest's switch the
/// descriptor takes a layer of digests, and with no switch of content
/// beside it the layer holds the place, as before the digests had
/// switches. (The place and digests together on a descriptor:
/// `--prov=/dev/fd/N` with the digest's switch.)
fn place_switch(cli: &Cli) -> bool {
    cli.prov.is_some() || (cli.prov_fd.is_some() && !digest_switches(cli).any())
}

/// The switch that asks for the layer, as a line names it.
fn layer_option(cli: &Cli) -> &'static str {
    if cli.prov.is_some() || cli.prov_fd.is_some() {
        "--prov"
    } else if cli.node_digest {
        "--node-digest"
    } else if cli.ancestry_digest {
        "--ancestry-digest"
    } else {
        "--subtree-digest"
    }
}

/// The table of mounts of a run (spec: The Provenance Layer): for
/// each name a source is mounted under, its mount string without the
/// credentials a target carries, an apex mount under the name its
/// provenance writes (`quarb::target::source_name`; the empty name
/// until 0.80).
/// An entry names its source by the mount's name, which is the run's
/// own word, and the table is what lets the layer be read apart from
/// the run. `sources` holds one mount string a line.
fn mounts_table(sources: &str) -> Vec<(String, String)> {
    let written: Vec<&str> = sources.lines().collect();
    let apex = matches!(written.as_slice(), [one] if written_mount(one).0.is_none());
    written
        .iter()
        .enumerate()
        .map(|(i, one)| {
            let (name, target) = written_mount(one);
            let name = match name {
                Some(name) => name,
                None if apex => quarb::target::source_name(&target),
                None => default_name(&target, i).unwrap_or_default(),
            };
            (name, quarb::target::without_credentials(&target))
        })
        .collect()
}

/// The name of the layer saved beside a saved result (spec: The
/// Provenance Layer; the user's ruling of 2026-12-07, AS133): the
/// file's name with `.prov` before its extension, `out.prov.json`
/// beside `out.json`. The extension is what follows the last dot of
/// the name, and a name with none takes `.prov` at its end. (A dot
/// that opens the name opens a hidden file's and is no extension's.)
fn prov_beside(path: &Path) -> anyhow::Result<PathBuf> {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return Err(save_refused(format!(
            "--save {}: the provenance is saved beside the file under its name with '.prov' \
             before the extension, and this name is not one to build it from: name the \
             provenance layer's file, --prov=FILE",
            path.display()
        )));
    };
    let beside = match name.rfind('.') {
        Some(at) if at > 0 => format!("{}.prov{}", &name[..at], &name[at..]),
        _ => format!("{name}.prov"),
    };
    Ok(path.with_file_name(beside))
}

/// Why a save to `path` is refused for what stands there, as
/// [`save_result`] refuses it: a file that exists, or the table in a
/// SQLite file that exists. Asked ahead where a run saves two files,
/// so that neither is written where one is refused. A save that is
/// told to replace what stands (`overwrite`) is barred by neither;
/// what stands under a table's name and is no database bars it
/// still.
fn save_blocked(path: &Path, table: &str, form: SaveForm, overwrite: bool) -> Option<String> {
    if !path.exists() {
        return None;
    }
    if form != SaveForm::Sqlite {
        // (a directory bars the save with the option too)
        return (!overwrite || path.is_dir()).then(|| name_stands_said(path));
    }
    // What stands there and cannot be read as a database is in the
    // way too: a file that is none, a directory. It was passed as a
    // name not taken, so the run wrote the answer and then failed on
    // the layer ("--prov: saving the provenance beside h1.db",
    // "file is not a database"), and the second try was refused for
    // the half the first had written. (The review of 2026-12-17,
    // frontends B12.)
    let unread = |e: rusqlite::Error| {
        format!(
            "{} stands and is no SQLite database to save into ({e})",
            path.display()
        )
    };
    let conn = match rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ) {
        Ok(conn) => conn,
        Err(e) => return Some(unread(e)),
    };
    let exists: i64 = match conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name = ?1",
        [table],
        |r| r.get(0),
    ) {
        Ok(n) => n,
        Err(e) => return Some(unread(e)),
    };
    (exists > 0 && !overwrite).then(|| table_stands_said(table, path))
}

/// Whether a SQLite file holds a table of the name.
fn table_stands(path: &Path, table: &str) -> bool {
    path.is_file()
        && rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|conn| {
                conn.query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name = ?1",
                    [table],
                    |r| r.get::<_, i64>(0),
                )
            })
            .is_ok_and(|n| n > 0)
}

/// Under `--overwrite`: the layer that an earlier save wrote beside
/// the answer about to be replaced, where this run writes none in
/// its place. `--overwrite` does not replace an answer and leave an
/// older layer beside it (the engine's word with WI125): the save
/// is refused with what stands and the two ways on, and nothing is
/// taken away that the command line did not name. `written` is the
/// layer's file that this run writes, where it writes one. The
/// layer of a table is the table of its name in the layer's file.
fn layer_left_behind(
    path: &Path,
    table: &str,
    form: SaveForm,
    written: Option<&Path>,
) -> Option<String> {
    let stands = |file: &Path| match form {
        SaveForm::Sqlite => table_stands(file, table),
        SaveForm::Files => false,
        SaveForm::Json | SaveForm::Delimited(_) => file.is_file(),
    };
    let beside = prov_beside(path).ok()?;
    if written == Some(beside.as_path()) || !stands(path) || !stands(&beside) {
        return None;
    }
    let (name, layer) = (path.display(), beside.display());
    Some(match form {
        SaveForm::Sqlite => format!(
            "--save {name} --overwrite: the table '{table}' of {layer} is the provenance of the \
             table that is saved there, and would be left beside one that it does not describe; \
             save the new result's provenance in its place (--prov), or take that table away"
        ),
        _ => format!(
            "--save {name} --overwrite: {layer} is the provenance of the result that is saved \
             there, and would be left beside one that it does not describe; save the new \
             result's provenance in its place (--prov), or take the file away"
        ),
    })
}

/// `--save FILE` under the layer (spec: The Provenance Layer; the
/// user's ruling of 2026-12-07, AS133): the answer saved as a plain
/// run saves it, and the layer saved beside it in the form the
/// answer is saved in, each value replaced by its provenance: the
/// list of its entry records in a `.json` file, and its line in a
/// cell of a delimited file or of a SQLite table, which is a text,
/// under the answer's columns and table name. Told to replace what
/// stands (`--overwrite`), the save replaces the pair, the answer
/// and its layer. The layer's file is the saved file's name with
/// `.prov` before its extension, or the file `--prov=FILE` names,
/// whose own name then says its form as a saved file's does. The
/// table of mounts and the run's settings are written beside the
/// layer, as beside one written apart.
///
/// A save of files, an archive or a directory, has no layer yet (the
/// question AS151 is open) and is refused before anything is
/// written.
#[allow(clippy::too_many_arguments)]
fn save_with_layer(
    rows: Vec<quarb::Traced>,
    layers: Vec<quarb::Layer>,
    path: &Path,
    table: &str,
    query: &str,
    sources: &str,
    diagnostics: &[quarb::Diagnostic],
    subtrees: Option<&[(String, Option<String>)]>,
    render: impl Fn(NodeId) -> String,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    let name = path.as_os_str().to_string_lossy();
    let beside = match &oc.prov_file {
        Some(named) => named.clone(),
        None => prov_beside(path)?,
    };
    let beside_name = beside.as_os_str().to_string_lossy();
    if names_files(&name) {
        return Err(save_refused(format!(
            "--save {name}: the provenance of a save of files is not written yet: save the \
             files without --prov, or the result as a .json, .csv or .tsv file or a SQLite table"
        )));
    }
    if names_files(&beside_name) {
        return Err(save_refused(format!(
            "--prov={beside_name}: beside a saved result the provenance layer is saved as the \
             result is, \
             in a .json, .csv or .tsv file or a SQLite table, and this name is an archive's or \
             a directory's"
        )));
    }
    if beside == path {
        return Err(save_refused(format!(
            "--prov={name}: the provenance layer's file is the saved file itself: name another, \
             or leave the name to the save (--prov alone)"
        )));
    }
    // A descriptor has no form beside a save, under either spelling:
    // `--prov-fd=3 --save` is refused where the options are read, and
    // `--prov=/dev/fd/3 --save` wrote a SQLite file through the
    // descriptor. (The review of 2026-12-17, frontends B15.)
    if descriptor_of(&beside).is_some() {
        return Err(save_refused(format!(
            "--prov={beside_name}: beside a saved result the provenance layer is saved as the \
             result is, \
             in a .json, .csv or .tsv file or a SQLite table, and this name is a descriptor's: \
             name a file, or leave the name to the save (--prov alone)"
        )));
    }
    // Each file's form is its own name's: the layer beside a
    // delimited file is a delimited file, each cell the line of the
    // cell in its place.
    let form = save_form(path, "--save ")?;
    let beside_form = save_form(&beside, "--prov=")?;
    // What stands in the way of either file is told before anything
    // is written, the answer's first, so a refusal leaves nothing
    // half written. Told to replace what stands, the save replaces
    // the pair; where the layer goes to a file of another name, the
    // one that stands beside the answer would be left behind.
    for (target, form) in [(path, form), (beside.as_path(), beside_form)] {
        if let Some(why) = save_blocked(target, table, form, oc.overwrite) {
            return Err(save_refused(why));
        }
    }
    if oc.overwrite
        && let Some(why) = layer_left_behind(path, table, form, Some(&beside))
    {
        return Err(save_refused(why));
    }
    // The answer, as the plain door hands it to a save: nodes as
    // their locators where no thread holds a value, else the values.
    let all_nodes = rows.iter().all(|r| r.topic.is_none());
    let values: Vec<Value> = rows
        .iter()
        .map(|r| match &r.topic {
            Some(v) if !all_nodes => v.clone(),
            _ => Value::Str(render(r.node)),
        })
        .collect();
    // The layer: at each place of each result the provenance of the
    // value there, the list of entry records where the form holds
    // structure and the line where a cell is a text.
    let lines = beside_form != SaveForm::Json;
    let place = |layer: &quarb::Layer, value: &Value| {
        if lines {
            layer.lines_in_shape_of(value)
        } else {
            layer.in_shape_of(value)
        }
    };
    // A table and a library value are saved as their rows (see the
    // plain save), and the layer's file has one row for each: a row's
    // own layer where the layer keeps the rows apart, and the whole's
    // where a command computed the table as a whole.
    let mut spread: Vec<Value> = Vec::with_capacity(values.len());
    let mut mirror: Vec<Value> = Vec::with_capacity(values.len());
    for (value, layer) in values.into_iter().zip(&layers) {
        let its_rows = match &value {
            Value::Table(t) => Some(t.rows_value()),
            Value::Foreign(f) => f.rows().ok(),
            _ => None,
        };
        match its_rows {
            Some(Value::List(items)) => {
                let own: Vec<&quarb::Layer> = match layer {
                    quarb::Layer::List(rows) if rows.len() == items.len() => rows.iter().collect(),
                    whole => vec![whole; items.len()],
                };
                for (item, layer) in items.iter().zip(own) {
                    mirror.push(place(layer, item));
                    spread.push(item.clone());
                }
            }
            Some(other) => {
                mirror.push(place(layer, &other));
                spread.push(other);
            }
            None => {
                mirror.push(place(layer, &value));
                spread.push(value);
            }
        }
    }
    let values = spread;
    let n = values.len();
    // files are stamped with the run's instant, and with the epoch
    // under a reproducible run
    let stamp = if oc.session.borrow().reproducible {
        0
    } else {
        u64::try_from(oc.now.0).unwrap_or(0)
    };
    // (the files' digests first: a file that cannot be read for its
    // digest fails the run before the answer and its layer are saved)
    let taken = take_file_digests(&beside, sources, oc)?;
    let what = save_result(path, table, values, stamp, oc.overwrite)?;
    save_result(&beside, table, mirror, stamp, oc.overwrite)
        .with_context(|| format!("--prov: saving the provenance beside {name}"))?;
    write_sidecar(
        &beside,
        query,
        sources,
        diagnostics,
        subtrees,
        taken,
        Some(path),
        oc,
    )?;
    eprintln!("saved {n} {what} to {}", path.display());
    eprintln!("saved the provenance to {}", beside.display());
    Ok(())
}

/// The answer as a plain run prints it, and the provenance layer
/// written apart (`--prov=FILE`; the user's rulings of 2026-12-07,
/// AS122, AS127 and AS129). FILE holds the layer in the answer's own
/// format and shape, each value replaced by its provenance: the list
/// of its entry records where the format holds structure (the plain
/// form, `--json`, `--jsonl`), and its line where a cell is a text
/// (`--csv`, `--pretty`, a closing `@| csv` or `@| pretty`). The two
/// are written by one printer from one list of results, so they have
/// a row for a row and, where there is one, the same header: the
/// query that reads a datum in the answer reads its provenance in
/// FILE. FILE may be a descriptor's path, `/dev/fd/3`.
///
/// FILE is plain UTF-8: an `@| encoding(…)` and `| copy` are the
/// answer's alone. The table of mounts has no place in the data's
/// shape and is not in FILE.
fn emit_mirror(
    rows: Vec<quarb::Traced>,
    layers: Vec<quarb::Layer>,
    closing: Option<quarb::ClosingTable>,
    file: &Path,
    render: impl Fn(NodeId) -> String,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    use std::io::Write as _;
    let mode = oc.output;
    // The answer, as the plain door hands it: nodes where no thread
    // holds a value, else values, with a thread that still stands on
    // a node among them as that node.
    let result = if rows.iter().all(|r| r.topic.is_none()) {
        QueryResult::Nodes(rows.iter().map(|r| r.node).collect())
    } else {
        QueryResult::Values(
            rows.iter()
                .map(|r| match &r.topic {
                    Some(v) => v.clone(),
                    None => Value::Str(render(r.node)),
                })
                .collect(),
        )
    };
    print_result(
        OutSink::new(oc.encoding.clone(), oc.copy),
        result,
        closing.clone(),
        &render,
        oc,
    )?;
    // The mirror: at each place of each result the provenance of the
    // value there. A cell of a drawn table and of a CSV file is a
    // text and holds the line; a place of a structured form holds the
    // list of entry records.
    let lines = closing.is_some() || matches!(mode, Output::Csv | Output::Table);
    let place = |layer: &quarb::Layer, value: &Value| {
        if lines {
            layer.lines_in_shape_of(value)
        } else {
            layer.in_shape_of(value)
        }
    };
    // (every form but the plain one prints the rows of a table and of
    // a library value as results each: the mirror's rows keep step)
    let expands = mode != Output::Quarb;
    let mut mirror: Vec<Value> = Vec::with_capacity(rows.len());
    for (row, layer) in rows.iter().zip(&layers) {
        let value = match &row.topic {
            None => Value::Str(render(row.node)),
            Some(Value::Node(n)) => Value::Str(render(NodeId(n.id))),
            Some(v) => v.clone(),
        };
        let its_rows = match &value {
            Value::Table(t) if expands => Some(t.rows_value()),
            Value::Foreign(f) if expands => f.rows().ok(),
            _ => None,
        };
        match its_rows {
            Some(its) => match (&its, place(layer, &its)) {
                (Value::List(items), Value::List(shaped)) if items.len() == shaped.len() => {
                    mirror.extend(shaped.iter().cloned())
                }
                (_, shaped) => mirror.push(shaped),
            },
            None => mirror.push(place(layer, &value)),
        }
    }
    let written = || -> anyhow::Result<()> {
        let mut out: Box<dyn std::io::Write + '_> = match &oc.prov_out {
            // (the caller's descriptor, written through as it is: at
            // the place it has reached, in the mode it was opened in)
            Some(taken) => Box::new(std::io::BufWriter::new(&**taken)),
            None => Box::new(std::io::BufWriter::new(std::fs::File::create(file)?)),
        };
        match &closing {
            Some(t) => writeln!(out, "{}", closing_text(&mirror, t, oc))?,
            None => emit_values(&mut out, mirror.clone(), mode, oc)?,
        }
        out.flush()?;
        Ok(())
    };
    written().with_context(|| match oc.prov_fd {
        Some(n) => format!("--prov-fd={n}: writing the provenance to descriptor {n}"),
        None => format!("--prov={}: writing the provenance", file.display()),
    })
}

/// The number of the descriptor a file's name stands for: `/dev/fd/3`
/// and `/proc/self/fd/3` are descriptor 3, and `/dev/stdin`,
/// `/dev/stdout` and `/dev/stderr` the run's own three. (Such a name
/// opened as a file is a second opening: with the answer redirected
/// to a file, `--prov=/dev/stdout` emptied that file under the
/// answer already written to it.)
fn descriptor_of(file: &Path) -> Option<u32> {
    let text = file.to_str()?;
    match text {
        "/dev/stdin" => return Some(0),
        "/dev/stdout" => return Some(1),
        "/dev/stderr" => return Some(2),
        _ => {}
    }
    let number = text
        .strip_prefix("/dev/fd/")
        .or_else(|| text.strip_prefix("/proc/self/fd/"))?;
    number.parse().ok()
}

/// The descriptor a provenance layer is written to (`--prov-fd=N`,
/// or `--prov` with a descriptor's path), taken when the command line
/// is read, before the tool opens a file of its own. `typed` is the
/// switch as it was written, for a refusal.
///
/// A descriptor is written through as it is: the caller's own open
/// file, at the place it has reached and in the mode it was opened
/// in, so `3>> prov.csv` appends and a line the caller wrote first
/// stays. Opening its path again is another thing on Linux, a second
/// opening of the file at its start: it would write over what the
/// caller wrote, and would empty a file the caller had opened for
/// reading. And a number that the caller did NOT open is free for the
/// tool's own next file: with descriptor 3 closed, the layer would
/// have been written into the source the tool had just opened. So
/// the descriptor is checked and taken first, and refused where it is
/// not open for writing.
#[cfg(unix)]
fn adopt_descriptor(n: u32, typed: &str) -> anyhow::Result<std::sync::Arc<std::fs::File>> {
    use std::os::fd::FromRawFd as _;
    if n < 3 {
        anyhow::bail!(
            "{typed}: descriptors 0, 1 and 2 are the run's input, its result and its \
             diagnostics; the provenance takes one from 3 up, as in `3> prov.csv`"
        );
    }
    let fd = i32::try_from(n).map_err(|_| anyhow::anyhow!("{typed}: {n} is no descriptor"))?;
    // SAFETY: `fcntl` with `F_GETFL` reads the status flags of a
    // descriptor and fails, changing nothing, where it is not open.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags == -1 {
        anyhow::bail!(
            "{typed}: descriptor {n} is not open; open it where the command is run, as in \
             `{n}> prov.csv`"
        );
    }
    if flags & libc::O_ACCMODE == libc::O_RDONLY {
        anyhow::bail!(
            "{typed}: descriptor {n} is open for reading, and the provenance is written to \
             it; open it for writing, as in `{n}> prov.csv`"
        );
    }
    // SAFETY: the descriptor is open (checked above) and was handed to
    // this process by its caller. Nothing in this process holds it:
    // this runs once, as the command line is read, before any file
    // is opened.
    Ok(std::sync::Arc::new(unsafe {
        std::fs::File::from_raw_fd(fd)
    }))
}

/// A system that hands a program no descriptor by number.
#[cfg(not(unix))]
fn adopt_descriptor(n: u32, typed: &str) -> anyhow::Result<std::sync::Arc<std::fs::File>> {
    let _ = n;
    anyhow::bail!(
        "{typed}: this system hands a program no descriptor by number; write the provenance \
         to a file, --prov=FILE"
    )
}

/// Whether a file's name is a descriptor's or a device's, which has
/// no place for another file beside it: `/dev/fd/3`, `/dev/stdout`,
/// `/proc/self/fd/3`. (The file behind a descriptor cannot be asked:
/// under `3> prov.csv` it is a regular file whose name the tool does
/// not learn.)
fn names_a_descriptor(file: &Path) -> bool {
    file.starts_with("/dev") || file.starts_with("/proc")
}

/// The file digest of each source that is a file (the user's ruling
/// of 2026-12-22, AT3): the SHA-256 of the file's bytes under the
/// mount's name, as the table of mounts names it, in the order of
/// the mounts. The file is what the mount's target names with no
/// reading in front and no option after ([`quarb::target_source`]),
/// as [`quarb::source_modified`] finds it. A source that is no file
/// of this machine has none: a directory, a store, an address, and
/// standard input. A SQLite database, an archive and a workbook are
/// files, and theirs is taken over their bytes as they stand.
fn file_digests(sources: &str, oc: &OutputCtx) -> anyhow::Result<Vec<(String, String)>> {
    // (standard input stands in the table under a word of the
    // tool's, which may be a file's name in the working directory)
    if oc.no_inputs {
        return Ok(Vec::new());
    }
    let mut digests = Vec::new();
    for (name, one) in mounts_table(sources)
        .into_iter()
        .map(|(name, _)| name)
        .zip(sources.lines())
    {
        let file = quarb::target_source(&written_mount(one).1);
        let path = Path::new(&file);
        if file == "-" || !std::fs::metadata(path).is_ok_and(|md| md.is_file()) {
            continue;
        }
        let digest = quarb::file_digest(path)
            .with_context(|| format!("{file}: reading the file for its digest"))?;
        digests.push((name, digest));
    }
    Ok(digests)
}

/// The digests of the files a sidecar names, taken before anything
/// is written (lang's reading of 2026-12-23: "a file digest that
/// cannot be taken fails the run before the layer is written"): each
/// source that is a file, and the model where one is set. A run that
/// fails here leaves nothing behind, where it left a layer without
/// its table. `None` where the run writes no sidecar (a layer that
/// went to a descriptor, with no file named for the table): no file
/// is read for a digest that nothing would hold.
struct FileDigests {
    files: Vec<(String, String)>,
    model: Option<String>,
}

fn take_file_digests(
    mirror: &Path,
    sources: &str,
    oc: &OutputCtx,
) -> anyhow::Result<Option<FileDigests>> {
    if oc.prov_meta.is_none() && names_a_descriptor(mirror) {
        return Ok(None);
    }
    let files = file_digests(sources, oc)?;
    let model = match &oc.model_name {
        Some(model) => Some(
            quarb::file_digest(Path::new(model))
                .with_context(|| format!("--model {model}: reading the file for its digest"))?,
        ),
        None => None,
    };
    Ok(Some(FileDigests { files, model }))
}

/// What a reading of a run's results told of a node that has no
/// digest (`NO_DIGEST`), put among the run's own lines: the layer
/// and the digests of the sources are read once the run has ended
/// and its lines are taken. One line a run, as the run tells it.
fn tell_no_digest(diagnostics: &mut Vec<quarb::Diagnostic>, untold: Option<quarb::Diagnostic>) {
    if let Some(line) = untold
        && !diagnostics
            .iter()
            .any(|d| d.code == quarb::diagnostic::NO_DIGEST)
    {
        diagnostics.push(line);
    }
}

/// The sidecar of a layer written apart (the user's ruling of
/// 2026-12-07, AS127 and AS131): one small JSON document of what the
/// layer stands on, which has no place in the data's shape. An entry
/// names its source by the mount's name, the run's own word, and
/// `mounts` says what each name stood for. Its members, in order:
/// `mounts`, `query` (the text the run was given), `engine` (the
/// version, and a dev build's commit), `instant` (the run's, left out
/// where instants are held back), `origins` (the bound: a number, or
/// `"all"`), `reproducible`, `model` where one is set, and `seed`
/// where the run used one, given or drawn.
///
/// After them, the digests (the user's ruling of 2026-12-22, AT3:
/// "The provenance layer's meta always carries the file digest of
/// each source that is a file, and of the model. Under
/// `--subtree-digest` … the meta carries the subtree digest of each
/// source's root"): `file-digests`, always, a member for each mount
/// that is a file under the mount's name as `mounts` has it, the
/// SHA-256 of the file's bytes ([`file_digests`]); `model-digest`
/// where a model is set, the same of the model's file; and
/// `tree-digests` where the switch asks, a member for each mount
/// (`subtrees`, as [`quarb::source_subtree_digests`] hands them),
/// null for a source that has no digest. Then the seal (the names
/// are the user's of 2026-12-23: "Change the spec terminology to
/// provenance-digest and result-digest"): `provenance-digest`, the
/// SHA-256 of the bytes of the provenance layer's file, and
/// `result-digest`, that of the saved result's file (`answer`) where
/// the run saved one. Until 0.80 the sidecar held no digest.
///
/// Beside a mirror with a name it is `FILE.meta.json`; `--prov-meta`
/// names it elsewhere. A mirror written to a descriptor has no name
/// to stand beside, and has a sidecar only where the switch names
/// one.
fn write_sidecar(
    mirror: &Path,
    query: &str,
    sources: &str,
    diagnostics: &[quarb::Diagnostic],
    subtrees: Option<&[(String, Option<String>)]>,
    taken: Option<FileDigests>,
    answer: Option<&Path>,
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    let target = match (&oc.prov_meta, names_a_descriptor(mirror)) {
        (Some(named), _) => named.clone(),
        (None, false) => {
            let mut name = mirror.as_os_str().to_owned();
            name.push(".meta.json");
            PathBuf::from(name)
        }
        (None, true) => {
            note_info(
                quarb::diagnostic::MOUNTS_NOT_WRITTEN,
                if oc.prov_fd.is_some() {
                    "--prov-fd"
                } else {
                    "--prov"
                },
                "the provenance went to a descriptor, which has no name for a second file \
                 to stand beside: the table of mounts was not written (--prov-meta=FILE \
                 names a file for it)",
            );
            return Ok(());
        }
    };
    // The seed the run used: the one it was given, else the one it
    // drew, which the run tells in its RANDOM_SEED line (the sidecar
    // is the record a reader keeps, and that line is gone with the
    // terminal).
    let drawn = diagnostics
        .iter()
        .find(|d| d.code == quarb::diagnostic::RANDOM_SEED)
        .and_then(|d| d.message.split("--seed=").nth(1))
        .and_then(|rest| {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u64>().ok()
        });
    let (origins, reproducible, seed) = {
        let session = oc.session.borrow();
        (
            session.origins.or(oc.origins),
            session.reproducible,
            session.seed.or(drawn),
        )
    };
    let engine = match BUILD_COMMIT {
        Some(commit) => format!("{} commit {commit}", env!("CARGO_PKG_VERSION")),
        None => env!("CARGO_PKG_VERSION").to_string(),
    };
    let mut members: Vec<(String, Value)> = vec![
        (
            "mounts".to_string(),
            Value::record(
                mounts_table(sources)
                    .into_iter()
                    .map(|(name, mount)| (name, Value::Str(mount)))
                    .collect(),
            ),
        ),
        ("query".to_string(), Value::Str(query.to_string())),
        ("engine".to_string(), Value::Str(engine.trim().to_string())),
    ];
    if !reproducible {
        members.push((
            "instant".to_string(),
            Value::Instant {
                secs: oc.now.0,
                nanos: 0,
                offset_min: Some(0),
                calendar: Default::default(),
            },
        ));
    }
    members.push((
        "origins".to_string(),
        match origins {
            Some(usize::MAX) => Value::Str("all".to_string()),
            Some(n) => Value::Int(n as i64),
            None => Value::Int(quarb::ORIGIN_CAP as i64),
        },
    ));
    members.push(("reproducible".to_string(), Value::Bool(reproducible)));
    if let Some(model) = &oc.model_name {
        members.push(("model".to_string(), Value::Str(model.clone())));
    }
    if let Some(seed) = seed {
        members.push(("seed".to_string(), Value::Int(seed as i64)));
    }
    let text = |digest: String| Value::Str(digest);
    // (taken before the layer was written, [`take_file_digests`]; a
    // caller that took none is one that writes no sidecar, and did
    // not come this far)
    let FileDigests { files, model } = match taken {
        Some(taken) => taken,
        None => FileDigests {
            files: file_digests(sources, oc)?,
            model: None,
        },
    };
    members.push((
        "file-digests".to_string(),
        Value::record(
            files
                .into_iter()
                .map(|(name, digest)| (name, text(digest)))
                .collect(),
        ),
    ));
    if let Some(digest) = model {
        members.push(("model-digest".to_string(), text(digest)));
    }
    if let Some(subtrees) = subtrees {
        // (a member for each mount of the table, under its name)
        let of = |name: &str| {
            subtrees
                .iter()
                .find(|(mount, _)| mount == name)
                .and_then(|(_, digest)| digest.clone())
        };
        members.push((
            "tree-digests".to_string(),
            Value::record(
                mounts_table(sources)
                    .into_iter()
                    .map(|(name, _)| {
                        let digest = of(&name).map_or(Value::Null, text);
                        (name, digest)
                    })
                    .collect(),
            ),
        ));
    }
    // The seal (the user's ruling of 2026-12-23 on L118: "OK, now I
    // understand the seal. Yes, add in 0.80."): the SHA-256 of the
    // bytes of the layer's file, and of the answer's file where the
    // run saved the answer to one, so that this file names by its
    // digest every file the run read and every file it wrote, and
    // one signature on it holds for all of them. A layer that went
    // to a descriptor is no file of a name, and an answer that went
    // to the screen is none.
    if !names_a_descriptor(mirror) {
        let digest = quarb::file_digest(mirror).with_context(|| {
            format!(
                "{}: reading the provenance layer's file for its digest",
                mirror.display()
            )
        })?;
        members.push(("provenance-digest".to_string(), text(digest)));
    }
    if let Some(answer) = answer {
        let digest = quarb::file_digest(answer).with_context(|| {
            format!(
                "{}: reading the saved result for its digest",
                answer.display()
            )
        })?;
        members.push(("result-digest".to_string(), text(digest)));
    }
    std::fs::write(&target, format!("{}\n", Value::record(members).to_json())).with_context(|| {
        format!(
            "{}: writing the table of mounts and the run's settings",
            target.display()
        )
    })
}

/// The provenance layer beside the answer (`--prov`, or a digest's
/// switch alone: `place` says whether the entries name their place).
/// In the plain form, under each result a line for each list of
/// entries, with where in the result it stands and what the entries
/// hold.
/// With `--json`, one document of four members: `results`, the
/// answer as `--json` prints it, `provenance`, the lists of entries
/// in the answer's shape, `mounts`, the table of mounts, and
/// `diagnostics`.
fn emit_prov(
    rows: Vec<quarb::Traced>,
    layers: Vec<quarb::Layer>,
    place: bool,
    sources: &str,
    render: impl Fn(NodeId) -> String,
    diagnostics: &[quarb::Diagnostic],
    oc: &OutputCtx,
) -> anyhow::Result<()> {
    use std::io::Write as _;
    let mut out = OutSink::new(oc.encoding.clone(), oc.copy);
    // each result as the answer prints it: a node by its locator
    // (a reference is the node it names, which may be another than
    // the one its thread stands on)
    let value_of = |row: &quarb::Traced| match &row.topic {
        None => Value::Str(render(row.node)),
        Some(Value::Node(n)) => Value::Str(render(NodeId(n.id))),
        Some(v) => v.clone(),
    };
    match oc.output {
        Output::Quarb => {
            let locale = oc.locale.map(|(l, _)| l);
            let (mode, precision) = {
                let s = oc.session.borrow();
                (s.pretty, s.precision)
            };
            for (row, layer) in rows.iter().zip(&layers) {
                let value = value_of(row);
                if mode.applies(&value) {
                    writeln!(out, "{}", quarb::pretty_value(&value, precision))?;
                } else {
                    match &locale {
                        Some(l) => writeln!(out, "{}", l.display(&value))?,
                        None => writeln!(out, "{}", value.display_form())?,
                    }
                }
                // (a line a list of entries, the places in the result
                // set to one width; a value with no origin has its
                // place and nothing after it)
                for line in layer.printed() {
                    writeln!(out, "{line}")?;
                }
            }
        }
        Output::Json => {
            // The answer as `--json` prints it: a table and a library
            // value are their rows, each a result. The layer stands
            // in the answer's shape (ruling AS129): every place holds
            // the list of the value at that place, and a row of a
            // table that a command computed as a whole has the
            // table's list under each of its fields, as a cell read
            // back in a query answers it.
            let mut results: Vec<String> = Vec::new();
            let mut provenance: Vec<String> = Vec::new();
            for (row, layer) in rows.iter().zip(&layers) {
                let value = value_of(row);
                let its_rows = match &value {
                    Value::Table(t) => Some(t.rows_value()),
                    Value::Foreign(f) => f.rows().ok(),
                    _ => None,
                };
                match its_rows {
                    Some(rows) => match (&rows, layer.in_shape_of(&rows)) {
                        (Value::List(items), Value::List(shaped))
                            if items.len() == shaped.len() =>
                        {
                            for (item, shape) in items.iter().zip(shaped.iter()) {
                                results.push(item.to_json());
                                provenance.push(shape.to_json());
                            }
                        }
                        (other, shaped) => {
                            results.push(other.to_json());
                            provenance.push(shaped.to_json());
                        }
                    },
                    None => {
                        results.push(value.to_json());
                        provenance.push(layer.in_shape_of(&value).to_json());
                    }
                }
            }
            let mounts: Vec<String> = mounts_table(sources)
                .into_iter()
                .map(|(name, mount)| {
                    format!(
                        "{}: {}",
                        Value::Str(name).to_json(),
                        Value::Str(mount).to_json()
                    )
                })
                .collect();
            let told: Vec<String> = diagnostics
                .iter()
                .map(|d| {
                    Value::record(vec![
                        (
                            "severity".to_string(),
                            Value::Str(d.severity.word().to_string()),
                        ),
                        ("code".to_string(), Value::Str(d.code.clone())),
                        ("site".to_string(), Value::Str(d.site.clone())),
                        ("message".to_string(), Value::Str(d.message.clone())),
                    ])
                    .to_json()
                })
                .collect();
            writeln!(
                out,
                "{{\"results\": [{}], \"provenance\": [{}], \"mounts\": {{{}}}, \"diagnostics\": [{}]}}",
                results.join(", "),
                provenance.join(", "),
                mounts.join(", "),
                told.join(", ")
            )?;
        }
        Output::Jsonl | Output::Table | Output::Csv if place => {
            anyhow::bail!(
                "--prov shows the provenance layer under each result of the plain form, or as \
                 one document with --json. Beside --jsonl, --csv or --pretty it is written to \
                 a file of its own, in the result's format: --prov=FILE"
            );
        }
        // (a digest's switch with no --prov: the refusal named --prov,
        // which the run was not given, and its way out adds the place)
        Output::Jsonl | Output::Table | Output::Csv => {
            anyhow::bail!(
                "a digest's switch alone shows the provenance layer of digests under each \
                 result of the plain form, or as one document with --json. Beside --jsonl, \
                 --csv or --pretty the provenance layer is written apart, in the result's \
                 format: to a descriptor with --prov-fd=N, the digests alone, or to a file \
                 with --prov=FILE, which holds each entry's place too"
            );
        }
    }
    out.finish()
}

/// The `--kaiv` document: every result under `/@results/N` — a
/// record spreading as its namespace's fields, a node as `::node`
/// (its locator), anything else as `::value` — with each leaf line
/// carrying the provenance of the value it holds: the value's
/// origins (where it was read, per field for a record, per item for
/// a list), resolved through the adapter's layers into kaiv
/// entries, `;`-separated, deduplicated by (source, dpid) with the
/// newest instant kept, at most `cap` named before the elision
/// marker `;+N` counts the rest. A value with no origin (a literal,
/// an expression over literals alone) is written with no provenance,
/// and a node result with its node's. Sources
/// are declared once each, `.?srcN uri`, in first-appearance
/// order; `q` names the query's own source (the fallback). Lists of
/// records place their fields under `/@results/N/@tags/M` (records
/// open namespaces, lists open arrays); quantities keep their unit
/// (`!float:B`). What canonical kaiv cannot hold on a flat line
/// falls back to its JSON text (quoted, single-line) as `str`.
///
/// Under a digest's switch (`digests`: for each node the export may
/// name, the digests asked for as a line writes them, each after its
/// stars, and no member for a node that has none) every entry bears
/// the digests of the node it was read from
/// ([`digests_on_a_line`]); without a switch no line bears one.
fn emit_kaiv(
    rows: &[quarb::Traced],
    source: &str,
    render: impl Fn(NodeId) -> String,
    prov_of: impl Fn(NodeId) -> quarb::ProvenanceList,
    cap: usize,
    digests: Option<&std::collections::HashMap<NodeId, String>>,
) -> anyhow::Result<String> {
    use kaiv::{KaivBuilder, ProvEntry, Provenance};
    use quarb::kaiv_out::{ProvCtx, ident_of, kaiv_put};
    let mut b = KaivBuilder::new();
    // (the word that carries a digest through the builder)
    let carrier = digests.map(|_| DigestCarrier::new());
    // A query that reads nothing, `= 42`, has no source to declare:
    // until 0.78 its export opened `.?q stdin` (lang's finding S17).
    // An expression head that grafts a text and reads its nodes has
    // leaves that name `q`, and keeps the declaration it had.
    let reads = source != NOTHING_READ
        || rows.iter().any(|r| {
            let mut read = Vec::new();
            origin_nodes(&r.prov, &mut read);
            r.topic.is_none() || !read.is_empty()
        });
    if reads {
        let named = if source == NOTHING_READ {
            "stdin".to_string()
        } else {
            declared_sources(source)
        };
        b.declare_source("q", &named).map_err(kaiv_err)?;
    }
    // Every node a leaf may be attributed to, in first-appearance
    // order: the row's own, then its value's origins, tree-walked.
    let nodes = exported_nodes(rows);
    // Declare each distinct source once under a short id — the
    // point of the declaration is that the URI is written once, up
    // top. A source the builder refuses maps to the fallback.
    //
    // What an entry's source is in kaiv: the data's own claim where
    // its record makes one (a kaiv line's source, a stored page's
    // address), declared as it stands, else what the name of its
    // mount stands for in this run. An entry of the apex mount has
    // neither and is the query's own source, `q`.
    let exported = |p: &quarb::Provenance| -> Option<String> {
        match (&p.claim, &p.source) {
            (Some(claim), _) => Some(claim.clone()),
            (None, Some(mount)) => Some(declared_source(source, mount)),
            (None, None) => None,
        }
    };
    let mut source_ids: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    for n in &nodes {
        for p in prov_of(*n).entries {
            let Some(src) = exported(&p) else { continue };
            if source_ids.contains_key(&src) {
                continue;
            }
            let id = format!("src{}", source_ids.len() + 1);
            let id = match b.declare_source(&id, &src) {
                Ok(()) => id,
                Err(_) => "q".to_string(),
            };
            source_ids.insert(src, id);
        }
    }
    // One kaiv entry per (origin node, recorded entry): the declared
    // source id (else `q`), the instant in the canonical dashed form
    // (an instant the form cannot hold — a year outside 0000–9999 —
    // is dropped rather than emitted invalid), and the dpid — the
    // source's own, else the node's path within the source (the
    // rule for a source without keys), else the sanitized locator;
    // never one that only repeats the source (a mount's root: its
    // source is the mount's name, and its path `/`).
    let entry_of = |n: NodeId, p: &quarb::Provenance| -> ProvEntry {
        ProvEntry {
            source: exported(p)
                .and_then(|s| source_ids.get(&s).cloned())
                .unwrap_or_else(|| "q".to_string()),
            timestamp: p
                .instant
                .map(|(secs, _, _)| quarb::temporal::format_instant(secs, 0, Some(0)))
                .filter(|t| t.len() == 20),
            dpid: p.dpid.as_deref().map(ident_of).or_else(|| {
                let loc = match p.path.as_deref() {
                    Some(path) if path != "/" => ident_of(path),
                    _ => ident_of(&render(n)),
                };
                match &p.source {
                    Some(s) if ident_of(s) == loc => None,
                    _ => Some(loc),
                }
            }),
        }
    };
    for (i, row) in rows.iter().enumerate() {
        // A leaf's prefix from its origin set: the entries in
        // first-read order, deduplicated by (source, dpid) keeping
        // the newest instant, bounded by `cap`; what the bound and
        // the origins' own records elide is counted.
        let entries_of = |ns: Vec<NodeId>, more: u32| -> Option<Provenance> {
            let mut entries: Vec<ProvEntry> = Vec::new();
            // (the node each entry was first read from, for its
            // digest)
            let mut read_at: Vec<NodeId> = Vec::new();
            let mut elided = more;
            for n in ns {
                let list = prov_of(n);
                elided = elided.saturating_add(list.elided);
                let ps = if list.entries.is_empty() {
                    vec![quarb::Provenance::default()]
                } else {
                    list.entries
                };
                for p in ps {
                    let e = entry_of(n, &p);
                    match entries
                        .iter()
                        .position(|q| q.source == e.source && q.dpid == e.dpid)
                    {
                        // The dashed form orders as it reads.
                        Some(at) => {
                            if e.timestamp > entries[at].timestamp {
                                entries[at].timestamp = e.timestamp;
                            }
                        }
                        None if entries.len() < cap => {
                            entries.push(e);
                            read_at.push(n);
                        }
                        None => elided = elided.saturating_add(1),
                    }
                }
            }
            // a digest's switch: each entry with the digests of its
            // node, after the entries that name one datum were made
            // one
            if let (Some(digests), Some(carrier)) = (digests, &carrier) {
                for (e, n) in entries.iter_mut().zip(&read_at) {
                    if let Some(digest) = digests.get(n) {
                        e.dpid = Some(carrier.carried(e.dpid.as_deref(), digest));
                    }
                }
            }
            Some(Provenance { entries, elided })
        };
        // A value's leaf is written with its origins. A value
        // computed from nothing that was read has none (spec:
        // Provenance of a Value: a literal, an expression over
        // literals alone), and its line carries no provenance. Until
        // 0.78 such a value was given the node its thread stood on,
        // so a constant read as the data's (lang's finding S6).
        let resolve = |o: &quarb::Origins| -> Option<Provenance> {
            if o.is_empty() {
                return None;
            }
            entries_of(o.positions().map(quarb::NodeId::from).collect(), o.more)
        };
        // A node result is the node itself.
        let own = |_: &quarb::Origins| entries_of(vec![row.node], 0);
        let ctx = ProvCtx {
            prov: Some(&row.prov),
            resolve: &resolve,
        };
        let base = format!("/@results/{i}");
        let mut used = std::collections::HashSet::new();
        match &row.topic {
            None => {
                let loc = render(row.node);
                let at_node = ProvCtx {
                    prov: Some(&row.prov),
                    resolve: &own,
                };
                kaiv_put(&mut b, &base, "node", &Value::Str(loc), &at_node, &mut used)
                    .map_err(anyhow::Error::msg)?;
            }
            Some(Value::Record(fields)) => {
                for (k, v) in fields {
                    let part = row.prov.part(k);
                    let fc = ProvCtx {
                        prov: Some(&part),
                        resolve: &resolve,
                    };
                    kaiv_put(&mut b, &base, k, v, &fc, &mut used).map_err(anyhow::Error::msg)?;
                }
            }
            Some(v) => {
                kaiv_put(&mut b, &base, "value", v, &ctx, &mut used).map_err(anyhow::Error::msg)?
            }
        }
    }
    let document = b.finish().map_err(kaiv_err)?;
    Ok(match &carrier {
        Some(carrier) => carrier.written(&document),
        None => document,
    })
}

/// Every node a line of the export may be attributed to, in
/// first-appearance order: each result's own, then its value's
/// origins, tree-walked.
fn exported_nodes(rows: &[quarb::Traced]) -> Vec<NodeId> {
    let mut nodes: Vec<NodeId> = Vec::new();
    for r in rows {
        nodes.push(r.node);
        origin_nodes(&r.prov, &mut nodes);
    }
    nodes
}

/// The nodes a value was read from, its parts' after its own.
fn origin_nodes(p: &quarb::Prov, out: &mut Vec<NodeId>) {
    out.extend(p.origins.positions().map(quarb::NodeId::from));
    for (_, q) in p.parts.iter() {
        origin_nodes(q, out);
    }
}

/// An entry's identifier and the digests of its node as a line of
/// the export bears them: the digests after the identifier, each
/// after its stars, `#dpid*…**…***…`, as a provenance string writes
/// them (the user's words of 2026-12-23: "*{node-digest},
/// **{ancestor-digest}, and ***{subtree-digest} so each is
/// independent and they are composable"), and where the entry has no
/// identifier the digests stand alone. `digests` is that text, as
/// `quarb::digests_written` hands it. Through the working pins of
/// 0.80 the line bore the ancestry digest alone, after `##sha256:`.
///
/// The grammar of a Darbor line is its documents' own, and this is
/// the one place that writes digests there. No reader of a digest on
/// such a line is built.
fn digests_on_a_line(dpid: Option<&str>, digests: &str) -> String {
    match dpid {
        Some(dpid) => format!("#{dpid}{digests}"),
        None => digests.to_string(),
    }
}

/// How the digests reach a line of the export. The builder of the
/// lines (the `kaiv` crate) has no place for a digest in an entry
/// and checks an identifier's characters, so a star cannot be handed
/// to it: the digests go through it at the end of the entry's
/// identifier, after a word that no text of the document holds, each
/// as a letter for its mark (`n` the node digest, `a` the ancestry
/// digest, `s` the subtree digest) and its 64 characters, a `z`
/// after the last, and the finished document is written with
/// [`digests_on_a_line`] in the place of each. The word is drawn
/// anew for each export, so no value of the data can hold it.
struct DigestCarrier(String);

impl DigestCarrier {
    fn new() -> DigestCarrier {
        use std::hash::{BuildHasher as _, Hasher as _};
        let drawn = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        DigestCarrier(format!("Qd{drawn:016x}g"))
    }

    /// The identifier that carries `digests` through the builder:
    /// the entry's own, where it has one, the word, and each digest
    /// as its letter and its hexadecimal characters. `digests` is
    /// the digests as a line writes them, each after its stars.
    fn carried(&self, dpid: Option<&str>, digests: &str) -> String {
        let mut code = String::with_capacity(digests.len() + 1);
        let mut rest = digests;
        while !rest.is_empty() {
            let stars = rest.bytes().take_while(|b| *b == b'*').count();
            let Some(letter) = [None, Some('n'), Some('a'), Some('s')]
                .get(stars)
                .copied()
                .flatten()
            else {
                break;
            };
            let hex = &rest[stars..];
            let len = hex.bytes().take_while(u8::is_ascii_hexdigit).count();
            code.push(letter);
            code.push_str(&hex[..len]);
            rest = &hex[len..];
        }
        format!("{}{}{code}z", dpid.unwrap_or(""), self.0)
    }

    /// The finished document with the carried digests written as a
    /// line bears them.
    fn written(&self, document: &str) -> String {
        const HEX: usize = 64;
        let mut out = String::with_capacity(document.len() + 64);
        let mut rest = document;
        while let Some(at) = rest.find(&self.0) {
            let (before, after) = (&rest[..at], &rest[at + self.0.len()..]);
            // the identifier before the word, back to its `#`
            let Some(mark) = before.rfind('#') else {
                break;
            };
            let dpid = &before[mark + 1..];
            // the digests: a letter and its characters each, to `z`
            let mut digests = String::new();
            let mut tail = after;
            let whole = loop {
                let mut chars = tail.chars();
                match chars.next() {
                    Some('z') => {
                        tail = chars.as_str();
                        break true;
                    }
                    Some(letter @ ('n' | 'a' | 's')) => {
                        let hex = chars.as_str();
                        if hex.len() < HEX || !hex.is_char_boundary(HEX) {
                            break false;
                        }
                        digests.push_str(match letter {
                            'n' => "*",
                            'a' => "**",
                            _ => "***",
                        });
                        digests.push_str(&hex[..HEX]);
                        tail = &hex[HEX..];
                    }
                    _ => break false,
                }
            };
            if !whole {
                break;
            }
            out.push_str(&before[..mark]);
            out.push_str(&digests_on_a_line(
                (!dpid.is_empty()).then_some(dpid),
                &digests,
            ));
            rest = tail;
        }
        out.push_str(rest);
        out
    }
}

fn kaiv_err(e: kaiv::PipelineError) -> anyhow::Error {
    anyhow::anyhow!("emitting kaiv: {e}")
}

#[cfg(test)]
mod tests {
    use super::{split_alias, split_scheme_query};
    use std::path::{Path, PathBuf};

    #[test]
    fn mount_aliases_split() {
        assert_eq!(
            split_alias(Path::new("ga=bigquery://p/quarb_ga?account=a@b.c")),
            Some((
                "ga".to_string(),
                PathBuf::from("bigquery://p/quarb_ga?account=a@b.c")
            ))
        );
        assert_eq!(
            split_alias(Path::new("raw_2026-06=events.jsonl")),
            Some(("raw_2026-06".to_string(), PathBuf::from("events.jsonl")))
        );
        // Not aliases: no '=', empty target, non-name prefix.
        assert_eq!(split_alias(Path::new("events.jsonl")), None);
        assert_eq!(split_alias(Path::new("ga=")), None);
        // A mount name in another script.
        assert_eq!(
            split_alias(Path::new("толстой=corpus:anna-karenina.atd")),
            Some((
                "толстой".to_string(),
                PathBuf::from("corpus:anna-karenina.atd")
            ))
        );
        // a name is what a bare path step spells (the rulings of
        // 2026-12-01: one rule wherever a mount string is written):
        // a digit first and a dot are in it, a slash is not
        assert_eq!(
            split_alias(Path::new("2ga=x.json")),
            Some(("2ga".to_string(), PathBuf::from("x.json")))
        );
        assert_eq!(
            split_alias(Path::new("books.csv=books.csv")),
            Some(("books.csv".to_string(), PathBuf::from("books.csv")))
        );
        assert_eq!(split_alias(Path::new("a/b=x.json")), None);
        assert_eq!(split_alias(Path::new("a--b=x.json")), None);
        // read by the text alone: a path that opens with a name and
        // `=` is read so wherever it stands, and is written with
        // `./` in front where the path is meant
        assert_eq!(
            split_alias(Path::new("year=2024/fleet.json")),
            Some(("year".to_string(), PathBuf::from("2024/fleet.json")))
        );
        assert_eq!(split_alias(Path::new("./year=2024/fleet.json")), None);
    }

    #[test]
    fn scheme_prefixed_queries_split() {
        assert_eq!(
            split_scheme_query("github:/torvalds/linux::stars"),
            Some(("github:", "/torvalds/linux::stars"))
        );
        assert_eq!(
            split_scheme_query("gitlab:/tesslab//*<repo>"),
            Some(("gitlab:", "/tesslab//*<repo>"))
        );
        assert_eq!(
            split_scheme_query("k8s:/namespaces/*"),
            Some(("k8s:", "/namespaces/*"))
        );
        // Anchored targets, payload schemes, and plain queries
        // keep the two-argument form.
        assert_eq!(split_scheme_query("github:torvalds/linux"), None);
        assert_eq!(split_scheme_query("git:/repo"), None);
        assert_eq!(split_scheme_query("/a/b::c"), None);
    }

    /// A result of the thread at node `n`: a value read there has
    /// that node as its origin, as a read records it.
    fn row(n: u64, topic: Option<quarb::Value>) -> quarb::Traced {
        let mut origins = quarb::Origins::default();
        if topic.is_some() {
            origins.insert(quarb::Origin::at(quarb::NodeId(n).into(), 1));
        }
        quarb::Traced {
            node: quarb::NodeId(n),
            topic,
            prov: quarb::Prov::leaf(origins),
        }
    }

    #[test]
    fn emit_kaiv_provenance_per_row() {
        use quarb::{NodeId, Provenance, ProvenanceList, Value};
        // Each value was read on its row's node.
        let rows = vec![
            row(1, Some(Value::Int(7))),
            row(2, Some(Value::Int(9))),
            row(3, Some(Value::Int(11))),
        ];
        let render = |n: NodeId| format!("/row/{}", n.0);
        // Node 1: a full triple. Node 2: same source, no ts/dpid.
        // Node 3: nothing — falls back to `q` + locator dpid.
        let (secs, _, _) = quarb::temporal::parse_iso("2026-07-17T12:00:00Z").unwrap();
        let prov_of = move |n: NodeId| match n.0 {
            1 => Provenance {
                claim: Some("https://sensors.example.com/1".into()),
                instant: Some((secs, 0, Some(0))),
                dpid: Some("req-42".into()),
                ..Default::default()
            },
            2 => Provenance {
                claim: Some("https://sensors.example.com/1".into()),
                ..Default::default()
            },
            _ => Provenance::default(),
        };
        let out = super::emit_kaiv(
            &rows,
            "a.daiv, b.csv",
            render,
            |n| ProvenanceList::single(prov_of(n)),
            8,
            None,
        )
        .unwrap();
        // One declaration per distinct source, after the fallback.
        assert!(out.contains(".?q a.daiv, b.csv\n"));
        assert_eq!(out.matches("sensors.example.com").count(), 1);
        // The declared id is short (`src1`, first appearance); it
        // carries the dashed instant and the pass-through dpid on
        // row 0 (authored block form); row 1 shares the source but
        // falls back to its locator dpid; row 2 rides `q`.
        assert!(out.contains(".?src1 https://sensors.example.com/1\n"));
        assert!(
            out.contains("!int?src1@2026-07-17T12:00:00Z#req-42\nvalue=7"),
            "{out}"
        );
        assert!(out.contains("!int?src1#row-2\nvalue=9"));
        assert!(out.contains("!int?q#row-3\nvalue=11"));

        // A locator that only repeats the source (a mount's root:
        // its source is the mount's name and its path `/`) adds no
        // dpid.
        let root = super::emit_kaiv(
            &[row(1, Some(Value::Int(1)))],
            "lib=books.csv",
            |_| "/lib".to_string(),
            |_| {
                ProvenanceList::single(Provenance {
                    source: Some("lib".into()),
                    path: Some("/".into()),
                    ..Default::default()
                })
            },
            8,
            None,
        )
        .unwrap();
        assert!(root.contains(".?src1 books.csv\n"), "{root}");
        assert!(root.contains("!int?src1\nvalue=1"), "{root}");
        assert!(!root.contains('#'), "{root}");

        // A record field opens a namespace; a list an array; a
        // quantity keeps its unit.
        let nested = super::emit_kaiv(
            &[row(
                1,
                Some(Value::record(vec![
                    (
                        "r".to_string(),
                        Value::record(vec![
                            ("n".to_string(), Value::Str("grc.atd".into())),
                            (
                                "size".to_string(),
                                Value::Quantity {
                                    value: 4025440.0,
                                    base: "B".into(),
                                    written: None,
                                    glued: false,
                                },
                            ),
                        ]),
                    ),
                    (
                        "tags".to_string(),
                        Value::list(vec![Value::Str("a".into()), Value::Str("b".into())]),
                    ),
                ])),
            )],
            "u.json",
            |_| "/0".to_string(),
            |_| ProvenanceList::default(),
            8,
            None,
        )
        .unwrap();
        assert!(nested.contains("(/r)"), "{nested}");
        assert!(nested.contains("\nn=grc.atd\n"), "{nested}");
        assert!(nested.contains("!float:B?q#0\nsize=4025440\n"), "{nested}");
        assert!(nested.contains("@tags"), "{nested}");
        assert!(!nested.contains("{\"n\""), "{nested}");

        // Provenance-less rows emit exactly the pre-upgrade shape.
        let plain = super::emit_kaiv(
            &rows,
            "data.json",
            |n: NodeId| format!("/r/{}", n.0),
            |_| ProvenanceList::default(),
            8,
            None,
        )
        .unwrap();
        assert!(plain.contains(".?q data.json\n"));
        assert!(plain.contains("!int?q#r-1\nvalue=7"));
        assert!(!plain.contains(".?q-"));
    }

    fn prov_back(back: &quarb_kaiv::KaivAdapter, q: &str) -> Vec<String> {
        match quarb::run(q, back).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            other => panic!("{other:?}"),
        }
    }

    /// The export's header declares each source as what it names:
    /// no userinfo, no option, no reading (lang's finding S26).
    #[test]
    fn the_exports_header_declares_sources_without_credentials() {
        assert_eq!(
            super::declared_sources(
                "s=neo4j://ada:s3cret@db:7687/app?key=id\nshelf.json?format=json\nt=text:notes.md"
            ),
            "s=neo4j://db:7687/app, shelf.json, t=notes.md"
        );
        assert_eq!(
            super::declared_sources("postgres://ada:s3cret@db.example.org/app"),
            "postgres://db.example.org/app"
        );
        assert_eq!(super::declared_sources("a.daiv, b.csv"), "a.daiv, b.csv");
        // a `.?srcN` line: a mount's NAME is declared as the source
        // its target names (a source with no written name is named by
        // its file, as the run names it), and a source that is no
        // mount's name as it stands
        let run = "s=neo4j://ada:s3cret@db:7687/app?key=id\nshelf.json";
        assert_eq!(super::declared_source(run, "s"), "neo4j://db:7687/app");
        assert_eq!(super::declared_source(run, "shelf"), "shelf.json");
        assert_eq!(super::declared_source(run, "annals"), "annals");
    }

    #[test]
    fn emit_kaiv_per_field_and_plural() {
        use quarb::{NodeId, Origin, Origins, Prov, Provenance, ProvenanceList, Value};
        let (t1, _, _) = quarb::temporal::parse_iso("2026-07-17T12:00:00Z").unwrap();
        let (t2, _, _) = quarb::temporal::parse_iso("2026-07-18T12:00:00Z").unwrap();
        // (each node's record names a source of its own: the data's
        // claim, which the export declares as it stands)
        let prov_of = move |n: NodeId| {
            ProvenanceList::single(Provenance {
                claim: Some(format!("https://s.example.com/{}", n.0)),
                instant: Some((if n.0 == 2 { t2 } else { t1 }, 0, Some(0))),
                dpid: Some(format!("row-{}", n.0)),
                ..Default::default()
            })
        };
        let at = |ns: &[u64]| {
            let mut o = Origins::default();
            for &n in ns {
                o.insert(Origin::at((NodeId(n)).into(), 1));
            }
            Prov::leaf(o)
        };
        // A record whose fields were read at different nodes: each
        // leaf line carries its own prefix; a field read from two
        // nodes lists both, `;`-separated, in first-read order.
        let rec = Value::record(vec![
            ("v".into(), Value::Int(1)),
            ("n".into(), Value::Int(2)),
            ("k".into(), Value::Int(3)),
        ]);
        let mut prov = Prov::record(vec![("v".into(), at(&[1])), ("n".into(), at(&[1, 2]))]);
        // A field with no origin (a literal) is written with no
        // provenance (spec: Provenance of a Value). Until 0.78 it
        // was given the row's node.
        prov.parts.push("k".into(), Prov::default());
        let rows = vec![quarb::Traced {
            node: NodeId(3),
            topic: Some(rec),
            prov,
        }];
        let out =
            super::emit_kaiv(&rows, "t", |n| format!("/r/{}", n.0), prov_of, 8, None).unwrap();
        assert!(out.contains(".?src1 https://s.example.com/3\n"), "{out}");
        assert!(out.contains(".?src2 https://s.example.com/1\n"), "{out}");
        assert!(out.contains(".?src3 https://s.example.com/2\n"), "{out}");
        assert!(
            out.contains("!int?src2@2026-07-17T12:00:00Z#row-1\nv=1\n"),
            "{out}"
        );
        assert!(
            out.contains(
                "!int?src2@2026-07-17T12:00:00Z#row-1;src3@2026-07-18T12:00:00Z#row-2\nn=2\n"
            ),
            "{out}"
        );
        assert!(out.contains("\n!int\nk=3\n"), "{out}");
        // The round trip: the emitted document mounts again. The
        // field that lists two sources is one datum still (spec:
        // Data Provenance): its node has one entry, its own, with
        // the newest instant the line declares and the first
        // identifier, and the two sources are the data's claim, which
        // the adapter's own keys read. Until 0.78 the node's line
        // listed them, `?URI@ts#x;URI@ts#y`.
        let back = quarb_kaiv::KaivAdapter::parse_kaiv(&out).unwrap();
        let prov = |q: &str| match quarb::run(q, &back).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        // (in the line a name that holds one of the line's marks is
        // in quotes, ruling AS125: the table's `@` is the name's. A
        // run that asks for no digest writes none, spec: Digests.)
        assert_eq!(
            prov("/@results/0/n:provenance"),
            ["?/\"@results\"/0/n@2026-07-18T12:00:00Z#row-1"]
        );
        assert_eq!(prov("/@results/0/n:instant"), ["2026-07-18T12:00:00Z"]);
        assert_eq!(prov("/@results/0/n:@provenance | count"), ["1"]);
        assert_eq!(prov("/@results/0/n:::sources | count"), ["2"]);
        assert_eq!(
            prov("/@results/0/n:::source-uri"),
            ["https://s.example.com/1"]
        );
        assert_eq!(prov("/@results/0/v:elided"), ["0"]);

        // The bound: a value read from twelve nodes names `cap` of
        // them and counts the rest; the engine's own bound adds to
        // the count.
        let mut o = Origins::default();
        for n in 1..=12 {
            o.insert(Origin::at((NodeId(n)).into(), 1));
        }
        assert_eq!(o.more, 12 - quarb::ORIGIN_CAP as u32);
        let rows = vec![quarb::Traced {
            node: NodeId(1),
            topic: Some(Value::Int(78)),
            prov: Prov::leaf(o),
        }];
        let out =
            super::emit_kaiv(&rows, "t", |n| format!("/r/{}", n.0), prov_of, 3, None).unwrap();
        let line = out.lines().find(|l| l.starts_with("!int?")).unwrap();
        assert_eq!(line.matches("#row-").count(), 3, "{line}");
        assert!(line.ends_with(";+9"), "{line}");
        let back = quarb_kaiv::KaivAdapter::parse_kaiv(&out).unwrap();
        assert_eq!(prov_back(&back, "/@results/0/value:elided"), ["9"]);
        assert_eq!(
            prov_back(&back, "/@results/0/value:@provenance | count"),
            ["1"]
        );
        assert_eq!(
            prov_back(&back, "/@results/0/value:::sources | count"),
            ["3"]
        );

        // The same (source, dpid) read twice keeps one entry with
        // the newest instant.
        let same = move |_: NodeId| {
            ProvenanceList::single(Provenance {
                claim: Some("https://s.example.com/x".into()),
                instant: None,
                dpid: Some("row-x".into()),
                ..Default::default()
            })
        };
        let rows = vec![quarb::Traced {
            node: NodeId(1),
            topic: Some(Value::Int(1)),
            prov: at(&[1, 2]),
        }];
        let out = super::emit_kaiv(&rows, "t", |n| format!("/r/{}", n.0), same, 8, None).unwrap();
        assert!(out.contains("!int?src1#row-x\nvalue=1\n"), "{out}");
    }

    /// A session is keyed on the build of the engine: the version,
    /// and the binary itself, so that a client is never answered by
    /// a session of another build (after an upgrade a standing
    /// session went on answering with the old engine).
    #[cfg(unix)]
    #[cfg(feature = "adapters")]
    #[test]
    fn a_session_is_of_one_build() {
        use super::engine_build_of;
        let dir = std::env::temp_dir().join(format!("qua-build-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::write(&a, b"one build").unwrap();
        std::fs::write(&b, b"one build").unwrap();
        // the same binary, twice: one build
        let first = engine_build_of("0.67.0", Some(&a));
        assert_eq!(first, engine_build_of("0.67.0", Some(&a)));
        assert!(first.starts_with("0.67.0 "), "{first}");
        // another version of it, another binary, the binary rewritten
        assert_ne!(first, engine_build_of("0.67.1", Some(&a)));
        assert_ne!(first, engine_build_of("0.67.0", Some(&b)));
        std::fs::write(&a, b"another build of it").unwrap();
        assert_ne!(first, engine_build_of("0.67.0", Some(&a)));
        // this process has one
        assert_eq!(super::engine_build(), super::engine_build());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
