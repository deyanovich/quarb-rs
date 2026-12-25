//! The HTML table: the grid a result closing in `@| pretty` renders as
//! in every browser host — the notebook's output cell, the
//! playground's result pane, the extension's side panel,
//! quarb.org/search — one renderer beside the text form
//! ([`tabulate`](crate::tabulate)) and one stylesheet ([`TABLE_CSS`])
//! shipped with the engine, so every host draws the same grid. The
//! rule: a result whose closing command is `@| pretty` renders as the
//! grid, everything else stays text; no toggle.
//!
//! Both forms read the same record stream: the header from the
//! record keys (or the named columns, in their order), one row per
//! record, a scalar in a `value` column, a field a record lacks an
//! empty cell. The HTML form adds what text cannot: numbers
//! right-aligned (`class="num"`, the header too when every cell of
//! the column is one), nulls marked (`class="null"`), lists and
//! records set in a monospace face (`class="nested"`). A koine
//! `table` node — the text-level lowering of a document's table,
//! rows as items, each cell carrying its column's `::lemma` and its
//! `::body` — renders through the same path once
//! [`table_node_records`] has read it into records.
use crate::value::Value;
use unicode_segmentation::UnicodeSegmentation;

/// The one stylesheet, scoped under `.quarb-table`: a host includes
/// it once (a `<style>` element, a notebook's output cell) and
/// every table it renders is dressed; the host's `--quarb-*`
/// variables set the colours where it has a theme.
pub const TABLE_CSS: &str = include_str!("table.css");

/// The columns a record stream tabulates under: the named columns in
/// their order, else the union of the records' fields in first-seen
/// order; a scalar rides a `value` column (so does an empty stream).
pub fn table_columns(values: &[Value], named: Option<&[String]>) -> Vec<String> {
    match named {
        Some(names) => names.to_vec(),
        None => {
            let mut columns: Vec<String> = Vec::new();
            let mut has_scalar = false;
            for v in values {
                match v {
                    Value::Record(fields) => {
                        for (k, _) in fields {
                            if !columns.contains(k) {
                                columns.push(k.clone());
                            }
                        }
                    }
                    _ => has_scalar = true,
                }
            }
            if has_scalar || columns.is_empty() {
                columns.push("value".to_string());
            }
            columns
        }
    }
}

/// The grid's cells, one row per value, one cell per column: a
/// record's field under its column (null where the record lacks
/// it), a scalar under `value`.
pub fn table_cells(values: &[Value], columns: &[String]) -> Vec<Vec<Value>> {
    values
        .iter()
        .map(|v| match v {
            Value::Record(fields) => columns
                .iter()
                .map(|c| {
                    fields
                        .iter()
                        .find(|(k, _)| k == c)
                        .map(|(_, v)| v.clone())
                        .unwrap_or(Value::Null)
                })
                .collect(),
            other => columns
                .iter()
                .map(|c| {
                    if c == "value" {
                        other.clone()
                    } else {
                        Value::Null
                    }
                })
                .collect(),
        })
        .collect()
}

/// The grid as HTML: `<table class="quarb-table">` with a header
/// row and one body row per value, every text escaped, the cell's
/// text from `cell` (the host's rendering: the output locale's, or
/// [`Value::display_form`] with a bare string as itself). The
/// element alone, no stylesheet — the host includes [`TABLE_CSS`]
/// once.
pub fn table_html(
    values: &[Value],
    named: Option<&[String]>,
    cell: &dyn Fn(&Value) -> String,
) -> String {
    html(values, named, cell, None, None)
}

/// [`table_html`] under the grid's own locale, the one
/// `pretty(--locale=tag)` names, as the text grid is drawn under it
/// ([`tabulate_pretty_under`](crate::tabulate_pretty_under); the
/// user's ruling of 2026-12-23, L117): a number is written in the
/// locale's form, a float with at most six digits after the mark,
/// and a text that writes a number in that form stands as a number
/// does. A column whose present cells are all numbers or such texts
/// is a column of numbers, its header and those texts marked
/// `class="num"`; the texts print as written. Under the host's
/// locale with no option of the grid's ([`table_html`], the
/// locale's in its cell renderer) and with no locale
/// ([`table_html_plain`]) no text is taken for a number.
pub fn table_html_under(
    values: &[Value],
    named: Option<&[String]>,
    locale: &crate::value::locale::OutputLocale,
) -> String {
    table_html_drawn(values, named, 6, Some(locale), true)
}

