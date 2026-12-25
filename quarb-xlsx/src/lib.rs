//! Spreadsheet adapter for the Quarb query engine.
//!
//! Workbooks (`.xlsx`, `.xls`, `.ods`, and Excel's `.xlsm`, `.xlsb`,
//! `.xlam`) map onto the relational
//! model's shape: each sheet is a table, its first row the column
//! headers, every following row a node named by its spreadsheet
//! row number (2, 3, ...), cells as properties typed by what the
//! cell holds (numbers arrive numeric, not stringly). Where the
//! mount names the header's row (`?headerrow=3`, for every sheet),
//! that row of the sheet holds the headers, the rows above it are no
//! rows of the table, and a row below it keeps the number it has in
//! the sheet as its name. No keys, no
//! foreign keys — a spreadsheet declares none — so a row's key is
//! its row number. The `-->` hint form works as on any schemaless
//! source, and a `--model` file declares the references a workbook
//! has (`ref … --> /sheet/*[::id = $] as name;`); a `--refs`
//! document is not read for a workbook.
//!
//! Headerless or ragged sheets get positional column names
//! (`c1`, `c2`, ...) where a header cell is empty or duplicated.
//! Everything loads eagerly (workbooks are local files); the
//! adapter never writes.

use calamine::{Data, Reader};
use quarb::{ArborAdapter, NodeId, Value};
use quarb_relational::{RelationalModel, RowSpec, TableSpec};

/// An error opening a workbook.
#[derive(Debug, thiserror::Error)]
pub enum XlsxError {
    #[error("xlsx: {0}")]
    Calamine(String),
    /// The header's row as the mount names it is no row of a sheet.
    #[error("{0}")]
    HeaderRow(String),
}

/// A workbook, exposed as an arbor of sheets and rows.
pub struct XlsxAdapter {
    model: RelationalModel,
}

fn cell_value(d: &Data) -> Value {
    match d {
        Data::Empty => Value::Null,
        Data::Int(n) => Value::Int(*n),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 9e15 {
                Value::Int(*f as i64)
            } else {
                Value::Float(*f)
            }
        }
        Data::Bool(b) => Value::Bool(*b),
        Data::String(s) => Value::Str(s.clone()),
        Data::DateTime(dt) => {
            // Excel stores a date/time as a serial day count in the
            // 1900 date system (serial 0 = 1899-12-30, serial 25569 =
            // the Unix epoch). Shift and scale to a UTC instant so the
            // cell reads and compares as a date, rather than surfacing
            // the raw serial as an opaque number. Spreadsheet dates
            // carry no timezone, so the offset is absent.
            let unix = (dt.as_f64() - 25569.0) * 86_400.0;
            Value::Instant {
                secs: unix.floor() as i64,
                nanos: ((unix - unix.floor()) * 1e9) as u32,
                offset_min: None,
                calendar: Default::default(),
            }
        }
        other => Value::Str(other.to_string()),
    }
}

/// The end of a refusal of the header's row where the workbook was
/// mounted whole: the option holds for every sheet, and the reader
/// who meets the refusal asked for another sheet than the one it
/// names, so it says how one sheet is mounted under a row of its own
/// (lang's note on the fourth working pin, 2026-12-23). Nothing where
/// the mount names one sheet already.
fn one_sheet_alone(only: Option<&str>) -> &'static str {
    match only {
        Some(_) => "",
        None => {
            "; the option holds for every sheet of the workbook, and one sheet is mounted alone \
             under its own row with ?root=SHEET&headerrow=N"
        }
    }
}

impl XlsxAdapter {
    /// Open a workbook; every sheet becomes a table.
    pub fn open(path: &std::path::Path) -> Result<Self, XlsxError> {
        Self::open_at(path, None)
    }

    /// Open a workbook whose headers stand on the row `header_row` of
    /// every sheet, counted from one as the sheet counts its rows,
    /// empty ones counted (`?headerrow=3`; the user's ruling of
    /// 2026-12-22, L107). The rows above it are no rows of the
    /// tables, and a row below it is named by its number in the
    /// sheet. `None` reads each sheet from its first row that holds a
    /// cell, as [`open`](Self::open) does. A sheet whose last row
    /// stands above the header's is refused, naming the option and
    /// the sheet; a sheet that holds no cell is the empty table it is
    /// without the option.
    pub fn open_at(path: &std::path::Path, header_row: Option<usize>) -> Result<Self, XlsxError> {
        let wb =
            calamine::open_workbook_auto(path).map_err(|e| XlsxError::Calamine(e.to_string()))?;
        Self::build(wb, header_row, None)
    }

    /// [`open_at`](Self::open_at) of one sheet: where a mount names
    /// one sheet as its root, the header's row is that sheet's alone
    /// (`?root=scrolls&headerrow=5`; spec: Mounts, "where the mount
    /// names one sheet as its root (`?root=`) it is that sheet's
    /// alone"). The workbook holds the sheet of that name and no
    /// other: no other sheet is looked at, so a row that another
    /// sheet lacks refuses nothing. A workbook with no sheet of the
    /// name holds none, and the root that names it is refused where
    /// it is resolved.
    pub fn open_sheet_at(
        path: &std::path::Path,
        header_row: Option<usize>,
        sheet: &str,
    ) -> Result<Self, XlsxError> {
        let wb =
            calamine::open_workbook_auto(path).map_err(|e| XlsxError::Calamine(e.to_string()))?;
        Self::build(wb, header_row, Some(sheet))
    }

