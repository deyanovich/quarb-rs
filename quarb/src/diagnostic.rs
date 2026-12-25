//! The diagnostics channel (spec: Execution Model, Diagnostics): a
//! query's evaluation yields its result and its diagnostics, each a
//! severity, a code, a message and the site that raised it. An error
//! withholds the answer; a warning and an info accompany it. A
//! diagnostic belongs to the query that raised it, as the answer
//! does: every host delivers a query's diagnostics with that query's
//! answer, in raising order. The level a host shows (error, warning,
//! info) changes what is shown, never what is raised.

use std::fmt;

/// The logging triple. A refusal is not a severity but the class of
/// error whose code names the rule under which a well-formed query
/// is declined, as against `SYNTAX`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Shown at every level.
    Error,
    /// Shown at `warning` and `info`.
    Warning,
    /// Shown at `info` and `debug`.
    Info,
    /// Shown at `debug` only: what the evaluation did on the way,
    /// round by round or mount by mount, for whoever works on the
    /// implementation or on a query that puzzles them; its content
    /// is the implementation's and need not keep still between
    /// releases. Raised only when the level asks for it.
    Debug,
}

impl Severity {
    /// The word a host prints and a switch takes.
    pub fn word(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
            Severity::Debug => "debug",
        }
    }

    /// Whether a diagnostic of this severity is shown at `level`:
    /// `error` shows errors, `warning` errors and warnings, `info`
    /// the infos too, `debug` everything.
    pub fn shown_at(self, level: Severity) -> bool {
        self <= level
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

impl std::str::FromStr for Severity {
    type Err = String;

    fn from_str(s: &str) -> Result<Severity, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "error" | "errors" => Ok(Severity::Error),
            "warning" | "warnings" | "warn" => Ok(Severity::Warning),
            "info" | "infos" => Ok(Severity::Info),
            "debug" | "all" => Ok(Severity::Debug),
            other => Err(format!(
                "'{other}' is no diagnostics level: error, warning, info or debug"
            )),
        }
    }
}

/// One diagnostic: its severity, a short code in capitals naming
/// the rule or the event (`QUANTIFIER_BOUND`, `SYNTAX`, `PUSHED`),
/// the message, and the site that raised it (a command, a step, a
/// round, a mount, the query).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    pub site: String,
}

/// The text on one line: each line break, with the blanks around
/// it, is one space, and none stands at either end. A text with no
/// line break is handed back as it is.
pub(crate) fn one_line(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains(['\n', '\r']) {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    for part in text.split(['\n', '\r']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
    }
    std::borrow::Cow::Owned(out)
}

impl Diagnostic {
    pub fn new(
        severity: Severity,
        code: impl Into<String>,
        site: impl Into<String>,
        message: impl Into<String>,
    ) -> Diagnostic {
        let code = code.into();
        // a code of the inventory is raised under a severity it has
        // a row for: a new pair is a row to ask the language
        // repository for, found here by any test that raises it
        debug_assert!(
            {
                let rows = rows_of(&code);
                rows.is_empty() || rows.iter().any(|r| r.severity == severity)
            },
            "{code} is raised as {severity}, and langspec/diagnostics.tsv has no such row"
        );
        // (every diagnostic is made here, and its words pass through
        // the mask here: a warning that quotes a target prints no
        // secret, whoever wrote it)
        // (and a diagnostic is one line, the code and the site first
        // and the way on last: a caller that reads the diagnostics by
        // the line must never meet half of one. The words a reader
        // quotes from its server may bring a line break of their own,
        // as Oracle's do, `ORA-00904: "CITY": invalid identifier` and
        // `Help: https://…` on a second line: it is folded to a space
        // here, for every reader at once. One message the engine lays
        // over several lines itself and keeps: an expansion's error,
        // which draws the operand it was given under its line.)
        let message = message.into();
        let message = match code.as_str() {
            EXPANSION => std::borrow::Cow::Borrowed(message.as_str()),
            _ => one_line(&message),
        };
        Diagnostic {
            severity,
            message: crate::target::masked(&message).into_owned(),
            site: crate::target::masked(&one_line(&site.into())).into_owned(),
            code,
        }
    }

    pub fn error(
        code: impl Into<String>,
        site: impl Into<String>,
        message: impl Into<String>,
    ) -> Diagnostic {
        Diagnostic::new(Severity::Error, code, site, message)
    }

    pub fn warning(
        code: impl Into<String>,
        site: impl Into<String>,
        message: impl Into<String>,
    ) -> Diagnostic {
        Diagnostic::new(Severity::Warning, code, site, message)
    }

    pub fn info(
        code: impl Into<String>,
        site: impl Into<String>,
        message: impl Into<String>,
    ) -> Diagnostic {
        Diagnostic::new(Severity::Info, code, site, message)
    }

    /// The line a terminal host prints: `SEVERITY CODE (site): message`,
    /// and after it the tail of a code that has a remedy: `Narrow
    /// first: qua man SORT_NOT_PUSHED`.
    pub fn line(&self) -> String {
        let head = self.head();
        match self.tail() {
            Some(tail) if self.message.ends_with('.') => format!("{head} {tail}"),
            Some(tail) => format!("{head}. {tail}"),
            None => head,
        }
    }

    /// The line without its tail: `SEVERITY CODE (site): message`.
    pub fn head(&self) -> String {
        format!(
            "{} {} ({}): {}",
            self.severity, self.code, self.site, self.message
        )
    }

    /// Where the remedy is read: the lead of the code's row in the
    /// inventory and the door to its page (`Narrow first: qua man
    /// SORT_NOT_PUSHED`; ruling 2026-11-17). `None` for a code whose
    /// row has no lead, and for one the inventory does not hold.
    pub fn tail(&self) -> Option<String> {
        self.lead()
            .map(|lead| format!("{lead}: {} {}", manual_door(), self.code))
    }

    /// The words a tail opens with (`Narrow first`), for a host
    /// that writes the door its own way: where no session is there
    /// to take `man CODE`, the door is the code's place on the page
    /// of the codes. `None` as [`tail`](Self::tail) is.
    pub fn lead(&self) -> Option<&'static str> {
        let row = row_of(&self.code, self.severity)?;
        (!row.lead.is_empty()).then_some(row.lead)
    }
}