/// The HTML grid as a closing `@| pretty` draws it, beside the text
/// grid of the same options ([`ClosingTable::drawn`]): a float with
/// at most `precision` digits after the mark; under `locale` a
/// number in the locale's form; and where the locale is the grid's
/// own (`own`, the one `pretty(--locale=tag)` names), a text that
/// writes a number in its form standing as a number does. With no
/// locale and six digits it is [`table_html_plain`].
///
/// [`ClosingTable::drawn`]: crate::ClosingTable::drawn
pub(crate) fn table_html_drawn(
    values: &[Value],
    named: Option<&[String]>,
    precision: usize,
    locale: Option<&crate::value::locale::OutputLocale>,
    own: bool,
) -> String {
    html(
        values,
        named,
        &|v| match (v, locale) {
            (Value::Str(s), _) => s.clone(),
            (Value::Float(f), Some(l)) => l.number(&crate::value::pretty_float(*f, precision)),
            (Value::Float(f), None) => crate::value::pretty_float(*f, precision),
            // (a built-in currency with the decimals of its minor
            // unit, as the text grid draws it)
            (Value::Quantity { .. }, Some(l)) => {
                crate::value::quantity::currency_filled(v, l.display(v), l.decimal)
            }
            (Value::Quantity { .. }, None) => {
                crate::value::quantity::currency_filled(v, v.display_form(), '.')
            }
            (other, Some(l)) => l.display(other),
            (other, None) => other.display_form(),
        },
        locale.filter(|_| own),
        Some(locale),
    )
}

/// The cells of a column of instants set field under field under
/// `locale`, `None` for a missing or a null cell: each field of the
/// locale's pattern padded to the widest of the column, a number on
/// its left and a name on its right, as a numeric column stands to
/// the right and a text to the left. `None` where the column is not
/// one of instants of one grain in one calendar (a day beside an
/// hour is two patterns, and stays as it is), and where the pieces
/// of two cells do not answer one another.
pub(crate) fn instants_field_under_field(
    cells: &[Option<Value>],
    locale: &crate::value::locale::OutputLocale,
) -> Option<Vec<Option<String>>> {
    instants_set(cells, locale).map(|(set, _)| set)
}

