//! `qua man`: the command inventory and the syntax index as the
//! manual reads them. The text is `langspec/commands.tsv` and
//! `langspec/syntax-index.tsv` of the language repository, vendored
//! here (`scripts/vendor-commands.sh`, once per train) so the door
//! works offline and never drifts from the spec; the documentation
//! gate diffs the vendored copies against the language's. The same
//! text answers `quai :man NAME`, the Jupyter kernel's `%docs NAME`
//! and `qc man`.

const INVENTORY: &str = include_str!("commands.tsv");

/// The syntax index: one row per glyph of the language, the pipes,
/// sigils, operators and brackets a command name does not reach.
const SYNTAX: &str = include_str!("syntax-index.tsv");

/// The parsed signatures of a built-in, one per form of its cell
/// (spec: Signatures, draft 203); `None` for a library command and
/// for the syntax rows that are no call.
pub fn signatures(name: &str) -> Option<&'static [crate::syntax::signature::Signature]> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static SIGS: OnceLock<HashMap<String, Vec<crate::syntax::signature::Signature>>> =
        OnceLock::new();
    SIGS.get_or_init(|| {
        entries()
            .into_iter()
            .filter(|e| e.library.is_empty())
            .filter_map(|e| {
                crate::syntax::signature::parse_cell(&e.synopsis)
                    .ok()
                    .map(|s| (e.name, s))
            })
            .collect()
    })
    .get(named(name))
    .map(Vec::as_slice)
}

/// The options a built-in declares, under the notation: every form's,
/// each once.
pub fn options_of(name: &str) -> Option<Vec<&'static crate::syntax::signature::OptSpec>> {
    let forms = signatures(name)?;
    let mut out: Vec<&'static crate::syntax::signature::OptSpec> = Vec::new();
    for o in forms.iter().flat_map(|f| f.options.iter()) {
        if !out.iter().any(|seen| {
            (seen.long.is_some() && seen.long == o.long)
                || (seen.short.is_some() && seen.short == o.short)
        }) {
            out.push(o);
        }
    }
    Some(out)
}

/// Whether the inventory's row for the command as written (`edges`,
/// `graph:closeness`) declares the long option `long` (`--harmonic`),
/// in any of its forms. A library's rows are read too, which
/// [`signatures`] leaves out: the parser asks this to tell a graph
/// command's option from an undirected step written first.
pub fn declares_long(written: &str, long: &str) -> bool {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static LONGS: OnceLock<HashMap<String, Vec<String>>> = OnceLock::new();
    LONGS
        .get_or_init(|| {
            let mut out: HashMap<String, Vec<String>> = HashMap::new();
            for e in entries() {
                let Ok(forms) = crate::syntax::signature::parse_cell(&e.synopsis) else {
                    continue;
                };
                out.entry(e.written()).or_default().extend(
                    forms
                        .iter()
                        .flat_map(|f| f.options.iter())
                        .filter_map(|o| o.long.clone()),
                );
            }
            out
        })
        .get(named(written))
        .is_some_and(|longs| longs.iter().any(|l| l == long))
}

/// Whether the command always spreads one value into several
/// (`words`, `split`, `lines`): every signature of its row answers
/// `…`. A bracket written on such a command reads the list of what
/// it spread (ruling 2026-11-21, the command's bracket).
pub fn always_spreads(name: &str) -> bool {
    row(name).is_some_and(|e| {
        let mut answers = e
            .typed
            .split(';')
            .filter_map(|signature| signature.split('→').nth(1))
            .peekable();
        answers.peek().is_some() && answers.all(|a| a.contains('…'))
    })
}

/// Whether the built-in's rows list `--of`, under the notation.
pub fn takes_of_by_signature(name: &str) -> Option<bool> {
    options_of(name).map(|opts| opts.iter().any(|o| o.long.as_deref() == Some("--of")))
}

/// One row of the inventory.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    /// The other names the command answers to, each written as the
    /// name is (the `aliases` cell: names separated by spaces). The
    /// one place an alias is declared (ruling 2026-11-15): the
    /// registry, the parser and this manual all read it here.
    pub aliases: Vec<String>,
    pub library: String,
    pub pipes: String,
    pub synopsis: String,
    pub kind: String,
    pub typed: String,
    pub onnull: String,
    pub en: String,
    pub ru: String,
    pub note_en: String,
    pub note_ru: String,
    pub anchor: String,
}

impl Entry {
    /// The name as written in a query: `pos` of the `morph` library
    /// is `morph:pos`.
    pub fn written(&self) -> String {
        self.in_library(&self.name)
    }

    /// The aliases as written in a query, in the cell's order.
    pub fn written_aliases(&self) -> Vec<String> {
        self.aliases.iter().map(|a| self.in_library(a)).collect()
    }

    fn in_library(&self, name: &str) -> String {
        if self.library.is_empty() {
            name.to_string()
        } else {
            format!("{}:{name}", self.library)
        }
    }
}

/// The aliases of the inventory, read once: each alias as written to
/// the command whose row declares it, and each command to its
/// aliases.
struct Aliases {
    command: std::collections::HashMap<String, String>,
    of: std::collections::HashMap<String, Vec<String>>,
}

fn alias_tables() -> &'static Aliases {
    static TABLES: std::sync::OnceLock<Aliases> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let mut tables = Aliases {
            command: Default::default(),
            of: Default::default(),
        };
        for e in entries() {
            let aliases = e.written_aliases();
            if aliases.is_empty() {
                continue;
            }
            for a in &aliases {
                tables.command.insert(a.clone(), e.written());
            }
            tables.of.insert(e.written(), aliases);
        }
        tables
    })
}

/// The command an alias names (`avg` is `mean`); `None` for a word
/// no row declares as an alias, a command's own name included.
pub fn alias_of(name: &str) -> Option<&'static str> {
    alias_tables().command.get(name).map(String::as_str)
}

/// The aliases of a command, as written, in its row's order; none
/// for most.
pub fn aliases_of(name: &str) -> &'static [String] {
    alias_tables().of.get(name).map_or(&[], Vec::as_slice)
}

/// The name of the row that answers for a word: the command an
/// alias names, the word itself otherwise.
fn named(name: &str) -> &str {
    alias_of(name).unwrap_or(name)
}

/// The inventory's rows, in the file's order (comments skipped).
pub fn entries() -> Vec<Entry> {
    rows().to_vec()
}

/// The inventory's rows, parsed once. A command that runs for every
/// thread asks about its own row (`reduces_values`), so the text is
/// not read again for each question.
fn rows() -> &'static [Entry] {
    static ROWS: std::sync::OnceLock<Vec<Entry>> = std::sync::OnceLock::new();
    ROWS.get_or_init(parse_inventory)
}

fn parse_inventory() -> Vec<Entry> {
    let mut header: Option<Vec<&str>> = None;
    let mut out = Vec::new();
    for line in INVENTORY.lines() {
        if line.trim().is_empty() || line.starts_with("# ") {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        let Some(h) = &header else {
            header = Some(cells);
            continue;
        };
        let col = |name: &str| -> String {
            h.iter()
                .position(|c| *c == name)
                .and_then(|i| cells.get(i))
                .map(|s| s.to_string())
                .unwrap_or_default()
        };
        out.push(Entry {
            name: col("name"),
            aliases: col("aliases")
                .split_whitespace()
                .map(str::to_string)
                .collect(),
            library: col("library"),
            pipes: col("pipes"),
            synopsis: col("synopsis"),
            kind: col("kind"),
            typed: col("typed"),
            onnull: col("onnull"),
            en: col("en"),
            ru: col("ru"),
            note_en: col("note_en"),
            note_ru: col("note_ru"),
            anchor: col("anchor"),
        });
    }
    out
}

/// The entry of a command, as written (`upper`, `morph:pos`); an
/// alias is answered by the row that declares it.
pub fn entry(name: &str) -> Option<Entry> {
    row(name).cloned()
}

/// The row of a command, as written, borrowed from the inventory
/// read once: a lookup by name, for the callers on the path of every
/// thread. The first row of a name answers.
pub fn row(name: &str) -> Option<&'static Entry> {
    static BY_NAME: std::sync::OnceLock<std::collections::HashMap<String, usize>> =
        std::sync::OnceLock::new();
    let by_name = BY_NAME.get_or_init(|| {
        let mut by_name = std::collections::HashMap::new();
        for (i, e) in rows().iter().enumerate() {
            by_name.entry(e.written()).or_insert(i);
        }
        by_name
    });
    by_name.get(named(name)).map(|&i| &rows()[i])
}

/// Whether the inventory lists the command as a scalar one (the
/// `kind` column): the commands that broadcast over a structure's
/// items (spec: Scalar commands, draft 166). Read once.
pub fn is_scalar_kind(name: &str) -> bool {
    static SCALARS: std::sync::OnceLock<std::collections::HashSet<String>> =
        std::sync::OnceLock::new();
    SCALARS
        .get_or_init(|| {
            entries()
                .into_iter()
                .filter(|e| e.kind == "scalar")
                .map(|e| e.written())
                .collect()
        })
        .contains(named(name))
}