/// The inventory of the codes: `langspec/diagnostics.tsv` of the
/// language repository, vendored beside the command inventory
/// (`scripts/vendor-commands.sh`). One row a code and severity: its
/// family, the class of its remedy, when it is raised and what to
/// do about it, in English and in Russian. `man CODE` prints the
/// row, a line's tail names the door to it, and a test holds the
/// codes below and the rows equal both ways.
const INVENTORY: &str = include_str!("syntax/diagnostics.tsv");

/// One row of the inventory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub code: &'static str,
    pub severity: Severity,
    /// `spec` (the specification names it), `planner` (a part of a
    /// query a source was not handed), `bridge` (a translator's
    /// refusal) or `engine` (the implementation's own).
    pub family: &'static str,
    /// The class of the remedy: `respell`, `narrow`, `choose`,
    /// `index`, `lenient` or `none`.
    pub remedy: &'static str,
    /// The words of a line's tail before the door (`Narrow first`);
    /// empty where the code has no tail.
    pub lead: &'static str,
    /// When the code is raised.
    pub raised_en: &'static str,
    pub raised_ru: &'static str,
    /// What to do about it; empty where there is nothing to do.
    pub remedy_en: &'static str,
    pub remedy_ru: &'static str,
}

/// The rows of the inventory, in its order.
pub fn inventory() -> &'static [Row] {
    static ROWS: std::sync::OnceLock<Vec<Row>> = std::sync::OnceLock::new();
    ROWS.get_or_init(|| parse_inventory(INVENTORY))
}

/// The columns are read by the names of the header line (the
/// comment that opens `# code`), so the language repository may
/// add one or move one.
fn parse_inventory(text: &'static str) -> Vec<Row> {
    let header: Vec<&str> = text
        .lines()
        .find(|l| l.starts_with("# code\t"))
        .map(|l| l.trim_start_matches("# ").split('\t').collect())
        .unwrap_or_default();
    let at = |name: &str| header.iter().position(|h| *h == name);
    let (code, severity, family, remedy) = (at("code"), at("severity"), at("family"), at("remedy"));
    let (lead, raised_en, raised_ru) = (at("lead_en"), at("raised_en"), at("raised_ru"));
    let (remedy_en, remedy_ru) = (at("remedy_en"), at("remedy_ru"));
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| {
            let cells: Vec<&'static str> = l.split('\t').collect();
            let cell = |i: Option<usize>| i.and_then(|i| cells.get(i).copied()).unwrap_or("");
            Some(Row {
                code: cell(code),
                severity: cell(severity).parse().ok()?,
                family: cell(family),
                remedy: cell(remedy),
                lead: cell(lead),
                raised_en: cell(raised_en),
                raised_ru: cell(raised_ru),
                remedy_en: cell(remedy_en),
                remedy_ru: cell(remedy_ru),
            })
        })
        .collect()
}

/// The rows of one code: one, or two where a code is raised under
/// two severities (`OMITTED`).
pub fn rows_of(code: &str) -> Vec<&'static Row> {
    inventory().iter().filter(|r| r.code == code).collect()
}

/// The row of a code under a severity, or its first row.
pub fn row_of(code: &str, severity: Severity) -> Option<&'static Row> {
    let rows = rows_of(code);
    rows.iter()
        .find(|r| r.severity == severity)
        .or(rows.first())
        .copied()
}

/// A translator's refusal as the line a tool prints for it: `error
/// SORT_NOT_TRANSLATED (jq): …`, the bridge the site. The tail of a
/// row whose remedy is the flag (`Or pass --lenient: …`) is printed
/// only where the flag helps: where the lenient translator takes
/// what was refused (`lenient_takes`) and is not the one that
/// refused it (`lenient_on`).
pub fn translator_refusal(
    bridge: &str,
    code: &str,
    reason: &str,
    lenient_takes: bool,
    lenient_on: bool,
) -> String {
    let d = Diagnostic::error(code, bridge, reason);
    let by_flag = row_of(code, Severity::Error).is_some_and(|r| r.remedy == "lenient");
    if by_flag && !lenient_takes {
        // A case of such a row that the lenient translator does not
        // take either: the row's other remedy, "Otherwise write the
        // query in Quarb", under the family's other lead. (The line
        // ended with no tail and no door: `error PATH_NOT_TRANSLATED
        // (xpath): steps after an attribute or text() step`. Lang's
        // finding of 2026-12-18.)
        let head = d.head();
        let stop = if head.ends_with('.') { "" } else { "." };
        format!("{head}{stop} {RESPELL_LEAD}: {} {code}", manual_door())
    } else if by_flag && lenient_on {
        d.head()
    } else {
        d.line()
    }
}

/// The lead of a bridge's refusal that no option lifts (the `respell`
/// rows of the family write it in their own lead).
const RESPELL_LEAD: &str = "Write it in Quarb";

/// A failure as the one line a host tells it by, where the engine
/// raised it (the review of 2026-11-23, front ends R1: every host
/// looked for the engine's error in its own way, and under a host's
/// context `qua` laid the context out as `Error:` with the engine's
/// line under `Caused by:` where `quai` put the context in front of
/// the message). The form is the user's word of 2026-11-24, "use the
/// quai form for the one teller": the engine's diagnostic line, the
/// code, the site, the message and the door to its remedy, with the
/// contexts a host laid over it in front of the message, the
/// outermost first. `None` for a failure with no engine error in
/// it: it has no code, and a host tells it as it tells any other.
pub fn told(e: &(dyn std::error::Error + 'static)) -> Option<String> {
    told_as(e, |q| q.diagnostic())
}

/// [`told`], the engine's error made into its diagnostic by the host
/// (`qua` counts a position past the definitions it put in front of
/// the query).
pub fn told_as(
    e: &(dyn std::error::Error + 'static),
    diagnostic: impl FnOnce(&crate::QuarbError) -> Diagnostic,
) -> Option<String> {
    let mut context: Vec<String> = Vec::new();
    let mut cause = Some(e);
    while let Some(c) = cause {
        if let Some(q) = c.downcast_ref::<crate::QuarbError>() {
            let mut d = diagnostic(q);
            if !context.is_empty() {
                d.message = format!("{}: {}", context.join(": "), d.message);
            }
            return Some(d.line());
        }
        context.push(c.to_string());
        cause = c.source();
    }
    None
}

static MANUAL_DOOR: std::sync::RwLock<&'static str> = std::sync::RwLock::new("qua man");

/// The words a line's tail opens the manual with: `qua man` from
/// the command line (the default), `man` where the manual is a line
/// of the session (quai, the browser hosts).
pub fn set_manual_door(door: &'static str) {
    if let Ok(mut d) = MANUAL_DOOR.write() {
        *d = door;
    }
}

/// The words that open the manual where this run's reader stands.
pub(crate) fn manual_door() -> &'static str {
    MANUAL_DOOR.read().map(|d| *d).unwrap_or("qua man")
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.line())
    }
}