    /// A workbook held in memory.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, XlsxError> {
        Self::from_bytes_at(bytes, None)
    }

    /// A workbook held in memory, its headers on the row `header_row`
    /// of every sheet ([`open_at`](Self::open_at)).
    pub fn from_bytes_at(bytes: &[u8], header_row: Option<usize>) -> Result<Self, XlsxError> {
        let wb = calamine::open_workbook_auto_from_rs(std::io::Cursor::new(bytes.to_vec()))
            .map_err(|e| XlsxError::Calamine(e.to_string()))?;
        Self::build(wb, header_row, None)
    }

    /// One sheet of a workbook held in memory, its header on the row
    /// `header_row` ([`open_sheet_at`](Self::open_sheet_at)).
    pub fn from_bytes_sheet_at(
        bytes: &[u8],
        header_row: Option<usize>,
        sheet: &str,
    ) -> Result<Self, XlsxError> {
        let wb = calamine::open_workbook_auto_from_rs(std::io::Cursor::new(bytes.to_vec()))
            .map_err(|e| XlsxError::Calamine(e.to_string()))?;
        Self::build(wb, header_row, Some(sheet))
    }

    /// The tables of the workbook's sheets: every worksheet, or the
    /// one that `only` names.
    fn build<RS: std::io::Read + std::io::Seek>(
        mut wb: calamine::Sheets<RS>,
        header_row: Option<usize>,
        only: Option<&str>,
    ) -> Result<Self, XlsxError> {
        let mut tables = Vec::new();
        // Only a worksheet is a table: a chart sheet, a macro sheet
        // or a dialog sheet holds none and is left out without a
        // word. (An OpenDocument sheet is always a worksheet.)
        let sheet_names: Vec<String> = wb
            .sheets_metadata()
            .iter()
            .filter(|s| s.typ == calamine::SheetType::WorkSheet)
            .map(|s| s.name.clone())
            // (the one sheet a mount's root names: the others are
            // not read, and the header's row is asked of none of
            // them)
            .filter(|name| only.is_none_or(|sheet| sheet == name))
            .collect();
        for sheet in sheet_names {
            let range = match wb.worksheet_range(&sheet) {
                Ok(range) => range,
                // A worksheet the reader fails on is left out, and
                // the mount says so: a table missing from the file
                // is not a thing to learn from a count.
                Err(e) => {
                    quarb::raise_at_mount(quarb::Diagnostic::warning(
                        quarb::diagnostic::UNREADABLE_SHEET,
                        "mount",
                        format!("the sheet '{sheet}' could not be read and is left out: {e}"),
                    ));
                    continue;
                }
            };
            let mut rows_iter = range.rows();
            // The header's row, and the number the first row after it
            // has. Without the option the first row that holds a cell
            // is the header, and the rows after it are numbered from
            // 2 (headers are row 1). With it the rows are the sheet's
            // own: the range starts at the first row that holds a
            // cell, so the header's row is counted from there, and a
            // header above the range is a row of empty cells.
            let (header_in_range, first_number) = match (header_row, range.start(), range.end()) {
                (Some(asked), Some((first, _)), Some((last, _))) => {
                    let (first, last) = (first as usize + 1, last as usize + 1);
                    if asked > last {
                        let option = quarb::adapter::HEADER_ROW_OPTION;
                        let has = match last {
                            1 => "1 row".to_string(),
                            n => format!("{n} rows"),
                        };
                        return Err(XlsxError::HeaderRow(format!(
                            "{option}={asked}: the sheet '{sheet}' has {has}; the option takes \
                             the number of the row that holds the header, counted from one{}",
                            one_sheet_alone(only)
                        )));
                    }
                    (asked.checked_sub(first), asked.max(first - 1) as i64 + 1)
                }
                // (a sheet that holds no cell has no row to name)
                _ => (Some(0), 2),
            };
            // Headers from that row; an empty or repeated cell reads
            // by its place, and the mount says so (the one rule of
            // the tabular sources: `quarb::adapter::header_names`).
            let head: Option<Vec<String>> = match header_in_range {
                Some(at) => rows_iter.nth(at).map(|head| {
                    head.iter()
                        .map(|c| match c {
                            Data::String(s) => s.trim().to_string(),
                            Data::Empty => String::new(),
                            other => other.to_string(),
                        })
                        .collect()
                }),
                // the header's row stands above the first cell
                None => Some(Vec::new()),
            };
            // A row that holds nothing holds no header: the option
            // names the row that holds one, and an empty row named is
            // refused as a row past the end is (lang's reading of
            // the ruling L107, 2026-12-23). It made a header of no
            // names, `c1`, `c2`.
            if let (Some(asked), Some(names)) = (header_row, &head)
                && names.iter().all(String::is_empty)
            {
                let option = quarb::adapter::HEADER_ROW_OPTION;
                return Err(XlsxError::HeaderRow(format!(
                    "{option}={asked}: row {asked} of the sheet '{sheet}' is empty and holds no \
                     header; the option takes the number of the row that holds the header, \
                     counted from one{}",
                    one_sheet_alone(only)
                )));
            }
            let columns = match head {
                Some(header) => {
                    quarb::adapter::header_names(&header, Some(&format!("sheet '{sheet}'")))
                }
                None => Vec::new(),
            };
            let mut rows = Vec::new();
            for (i, r) in rows_iter.enumerate() {
                let mut values: Vec<Value> = r.iter().map(cell_value).collect();
                values.resize(columns.len(), Value::Null);
                rows.push(RowSpec {
                    // Spreadsheet row numbers.
                    rowid: Some(first_number + i as i64),
                    values,
                });
            }
            tables.push((
                TableSpec {
                    name: sheet,
                    columns,
                    pk: None,
                    // (a sheet declares no key)
                    key: Vec::new(),
                    fks: Vec::new(),
                    json_columns: Vec::new(),
                    column_types: Vec::new(),
                    stored: None,
                },
                rows,
            ));
        }
        Ok(XlsxAdapter {
            model: RelationalModel::build(tables),
        })
    }

    /// A human-readable locator: `/sheet/rownum`.
    pub fn locator(&self, node: NodeId) -> String {
        self.model.locator(node)
    }
}