/// The manual page of a command asked for by `asked`. An alias is
/// told as one, in its own line, and answered by the page of the
/// command it names (`man product` opens "product — alias of prod"
/// and prints the page of `prod`, which names its aliases; the
/// user's word of 2026-11-15). The line is generic: an alias is
/// declared in its command's row and has no text of its own.
pub fn page(asked: &str, e: &Entry, ru: bool) -> String {
    let name = e.written();
    if asked != name {
        let said = if ru { "псевдоним" } else { "alias of" };
        return format!("{asked} — {said} {name}\n\n{}", own_page(e, ru));
    }
    own_page(e, ru)
}

/// The page of a command's own row: its line, its aliases, the call
/// forms, the pipes, the typed signature, the result on a null
/// topic, the note and the spec section.
fn own_page(e: &Entry, ru: bool) -> String {
    let (line, note) = if ru {
        (&e.ru, &e.note_ru)
    } else {
        (&e.en, &e.note_en)
    };
    let mut s = format!("{} — {}\n", e.written(), line);
    let row = |s: &mut String, label: &str, text: &str| {
        if !text.is_empty() {
            s.push_str(&format!("  {label:<9} {text}\n"));
        }
    };
    row(&mut s, "aliases", &e.written_aliases().join(" "));
    row(&mut s, "synopsis", &e.synopsis);
    row(&mut s, "pipes", &e.pipes);
    row(&mut s, "type", &e.typed);
    row(&mut s, "on null", &e.onnull);
    row(&mut s, "note", note);
    row(&mut s, "spec", &e.anchor);
    s.trim_end().to_string()
}

/// Every command, one per line with its one-liner; `pipe` keeps the
/// commands of one pipe (`|`, `@|`, `$|`). An alias has its own line
/// under its command, so a name is found whichever way it is
/// written.
pub fn list(pipe: Option<&str>, ru: bool) -> String {
    let said = if ru { "псевдоним" } else { "alias of" };
    let mut lines: Vec<(String, String)> = Vec::new();
    for e in entries()
        .into_iter()
        .filter(|e| pipe.is_none_or(|p| e.pipes.split_whitespace().any(|x| x == p)))
    {
        let name = e.written();
        let aliases = e.written_aliases();
        lines.push((name.clone(), if ru { e.ru } else { e.en }));
        for alias in aliases {
            lines.push((alias, format!("{said} {name}")));
        }
    }
    let width = lines
        .iter()
        .map(|(name, _)| name.chars().count())
        .max()
        .unwrap_or(0);
    lines
        .iter()
        .map(|(name, line)| {
            let pad = " ".repeat(width - name.chars().count());
            format!("{name}{pad}  {line}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One row of the syntax index: a glyph of the language, its name,
/// where the specification defines it and the page of the Language
/// Reference that treats it.
#[derive(Clone, Debug)]
pub struct Glyph {
    pub id: String,
    /// The glyph as written, its variable parts in angle quotes
    /// (`⟨a⟩..⟨b⟩`) and an open body as `␣` (`[␣]`).
    pub glyph: String,
    pub name_en: String,
    pub name_ru: String,
    /// The spec label that defines it, or `see:ID` for a second
    /// spelling of the row `ID`.
    pub anchor: String,
    /// The Language Reference page; `model` for a statement of a
    /// model file (no page each: the spec section is its home), `-`
    /// for a row kept only for the spec's index (stale syntax).
    pub entry: String,
    /// What the glyph does, one sentence (the columns `does_en` and
    /// `does_ru`, where the index carries them).
    pub en: String,
    pub ru: String,
    /// The kind of the glyph (pipe, sigil, operator, …), where the
    /// index carries the column.
    pub kind: String,
}

impl Glyph {
    /// The glyph's own marks: the variable parts and the open body
    /// left out, `..` of `⟨a⟩..⟨b⟩`, `[]` of `[␣]`.
    pub fn marks(&self) -> String {
        let mut out = String::new();
        let mut held = false;
        for c in self.glyph.chars() {
            match c {
                '⟨' => held = true,
                '⟩' => held = false,
                '␣' | ' ' => {}
                c if !held => out.push(c),
                _ => {}
            }
        }
        out
    }

    /// Whether `written` is this glyph with its variable parts
    /// filled in: `1..5` for `⟨a⟩..⟨b⟩`, `$.total` for `$.⟨name⟩`,
    /// `[::n > 3]` for `[␣]`. A glyph that is all variable (`⟨name⟩`)
    /// is no pattern: any word would be it.
    pub fn is_written_as(&self, written: &str) -> bool {
        if self.marks().is_empty() {
            return false;
        }
        // the glyph as a sequence of literal runs and variable parts
        enum Part {
            Run(String),
            /// A variable part: one character at least; a count
            /// (`⟨N⟩`, `⟨n⟩`, `⟨k⟩`, `⟨m⟩`) is digits, and a part
            /// the index writes as an example number (`⟨5⟩` of
            /// `⟨5⟩_⟨km⟩`) opens with a digit: `t_score` is a
            /// command's name, no quantity (`man sort_by` printed
            /// the quantity literal's page under its own).
            ///
            /// A part that stands first or last in the glyph, with
            /// no mark of the glyph on one side of it, is one word:
            /// it holds no white space and no pipe (`edge`). It took
            /// any text, so `$THREAD + 1` was the page of the
            /// fragment parameter `$⟨p⟩`, and `| [cond]` that of a
            /// command's brackets, `⟨cmd⟩[⟨i⟩]`. A part between two
            /// marks is an expression and takes any text, as the
            /// condition of `@| [⟨cond⟩]` does.
            ///
            /// A part the index names `cmd` is a command's word
            /// (`sort`, `graph:kcore`), and a `v` that opens the
            /// glyph is a value, which a bare step is not: `/*[::id
            /// = 1]` and `/a[1]` were the pages of a command's and
            /// a value's brackets, `⟨cmd⟩[⟨i⟩]` and `⟨v⟩[⟨i⟩]`,
            /// where the parser reads a step and its predicate.
            Var {
                digits: bool,
                number: bool,
                edge: bool,
                word: Word,
            },
            /// An open body (`␣`): anything, nothing included.
            Body,
        }
        #[derive(Clone, Copy, PartialEq)]
        enum Word {
            Any,
            Command,
            Value,
        }
        impl Word {
            fn takes(self, text: &str) -> bool {
                match self {
                    Word::Any => true,
                    Word::Command => {
                        text.starts_with(char::is_alphabetic)
                            && text
                                .chars()
                                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ':'))
                    }
                    // a step and nothing read off it: a navigation
                    // operator opens it and no projection follows
                    Word::Value => {
                        !(["/", "\\", "->", "<-", "--", "^//", "=>"]
                            .iter()
                            .any(|nav| text.starts_with(nav))
                            && !text.contains(':'))
                    }
                }
            }
        }
        let mut parts: Vec<Part> = Vec::new();
        let mut name: Option<String> = None;
        for c in self.glyph.chars() {
            match (c, &mut name) {
                ('⟨', None) => name = Some(String::new()),
                ('⟩', Some(n)) => {
                    let digits = matches!(n.as_str(), "N" | "n" | "k" | "m");
                    let number = !n.is_empty() && n.chars().all(|c| c.is_ascii_digit());
                    let word = match n.as_str() {
                        "cmd" => Word::Command,
                        "v" if parts.is_empty() => Word::Value,
                        _ => Word::Any,
                    };
                    parts.push(Part::Var {
                        digits,
                        number,
                        edge: false,
                        word,
                    });
                    name = None;
                }
                (c, Some(n)) => n.push(c),
                ('␣', None) => parts.push(Part::Body),
                (c, None) => match parts.last_mut() {
                    Some(Part::Run(run)) => run.push(c),
                    _ => parts.push(Part::Run(c.to_string())),
                },
            }
        }
        if parts.iter().all(|p| matches!(p, Part::Run(_))) {
            return false;
        }
        let last = parts.len() - 1;
        for at in [0, last] {
            if let Part::Var { edge, .. } = &mut parts[at] {
                *edge = true;
            }
        }
        // backtracking over the parts: the glyphs are short
        fn fits(parts: &[Part], text: &str) -> bool {
            match parts.split_first() {
                None => text.is_empty(),
                Some((Part::Run(run), rest)) => text
                    .strip_prefix(run.as_str())
                    .is_some_and(|t| fits(rest, t)),
                Some((Part::Body, rest)) => text
                    .char_indices()
                    .map(|(at, _)| at)
                    .chain([text.len()])
                    .any(|at| fits(rest, &text[at..])),
                Some((
                    Part::Var {
                        digits,
                        number,
                        edge,
                        word,
                    },
                    rest,
                )) => {
                    let mut ends = text
                        .char_indices()
                        .map(|(at, _)| at)
                        .skip(1)
                        .chain([text.len()]);
                    !text.is_empty()
                        && (!*number || text.starts_with(|c: char| c.is_ascii_digit()))
                        && ends.any(|at| {
                            !(*edge && text[..at].contains(|c: char| c.is_whitespace() || c == '|'))
                                && (!*digits || text[..at].chars().all(|c| c.is_ascii_digit()))
                                && word.takes(&text[..at])
                                && fits(rest, &text[at..])
                        })
                }
            }
        }
        fits(&parts, written)
    }
}

/// The rows of the syntax index, in the file's order. The header is
/// the file's first line, written as a comment.
pub fn glyphs() -> Vec<Glyph> {
    // a row without an entry is stale syntax, kept for the spec's
    // index alone: the door does not show it
    index_rows()
        .iter()
        .filter(|g| g.entry != "-")
        .cloned()
        .collect()
}

/// Every row of the index, the stale ones among them: read once (one
/// `man WORD` read the file up to four times).
fn index_rows() -> &'static [Glyph] {
    static ROWS: std::sync::OnceLock<Vec<Glyph>> = std::sync::OnceLock::new();
    ROWS.get_or_init(read_index)
}

fn read_index() -> Vec<Glyph> {
    let mut lines = SYNTAX.lines();
    let header: Vec<&str> = lines
        .next()
        .unwrap_or_default()
        .trim_start_matches('#')
        .trim_start()
        .split('\t')
        .collect();
    let at = |name: &str| header.iter().position(|c| *c == name);
    let (id, glyph, name_en, name_ru, anchor, entry) = (
        at("id"),
        at("glyph"),
        at("name_en"),
        at("name_ru"),
        at("anchor"),
        at("entry"),
    );
    let (en, ru, kind) = (at("does_en"), at("does_ru"), at("kind"));
    lines
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|line| {
            let cells: Vec<&str> = line.split('\t').collect();
            let cell = |i: Option<usize>| -> String {
                i.and_then(|i| cells.get(i))
                    .map(|c| c.to_string())
                    .unwrap_or_default()
            };
            Glyph {
                id: cell(id),
                glyph: cell(glyph),
                name_en: cell(name_en),
                name_ru: cell(name_ru),
                anchor: cell(anchor),
                entry: cell(entry),
                en: cell(en),
                ru: cell(ru),
                kind: cell(kind),
            }
        })
        .collect()
}

