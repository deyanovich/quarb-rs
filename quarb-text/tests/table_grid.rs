//! A table's grid: what `| #` and the writers read of a text
//! reading's table (spec: The Table, the constructor on a node; the
//! Readings, "Tables Denormalize into Lists"). The table is kept as
//! its producer handed it and laid out when one of them asks; a
//! writer is told each cell's node by its way down from the table.
//! (Until 0.79 the grid was laid out at the lowering and kept, a
//! copy of a cell's text at every place of its span and each cell's
//! node as the reading's own number in a value: the review of
//! 2026-12-17, text B1 and B3.)

use quarb::{ArborAdapter, NodeId, Value};
use quarb_text::{Block, Cell, TextModel};

/// A grid: the header, whether the rows open with a header cell,
/// the texts by row and column, the cell at each place (its row and
/// its number among the row's cells that hold a text), and the name
/// each such cell answers as `::lemma`, by row.
#[derive(Debug, PartialEq)]
struct Grid {
    header: Option<Vec<String>>,
    index: bool,
    rows: Vec<Vec<String>>,
    cells: Vec<Vec<Option<(usize, usize)>>>,
    lemmas: Vec<Vec<Option<String>>>,
}

fn fold(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The grid laid out column by column, as the lowering laid it out
/// until 0.79: the measure the layout by runs is held to.
fn by_columns(headers: &Option<Vec<String>>, rows: &[Vec<Cell>]) -> Grid {
    type At = Option<(usize, usize)>;
    let headers: Option<Vec<String>> = headers
        .as_ref()
        .map(|h| h.iter().map(|c| fold(c)).collect());
    let mut covered: Vec<(u16, String, bool, At)> = Vec::new();
    let mut grid: Vec<Vec<(String, bool, At)>> = Vec::new();
    let labeled_row = |r: &[Cell]| !r.is_empty() && r.iter().all(|c| c.label.is_some());
    let label_alone = |r: &[Cell]| {
        r.first().is_some_and(|c| c.head && c.label.is_none())
            && r[1..]
                .iter()
                .all(|c| !c.head && c.label.is_none() && c.text.trim().is_empty())
    };
    let valued = |r: &[Cell]| r.iter().any(|c| !c.text.trim().is_empty());
    let labeled = headers.is_none()
        && rows.iter().any(|r| labeled_row(r) && valued(r))
        && !rows
            .iter()
            .any(|r| r.len() >= 2 && !labeled_row(r) && !label_alone(r));
    let mut by_label: Vec<(String, Vec<(String, At)>)> = Vec::new();
    let mut lemmas = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let mut line: Vec<(String, bool, At)> = Vec::new();
        let mut row_lemmas = Vec::new();
        let row_label = (headers.is_none() && labeled_row(row))
            .then(|| fold(row[0].label.as_deref().unwrap_or("")));
        let row_valued = valued(row);
        if !labeled && let Some(l) = &row_label {
            line.push((l.clone(), true, None));
        }
        let take_covered = |line: &mut Vec<(String, bool, At)>,
                            covered: &mut Vec<(u16, String, bool, At)>| {
            while line.len() < covered.len() && covered[line.len()].0 > 0 {
                let j = line.len();
                covered[j].0 -= 1;
                line.push((covered[j].1.clone(), covered[j].2, covered[j].3));
            }
        };
        let mut held = 0usize;
        for cell in row {
            take_covered(&mut line, &mut covered);
            let column = line.len();
            let value = fold(&cell.text);
            let across = usize::from(cell.colspan.max(1));
            let down = cell.rowspan.max(1);
            for j in column..column + across {
                line.push((value.clone(), cell.head, None));
                if covered.len() <= j {
                    covered.resize(j + 1, (0, String::new(), false, None));
                }
                covered[j] = (down - 1, value.clone(), cell.head, None);
            }
            let in_label_column = labeled && row_valued && row_label.is_some();
            if in_label_column && let Some(l) = &row_label {
                match by_label.iter_mut().find(|(name, _)| name == l) {
                    Some((_, cells)) => cells.push((value.clone(), None)),
                    None => by_label.push((l.clone(), vec![(value.clone(), None)])),
                }
            }
            if value.is_empty() {
                continue;
            }
            row_lemmas.push(
                cell.label
                    .as_deref()
                    .or_else(|| {
                        headers
                            .as_ref()
                            .and_then(|h| h.get(column))
                            .map(|h| h.as_str())
                    })
                    .map(fold)
                    .filter(|h| !h.is_empty()),
            );
            let at = Some((i, held));
            held += 1;
            for j in column..column + across {
                line[j].2 = at;
                covered[j].3 = at;
            }
            if in_label_column
                && let Some(l) = &row_label
                && let Some((_, cells)) = by_label.iter_mut().find(|(name, _)| name == l)
                && let Some(last) = cells.last_mut()
            {
                last.1 = at;
            }
        }
        take_covered(&mut line, &mut covered);
        grid.push(line);
        lemmas.push(row_lemmas);
    }
    if labeled {
        let depth = by_label.iter().map(|(_, c)| c.len()).max().unwrap_or(0);
        return Grid {
            header: Some(by_label.iter().map(|(l, _)| l.clone()).collect()),
            index: false,
            rows: (0..depth)
                .map(|k| {
                    by_label
                        .iter()
                        .map(|(_, c)| c.get(k).map(|(t, _)| t.clone()).unwrap_or_default())
                        .collect()
                })
                .collect(),
            cells: (0..depth)
                .map(|k| {
                    by_label
                        .iter()
                        .map(|(_, c)| c.get(k).and_then(|(_, n)| *n))
                        .collect()
                })
                .collect(),
            lemmas,
        };
    }
    let width = grid
        .iter()
        .map(Vec::len)
        .chain(headers.iter().map(Vec::len))
        .max()
        .unwrap_or(0);
    let header = headers.map(|mut h| {
        h.resize(width, String::new());
        h
    });
    Grid {
        index: header.is_some()
            && width > 1
            && !grid.is_empty()
            && grid
                .iter()
                .all(|r| r.first().is_some_and(|(_, head, _)| *head)),
        header,
        cells: grid
            .iter()
            .map(|r| {
                let mut of: Vec<At> = r.iter().map(|(_, _, n)| *n).collect();
                of.resize(width, None);
                of
            })
            .collect(),
        rows: grid
            .into_iter()
            .map(|r| {
                let mut texts: Vec<String> = r.into_iter().map(|(t, _, _)| t).collect();
                texts.resize(width, String::new());
                texts
            })
            .collect(),
        lemmas,
    }
}