/// [`instants_field_under_field`], with whether a field of a cell was
/// filled: a pattern of one width, `21.07.2026`, fills nothing.
fn instants_set(
    cells: &[Option<Value>],
    locale: &crate::value::locale::OutputLocale,
) -> Option<(Vec<Option<String>>, bool)> {
    use crate::temporal::FieldKind;
    let width = |s: &str| s.graphemes(true).count();
    let mut shape: Option<(bool, crate::calendar::Calendar)> = None;
    let mut pieces: Vec<Option<Vec<(FieldKind, String)>>> = Vec::with_capacity(cells.len());
    for cell in cells {
        match cell {
            None | Some(Value::Null) => pieces.push(None),
            Some(Value::Instant {
                secs,
                nanos,
                offset_min,
                calendar,
            }) => {
                let grain = (
                    crate::temporal::prints_at_day(*secs, *nanos, *offset_min),
                    *calendar,
                );
                if *shape.get_or_insert(grain) != grain {
                    return None;
                }
                pieces.push(Some(locale.instant_fields(
                    *secs,
                    *nanos,
                    *offset_min,
                    *calendar,
                )));
            }
            Some(_) => return None,
        }
    }
    let first = pieces.iter().flatten().next()?;
    // one pattern: the same kinds in the same order, and the same
    // characters between the fields
    let alike = pieces.iter().flatten().all(|row| {
        row.len() == first.len()
            && row.iter().zip(first).all(|((kind, text), (k, t))| {
                kind == k && (*kind != FieldKind::Literal || text == t)
            })
    });
    if !alike {
        return None;
    }
    let widest: Vec<usize> = (0..first.len())
        .map(|at| {
            pieces
                .iter()
                .flatten()
                .map(|row| width(&row[at].1))
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut filled = false;
    let mut set = Vec::with_capacity(pieces.len());
    for row in &pieces {
        let Some(row) = row else {
            set.push(None);
            continue;
        };
        let mut out = String::new();
        for ((kind, text), wide) in row.iter().zip(&widest) {
            let pad = " ".repeat(wide.saturating_sub(width(text)));
            match kind {
                FieldKind::Number => {
                    out.push_str(&pad);
                    out.push_str(text);
                }
                FieldKind::Name => {
                    out.push_str(text);
                    out.push_str(&pad);
                }
                FieldKind::Literal => out.push_str(text),
            }
        }
        // (a name that ends the pattern is padded for the fields
        // after it, and there are none)
        let out = out.trim_end().to_string();
        filled |= out.len() != row.iter().map(|(_, text)| text.len()).sum::<usize>();
        set.push(Some(out));
    }
    Some((set, filled))
}

/// The class of a cell that the grid of `pretty` filled: its text is
/// filled as the text grid fills it, and the stylesheet sets such a
/// cell in a face of one width ([`TABLE_CSS`], `td.aligned`), so that
/// mark stands under mark and day under day whatever font the page
/// has (the user's word of 2026-12-24: "in the browser (demo, Chrome
/// extension, Jupyter notebook), pretty should display nice HTML
/// tables. We need to make sure this alignment works there as well").
/// A column that needs no filling, whole numbers, amounts of one
/// count of decimals, a pattern of one width, is marked as it was:
/// its cells stand right or left by their class alone.
const ALIGNED: &str = "aligned";

/// What the grid of `pretty` does with one column on a page.
#[derive(Clone, Default)]
pub(crate) struct Aligned {
    /// The column stands to the right, its header with it: quantities
    /// of one unit, and under the command's own locale the texts that
    /// write one.
    pub(crate) right: bool,
    /// A cell of the column was filled: its cells are marked.
    filled: bool,
    /// The cells' texts, `None` for a missing cell and for a column
    /// the grid does not align (its cells are drawn one by one).
    texts: Option<Vec<Option<String>>>,
}

impl Aligned {
    /// The text of the cell at a row, where the column was drawn
    /// whole, and whether it is marked as filled.
    pub(crate) fn text(&self, at: usize) -> Option<(&str, bool)> {
        let text = self.texts.as_ref()?.get(at)?.as_deref()?;
        Some((text, self.filled))
    }
}

/// The columns that the grid of `pretty` aligns: a column of instants
/// of one grain under a locale, field under field; a column of
/// numbers, and under the command's own locale of texts that write
/// one, mark under mark; and a column of quantities of one unit, and
/// of such texts, mark under mark with the unit after the magnitude.
/// The text grid's rules
/// ([`tabulate_pretty_under`](crate::tabulate_pretty_under)), for a
/// page. `own` is the command's own locale, `under` the one the
/// values are written under.
pub(crate) fn aligned_columns(
    rows: &[Vec<Value>],
    width: usize,
    cell: &dyn Fn(&Value) -> String,
    own: Option<&crate::value::locale::OutputLocale>,
    under: Option<&crate::value::locale::OutputLocale>,
) -> Vec<Aligned> {
    let point = under.map_or('.', |l| l.decimal);
    let writes_quantity = |s: &str| {
        own.is_some_and(|l| {
            s.split_once('_')
                .is_some_and(|(magnitude, unit)| !unit.is_empty() && l.writes_number(magnitude))
        })
    };
    (0..width)
        .map(|i| {
            let present = || {
                rows.iter()
                    .filter_map(|r| r.get(i))
                    .filter(|v| !matches!(v, Value::Null))
            };
            let Some(first) = present().next() else {
                return Aligned::default();
            };
            let texts = || -> Vec<Option<String>> {
                rows.iter()
                    .map(|r| match r.get(i) {
                        None | Some(Value::Null) => None,
                        Some(v) => Some(cell(v)),
                    })
                    .collect()
            };
            if let (Value::Instant { .. }, Some(l)) = (first, under) {
                let cells: Vec<Option<Value>> = rows.iter().map(|r| r.get(i).cloned()).collect();
                return match instants_set(&cells, l) {
                    Some((set, filled)) => Aligned {
                        right: false,
                        filled,
                        texts: Some(set),
                    },
                    None => Aligned::default(),
                };
            }
            // numbers, and under the command's own locale the texts
            // that write one
            let numbers = present().all(|v| match v {
                Value::Int(_) | Value::Float(_) => true,
                Value::Str(s) => own.is_some_and(|l| l.writes_number(s)),
                _ => false,
            });
            if numbers {
                let texts = texts();
                let filled = mark_under_mark(&texts, point, false);
                return Aligned {
                    right: false,
                    filled: filled.is_some(),
                    texts: Some(filled.unwrap_or(texts)),
                };
            }
            // quantities of one unit, and such texts
            let quantities = present().all(|v| match v {
                Value::Quantity { .. } => true,
                Value::Str(s) => writes_quantity(s),
                _ => false,
            });
            if !quantities {
                return Aligned::default();
            }
            let texts = texts();
            let mut units = texts
                .iter()
                .flatten()
                .map(|text| text.split_once('_').map(|(_, unit)| unit));
            let one = match units.next() {
                Some(Some(unit)) => units.all(|u| u == Some(unit)),
                _ => false,
            };
            if !one {
                return Aligned::default();
            }
            let filled = mark_under_mark(&texts, point, true);
            Aligned {
                right: true,
                filled: filled.is_some(),
                texts: Some(filled.unwrap_or(texts)),
            }
        })
        .collect()
}

/// Texts of a column filled so that mark stands under mark: each
/// part before the decimal mark filled on its left to the widest,
/// each part from the mark on (a quantity's with its unit) on its
/// right, so every text of the column is one width. `None` where
/// the parts from the mark on are of one width already: such a
/// column stands mark under mark by standing to the right.
fn mark_under_mark(
    texts: &[Option<String>],
    point: char,
    quantity: bool,
) -> Option<Vec<Option<String>>> {
    let width = |s: &str| s.graphemes(true).count();
    let cut = |s: &str| -> usize {
        let magnitude = match quantity {
            true => s.find('_').unwrap_or(s.len()),
            false => s.len(),
        };
        s[..magnitude].rfind(point).unwrap_or(magnitude)
    };
    let widest = |part: &dyn Fn(&str) -> usize| texts.iter().flatten().map(|s| part(s)).max();
    let whole = widest(&|s| width(&s[..cut(s)])).unwrap_or(0);
    let rest = widest(&|s| width(&s[cut(s)..])).unwrap_or(0);
    if texts.iter().flatten().all(|s| width(&s[cut(s)..]) == rest) {
        return None;
    }
    Some(
        texts
            .iter()
            .map(|text| {
                text.as_ref().map(|s| {
                    let at = cut(s);
                    format!(
                        "{}{s}{}",
                        " ".repeat(whole - width(&s[..at])),
                        " ".repeat(rest - width(&s[at..]))
                    )
                })
            })
            .collect(),
    )
}

fn html(
    values: &[Value],
    named: Option<&[String]>,
    cell: &dyn Fn(&Value) -> String,
    locale: Option<&crate::value::locale::OutputLocale>,
    // `Some` for the grid of `pretty`, with the locale its values
    // are written under, if any: the columns that it aligns
    drawn: Option<Option<&crate::value::locale::OutputLocale>>,
) -> String {
    let columns = table_columns(values, named);
    let rows = table_cells(values, &columns);
    let aligned = match drawn {
        Some(under) => aligned_columns(&rows, columns.len(), cell, locale, under),
        None => vec![Aligned::default(); columns.len()],
    };
    // A number, or under the grid's own locale a text that writes
    // one in the locale's form.
    let number = |v: &Value| {
        is_number(v) || matches!((v, locale), (Value::Str(s), Some(l)) if l.writes_number(s))
    };
    // A column of numbers: every present cell one, and one at least.
    let numeric: Vec<bool> = (0..columns.len())
        .map(|i| {
            aligned[i].right
                || rows.iter().filter_map(|r| r.get(i)).any(&number)
                    && rows
                        .iter()
                        .filter_map(|r| r.get(i))
                        .all(|v| number(v) || matches!(v, Value::Null))
        })
        .collect();
    let mut out = String::with_capacity(64 + rows.len() * columns.len() * 24);
    out.push_str("<table class=\"quarb-table\">\n<thead>\n<tr>");
    for (i, c) in columns.iter().enumerate() {
        // A header is right-aligned over a column of numbers.
        if numeric[i] {
            out.push_str("<th class=\"num\">");
        } else {
            out.push_str("<th>");
        }
        out.push_str(&escape(c));
        out.push_str("</th>");
    }
    out.push_str("</tr>\n</thead>\n<tbody>\n");
    for (at, row) in rows.iter().enumerate() {
        out.push_str("<tr>");
        for (i, v) in row.iter().enumerate() {
            match v {
                Value::Null => out.push_str("<td class=\"null\"></td>"),
                _ => {
                    // (a text of a column of numbers writes a number
                    // in the locale's form, and is set as one; in
                    // any other column a text is a text. A quantity
                    // of a column of one unit stands to the right
                    // whatever its unit, a span of minutes too)
                    let class = match v {
                        _ if aligned[i].right => "num",
                        Value::Str(_) if numeric[i] => "num",
                        _ => cell_class(v),
                    };
                    let text = aligned[i].text(at);
                    push_cell(&mut out, &[class], text, &|| cell(v));
                }
            }
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</tbody>\n</table>");
    out
}

/// One body cell: its classes (the empty ones left out), the mark of
/// a filled cell after them, and the text, the column's where the
/// grid drew the column whole and the cell's own where it did not.
pub(crate) fn push_cell(
    out: &mut String,
    classes: &[&str],
    aligned: Option<(&str, bool)>,
    own: &dyn Fn() -> String,
) {
    let filled = matches!(aligned, Some((_, true)));
    let mut classes = classes.iter().filter(|c| !c.is_empty()).copied();
    match classes.next() {
        None if !filled => out.push_str("<td>"),
        first => {
            out.push_str("<td class=\"");
            let mut any = false;
            for class in first
                .into_iter()
                .chain(classes)
                .chain(filled.then_some(ALIGNED))
            {
                if any {
                    out.push(' ');
                }
                out.push_str(class);
                any = true;
            }
            out.push_str("\">");
        }
    }
    match aligned {
        Some((text, _)) => out.push_str(&escape(text)),
        None => out.push_str(&escape(&own())),
    }
    out.push_str("</td>");
}

/// [`table_html`] with the default cell text: a string as itself,
/// anything else in its Quarb form.
pub fn table_html_plain(values: &[Value], named: Option<&[String]>) -> String {
    // (a float with at most six digits after the point, as the text
    // grid of `pretty` draws it: spec, Output Commands)
    table_html_drawn(values, named, 6, None, false)
}

fn is_number(v: &Value) -> bool {
    matches!(v, Value::Int(_) | Value::Float(_) | Value::Quantity { .. })
}

fn cell_class(v: &Value) -> &'static str {
    match v {
        Value::Instant { .. } => "time",
        Value::Quantity { base, .. } if base == "s" => "time",
        Value::Int(_) | Value::Float(_) | Value::Quantity { .. } => "num",
        Value::Bool(_) => "bool",
        Value::List(_) | Value::Record(_) => "nested",
        _ => "",
    }
}

/// HTML text escaping: the five characters with a meaning.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}