/// The page of a retired word that names its successor: a row of
/// kind `retired` whose anchor is `see:ID` (`$ORD`, retired for
/// `$THREAD`). The word is found by its exact glyph, and only where
/// no live row is written that way; the page is the word's line, its
/// kind, the successor, then the successor's own page. A retired row
/// that names none stays out of the door: the word reads as whatever
/// is written that way today. (Until 0.74 a
/// retired word fell to the row its letters fit: `man '$ORD'`
/// answered the fragment parameter, `$⟨p⟩`, where the parser's
/// refusal names `$THREAD`.)
fn retired_page(word: &str, ru: bool) -> Option<String> {
    let all = index_rows();
    let old = all
        .iter()
        .find(|g| g.glyph == word && g.kind == "retired" && g.entry == "-")?;
    let successor = old
        .anchor
        .strip_prefix("see:")
        .and_then(|id| all.iter().find(|c| c.id == id && c.entry != "-"))?;
    if all.iter().any(|g| g.glyph == word && g.entry != "-") {
        return None;
    }
    let name = |g: &Glyph| -> String {
        if ru {
            g.name_ru.clone()
        } else {
            g.name_en.clone()
        }
    };
    Some(format!(
        "{} — {}\n  {:<9} {}\n  {:<9} {} — {}\n\n{}",
        old.glyph,
        name(old),
        "kind",
        old.kind,
        "see",
        successor.glyph,
        name(successor),
        glyph_page(successor, ru)
    ))
}

/// The rows a word of syntax names, nearest reading first: the glyph
/// as the index writes it; its own marks (`..`, `[]`, `$.`); the
/// glyph with its variable parts filled in (`1..5`, `$.total`); the
/// name of its reference entry (`aggregation-pipe`, the stable name:
/// it is the page's address); the row's id. The first reading that
/// names any row is the answer.
pub fn glyphs_of(word: &str) -> Vec<Glyph> {
    let all = glyphs();
    let bare: String = word.chars().filter(|c| !c.is_whitespace()).collect();
    // a written form has something written in it: a word of marks
    // alone is a glyph or none (`=>*` is not the expression head `=`
    // with `>*` for its body)
    let filled = word
        .chars()
        .any(|c| c.is_alphanumeric() || c.is_whitespace());
    let readings: [&dyn Fn(&Glyph) -> bool; 5] = [
        &|g| g.glyph == word,
        &|g| !bare.is_empty() && g.marks() == bare,
        &|g| filled && g.is_written_as(word),
        &|g| g.entry == word && g.entry != "model",
        &|g| g.id == word,
    ];
    for (i, reading) in readings.into_iter().enumerate() {
        let mut rows: Vec<Glyph> = all.iter().filter(|g| reading(g)).cloned().collect();
        if rows.is_empty() {
            continue;
        }
        // a written form fits several glyphs (`$.total` is `$.⟨name⟩`,
        // and `$⟨N⟩` would take it whole were a count not digits):
        // the ones that say the most of it in their own marks
        if i == 2 {
            let most = rows
                .iter()
                .map(|g| g.marks().chars().count())
                .max()
                .unwrap_or(0);
            rows.retain(|g| g.marks().chars().count() == most);
        }
        return rows;
    }
    Vec::new()
}

/// The rows a name answers, where the word is no command, no glyph
/// and no code: the rows of a page of the Language Reference whose
/// name is written with spaces (`weighted quantifier` for the page
/// `weighted-quantifier`, which `man weighted-quantifier` answers),
/// or else the rows that carry the name as their own in either
/// language (`star unit`, `звёздочная единица`). Capitals and the
/// width of the spaces do not count. A term the specification
/// defines is found by its words (the user's words of 2026-12-04:
/// "we need to make sure official terms provide searchability").
pub fn glyphs_named(name: &str) -> Vec<Glyph> {
    let fold = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let asked = fold(name);
    if asked.is_empty() {
        return Vec::new();
    }
    let all = glyphs();
    let page: Vec<Glyph> = all
        .iter()
        .filter(|g| g.entry != "model" && g.entry.replace('-', " ") == asked)
        .cloned()
        .collect();
    if !page.is_empty() {
        return page;
    }
    all.into_iter()
        .filter(|g| fold(&g.name_en) == asked || fold(&g.name_ru) == asked)
        .collect()
}

/// The Language Reference's address of an entry. The reference is
/// English: a page under `--ru` names the spec section alone, as a
/// command's page does.
fn reference_url(entry: &str) -> String {
    format!("https://quarb.org/reference/{entry}.html")
}

/// The manual page of one glyph: its line, what it does where the
/// index says, the spelling it stands for (a second spelling), the
/// spec section and the reference page (a statement of a model file
/// has the section alone).
pub fn glyph_page(g: &Glyph, ru: bool) -> String {
    let all = glyphs();
    // a second spelling takes its section, and its sentence where it
    // has none of its own, from the row it stands for
    let canonical = g
        .anchor
        .strip_prefix("see:")
        .and_then(|id| all.iter().find(|c| c.id == id));
    let name = |g: &Glyph| {
        if ru {
            g.name_ru.clone()
        } else {
            g.name_en.clone()
        }
    };
    let what = |g: &Glyph| if ru { g.ru.clone() } else { g.en.clone() };
    let mut s = format!("{} — {}\n", g.glyph, name(g));
    let row = |s: &mut String, label: &str, text: &str| {
        if !text.is_empty() {
            s.push_str(&format!("  {label:<9} {text}\n"));
        }
    };
    let sentence = match what(g) {
        w if w.is_empty() => canonical.map(&what).unwrap_or_default(),
        w => w,
    };
    row(&mut s, "what", &sentence);
    if !g.kind.is_empty() {
        row(&mut s, "kind", &g.kind);
    }
    if let Some(c) = canonical {
        row(&mut s, "see", &format!("{} — {}", c.glyph, name(c)));
    }
    let anchor = canonical.map_or(g.anchor.as_str(), |c| c.anchor.as_str());
    if !anchor.starts_with("see:") {
        row(&mut s, "spec", anchor);
    }
    let entry = match g.entry.as_str() {
        "-" | "" => canonical.map_or("", |c| c.entry.as_str()),
        e => e,
    };
    if !ru && !matches!(entry, "" | "-" | "model") {
        row(&mut s, "reference", &reference_url(entry));
    }
    s.trim_end().to_string()
}