fn table_of(model: &TextModel) -> NodeId {
    match quarb::run("//*<tabula>", model).unwrap() {
        quarb::QueryResult::Nodes(ns) => {
            assert_eq!(ns.len(), 1);
            ns[0]
        }
        quarb::QueryResult::Values(_) => panic!("expected a node"),
    }
}

fn items(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::List(items)) => items.iter().cloned().collect(),
        _ => Vec::new(),
    }
}

/// The grid as the model answers it: the two records a reader asks
/// for, and each cell's way walked through the model's children.
fn as_answered(model: &TextModel) -> Grid {
    let table = table_of(model);
    // the cells of each row in order, as the tree holds them
    let held: Vec<Vec<NodeId>> = model
        .children(table)
        .into_iter()
        .map(|row| {
            model
                .children(row)
                .into_iter()
                .flat_map(|list| model.children(list))
                .collect()
        })
        .collect();
    let Some(Value::Record(grid)) = model.metadata(table, quarb::adapter::TABLE_GRID) else {
        panic!("a table answers its grid");
    };
    let Some(Value::Record(cells)) = model.metadata(table, quarb::adapter::TABLE_CELLS) else {
        panic!("a table answers its cells");
    };
    let texts =
        |v: &Value| -> Vec<String> { items(Some(v)).iter().map(|c| c.to_string()).collect() };
    let reached: Vec<NodeId> = items(cells.get("paths"))
        .iter()
        .map(|way| {
            items(Some(way)).iter().fold(table, |at, step| match step {
                Value::Int(k) => model.children(at)[*k as usize],
                other => panic!("a step is a number: {other:?}"),
            })
        })
        .collect();
    let at = |node: NodeId| -> (usize, usize) {
        held.iter()
            .enumerate()
            .find_map(|(i, row)| row.iter().position(|c| *c == node).map(|k| (i, k)))
            .expect("a way leads to a cell of the table")
    };
    Grid {
        header: match grid.get("header") {
            Some(h @ Value::List(_)) => Some(texts(h)),
            _ => None,
        },
        index: matches!(grid.get("index"), Some(Value::Bool(true))),
        rows: items(grid.get("rows")).iter().map(texts).collect(),
        cells: items(cells.get("of"))
            .iter()
            .map(|row| {
                items(Some(row))
                    .iter()
                    .map(|c| match c {
                        Value::Int(n) => Some(at(reached[*n as usize])),
                        _ => None,
                    })
                    .collect()
            })
            .collect(),
        lemmas: held
            .iter()
            .map(|row| {
                row.iter()
                    .map(|c| model.property(*c, "lemma").map(|l| l.to_string()))
                    .collect()
            })
            .collect(),
    }
}