/// The codes, each a constant of its own name, and [`CODES`], the
/// list of them all: what the test holds against the inventory.
macro_rules! codes {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {
        $($(#[$doc])* pub const $name: &str = stringify!($name);)*
        /// Every code the engine, its tools and its bridges raise.
        pub const CODES: &[&str] = &[$($name),*];
    };
}

codes! {
    /// The code of a refusal no rule has named yet.
    REFUSED,
    /// Data the source withholds from the caller (spec: omitted data): a
    /// property, or whole nodes; a warning once per query where data was
    /// omitted, an error where the query keyed on an omitted property.
    OMITTED,
    /// A query text the lexer or the parser could not read.
    SYNTAX,
    /// An open walk or loop that reached the quantifier bound with
    /// rounds still to take, an open one whose minimum is above it,
    /// or a written ceiling beyond the most one may ask.
    QUANTIFIER_BOUND,
    /// An exact walk whose expansion paths in flight exceeded the
    /// frontier bound.
    FRONTIER_BOUND,
    /// A recall of a regula that is not there (ruling 2026-11-25):
    /// no push of the query names it, told when the query is
    /// parsed, or the thread that reads does not hold it when the
    /// read is made, a name pushed only later or on other threads,
    /// an ordinal past its regulae. A read whose absence the query
    /// answers for, on the left of `??` or in an interpolation with
    /// a default, is not refused.
    UNBOUND_REGULA,
    /// Debug: the walk engine's account of one round.
    WALK,
    /// Lone values of a kind a numeric command does not take (text with
    /// no numeric reading under `sqrt`, a boolean under `round`): each
    /// answered null; one warning per command, counting them.
    NOT_NUMERIC,
    /// Bytes values met where a text is taken (spec: Bytes; the
    /// user's ruling of 2026-12-03): under a command that takes a
    /// text, on a side of `++` and in an interpolation each answered
    /// null, and `join` left each out; one warning per command,
    /// counting them and naming `decode`.
    NOT_TEXT,
    /// Warning: a unit trait on a value the query holds (`$.d<_h>`)
    /// met values that are no quantity (a bare number, text, a
    /// boolean): it only converts there (ruling 2026-11-21, the split
    /// by ordinal), so each answered null; one warning per spelling,
    /// counting them and naming the spelling that reads them. Quiet
    /// on null and on a quantity of another dimension.
    NOT_A_QUANTITY,
    /// A type on a read, `::age<int>`, or a model's typed property,
    /// met values that do not read as the type (the user's rulings
    /// of 2026-11-29): each answered null; one warning per spelling,
    /// counting them and showing the first.
    NOT_OF_TYPE,
    /// A keyed command (`sort`, `unique`, a fold's key) ordered or
    /// told apart, as the texts they are, values that write numbers
    /// (the user's ruling of 2026-11-29: "I'm fine with the
    /// warning"): one warning per command, counting them, showing
    /// the first pair and naming the type on the read and
    /// `--as=number`.
    NUMBERS_AS_TEXT,
    /// A `!` (or `.not.`) written before a comparison negated its
    /// left operand alone, as it binds tight (the user's ruling of
    /// 2026-11-29: "I would not refuse it but give a warning"): one
    /// warning per spelling, naming the parenthesized form and the
    /// negative operator.
    NEGATED_OPERAND,
    /// A `+` stood between two texts, one of them a quoted literal
    /// the query wrote or one that writes no number, quantity, span
    /// or instant (the user's ruling of 2026-11-29: "I would add a
    /// warning here that for string concatenation ++ should be
    /// used"): one warning per spelling, naming `++`.
    TEXTS_ADDED,
    /// `${$.n}` in an interpolated string, the regula in braces with
    /// its `$` (the user's ruling of 2026-11-29: "deprecate
    /// ${$.n}"): it answers as before; one warning per spelling,
    /// naming `$.n` and `${.n}`.
    INTERPOLATION_DEPRECATED,
    /// A text read in a notation the query asserted, by a named step
    /// that carries the notation trait alone or by `graft`, is not
    /// written in it (the user's ruling of 2026-11-29, "1,
    /// harmonize"): the step matches nothing there and the command
    /// answers null; one warning per spelling, with the count of
    /// such texts and the first. Declared with its row; raised from
    /// the pin that builds the notation's telling.
    NOT_IN_NOTATION,
    /// A source cut a listing at a bound of its own (the user's
    /// ruling of 2026-11-29, decision 10: "agreed on all three"; a
    /// listing cut at a bound is told): the message names the
    /// listing, the bound and the option that raises it. A count
    /// over the listing answers the bound.
    LISTING_BOUNDED,
    /// Info: a spelling accepted beside its canonical form was read,
    /// a condition after the plain pipe (`| [cond]`, canonical `@|
    /// [cond]`, ruling 2026-11-21); once per spelling, naming the
    /// canonical form.
    CANONICAL_FORM,
    /// Warning: a reducer of numbers, `min`, `max` or an association
    /// met lists beside the values it takes and skipped them, the
    /// answer being that of the rest (ruling 2026-11-22: "cover the
    /// warning as well"); one warning per command, counting them and
    /// showing the first. Where nothing is taken the command is
    /// refused instead.
    LISTS_SKIPPED,
    /// Warning: a bare wildcard link step (`->*`, `<-*`, `--*`)
    /// walked no edge in the whole run and passed over references an
    /// edge declaration consumed (spec: Edge rows; the user's ruling
    /// of 2026-11-29); one warning per step, counting them and naming
    /// the labels a step still walks them by.
    REFERENCES_SKIPPED,
    /// Warning: inside a parenthesized pipeline a command of the
    /// aggregation pipe was handed one thread whose topic is a list
    /// (ruling 2026-11-22: "yes inside parentheses"). It reads the
    /// thread, where until 0.73 the list was opened into its items
    /// first; one warning per command, counting the times and showing
    /// the first list. Quiet where the command refuses the list
    /// itself (`sum`), and at the top level, where a list in one
    /// thread was always one thread.
    LONE_LIST,
    /// Warning: a command that reads a value (a value command, an
    /// operator at the head of a command, a reducer of values) met
    /// threads standing on a node with nothing projected: each
    /// answered null, or false to a comparison (ruling 2026-11-21);
    /// one warning per command, counting them, naming the first node
    /// and the projection to write before it.
    NOT_A_VALUE,
    /// Warning: after the plain pipe a command whose input is a list
    /// (a reducer, a selection by key, an association) was handed a
    /// lone value or a node and read it as a list of one (the user's
    /// ruling of 2026-11-26: "should only apply to plain pipes with a
    /// non-iterable topic"); one warning per command, counting them
    /// and naming the first. The call form whose first operand is a
    /// lone literal is the same slip, `join("+")` being `("+" |
    /// join)`: its warning names the spelling with the input first.
    NOT_A_LIST,
    /// Warning: a step names a label that the surface its source
    /// declares lacks (a table's keys); the labels there are named. A
    /// source that declares nothing raises nothing (ruling 2026-11-10).
    UNKNOWN_LABEL,
    /// Warning: a child step directly under a database names no table
    /// of it, or directly under a workbook no sheet (the children the
    /// source declares for the node, all of them): the step answers
    /// nothing, as ever, and the tables or the sheets there are named
    /// (the user's ruling of 2026-12-22, "L105: agreed, (a) -
    /// warning"). One code for a table and a sheet. One warning per
    /// node and name.
    UNKNOWN_TABLE,
    /// Warning: a projection or a predicate names a property that the
    /// surface its source declares lacks (a table's columns, a CSV's
    /// header), or, on a source that declares nothing, one that no
    /// node read in the run has (ruling 2026-11-25); the properties
    /// there are named.
    UNKNOWN_PROPERTY,
    /// Warning: the query read a field by name on records, and no record
    /// it read under that name has it (ruling 2026-11-11): the answer is
    /// null as ever, and the fields the records have are named. Quiet
    /// where one record read under the name has the field. One warning
    /// per name, when the run ends.
    UNKNOWN_FIELD,
    /// Warning: a read under the triple colon on a record, a table or
    /// a list of records names no descriptor of the value (the user's
    /// ruling of 2026-11-26): the answer is null as ever, the
    /// descriptors are named, and so is the read of the position that
    /// reaches the node's own metadata, `$$_:::key`. Quiet where the
    /// query answers for the absence itself (`:::size ?? 0`). One
    /// warning per name, when the run ends.
    UNKNOWN_DESCRIPTOR,
    /// Warning: a step names a node by a name its kind no longer
    /// bears in a text reading, or filters by a trait no node wears
    /// there any more: `dialogue` for the drama speech, `verse`,
    /// `strophe` and `stichos` for the poetry block, its stanza and
    /// its line, `<dangling>` for the trait of an undefined reference
    /// (`speech`, `poetry`, `stanza`, `line`, `<undef-ref>` since
    /// 0.75; the user's rulings of 2026-11-26 and 2026-11-27): the step
    /// matches nothing, as it would, and the message names the kind
    /// or the trait as it is called. One warning per name. It
    /// leaves with 0.77.
    KIND_RENAMED,
    /// Warning: a worksheet of a workbook could not be read and is left
    /// out of the mount; the sheet and the reader's error are named
    /// (ruling 2026-11-13: a table missing from a file the user mounted
    /// is told, as a record's missing field is). Raised once per sheet,
    /// at the mount, and told with the first run. Sheets that hold no
    /// table (a chart sheet, a macro sheet) are left out without it.
    UNREADABLE_SHEET,
    /// Warning: the header of a tabular source (a delimited file, a
    /// worksheet) named one column twice or left a name empty, and the
    /// column reads under a name made of its place, `c3` (ruling
    /// 2026-11-23: "rename by place with a warning"); so does a column
    /// that a record of a delimited file fills past the header's
    /// width, as a sheet's cell past its header does (the user's
    /// ruling of 2026-12-22, L107, 2(a)). Raised once per renamed
    /// column, at the mount: the place, the header as written and the
    /// name given.
    COLUMN_RENAMED,
    /// Warning: a schema of Oracle holds one name in capitals and in
    /// lower case (`ALBUMS` and `"albums"`, two tables, or two columns
    /// of one table). A name stored with no lowercase letter is
    /// listed in lower case, "so that one query reads a schema on
    /// every database"; here the one stored in lower case keeps its
    /// spelling, the other is listed in capitals, "and the mount says
    /// so" (spec: Names Across Domains; the user's rulings of
    /// 2026-12-19, L45 and L46). Raised once per such name, at the
    /// mount.
    NAME_IN_CAPITALS,
    /// Warning: the YAML header of a text (a Markdown note's front
    /// matter) writes a key twice, which YAML does not allow, and
    /// the header is left unread: the text is read with no header,
    /// its lines standing in the body (the user's ruling AS246 of
    /// 2026-12-10, as lang read it: the block is no YAML, so it is no
    /// header, and that is told). Raised at the mount, naming the
    /// key and its two values.
    YAML_HEADER_UNREAD,
    /// Warning: the program of a served source stopped answering
    /// after the handshake: its stream closed, or what it wrote is no
    /// message (the user's ruling AS252 of 2026-12-11, after his of
    /// 2026-11-20 on quiet failures: "a warning diagnostic should be
    /// returned"). Each request left unanswered takes what its
    /// operation answers by default, as it did in silence, so the
    /// result can be short or empty. One warning per mount in a run,
    /// naming the program and the first request it left unanswered.
    /// An answer that is an error stays silent: an older server errs
    /// on an operation it does not know, and the default is the
    /// protocol at work.
    SERVE_UNANSWERED,
    /// Warning: the file given to `quai --run` holds no cell, so
    /// nothing ran (the user's ruling of 2026-12-16, IM19 under
    /// AS253). It ended well without a word, and a file whose code
    /// stands in a fence looked as if it had run.
    NO_CELL,
    /// Warning: a server's certificate was to be checked and was not
    /// (the user's rulings AS257 and AS258 of 2026-12-16): the root
    /// certificate file named does not exist, and the connection is
    /// encrypted and unchecked; or under `sslmode=prefer` the
    /// certificate failed its check or could not be checked, and the
    /// connection went on without TLS. PostgreSQL's own client does
    /// the same and says nothing. The message says which.
    SERVER_UNVERIFIED,
    /// Warning: an ordinal word (`$ord`, `$THREAD`, `$thread`) was
    /// compared for equality with zero or a negative number (ruling
    /// 2026-11-24: "$ord can never be negative or zero"). An ordinal
    /// counts from one, so the comparison holds for nothing; a reader
    /// who wrote `[$ord = -1]` meant `[-1]`, the number alone, which
    /// counts from the end. Raised once per comparison as written.
    ORDINAL_BELOW_ONE,
    /// Warning: a plain correlation (`<=>`, `<=>?`) bound the first of
    /// several satisfying candidates for some driver, and the query
    /// reads that witness: the answer depends on which one was bound.
    /// Quiet where the join only filters, and under `<=>*`, which binds
    /// every candidate (ruling 2026-11-11).
    SEVERAL_WITNESSES,
    /// Warning: a negative comparison (`!=`, `!==`, `!*=`) or a
    /// negated equality (`!(a = b)`) in a correlation's condition was
    /// unknown for some pairs because a side held no value, and the
    /// condition left them out as an equality leaves them (spec: Null
    /// keys; the user's rulings of 2026-11-28, to keep the rule and
    /// end its silence: "ok, proceed as recommended."; of the negated
    /// equality: "Agreed on both"; of the two others: "Yes, cover !==
    /// and !*= over a null key"). The answer is unchanged. Raised once for an entry,
    /// with the number of the pairs judged that the comparison, read
    /// as it is outside a join's condition, would have admitted, and
    /// the two ways to ask for them. Quiet for `=`, an ordering, a
    /// chain and a comparison with the literal null.
    NULL_KEY,
    /// Warning: a comparison met a quantity against a quantity of
    /// another dimension or against a bare number, a pair the rule of
    /// dimensions never finds equal or ordered, whatever the
    /// magnitudes (spec: Relations; the user's ruling of 2026-11-28,
    /// to keep the answer and end its silence: "Agreed, proceed as
    /// recommended"). Under `=`, `!=` and the four orderings; text
    /// that reads as a number or as a quantity is told as that number
    /// or quantity is. A ratio orders with a bare number and is told
    /// only of its equality. One line for a comparison as written
    /// when the run ends, with the count of the pairs judged and the
    /// first of them.
    UNLIKE_DIMENSIONS,
    /// Warning: `$$__` was read where no subcontext encloses it, the
    /// top level, and is null there (spec: the invoking position;
    /// the user's ruling of 2026-11-28: "Agreed, proceed as
    /// recommended"). The answer is unchanged. Once for a read as
    /// written, judged where it runs; silent inside a subcontext,
    /// whatever the read then answers.
    NO_INVOKER,
    /// Warning: a read by name met values that are no record, a
    /// number, a text, a boolean, an instant, a period or a
    /// quantity, an item of a list among them; each answers null
    /// (spec: Fields that are not there; the user's ruling of
    /// 2026-11-28: "OK."). The answer is unchanged. One line for a
    /// name when the run ends, with their count and the first. A
    /// null asks nothing; a record that lacks the field is
    /// `UNKNOWN_FIELD`'s; a core field's name on a thread that
    /// stands on a node reads the node.
    NOT_A_RECORD,
    /// Warning: the expression of a node-id anchor (`((!expr))`)
    /// yielded values of a kind that is never an id: a boolean, a
    /// text that writes no whole number, a float, an instant, a
    /// period, a quantity, a record that holds no `id` (spec: the
    /// node-id anchor; the user's ruling of 2026-11-28: "Agreed,
    /// warning, NOT_AN_ID"; a text that writes a whole number is the
    /// id it writes, by his word of the same day). The anchor stands
    /// on no node for them, as it did. One line for an anchor as
    /// written when the run ends, with their count and the first; for
    /// a boolean, the spelling of a negation in a group. Quiet for a
    /// null, an integer no node carries and a negative one.
    NOT_AN_ID,
    /// Warning: a capture, `$1` or a named group read off `%+`, was
    /// read on threads that hold no match, where it reads null
    /// (spec: Match Captures; the user's ruling AS146 of 2026-12-07:
    /// "ok"). It was most likely matched where a match binds
    /// nothing, the condition of a value's bracket or a field of a
    /// record. The answer is unchanged. One line for a capture as
    /// written when the run ends, with the count of those reads.
    UNBOUND_CAPTURE,
    /// Warning: a text read from the data as a pattern, the right
    /// operand of the pattern comparison or the operand of
    /// `captures`, is no regular expression (lang's naming of
    /// 2026-12-09, with the user's rationale of 11-20 for a quiet
    /// failure: "a warning diagnostic should be returned"). The
    /// comparison is false there and the command answers null, as
    /// before: the comparison dropped the thread with no word. One
    /// line per spelling when the run ends, with the count of such
    /// texts and the first.
    NOT_A_PATTERN,
    /// Warning: a pattern read from the data and handed to
    /// `captures` names no group, and the command answers the empty
    /// record there (lang's naming of 2026-12-09). One line per
    /// command when the run ends, with the count and the first. A
    /// literal that names none is refused where the query is read.
    NO_NAMED_GROUP,
    /// Warning: an arrow step inside an expression was evaluated
    /// where the thread stands on no node, where it matches nothing
    /// (spec: A value where a step is taken; the user's ruling AS149
    /// of 2026-12-07: "ok"). The answer is unchanged. One line for a
    /// step when the run ends, with the count; for the incoming
    /// arrow written by its alias, `-:name`, the spelling of the
    /// negation the glued minus most likely meant.
    NOT_A_NODE,
    /// Warning: a budget met no edge that carries a weight of its
    /// dimension, so its walk crossed none (spec: the budget
    /// quantifier; the user's ruling of 2026-11-28: "Agreed, warning,
    /// NO_WEIGHT"). The answer is unchanged. One line for a budget as
    /// written when the run ends, over all its walks, naming its
    /// unit and the units of the weights those edges carry. Quiet
    /// where some edge carried the dimension: that is the data's.
    NO_WEIGHT,
    /// Info: two indexes met and the labels of a side were cast to the
    /// type they agreed on (a declared index won, two undeclared were
    /// upcast to their common type, an integer met a float).
    INDEX_CAST,
    /// Info: the run drew its random seed (none was pinned), named so
    /// that the run can be repeated.
    RANDOM_SEED,
    /// Info: a transposition brought the cells of columns of several
    /// kinds to their common type.
    TRANSPOSE_CAST,
    /// An induced subgraph a graph library command was asked about
    /// that exceeded the graph bound.
    GRAPH_BOUND,
    /// Warning: a path written with no anchor after an aggregation
    /// pipe went on from the root, the context standing on no node
    /// (ruling 2026-11-06). A path anchored there, `^/…`, is quiet
    /// (ruling 2026-11-26).
    NAVIGATION_RESTARTED,
    /// The error type's own: a construct the grammar reads and the
    /// engine does not run yet.
    UNSUPPORTED,
    /// The error type's own: a macro or a template that failed while
    /// it expanded, wrapping the error inside it.
    EXPANSION,
    /// Info: a part of the query a source answered in its own
    /// language, or a library command answered from a declared graph.
    PUSHED,
    /// Info: a part of the query a source answered natively.
    DELEGATED,
    /// Info: the locale in force.
    LOCALE,
    /// Warning: a locale tag the implementation has no rules for.
    LOCALE_UNKNOWN,
    /// Info: the units a header's suffixes gave a table's columns.
    AUTOUNITS,
    /// Info: what a correlation of two tables did with its keys.
    CORRELATE,
    /// Warning: a column of a table fell to text.
    TABLE_TEXT,
    /// Info: a step read a table by a column no index leads
    /// (quarb-relational).
    UNINDEXED,
    /// Warning: under `--lenient` a translator took the nearest
    /// Quarb construct for one with no exact counterpart.
    LENIENT_TRANSLATION,
    /// Info: an external reference the run left unresolved (qua).
    UNRESOLVED,
    /// Info: a file under a directory or an archive that a reading
    /// could not read; its fields answer null (qua).
    READING,
    /// Info or warning: what `--copy` put on the clipboard (qua).
    COPIED,
    /// Debug: the plan a source was handed (qua).
    PLAN,
    /// Debug: the adapter a query ran over (qua).
    MOUNT,
    /// The browser builds' code of a failure no rule has named.
    ERROR,

    // The planner's words (ruling 2026-11-17: one word per reason,
    // where `NOT_PUSHED` was the one kind): the part of a query a
    // source was not handed, named by what the user wrote. Info.
    /// A sort: a database orders text by its own collation.
    SORT_NOT_PUSHED,
    /// A fold, a command over its groups, or a filter after its
    /// record that compares the record itself.
    FOLD_NOT_PUSHED,
    /// `unique`: DISTINCT returns rows in no stated order.
    UNIQUE_NOT_PUSHED,
    /// A selection by ordinal.
    TAKE_NOT_PUSHED,
    /// A regular expression or a substring test.
    PATTERN_NOT_PUSHED,
    /// A condition that follows a reference or navigates.
    RESOLUTION_NOT_PUSHED,
    /// Navigation beyond a table's rows.
    WALK_NOT_PUSHED,
    /// A read of the query's own state: a register, the topic, a
    /// capture, a pushed value.
    STATE_NOT_PUSHED,
    /// A correlation in a form with no JOIN.
    JOIN_NOT_PUSHED,
    /// A reducer over row nodes, after a fold or another reducer (a
    /// plan reduces once), or one SQL has no aggregate for.
    REDUCER_NOT_PUSHED,
    /// A comparison or a reducer that would follow the column's
    /// declared type where the engine follows each value.
    TYPE_NOT_PUSHED,
    /// A union of branches.
    UNION_NOT_PUSHED,
    /// An operator, a command or a projection with no SQL form.
    OPERATOR_NOT_PUSHED,
    /// A table or a column name that is no plain SQL identifier.
    NAME_NOT_PUSHED,
    /// A condition on a JSON column written by children, under the
    /// property reading of the mount's grafts.
    GRAFT_NOT_PUSHED,
    /// Pushdown is off for the run: a flag, a model, a plan, a
    /// budget, a standing session.
    OPTION_NOT_PUSHED,
    /// The database refused the statement the planner sent.
    STATEMENT_NOT_PUSHED,
    /// A step of a declared graph its store did not answer.
    GRAPH_NOT_PUSHED,
    /// A leading condition the database could take that was not
    /// sent ahead of the scan: what follows would see the difference
    /// (a step that could reach the filtered table, metadata that
    /// would observe the filtering, a table reached twice).
    CONDITION_NOT_PUSHED,

    // The bridges' words: a construct of jq, XPath or SQL with no
    // Quarb translation. Errors, the bridge as the site.
    /// jq: a construction, an assignment, an interpolation, a
    /// variable; SQL: an OFFSET, a subquery, a window function.
    CONSTRUCT_NOT_TRANSLATED,
    /// jq: a recursive descent.
    DESCENT_NOT_TRANSLATED,
    /// jq: a slice.
    SLICE_NOT_TRANSLATED,
    /// jq: values built or iterated in a form with no translation.
    VALUES_NOT_TRANSLATED,
    /// jq: a `map`.
    MAP_NOT_TRANSLATED,
    /// jq, XPath: a function.
    FUNCTION_NOT_TRANSLATED,
    /// jq, SQL: a sort (`--lenient` translates jq's by-key ones).
    SORT_NOT_TRANSLATED,
    /// jq: `keys`, whose translation answers differently on an
    /// array (jq answers its indices from zero) and has no exact
    /// form, the query not saying an array from an object (ruling
    /// 2026-11-24: "a differing answer is a refusal unless
    /// `--lenient`", the line saying what differs and naming the
    /// flag). `--lenient` translates it and tells the difference.
    KEYS_NOT_TRANSLATED,
    /// XPath: `sum`, which is NaN there where an element holds no
    /// number; `--lenient` translates it to Quarb's sum, which
    /// leaves the element out, and tells the difference.
    SUM_NOT_TRANSLATED,
    /// XPath: a union of paths, which answers its nodes in document
    /// order there where `a || b` answers one branch and then the
    /// other. Paths that differ in the name of the last step alone
    /// are one walk, the exact form, with a `text()` after that step
    /// on every side too; `--lenient` writes `||` for any other and
    /// tells the order.
    PATH_UNION_NOT_TRANSLATED,
    /// To jq: `@| unique`, which keeps the values in the order of
    /// their first appearance where jq's `unique` sorts them.
    UNIQUE_NOT_TRANSLATED,
    /// To jq: `@| min` and `@| max`, which pass over a null and a text
    /// among numbers, where jq ranks a null below every value and a
    /// text above every number.
    EXTREME_NOT_TRANSLATED,
    /// To XPath: `:::texts`, the trimmed text runs of an element,
    /// where `text()` keeps its text nodes as written.
    TEXTS_NOT_TRANSLATED,
    /// To SQL: a correlation, `<=>`, one row for each driving node,
    /// where a JOIN answers a row for every matching pair.
    CORRELATION_NOT_TRANSLATED,
    /// To SQL: a flag predicate, `[::c]`, where `c IS NOT NULL` keeps
    /// a zero and an empty text as well. To jq: a path as a
    /// condition with no short exact filter, where the nearest tests
    /// the value's truth.
    FLAG_NOT_TRANSLATED,
    /// To jq: a test that a key's value is null over a path with no
    /// short exact filter, where jq's `== null` holds for a missing
    /// key and not for a container.
    NULL_TEST_NOT_TRANSLATED,
    /// to SQL: a division, whose float type is the dialect's, and a
    /// remainder (`--lenient` writes the bare `/` and `%`, which read
    /// whole numbers in some dialects).
    DIVISION_NOT_TRANSLATED,
    /// XPath: an order against a literal that writes no number,
    /// never true in XPath 1.0, where the nearest Quarb orders the
    /// two texts.
    COMPARISON_NOT_TRANSLATED,
    /// jq, XPath: a literal.
    LITERAL_NOT_TRANSLATED,
    /// XPath: a path (`--lenient` reads a relative one from the root).
    PATH_NOT_TRANSLATED,
    /// XPath: an axis.
    AXIS_NOT_TRANSLATED,
    /// XPath: the or-self axes, and `//` before an attribute or
    /// `text()` below a step (`--lenient` writes the quantified
    /// walk, which answers by depth).
    SELF_AXIS_NOT_TRANSLATED,
    /// XPath: a node test (`--lenient` reads `node()` as the elements).
    NODE_TEST_NOT_TRANSLATED,
    /// XPath: an attribute form.
    ATTRIBUTE_NOT_TRANSLATED,
    /// XPath: a position.
    POSITION_NOT_TRANSLATED,
    /// SQL: a statement that is no translatable SELECT.
    STATEMENT_NOT_TRANSLATED,
    /// SQL: a JOIN.
    JOIN_NOT_TRANSLATED,
    /// SQL: a DISTINCT.
    DISTINCT_NOT_TRANSLATED,
    /// SQL: a GROUP BY.
    GROUP_NOT_TRANSLATED,
    /// SQL: a HAVING.
    HAVING_NOT_TRANSLATED,
    /// SQL: a UNION outside two single columns.
    UNION_NOT_TRANSLATED,
    /// SQL: a comparison with the NULL literal, which is never true.
    NULL_NOT_TRANSLATED,
    /// SQL: an identifier or an alias that is no plain name.
    NAME_NOT_TRANSLATED,
    /// SQL: an aggregate.
    AGGREGATE_NOT_TRANSLATED,
    /// The model's family (the user's rulings of 2026-12-01: one
    /// word a reason a model is refused for, where every refusal of
    /// a model printed as a plain `Error:` with no code).
    /// A statement of a model not in the form its grammar gives it
    /// (quarb-model).
    MODEL_SYNTAX,
    /// A name, or a file of declarations, a model gives twice
    /// (quarb-model).
    DECLARED_TWICE,
    /// A name a model declares that something else bears already:
    /// a notation, a built-in unit, the arbor's own trait
    /// (quarb-model).
    NAME_TAKEN,
    /// A `use` statement that names a model still being read
    /// (quarb-model).
    USE_CYCLE,
    /// A statement that names what the model declares only later
    /// (quarb-model).
    DECLARED_LATER,
    /// A tree's path or a reference's target that names nothing
    /// (quarb-model).
    UNKNOWN_TARGET,
    /// A unit a model types a property or a weight in and nothing
    /// declares (quarb-model).
    UNKNOWN_UNIT,
    /// A graph declaration that names no measure (quarb-model).
    UNKNOWN_MEASURE,
    /// An edge whose field no reference declares (quarb-model).
    EDGE_WITHOUT_REF,
    /// A weight with no dimension, or two weights of one
    /// (quarb-model).
    WEIGHT_DIMENSION,
    /// A weight potential that is neither an instant nor a quantity
    /// (quarb-model).
    NOT_A_POTENTIAL,
    /// A label by a property that is no text (quarb-model).
    LABEL_NOT_TEXT,
    /// A mount's name that a bare path step cannot spell
    /// (quarb-model; a mount string's `NAME=`).
    MOUNT_NAME,
    /// An apex mount, a source with no name, that has another
    /// mount or source beside it where the set is read: in a model
    /// a source has a name, or it is the apex and stands alone (the
    /// user's rulings of 2026-12-01).
    APEX_NOT_ALONE,
    /// Warning: a mount in a session over an apex mount, which
    /// leaves the session (the hosts).
    APEX_DROPPED,
    /// Warning: a mount in a session under a name that stands,
    /// which takes that mount's place (the hosts).
    MOUNT_REPLACED,
    /// Info: a line of a session changed its sources, and the sources
    /// that stay were read again (the hosts).
    SOURCES_REMOUNTED,
    /// Warning: a path's first step names no mounted source, under
    /// named mounts.
    UNKNOWN_SOURCE,
    /// Warning: a line of a session met a source that is no longer
    /// what the session read of it, in a row's values or in what a
    /// database lists of a table. The session keeps what it holds,
    /// and `remount` reads the source again (the user's ruling of
    /// 2026-12-21 on IM104: "if an inconsistency is detected, a
    /// warning should be issued suggesting to remount the db as the
    /// catalog might be stale"). A session looks for no change, so
    /// the warning is told only where a line meets one.
    SOURCE_CHANGED,
    /// A source that a mount string names, or the document on
    /// standard input, could not be opened, or could not be read as
    /// what its name or its reading says (the user's ruling of
    /// 2026-12-22, L110: "agreed, (a)"). The message names the mount
    /// and its target and gives the reader's own words, and no query
    /// runs. What the mount string alone shows wrong (an option that
    /// is not known, a value that an option does not take, an option
    /// that the target's kind does not take) is `SYNTAX` at the
    /// mount. Through 0.79 the tools printed such a failure with no
    /// code, as `Error:` and its causes, and the browser builds told
    /// it under `ERROR`.
    SOURCE_NOT_OPENED,
    /// Warning: a source named on the command line beside a query
    /// that opens with an expression head, which reads no source
    /// (the tool; the user's ruling of 2026-12-22).
    SOURCE_UNREAD,
    /// Warning: a pattern literal whose quoted text holds a star
    /// held for no value the run compared with it; the star that
    /// matches any text stands outside the quotes (the user's ruling
    /// of 2026-12-22, L102).
    STAR_QUOTED,
    /// Warning: a digest was read that is taken over a node whose
    /// record holds a value with no text, one that a host's library
    /// made; the digest answers null (spec: Digests; the user's
    /// rulings of 2026-12-22, AT3). One message a run, naming the
    /// first such node and the property that holds the value.
    NO_DIGEST,
    /// Warning: a run that asks for a digest has a value that stands
    /// for more origins than it keeps, so the value's entry is a
    /// count and bears no digest (the user's ruling of 2026-12-23 on
    /// L124: "I like the warning pointing to --origins=all, as long
    /// as the warning is only issued with --prov"). One message a
    /// run, naming the count and the switch that keeps every origin,
    /// raised only in a run that asks for a provenance layer.
    ORIGINS_BOUND,
    /// Info: a provenance layer was written to a descriptor and no
    /// file was named for its table of mounts, which was not written
    /// (`--prov-fd=N` without `--prov-meta=FILE`; the user's rulings
    /// of 2026-12-07, AS130 and AS131).
    MOUNTS_NOT_WRITTEN,
}

/// The one wording of [`OMITTED`], error and warning, naming no
/// field, no node and no count.
pub const OMITTED_TEXT: &str = "some data is omitted due to insufficient permissions";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_lines() {
        assert!(Severity::Error.shown_at(Severity::Error));
        assert!(!Severity::Warning.shown_at(Severity::Error));
        assert!(Severity::Warning.shown_at(Severity::Warning));
        assert!(Severity::Info.shown_at(Severity::Info));
        assert!(!Severity::Info.shown_at(Severity::Warning));
        assert!(Severity::Debug.shown_at(Severity::Debug));
        assert!(!Severity::Debug.shown_at(Severity::Info));
        assert_eq!("debug".parse::<Severity>().unwrap(), Severity::Debug);
        assert_eq!("warn".parse::<Severity>().unwrap(), Severity::Warning);
        assert!("loud".parse::<Severity>().is_err());
        let d = Diagnostic::error(SYNTAX, "query", "an open bracket");
        assert_eq!(d.to_string(), "error SYNTAX (query): an open bracket");
    }

    /// A diagnostic is one line whatever its words bring: a server's
    /// message of two lines, as Oracle's is, is folded to one, and
    /// the blanks around the break with it.
    #[test]
    fn a_diagnostic_is_one_line() {
        let d = Diagnostic::error(
            REFUSED,
            "query",
            "refused: loading table 'works': oracle: OCI Error: ORA-00904: \"KIND\": invalid \
             identifier\nHelp: https://docs.oracle.com/error-help/db/ora-00904/; the catalog \
             is no longer the one this session read",
        );
        assert_eq!(
            d.to_string(),
            "error REFUSED (query): refused: loading table 'works': oracle: OCI Error: \
             ORA-00904: \"KIND\": invalid identifier Help: \
             https://docs.oracle.com/error-help/db/ora-00904/; the catalog is no longer the \
             one this session read"
        );
        assert_eq!(one_line("a \r\n  b\n\nc\n"), "a b c");
        assert_eq!(one_line("a  b"), "a  b");
        assert!(matches!(one_line("plain"), std::borrow::Cow::Borrowed(_)));
    }

    /// A code whose row has a lead ends its line with the door to
    /// its page; the door is the host's.
    #[test]
    fn a_line_ends_with_the_door_to_its_remedy() {
        let d = Diagnostic::info(
            SORT_NOT_PUSHED,
            "query",
            "ORDER BY collations differ per engine; scanning",
        );
        assert_eq!(
            d.to_string(),
            "info SORT_NOT_PUSHED (query): ORDER BY collations differ per engine; scanning. \
             Narrow first: qua man SORT_NOT_PUSHED"
        );
        // the lead alone, for a host that writes the door its own way
        assert_eq!(
            Diagnostic::info(SORT_NOT_PUSHED, "query", "x").lead(),
            Some("Narrow first")
        );
        assert_eq!(Diagnostic::info(LOCALE, "run", "C").lead(), None);
        // a row with no lead has no tail, and a code with no row none
        assert_eq!(Diagnostic::info(LOCALE, "run", "C").tail(), None);
        assert_eq!(Diagnostic::info("NO_SUCH_CODE", "run", "x").tail(), None);
    }

    /// The codes and the inventory's rows are the same set: a code
    /// with no row fails here, and a row no code raises.
    #[test]
    fn every_code_has_a_row_and_every_row_a_code() {
        let rows: std::collections::BTreeSet<&str> = inventory().iter().map(|r| r.code).collect();
        let codes: std::collections::BTreeSet<&str> = CODES.iter().copied().collect();
        assert_eq!(codes.len(), CODES.len(), "a code listed twice");
        let unlisted: Vec<&&str> = codes.difference(&rows).collect();
        let unraised: Vec<&&str> = rows.difference(&codes).collect();
        assert!(
            unlisted.is_empty() && unraised.is_empty(),
            "codes with no row in langspec/diagnostics.tsv: {unlisted:?}; rows no code raises: \
             {unraised:?}"
        );
        // every row is whole: a severity, a family, a sentence
        for r in inventory() {
            assert!(
                !r.family.is_empty() && !r.raised_en.is_empty() && !r.raised_ru.is_empty(),
                "{r:?}"
            );
            assert_eq!(
                r.lead.is_empty(),
                r.remedy == "none",
                "a lead goes with a remedy: {r:?}"
            );
        }
    }
}