/// Glyphs one per line: the glyph, its kind where the index names
/// the kinds, its name (`man syntax`, `man syntax operator`).
pub fn glyph_list(rows: &[Glyph], ru: bool) -> String {
    let width = |of: &dyn Fn(&Glyph) -> usize| rows.iter().map(of).max().unwrap_or(0);
    let glyph = width(&|g| g.glyph.chars().count());
    let kind = width(&|g| g.kind.chars().count());
    rows.iter()
        .map(|g| {
            let pad = " ".repeat(glyph - g.glyph.chars().count());
            let name = if ru { &g.name_ru } else { &g.name_en };
            if kind == 0 {
                format!("{}{pad}  {name}", g.glyph)
            } else {
                let gap = " ".repeat(kind - g.kind.chars().count());
                format!("{}{pad}  {}{gap}  {name}", g.glyph, g.kind)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The rows of a diagnostic code asked for in small letters
/// (`sort_not_pushed`).
fn code_rows(name: &str) -> Vec<&'static crate::diagnostic::Row> {
    crate::diagnostic::rows_of(&name.to_ascii_uppercase())
}

/// The manual page of a diagnostic code: its severity and family,
/// when it is raised, and the remedy where there is one. A code
/// raised under two severities (`OMITTED`) has a block for each.
pub fn code_page(rows: &[&crate::diagnostic::Row], ru: bool) -> String {
    rows.iter()
        .map(|r| {
            let (raised, remedy) = if ru {
                (r.raised_ru, r.remedy_ru)
            } else {
                (r.raised_en, r.remedy_en)
            };
            let mut s = format!("{} — {}, {}\n", r.code, r.severity, r.family);
            let row = |s: &mut String, label: &str, text: &str| {
                if !text.is_empty() {
                    s.push_str(&format!("  {label:<9} {text}\n"));
                }
            };
            row(&mut s, "raised", raised);
            row(&mut s, "remedy", remedy);
            s.trim_end().to_string()
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Diagnostic codes one per line: the code, its severity, when it
/// is raised (`man diagnostics`, `man diagnostics planner`).
fn code_list<'a>(rows: impl Iterator<Item = &'a crate::diagnostic::Row>, ru: bool) -> String {
    let rows: Vec<&crate::diagnostic::Row> = rows.collect();
    let code = rows.iter().map(|r| r.code.len()).max().unwrap_or(0);
    let severity = rows
        .iter()
        .map(|r| r.severity.word().len())
        .max()
        .unwrap_or(0);
    rows.iter()
        .map(|r| {
            format!(
                "{:<code$}  {:<severity$}  {}",
                r.code,
                r.severity.word(),
                if ru { r.raised_ru } else { r.raised_en }
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The families the inventory names, in the order it first names
/// them.
fn code_families() -> Vec<&'static str> {
    let mut families: Vec<&'static str> = Vec::new();
    for r in crate::diagnostic::inventory() {
        if !families.contains(&r.family) {
            families.push(r.family);
        }
    }
    families
}

/// The kinds the index names, in the order it first names them.
pub fn kinds() -> Vec<String> {
    let mut kinds: Vec<String> = Vec::new();
    for g in glyphs() {
        if !g.kind.is_empty() && !kinds.contains(&g.kind) {
            kinds.push(g.kind);
        }
    }
    kinds
}

/// `man [--ru] [NAME | GLYPH | syntax [KIND]]`: the door's arguments
/// to its text, or the message of a word neither table has.
///
/// A command's name is its page. A glyph of the language (a pipe, a
/// sigil, an operator, a bracket) is the page of every row that
/// writes it, as the index writes it (`<=>`, `::`), by its own marks
/// (`..`, `[]`), or with its variable parts filled in (`$.total`).
/// A word that is none of these is tried as a name, in one word or
/// in several: of a page of the reference (`weighted quantifier`)
/// or of a row of the index (`star unit`), see [`glyphs_named`].
/// A pipe is both: its page, then the commands that stand after it.
/// `syntax` lists the glyphs as the bare `man` lists the commands,
/// and `syntax KIND` those of one kind (`syntax operator`, `syntax
/// sigils`). A diagnostic code is its row of the inventory: when it
/// is raised and what to do (`man SORT_NOT_PUSHED`, the door a
/// line's tail names); `diagnostics` lists the codes, and
/// `diagnostics WORD` those of one family, severity or remedy
/// (`diagnostics planner`, `diagnostics warning`, `diagnostics
/// respell`).
pub fn man(args: &[&str]) -> Result<String, String> {
    let ru = args.iter().any(|a| *a == "--ru");
    let words: Vec<&str> = args.iter().copied().filter(|a| *a != "--ru").collect();
    let pages = |rows: &[Glyph]| -> String {
        rows.iter()
            .map(|g| glyph_page(g, ru))
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    match words.as_slice() {
        [] => Ok(list(None, ru)),
        [pipe] if matches!(*pipe, "|" | "@|" | "$|") => {
            let rows = glyphs_of(pipe);
            let commands = list(Some(pipe), ru);
            Ok(if rows.is_empty() {
                commands
            } else {
                format!("{}\n\n{commands}", pages(&rows))
            })
        }
        [word] if *word == "syntax" && entry(word).is_none() => Ok(glyph_list(&glyphs(), ru)),
        [word, kind] if *word == "syntax" && entry(word).is_none() => {
            let kinds = kinds();
            // the kind as the index names it, or its plural
            let named = kinds.iter().find(|k| {
                k.as_str() == *kind
                    || format!("{k}s") == *kind
                    || k.strip_suffix('y')
                        .is_some_and(|stem| format!("{stem}ies") == *kind)
            });
            match named {
                Some(k) => {
                    let rows: Vec<Glyph> = glyphs().into_iter().filter(|g| g.kind == *k).collect();
                    Ok(glyph_list(&rows, ru))
                }
                None if kinds.is_empty() => Err("the syntax index names no kinds".into()),
                // the kind's name until 0.67 (the term was renamed,
                // ruling 2026-11-17)
                None if matches!(*kind, "hop" | "hops") && kinds.iter().any(|k| k == "step") => {
                    Err(
                        "no kind 'hop' of syntax: a hop is a step since 0.67, 'man syntax step'"
                            .into(),
                    )
                }
                None => Err(format!(
                    "no kind '{kind}' of syntax; the kinds: {}",
                    kinds.join(", ")
                )),
            }
        }
        [word] if *word == "diagnostics" && entry(word).is_none() => {
            Ok(code_list(crate::diagnostic::inventory().iter(), ru))
        }
        [word, of] if *word == "diagnostics" && entry(word).is_none() => {
            let rows: Vec<&crate::diagnostic::Row> = crate::diagnostic::inventory()
                .iter()
                .filter(|r| r.family == *of || r.severity.word() == *of || r.remedy == *of)
                .collect();
            if rows.is_empty() {
                Err(format!(
                    "no family, severity or remedy '{of}' of diagnostics; the families: {}",
                    code_families().join(", ")
                ))
            } else {
                Ok(code_list(rows.into_iter(), ru))
            }
        }
        // a diagnostic code as a line prints it
        [name] if !crate::diagnostic::rows_of(name).is_empty() => {
            Ok(code_page(&crate::diagnostic::rows_of(name), ru))
        }
        // a retired word that names its successor, before any row
        // its letters happen to fit
        [name] if entry(name).is_none() && retired_page(name, ru).is_some() => {
            Ok(retired_page(name, ru).unwrap_or_default())
        }
        [name] => {
            let rows = glyphs_of(name);
            match (entry(name), rows.is_empty()) {
                // a code in small letters, where the word is no
                // command and no glyph (`mount` is a statement of a
                // model file, `MOUNT` a code)
                (None, true) if !code_rows(name).is_empty() => Ok(code_page(&code_rows(name), ru)),
                // a reading that is a command and a glyph (`#`, `%`)
                (Some(e), false) => Ok(format!("{}\n\n{}", page(name, &e, ru), pages(&rows))),
                (Some(e), true) => Ok(page(name, &e, ru)),
                (None, false) => Ok(pages(&rows)),
                // a name of the syntax index, or of a page of the
                // reference written with spaces
                (None, true) if !glyphs_named(name).is_empty() => Ok(pages(&glyphs_named(name))),
                (None, true) => Err(unknown(name, ru)),
            }
        }
        // a name of several words needs no quotes: `man star unit`
        words if !glyphs_named(&words.join(" ")).is_empty() => {
            Ok(pages(&glyphs_named(&words.join(" "))))
        }
        _ => Err(
            "man takes one name, one glyph, a diagnostic code, or the word syntax or \
             diagnostics: man upper, man '@|', man '<=>', man star unit, man syntax, \
             man syntax operator, man SORT_NOT_PUSHED, man diagnostics, \
             man diagnostics planner, man --ru upper"
                .into(),
        ),
    }
}

/// What a build says of itself under the root word `version`: the
/// line `--version` prints, the commit of a dev build, and what is
/// compiled in, a line each. The hosts differ exactly there (the
/// command, the calculator, the session, the browser's session), and
/// a reader in the browser cannot learn it another way.
#[derive(Clone, Debug)]
pub struct Build {
    /// the program as `--version` names it: `qua`, `qc`, `quai`
    pub name: &'static str,
    pub version: &'static str,
    /// the commit a dev build was made at; a release build has none
    pub commit: Option<&'static str>,
    /// what is compiled in: `("adapters", "all")`, a line each
    pub has: Vec<(&'static str, String)>,
}

static BUILD: std::sync::RwLock<Option<Build>> = std::sync::RwLock::new(None);

/// The host names its build, once, at its start.
pub fn set_build(build: Build) {
    if let Ok(mut b) = BUILD.write() {
        *b = Some(build);
    }
}

/// The answer to the root word `version` (`qua version`, the line
/// `version` of a session). The word is the tool's and stays
/// outside the language: no query reads it, so no answer depends on
/// the build. A host that named no build answers with the engine's
/// own version.
pub fn version() -> String {
    let Some(build) = BUILD.read().ok().and_then(|b| b.clone()) else {
        return format!("quarb {}", env!("CARGO_PKG_VERSION"));
    };
    let mut out = format!("{} {}", build.name, build.version);
    if let Some(commit) = build.commit {
        out.push_str(&format!("\ncommit {commit}"));
    }
    for (what, which) in &build.has {
        out.push_str(&format!("\n{what}: {which}"));
    }
    out
}

/// A line of a session that is a root word's: the manual (`man`,
/// `man sort`, `man @|`, `man --ru sort`) or the build (`version`),
/// and the same behind the REPL's colon (`:man sort`, `:version`).
/// `None` for any other line; a query never opens with a bare word,
/// so a root word at the head of a line is free. The hosts that
/// have no shell (the browser extension, the playground) reach the
/// manual this way and no other. Quotes around a glyph, a shell's
/// habit, are taken off: `man '<=>'`. `version` takes no argument:
/// a line that goes on after it is not the word.
pub fn line(line: &str) -> Option<Result<String, String>> {
    let t = line.trim();
    if t == "version" || t == ":version" {
        return Some(Ok(version()));
    }
    let rest = t.strip_prefix(":man").or_else(|| t.strip_prefix("man"))?;
    if !(rest.is_empty() || rest.starts_with(char::is_whitespace)) {
        return None;
    }
    // quotes around all that follows hold one name or one written
    // form, as a shell's do: `man "star unit"`, `man '@| [cond]'`
    let whole = rest.trim();
    let quoted = ['\'', '"'].iter().find_map(|q| {
        whole
            .strip_prefix(*q)
            .and_then(|w| w.strip_suffix(*q))
            .filter(|w| !w.trim().is_empty() && !w.contains(*q))
    });
    if let Some(one) = quoted.filter(|w| w.contains(char::is_whitespace)) {
        return Some(man(&[one.trim()]));
    }
    let words: Vec<&str> = rest
        .split_whitespace()
        .map(|w| {
            ['\'', '"']
                .iter()
                .find_map(|q| {
                    w.strip_prefix(*q)
                        .and_then(|w| w.strip_suffix(*q))
                        .filter(|w| !w.is_empty())
                })
                .unwrap_or(w)
        })
        .collect();
    Some(man(&words))
}

/// The message of a word neither table has: the nearest command
/// names, and the glyphs that carry the word's marks.
fn unknown(name: &str, ru: bool) -> String {
    // A name the parser calls retired and the inventory has no row
    // for (`pagerank`, `types`, `project`): the pointer the parser's
    // own refusal gives. It was "no command 'pagerank'; the nearest:
    // era, graph:pagerank, rank" of a name whose refusal says where
    // it went. (The review of 2026-12-17, syntax W3; whether the
    // five such names get rows is the inventory's.)
    if let Some(pointer) = crate::syntax::registry::retired(name) {
        return pointer.to_string();
    }
    // a word in capitals is asked for as a diagnostic code: the
    // codes that share a part with it
    if name.len() > 3
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit())
    {
        let mut near: Vec<&str> = Vec::new();
        for r in crate::diagnostic::inventory() {
            // the family's suffix is shared by every code of it
            let shares = name.split('_').any(|part| {
                part.len() > 2
                    && !matches!(part, "NOT" | "PUSHED" | "TRANSLATED")
                    && r.code.split('_').any(|p| p == part)
            });
            if shares && !near.contains(&r.code) {
                near.push(r.code);
            }
        }
        near.truncate(8);
        return if near.is_empty() {
            format!("no diagnostic code '{name}' (`man diagnostics` lists the codes)")
        } else {
            format!(
                "no diagnostic code '{name}'; the nearest: {} (`man diagnostics` lists the codes)",
                near.join(", ")
            )
        };
    }
    // a command the word is part of, or one (of three letters at
    // least: `s` is in every other word) that is part of it
    let near: Vec<String> = entries()
        .iter()
        .flat_map(|e| std::iter::once(e.written()).chain(e.written_aliases()))
        .filter(|n| {
            n.to_lowercase().contains(&name.to_lowercase())
                || (n.chars().count() >= 3 && name.to_lowercase().contains(&n.to_lowercase()))
        })
        .take(5)
        .collect();
    // a word of marks: the glyphs it is part of
    let symbolic = !name.chars().any(char::is_alphanumeric);
    let part_of: Vec<Glyph> = if symbolic {
        glyphs()
            .into_iter()
            .filter(|g| g.marks().contains(name))
            .take(12)
            .collect()
    } else {
        Vec::new()
    };
    if !part_of.is_empty() {
        return format!(
            "no glyph '{name}' alone; it is part of:\n{}",
            glyph_list(&part_of, ru)
        );
    }
    // a name the word opens a word of, in the language of the word:
    // of a page of the reference (`weighted` of `weighted
    // quantifier`), then of a row of the index (`budget` of `budget
    // quantifier`). Inside a word it is no part (`end` of
    // `descendant`).
    let asked = name.to_lowercase();
    let opens_a_word = |n: &str| {
        let n = n.to_lowercase();
        n.match_indices(&asked).any(|(at, _)| {
            !n[..at]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
        })
    };
    let mut named: Vec<String> = Vec::new();
    if !symbolic && asked.chars().count() >= 3 {
        let live: Vec<Glyph> = glyphs()
            .into_iter()
            .filter(|g| g.kind != "retired")
            .collect();
        let names: Vec<String> = if name.is_ascii() {
            live.iter()
                .filter(|g| g.entry != "model")
                .map(|g| g.entry.replace('-', " "))
                .chain(live.iter().map(|g| g.name_en.clone()))
                .collect()
        } else {
            live.iter().map(|g| g.name_ru.clone()).collect()
        };
        for n in names {
            if opens_a_word(&n) && !named.contains(&n) {
                named.push(n);
            }
        }
    }
    // a name can hold a comma (`and, as a word`): each in its marks
    let more = named.len().saturating_sub(5);
    let mut named = named
        .iter()
        .take(5)
        .map(|n| format!("`{n}`"))
        .collect::<Vec<_>>()
        .join(", ");
    if more > 0 {
        named.push_str(&format!(" and {more} more"));
    }
    if !named.is_empty() {
        named = format!("; the names it is part of: {named}");
    }
    if near.is_empty() && named.is_empty() {
        format!(
            "no command '{name}', and no glyph (`man` alone lists the commands, `man syntax` \
             the glyphs)"
        )
    } else if near.is_empty() {
        format!("no command '{name}', and no glyph{named}")
    } else {
        format!(
            "no command '{name}'; the nearest: {}{named}",
            near.join(", ")
        )
    }
}

/// The most operands a built-in command takes after a pipe, read
/// from its synopsis (spec: the adjacency rule — a surplus operand
/// is refused): the longest form's operand count, `None` where a
/// form is open-ended (`…`), where the inventory has no row, or
/// where the command belongs to a library (its own gate counts).
/// Options (`--name=`) are not operands.
pub fn operand_bound(name: &str) -> Option<usize> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static BOUNDS: OnceLock<HashMap<String, Option<usize>>> = OnceLock::new();
    BOUNDS
        .get_or_init(|| {
            entries()
                .into_iter()
                .filter(|e| e.library.is_empty())
                .map(|e| {
                    // The widest form's parenthesis is the bound (the
                    // braced slot is no operand); a `…` leaves it open,
                    // and a row that is no call has none.
                    let bound = signatures(&e.name).and_then(|forms| {
                        forms
                            .iter()
                            .map(crate::syntax::signature::Signature::max_operands)
                            .try_fold(0usize, |acc, m| m.map(|m| acc.max(m)))
                    });
                    (e.name.clone(), bound)
                })
                .collect()
        })
        .get(named(name))
        .copied()
        .flatten()
}

/// The synopsis of a built-in, as the inventory writes it.
pub fn synopsis(name: &str) -> Option<String> {
    entry(name).map(|e| e.synopsis)
}

/// The registry's own listing as TSV (`qua --commands`): name,
/// aliases, kind, pipes, layer, the result on a null topic, and the
/// one line, for the documentation gate to diff against the
/// inventory. The aliases are the vendored inventory's own cell (the
/// registry holds no table of them), so that column tells whether
/// the binary was built from the inventory it is compared with.
pub fn registry_tsv() -> String {
    use crate::syntax::registry::{Layer, OnNull, SPECS};
    let mut s = String::from("name\taliases\tkind\tpipes\tlayer\tonnull\tdoc\n");
    for spec in SPECS {
        let kind = spec.kind.word();
        let mut pipes = Vec::new();
        if spec.scalar {
            pipes.push("|");
        }
        if spec.agg.is_some() {
            pipes.push("@|");
        }
        // `session` heads a query and rides no pipe, as `now()` does
        // (the inventory's `expr` rows are no pipeline command); it is
        // registered for its options' sake and, like `now`, not listed.
        if spec.name == "session" {
            continue;
        }
        let layer = match spec.layer {
            Layer::Value => "value",
            Layer::Node => "node",
        };
        // The on-null cell in the inventory's own vocabulary (`no
        // thread`, `"null"`, `v`, `0`, `1`, `""`, `unchanged`), from
        // the vendored row; the registry's word where a command has
        // no row.
        let onnull = entry(spec.name).map(|e| e.onnull).unwrap_or_else(|| {
            match spec.null {
                OnNull::Null => "null",
                OnNull::Nothing => "no thread",
                OnNull::Keep => "",
            }
            .to_string()
        });
        s.push_str(&format!(
            "{}\t{}\t{kind}\t{}\t{layer}\t{onnull}\t{}\n",
            spec.name,
            aliases_of(spec.name).join(" "),
            pipes.join(" "),
            crate::syntax::registry::doc(spec.name).unwrap_or("")
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    /// The root word `version` (ruling 2026-11-21): the one word,
    /// with the colon or without; anything after it, or a longer
    /// word, is not it. The build is the one the host named.
    #[test]
    fn version_is_a_line_of_its_own() {
        super::set_build(super::Build {
            name: "qua",
            version: "1.2.3-dev",
            commit: Some("0123abcd"),
            has: vec![
                ("adapters", "all".to_string()),
                ("Python libraries", "none".to_string()),
            ],
        });
        let want = "qua 1.2.3-dev\ncommit 0123abcd\nadapters: all\nPython libraries: none";
        assert_eq!(super::line("version"), Some(Ok(want.to_string())));
        assert_eq!(super::line("  :version "), Some(Ok(want.to_string())));
        assert_eq!(super::line("version x"), None);
        assert_eq!(super::line("versions"), None);
        assert_eq!(super::line("/version"), None);
        super::set_build(super::Build {
            name: "qc",
            version: "1.2.3",
            commit: None,
            has: Vec::new(),
        });
        assert_eq!(super::version(), "qc 1.2.3");
    }

    use super::*;

    /// A diagnostic code is a page: the door a line's tail names.
    #[test]
    fn a_diagnostic_code_has_a_page() {
        let page = man(&["SORT_NOT_PUSHED"]).unwrap();
        // the sentence is the inventory's, and moves with it: the
        // page's frame is what is held here
        assert!(
            page.starts_with("SORT_NOT_PUSHED — info, planner\n  raised    a sort"),
            "{page}"
        );
        assert!(page.contains("\n  remedy    "), "{page}");
        // small letters ask for the same page
        assert_eq!(man(&["sort_not_pushed"]).unwrap(), page);
        // a word of the language keeps its own page: `mount` is a
        // statement of a model file, `MOUNT` the debug code
        assert!(!man(&["mount"]).unwrap().starts_with("MOUNT"));
        assert!(
            man(&["MOUNT"])
                .unwrap()
                .starts_with("MOUNT — debug, engine")
        );
        // a session's line
        assert_eq!(line("man SORT_NOT_PUSHED").unwrap().unwrap(), page);
        // the Russian page keeps the code and the labels
        let ru = man(&["--ru", "SORT_NOT_PUSHED"]).unwrap();
        assert!(
            ru.starts_with("SORT_NOT_PUSHED — info, planner\n  raised    "),
            "{ru}"
        );
        assert_ne!(ru, page);
        // a code under two severities prints both rows
        let omitted = man(&["OMITTED"]).unwrap();
        assert!(
            omitted.contains("OMITTED — error, spec")
                && omitted.contains("OMITTED — warning, spec"),
            "{omitted}"
        );
        // a row with nothing to do has no remedy line
        let locale = man(&["LOCALE"]).unwrap();
        assert!(!locale.contains("remedy"), "{locale}");
    }

    #[test]
    fn the_codes_are_listed_whole_and_by_family() {
        let all = man(&["diagnostics"]).unwrap();
        assert_eq!(all.lines().count(), crate::diagnostic::inventory().len());
        let planner = man(&["diagnostics", "planner"]).unwrap();
        assert!(
            planner.lines().all(|l| l.contains("_NOT_PUSHED")) && planner.lines().count() >= 16,
            "{planner}"
        );
        // a severity and a remedy filter as a family does
        assert!(
            man(&["diagnostics", "warning"])
                .unwrap()
                .lines()
                .all(|l| l.contains("  warning  "))
        );
        assert!(
            man(&["diagnostics", "lenient"])
                .unwrap()
                .contains("SORT_NOT_TRANSLATED")
        );
        let err = man(&["diagnostics", "nonesuch"]).unwrap_err();
        assert!(
            err.contains("the families: spec, planner, bridge, engine"),
            "{err}"
        );
    }

    #[test]
    fn an_unknown_code_names_the_nearest() {
        let err = man(&["SORT_NOT_PUSHD"]).unwrap_err();
        assert!(
            err.starts_with(
                "no diagnostic code 'SORT_NOT_PUSHD'; the nearest: SORT_NOT_PUSHED, \
                 SORT_NOT_TRANSLATED ("
            ),
            "{err}"
        );
        assert!(err.contains("`man diagnostics` lists the codes"), "{err}");
        assert_eq!(
            man(&["NOPE_NOT_PUSHED"]).unwrap_err(),
            "no diagnostic code 'NOPE_NOT_PUSHED' (`man diagnostics` lists the codes)"
        );
    }

    #[test]
    fn the_inventory_and_the_registry_name_the_same_commands() {
        // every inventory row is a command the registry knows (the
        // call operand now() excepted), and every registered
        // command has its row
        let names: std::collections::BTreeSet<String> =
            entries().iter().map(Entry::written).collect();
        for e in entries() {
            // a library's row names the library's command (the
            // engine's own `graph:`; a linked library's rows are
            // the host's to check)
            if !e.library.is_empty() {
                if e.library == "graph" {
                    use crate::pipeline::library::CommandLibrary as _;
                    assert!(
                        crate::graph::library::GRAPH.synopsis(&e.name).is_some(),
                        "inventory row without a library command: {}",
                        e.written()
                    );
                }
                if e.library == "syntax" {
                    use crate::pipeline::library::CommandLibrary as _;
                    assert!(
                        crate::syntax::construct::SYNTAX.synopsis(&e.name).is_some(),
                        "inventory row without a library command: {}",
                        e.written()
                    );
                }
                if e.library == "text" {
                    use crate::pipeline::library::CommandLibrary as _;
                    assert!(
                        crate::pipeline::textlib::TEXT.synopsis(&e.name).is_some(),
                        "inventory row without a library command: {}",
                        e.written()
                    );
                }
                continue;
            }
            assert!(
                e.written() == "now" || crate::syntax::registry::spec(&e.written()).is_some(),
                "inventory row without a command: {}",
                e.written()
            );
        }
        use crate::pipeline::library::CommandLibrary as _;
        for syn in crate::graph::library::GRAPH.commands() {
            assert!(
                names.contains(&format!("graph:{}", syn.name)),
                "library command without an inventory row: graph:{}",
                syn.name
            );
        }
        for syn in crate::syntax::construct::SYNTAX.commands() {
            assert!(
                names.contains(&format!("syntax:{}", syn.name)),
                "library command without an inventory row: syntax:{}",
                syn.name
            );
        }
        for spec in crate::syntax::registry::SPECS {
            assert!(
                spec.name == "#" || names.contains(spec.name),
                "command without an inventory row: {}",
                spec.name
            );
        }
        // an alias is declared once, on its command's row, and names
        // no command: no row and no registry entry carries its name
        let mut declared = std::collections::BTreeSet::new();
        for e in entries() {
            for alias in e.written_aliases() {
                assert!(!names.contains(&alias), "an alias and a command: {alias}");
                assert!(
                    declared.insert(alias.clone()),
                    "an alias declared twice: {alias}"
                );
                assert_eq!(alias_of(&alias), Some(e.written().as_str()));
                assert!(
                    !crate::syntax::registry::SPECS
                        .iter()
                        .any(|s| s.name == alias),
                    "an alias with a registry entry of its own: {alias}"
                );
            }
        }
        assert!(declared.contains("avg") && declared.contains("wordcount"));
    }

    #[test]
    fn an_alias_is_read_from_its_commands_row() {
        // the command's page names its aliases
        let prod = man(&["prod"]).unwrap();
        assert!(prod.starts_with("prod — "), "{prod}");
        assert!(prod.contains("\n  aliases   product\n"), "{prod}");
        // the alias says what it is and prints that page
        let product = man(&["product"]).unwrap();
        assert_eq!(product, format!("product — alias of prod\n\n{prod}"));
        let ru = man(&["--ru", "product"]).unwrap();
        assert!(ru.starts_with("product — псевдоним prod\n\n"), "{ru}");
        // a command without one has no such row
        assert!(!man(&["upper"]).unwrap().contains("aliases"));
        // the list has a line for the alias under its command
        let all = man(&[]).unwrap();
        let lines: Vec<&str> = all.lines().collect();
        let at = lines.iter().position(|l| l.starts_with("mean ")).unwrap();
        assert!(lines[at + 1].starts_with("avg "), "{}", lines[at + 1]);
        assert!(
            lines[at + 1].ends_with("  alias of mean"),
            "{}",
            lines[at + 1]
        );
        // and on its command's pipe alone
        let aggs = man(&["@|"]).unwrap();
        assert!(aggs.lines().any(|l| l.starts_with("avg ")), "{aggs}");
        assert!(!aggs.lines().any(|l| l.starts_with("wordcount ")), "{aggs}");
        // the alias has its command's signature, bound and kind
        assert_eq!(synopsis("tfmt"), synopsis("strftime"));
        assert_eq!(operand_bound("tfmt"), operand_bound("strftime"));
        assert_eq!(operand_bound("tfmt"), Some(3));
        assert!(is_scalar_kind("wordcount") && !is_scalar_kind("avg"));
        assert_eq!(takes_of_by_signature("avg"), Some(true));
        // a name with an underscore is no quantity literal
        assert_eq!(man(&["tscore"]).unwrap().lines().count(), 10);
        assert!(!man(&["sort_by"]).unwrap().contains("quantity literal"));
        assert!(man(&["5_km"]).unwrap().contains("quantity literal"));
        assert!(man(&["1.5_km"]).unwrap().contains("quantity literal"));
        assert!(man(&["1_000"]).unwrap().contains("digit grouping"));
        // a near miss is told the alias too
        let e = man(&["stdde"]).unwrap_err();
        assert!(e.contains("stddev"), "{e}");
        // the registry's listing carries the cell
        let tsv = registry_tsv();
        assert!(tsv.starts_with("name\taliases\tkind\t"), "{tsv}");
        assert!(tsv.lines().any(|l| l.starts_with("mean\tavg\treducing\t")));
        assert!(!tsv.lines().any(|l| l.starts_with("avg\t")));
    }

    #[test]
    fn a_row_is_looked_up_as_the_inventory_lists_it() {
        // The lookup by name answers what a walk of the rows answers:
        // the first row of a name, an alias by its command's row, a
        // library's command by its written name, and no row for a
        // word the inventory lacks. (The rows are parsed once: a
        // command that runs for every thread asks about its row.)
        let all = entries();
        for e in &all {
            let first = all.iter().find(|x| x.written() == e.written()).unwrap();
            let found = row(&e.written()).unwrap_or_else(|| panic!("{}", e.written()));
            assert_eq!(found.synopsis, first.synopsis, "{}", e.written());
            assert_eq!(found.typed, first.typed, "{}", e.written());
            for alias in e.written_aliases() {
                let by_alias = row(&alias).unwrap_or_else(|| panic!("{alias}"));
                assert_eq!(by_alias.written(), e.written(), "{alias}");
            }
        }
        assert_eq!(row("avg").map(|e| e.name.as_str()), Some("mean"));
        assert_eq!(
            entry("count").map(|e| e.typed),
            row("count").map(|e| e.typed.clone())
        );
        assert!(row("nosuchcommand").is_none() && entry("nosuchcommand").is_none());
        // the two questions asked on the path of a thread
        assert!(always_spreads("words") && !always_spreads("count"));
    }

    /// A null topic is no lone value (the user's ruling AS233 of
    /// 2026-12-10, (c)): every command whose input is a list answers
    /// null to it after the plain pipe, and the inventory's on-null
    /// cell says so for each of them. (The column was written by
    /// hand and never held to the build: it said `1` for `count`,
    /// `false` for `any` and `all`, and no thread for twenty-two
    /// commands that answered a list or null. lang rewrote it from a
    /// run of every command on 2026-12-10.) The answers themselves
    /// are held by qua/tests/review_1209.rs.
    #[test]
    fn every_list_command_says_null_for_a_null_topic() {
        let mut held = 0;
        for spec in crate::syntax::registry::SPECS {
            if !crate::pipeline::takes_a_list(spec.name) {
                continue;
            }
            let Some(e) = entry(spec.name) else { continue };
            assert_eq!(e.onnull, "null", "the on-null cell of '{}'", spec.name);
            held += 1;
        }
        assert!(held >= 50, "{held} list commands have a row");
    }

    /// The same for a table or a record (the user's ruling AS244 of
    /// 2026-12-10): each command the dispatcher lets a null topic
    /// pass has a cell of null in the inventory, and the list is in
    /// the order its search wants. (That every cell of null is held
    /// by the build is qua/tests/rulings_1210.rs.)
    #[test]
    fn every_table_or_record_command_of_the_rule_says_null() {
        let names = crate::pipeline::NULL_FOR_NULL;
        assert!(names.windows(2).all(|w| w[0] < w[1]), "{names:?}");
        for name in names.iter().chain(&["%"]) {
            let e = entry(name).unwrap_or_else(|| panic!("'{name}' has no row"));
            assert_eq!(e.onnull, "null", "the on-null cell of '{name}'");
        }
    }

    #[test]
    fn every_built_in_row_writes_the_notation() {
        // Under the notation every built-in cell parses (the syntax
        // rows that are no call excepted), and a row that declares
        // a short letter or a long name twice is refused here, at
        // build, not at the first call.
        let mut bad = Vec::new();
        for e in entries().into_iter().filter(|e| e.library.is_empty()) {
            let opens_as_call = e.synopsis.starts_with(&format!("{}(", e.name))
                || e.synopsis.starts_with(&format!("{}{{", e.name));
            if !e.name.chars().all(|c| c.is_alphanumeric() || c == '_') || !opens_as_call {
                continue;
            }
            if let Err(why) = crate::syntax::signature::parse_cell(&e.synopsis) {
                bad.push(format!("{}: {why}", e.name));
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    #[test]
    fn the_row_gives_the_operand_bound() {
        assert_eq!(operand_bound("round"), Some(1));
        assert_eq!(operand_bound("sum"), Some(0));
        assert_eq!(operand_bound("csv"), None);
        assert_eq!(operand_bound("morph:pos"), None);
        // a row that is no call has no bound
        assert_eq!(operand_bound("#"), None);
    }

    /// A retired word that names its successor answers with both:
    /// `$ORD` (0.73) and `$ordinal` (before it) point to `$THREAD`.
    #[test]
    fn a_retired_word_names_its_successor() {
        for old in ["$ORD", "$ordinal"] {
            let p = man(&[old]).unwrap();
            let mut lines = p.lines();
            assert_eq!(
                lines.next(),
                Some(format!("{old} — thread ordinal").as_str()),
                "{p}"
            );
            assert_eq!(lines.next(), Some("  kind      retired"), "{p}");
            assert_eq!(
                lines.next(),
                Some("  see       $THREAD — thread ordinal"),
                "{p}"
            );
            assert_eq!(lines.next(), Some(""), "{p}");
            // then the successor's own page, whole
            let rest: Vec<&str> = lines.collect();
            assert_eq!(rest.join("\n"), man(&["$THREAD"]).unwrap(), "{p}");
            assert!(!p.contains("fragment parameter"), "{p}");
        }
        let ru = man(&["--ru", "$ORD"]).unwrap();
        assert!(ru.starts_with("$ORD — ординал нити\n"), "{ru}");
        // the live words are their own pages
        assert!(
            man(&["$THREAD"])
                .unwrap()
                .starts_with("$THREAD — thread ordinal\n")
        );
        assert!(man(&["$ord"]).unwrap().starts_with("$ord — ordinal\n"));
        // any other word after `$` is still a fragment's parameter
        assert!(man(&["$limit"]).unwrap().contains("fragment parameter"));
        // the leaf anchor, retired in 0.74, names the test that
        // says the same
        assert!(
            man(&["$"]).unwrap().starts_with(
                "$ — leaf anchor\n  kind      retired\n  see       : — core field projection\n"
            ),
            "{}",
            man(&["$"]).unwrap()
        );
        // a retired row that names no successor stays out of the door
        assert!(!man(&["$$"]).unwrap().contains("retired"));
        // and the list of the glyphs shows live rows alone
        let listed = man(&["syntax"]).unwrap();
        assert!(!listed.lines().any(|l| l.starts_with("$ORD ")), "{listed}");
        assert!(!kinds().iter().any(|k| k == "retired"));
    }

    #[test]
    /// A term is found by its words (the user's words of 2026-12-04:
    /// "we need to make sure official terms provide searchability").
    /// The name of a page of the reference written with spaces
    /// answers as the page's address does, a row's own name answers
    /// its row in either language, and several words need no quotes.
    /// It is the last door: it is tried where the word was refused.
    fn a_name_is_found_by_its_words() {
        let page = man(&["weighted-quantifier"]).unwrap();
        assert_eq!(
            page.matches("reference https://quarb.org/reference/weighted-quantifier.html")
                .count(),
            4,
            "{page}"
        );
        for words in [
            &["weighted quantifier"][..],
            &["weighted", "quantifier"],
            &["Weighted  Quantifier"],
        ] {
            assert_eq!(man(words).unwrap(), page, "{words:?}");
        }
        let row = man(&["qunit"]).unwrap();
        assert!(row.starts_with("{*_⟨km⟩} — star unit\n"), "{row}");
        assert_eq!(man(&["star unit"]).unwrap(), row);
        assert_eq!(man(&["star", "unit"]).unwrap(), row);
        let ru = man(&["--ru", "звёздочная", "единица"]).unwrap();
        assert_eq!(ru, man(&["--ru", "qunit"]).unwrap());
        assert!(ru.starts_with("{*_⟨km⟩} — звёздочная единица\n"), "{ru}");
        // a line of a session, with quotes around the name or without
        for l in [
            "man star unit",
            ":man star unit",
            "man \"star unit\"",
            "man 'star unit'",
        ] {
            assert_eq!(line(l).unwrap().unwrap(), row, "{l}");
        }
        // quotes around all that follows hold one written form too,
        // as a shell's do
        assert_eq!(
            line("man '@| [cond]'").unwrap().unwrap(),
            man(&["@| [cond]"]).unwrap()
        );
        // one quoted glyph is still itself
        assert_eq!(line("man '<=>'").unwrap(), man(&["<=>"]));
        // a word that is part of a name is told the names
        assert_eq!(
            man(&["budget"]).unwrap_err(),
            "no command 'budget', and no glyph; the names it is part of: `budget quantifier`"
        );
        assert_eq!(
            man(&["weighted"]).unwrap_err(),
            "no command 'weighted', and no glyph; the names it is part of: `weighted quantifier`"
        );
        // two commands are no name
        assert!(
            man(&["sort", "top"])
                .unwrap_err()
                .starts_with("man takes one name")
        );
    }

    #[test]
    /// A typed form is answered by the row of the parser's reading,
    /// or by none (the review of 2026-11-23). A glyph's first or
    /// last variable part is one word, so an expression is not the
    /// fragment parameter's page (`$⟨p⟩`) and a piped bracket not a
    /// command's brackets (`⟨cmd⟩[⟨i⟩]`). The rows the index gained
    /// with it answer the rest: the two filters after their pipes,
    /// a walk fact at a level, the walk total in a unit, and the
    /// edge facts retired for the walk's own words.
    fn a_typed_form_is_the_row_of_the_parsers_reading() {
        let first = |w: &str| man(&[w]).map(|p| p.lines().next().unwrap_or("").to_string());
        // a step with its brackets is no command's and no value's
        // brackets (found 2026-12-04: `man '/*[::id = 1]'` printed
        // "command indexing" and "value indexing")
        let rows = |w: &str| -> Vec<String> {
            man(&[w])
                .unwrap_or_default()
                .lines()
                .filter(|l| l.contains(" — "))
                .map(str::to_string)
                .collect()
        };
        for step in [
            "/*[::id = 1]",
            "/a[1]",
            "->stage[::km > 3]",
            "\\\\section[2]",
        ] {
            let e = first(step).unwrap_err();
            assert!(e.contains("and no glyph"), "{step}: {e}");
        }
        // a word may be a command or a value held under the word
        assert_eq!(
            rows("sort[1]"),
            ["⟨cmd⟩[⟨i⟩] — command indexing", "⟨v⟩[⟨i⟩] — value indexing"]
        );
        assert_eq!(
            rows("graph:kcore[1]"),
            ["⟨cmd⟩[⟨i⟩] — command indexing", "⟨v⟩[⟨i⟩] — value indexing"]
        );
        // a read is a value and no command, with a path before it or not
        assert_eq!(rows("//a::tags[1]"), ["⟨v⟩[⟨i⟩] — value indexing"]);
        assert_eq!(
            rows("$.xs[2]"),
            ["$.⟨name⟩ — named reg", "⟨v⟩[⟨i⟩] — value indexing"]
        );
        assert_eq!(rows("::tags[1]"), ["::⟨name⟩[⟨i⟩] — projection indexing"]);
        let e = first("$THREAD + 1").unwrap_err();
        assert!(e.contains("and no glyph"), "{e}");
        for (w, row) in [
            ("@| [cond]", "@| [⟨cond⟩] — thread filter"),
            ("| [cond]", "| [⟨cond⟩] — thread filter"),
            ("$| [cond]", "$| [⟨cond⟩] — element filter"),
            ("$total2", "$total⟨N⟩ — outer walk total"),
            ("$steps3", "$steps⟨N⟩ — outer walk steps"),
            ("@total2", "@total⟨N⟩ — outer walk totals"),
            ("$iter2", "$iter⟨N⟩ — outer iteration counter"),
            ("$total<_h>", "$total<_⟨unit⟩> — walk total in a unit"),
            ("$-:steps", "$-:steps — walk steps"),
            ("$-:hops", "$-:hops — walk steps"),
            // the forms that were right stay
            ("$-:label", "$-:⟨fact⟩ — edge fact"),
            // (a unit glued to a projection is first the unit on a
            // read, the index's row since 2026-11-29; the weights
            // clause's typed weight is the same spelling in a model)
            ("::p<_km>", "::⟨name⟩<_⟨unit⟩> — unit on a read"),
            ("$THREAD", "$THREAD — thread ordinal"),
            ("$.total", "$.⟨name⟩ — named reg"),
            ("1..5", "⟨a⟩..⟨b⟩ — range"),
            ("5_km", "⟨5⟩_⟨km⟩ — quantity literal"),
            ("a ?? b", "⟨a⟩ ?? ⟨b⟩ — null default"),
            ("v[$.k + 1]", "⟨cmd⟩[⟨i⟩] — command indexing"),
            ("upper[1]", "⟨cmd⟩[⟨i⟩] — command indexing"),
            ("$p", "$⟨p⟩ — fragment parameter"),
        ] {
            assert_eq!(first(w).as_deref(), Ok(row), "{w}");
        }
        // a retired edge fact names the walk's word for it
        let page = man(&["$-:round"]).unwrap();
        assert!(
            page.contains("retired") && page.contains("$iter — iteration counter"),
            "{page}"
        );
    }

    #[test]
    fn the_door_answers() {
        let p = man(&["upper"]).unwrap();
        assert!(p.starts_with("upper — the text in upper case\n"), "{p}");
        assert!(p.contains("  on null   null"), "{p}");
        assert!(p.contains("  spec      sec:value-commands"), "{p}");
        let ru = man(&["--ru", "upper"]).unwrap();
        assert!(ru.contains("верхнем"), "{ru}");
        let all = man(&[]).unwrap();
        assert!(all.lines().count() > 150, "{}", all.lines().count());
        let aggs = man(&["@|"]).unwrap();
        assert!(aggs.lines().any(|l| l.starts_with("tree ")), "{aggs}");
        assert!(!aggs.lines().any(|l| l.starts_with("upper ")), "{aggs}");
        let e = man(&["uper"]).unwrap_err();
        assert!(e.contains("no command 'uper'"), "{e}");
        // a written form answers the page of its own construct (the
        // language side's rows of 2026-12-18: two `see:` rows, and
        // four glyphs whose variable parts were read as counts)
        for (written, name) in [
            (r"^\footnote", "metadata step"),
            ("&::n", "dereferenced projection"),
            (":price@{:ticker}", "windowed read over a partition"),
            (r#"(x ?= "k" ? "a" : "b")"#, "switch"),
            ("s/a/b/", "substitution"),
            ("s/a/b/g", "substitution"),
            ("(a ?? b)", "null default"),
        ] {
            let page = man(&[written]).unwrap_or_else(|e| panic!("{written}: {e}"));
            let first = page.lines().next().unwrap_or_default();
            assert!(first.ends_with(&format!("— {name}")), "{written}: {first}");
        }
        // a retired name with no row of its own: the parser's pointer
        for name in ["pagerank", "types", "project"] {
            let e = man(&[name]).unwrap_err();
            assert!(e.contains("is retired"), "{name}: {e}");
            assert!(!e.contains("no command"), "{name}: {e}");
            assert_eq!(Some(e.as_str()), crate::syntax::registry::retired(name));
        }
        assert!(
            registry_tsv()
                .lines()
                .any(|l| l.starts_with("tree\t\tcontext\t| @|\tnode\t"))
        );
    }
}