impl ArborAdapter for XlsxAdapter {
    // Every method of the relational model but the ones the workbook
    // answers itself, by the macro: a method added to the trait
    // reaches the workbook with it. The forwarding was written out by
    // hand and lacked the four methods the model gained since
    // (`surface`, `link_rows_by`, `backlink_rows_by`,
    // `prefetch_links_by`): a workbook did not say which properties
    // its sheets lack. `has_trait` stays the trait's own, which reads
    // the words below.
    quarb::forward_arbor_adapter!(
        model;
        except walks_for_references, traits, has_trait, children_stand, declared_children
    );

    /// In memory: an unscoped reverse resolution or value match may
    /// walk the arbor.
    fn walks_for_references(&self) -> bool {
        true
    }

    /// How a workbook's nodes hold their children (spec: Digests,
    /// "The chain and the nesting"): the sheets are a set under their
    /// names; a sheet's rows stand in the sheet's order, each under
    /// its number, which is the sheet's own address for it and data;
    /// a row's cells are a set under the header's names.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        use quarb::adapter::ChildrenStand;
        let root = self.model.root();
        if node == root {
            return Some(ChildrenStand::Members);
        }
        let above = self.model.parent(node)?;
        if above == root {
            return Some(ChildrenStand::Elements);
        }
        (self.model.parent(above)? == root).then_some(ChildrenStand::Members)
    }

    /// A workbook declares its sheets (the user's ruling of
    /// 2026-12-22, UNKNOWN_TABLE: one code for a table and a sheet):
    /// the relational model's list of its tables, in the workbook's
    /// words. A sheet that could not be read, or that holds no table,
    /// is not among them, as it is not in the mount.
    fn declared_children(&self, node: NodeId) -> Option<quarb::adapter::DeclaredChildren> {
        let tables = self.model.declared_children(node)?;
        Some(quarb::adapter::DeclaredChildren {
            one: "sheet",
            many: "sheets",
            ..tables
        })
    }
    /// The kind first (spec: Traits), by depth in the workbook:
    /// `<workbook>` at the root, `<sheet>`, `<row>`, `<cell>`; the
    /// model's own traits follow (the kind not repeated).
    fn traits(&self, node: NodeId) -> Vec<String> {
        let root = self.model.root();
        let kind = if node == root {
            "workbook"
        } else {
            match self.model.parent(node) {
                Some(p) if p == root => "sheet",
                Some(p) => match self.model.parent(p) {
                    Some(pp) if pp == root => "row",
                    _ => "cell",
                },
                None => "workbook",
            }
        };
        // the workbook's words replace the relational model's kind
        // (database/table/row/cell); its other traits follow
        let mut out = vec![kind.to_string()];
        out.extend(
            self.model
                .traits(node)
                .into_iter()
                .skip(1)
                .filter(|t| t != kind),
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use calamine::{ExcelDateTime, ExcelDateTimeType};

    #[test]
    fn datetime_cell_mints_instant() {
        // Excel serial 45292 is 2024-01-01 in the 1900 date system;
        // it must surface as an instant (which displays as the bare
        // date), not the opaque serial string "45292".
        let cell = Data::DateTime(ExcelDateTime::new(
            45292.0,
            ExcelDateTimeType::DateTime,
            false,
        ));
        assert_eq!(
            cell_value(&cell),
            Value::Instant {
                secs: 1_704_067_200,
                nanos: 0,
                offset_min: None,
                calendar: Default::default(),
            }
        );
    }
}