/// A table drawn from a seed: up to five rows of up to four cells,
/// with and without a header row, cells that span and cells that
/// are empty, rows that carry a label and rows that are a label
/// alone.
fn drawn(seed: u64) -> (Option<Vec<String>>, Vec<Vec<Cell>>) {
    let mut state = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let mut next = |below: u64| -> u64 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % below
    };
    let texts = ["", " ", "Iliad", "the  Aeneid", "Homer", "\tOdyssey "];
    let heads = ["Poet", " Work", "", "Year  of it", "Place"];
    let headers = (next(3) == 0).then(|| {
        (0..next(5))
            .map(|_| heads[next(5) as usize].to_string())
            .collect()
    });
    // how the rows are labeled: none, every one, some of them
    let labels = next(3);
    let rows = (0..next(6))
        .map(|r| {
            let label = match labels {
                1 => true,
                2 => next(2) == 0,
                _ => false,
            };
            if labels == 2 && next(5) == 0 {
                // a label alone: a head cell, then empty cells
                let mut row = vec![Cell {
                    head: true,
                    ..Cell::new(None, "Port")
                }];
                row.extend((0..next(3)).map(|_| Cell::new(None, "")));
                return row;
            }
            (0..next(5))
                .map(|_| Cell {
                    label: label.then(|| format!("label {}", (r + next(2)) % 3)),
                    text: texts[next(6) as usize].to_string(),
                    colspan: [0, 1, 1, 1, 2, 3, 5][next(7) as usize],
                    rowspan: [0, 1, 1, 1, 2, 3][next(6) as usize],
                    head: next(4) == 0,
                })
                .collect()
        })
        .collect();
    (headers, rows)
}

#[test]
fn the_grid_laid_out_when_asked_is_the_grid_laid_out_by_columns() {
    let mut spanning = 0;
    let mut turned = 0;
    for seed in 0..4000 {
        let (headers, rows) = drawn(seed);
        let measure = by_columns(&headers, &rows);
        if rows
            .iter()
            .flatten()
            .any(|c| c.colspan > 1 || c.rowspan > 1)
        {
            spanning += 1;
        }
        if headers.is_none() && measure.header.is_some() {
            turned += 1;
        }
        let model = TextModel::build(vec![Block::Table {
            lemma: None,
            headers: headers.clone(),
            rows: rows.clone(),
        }]);
        assert_eq!(
            as_answered(&model),
            measure,
            "seed {seed}: {headers:?} {rows:?}"
        );
    }
    // (the draw reaches what it is for)
    assert!(spanning > 1000, "{spanning}");
    assert!(turned > 100, "{turned}");
}

/// A cell's span costs nothing until its table's grid is asked for,
/// and then no copy of its text: a cell of sixty-four kilobytes over
/// a thousand columns and five hundred rows is lowered and counted
/// (the grid kept at the lowering was thirty-two gigabytes of it),
/// and a writer is told where the cell stands, at every place of
/// its span, without its text. And a row of cells that each span
/// sixty thousand columns is walked by its cells.
#[test]
fn a_span_costs_nothing_until_the_grid_is_asked() {
    let text = "Sing, goddess. ".repeat(64 * 1024 / 15);
    let mut rows = vec![vec![Cell {
        colspan: 1000,
        rowspan: 60_000,
        ..Cell::new(None, text)
    }]];
    rows.extend((0..499).map(|_| Vec::new()));
    let model = TextModel::build(vec![Block::Table {
        lemma: None,
        headers: None,
        rows,
    }]);
    let table = table_of(&model);
    let Some(Value::Record(cells)) = model.metadata(table, quarb::adapter::TABLE_CELLS) else {
        panic!("a table answers its cells");
    };
    let of = items(cells.get("of"));
    assert_eq!(of.len(), 500);
    assert!(
        of.iter()
            .all(|row| items(Some(row)) == vec![Value::Int(0); 1000])
    );
    assert_eq!(items(cells.get("paths")).len(), 1);

    let wide = TextModel::build(vec![Block::Table {
        lemma: None,
        headers: None,
        rows: (0..2000)
            .map(|_| {
                (0..10)
                    .map(|_| Cell {
                        colspan: 60_000,
                        rowspan: 3,
                        ..Cell::new(None, "Iliad")
                    })
                    .collect()
            })
            .collect(),
    }]);
    match quarb::run("//*<cell> @| count", &wide).unwrap() {
        quarb::QueryResult::Values(vs) => assert_eq!(vs, [Value::Int(20_000)]),
        quarb::QueryResult::Nodes(_) => panic!("expected a count"),
    }
}
