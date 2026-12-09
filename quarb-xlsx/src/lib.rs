//! Spreadsheet adapter for the Quarb query engine.
//!
//! Workbooks (`.xlsx`, `.xls`, `.ods`, and Excel's `.xlsm`, `.xlsb`,
//! `.xlam`) map onto the relational
//! model's shape: each sheet is a table, its first row the column
//! headers, every following row a node named by its spreadsheet
//! row number (2, 3, ...), cells as properties typed by what the
//! cell holds (numbers arrive numeric, not stringly). No keys, no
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
use quarb::{AstAdapter, NodeId, Value};
use quarb_relational::{RelationalModel, RowSpec, TableSpec};

/// An error opening a workbook.
#[derive(Debug, thiserror::Error)]
pub enum XlsxError {
    #[error("xlsx: {0}")]
    Calamine(String),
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

impl XlsxAdapter {
    /// Open a workbook; every sheet becomes a table.
    pub fn open(path: &std::path::Path) -> Result<Self, XlsxError> {
        let wb =
            calamine::open_workbook_auto(path).map_err(|e| XlsxError::Calamine(e.to_string()))?;
        Self::build(wb)
    }

    /// A workbook held in memory.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, XlsxError> {
        let wb = calamine::open_workbook_auto_from_rs(std::io::Cursor::new(bytes.to_vec()))
            .map_err(|e| XlsxError::Calamine(e.to_string()))?;
        Self::build(wb)
    }

    fn build<RS: std::io::Read + std::io::Seek>(
        mut wb: calamine::Sheets<RS>,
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
            // Headers from the first row; an empty or repeated cell
            // reads by its place, and the mount says so (the one rule
            // of the tabular sources: `quarb::adapter::header_names`).
            let mut columns: Vec<String> = Vec::new();
            if let Some(head) = rows_iter.next() {
                let header: Vec<String> = head
                    .iter()
                    .map(|c| match c {
                        Data::String(s) => s.trim().to_string(),
                        Data::Empty => String::new(),
                        other => other.to_string(),
                    })
                    .collect();
                columns = quarb::adapter::header_names(&header, Some(&format!("sheet '{sheet}'")));
            }
            let mut rows = Vec::new();
            for (i, r) in rows_iter.enumerate() {
                let mut values: Vec<Value> = r.iter().map(cell_value).collect();
                values.resize(columns.len(), Value::Null);
                rows.push(RowSpec {
                    // Spreadsheet row numbers: headers are row 1.
                    rowid: Some(i as i64 + 2),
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

impl AstAdapter for XlsxAdapter {
    // Every method of the relational model but the ones the workbook
    // answers itself, by the macro: a method added to the trait
    // reaches the workbook with it. The forwarding was written out by
    // hand and lacked the four methods the model gained since
    // (`surface`, `link_rows_by`, `backlink_rows_by`,
    // `prefetch_links_by`): a workbook did not say which properties
    // its sheets lack. `has_trait` stays the trait's own, which reads
    // the words below.
    quarb::forward_ast_adapter!(model; except walks_for_references, traits, has_trait);

    /// In memory: an unscoped reverse resolution or value match may
    /// walk the arbor.
    fn walks_for_references(&self) -> bool {
        true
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
