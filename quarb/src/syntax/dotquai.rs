//! The blocks of a `.quai` file (spec: `.quai`, Blocks): what every
//! host that reads the file splits it by.
//!
//! A file is blocks separated by blank lines. A block whose every
//! line is indented, by four spaces or a tab, is a cell, and its text
//! is the lines with that indentation taken off. Any other block is
//! prose, CommonMark as it stands. A cell is a query, a session's own
//! line or a model cell: what it is, the session says
//! (`Session::read`), not the splitter.
//!
//! `quai --run` splits a file by this, and so does the converter to a
//! Jupyter notebook. (The splitter stood in quai's file runner alone,
//! and kept the cells only.)

/// One block of a `.quai` file, in the file's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuaiBlock {
    /// An unindented block: prose, its lines as written.
    Prose(Vec<String>),
    /// An indented block: a cell, each line with its four spaces or
    /// its tab taken off.
    Cell(Vec<String>),
}

/// The blocks of a `.quai` file's text.
pub fn quai_blocks(text: &str) -> Vec<QuaiBlock> {
    let mut blocks = Vec::new();
    let mut raw: Vec<&str> = Vec::new();
    let mut close = |raw: &mut Vec<&str>| {
        if raw.is_empty() {
            return;
        }
        let unindented: Option<Vec<&str>> = raw
            .iter()
            .map(|line| {
                line.strip_prefix("    ")
                    .or_else(|| line.strip_prefix('\t'))
            })
            .collect();
        blocks.push(match unindented {
            Some(lines) => QuaiBlock::Cell(lines.into_iter().map(str::to_string).collect()),
            None => QuaiBlock::Prose(raw.iter().map(|l| l.to_string()).collect()),
        });
        raw.clear();
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            close(&mut raw);
        } else {
            raw.push(line);
        }
    }
    close(&mut raw);
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_prose_and_cells() {
        let text = "# Title\nSome prose,\n    with an indented line inside.\n\n    \
                    mount lib=shelf.json;\n\n\t/lib/books/*\n\t| ::title\n\n\n\nMore prose.\n\n    \
                    = 1 + 1\n";
        let line = |s: &str| s.to_string();
        assert_eq!(
            quai_blocks(text),
            [
                QuaiBlock::Prose(vec![
                    line("# Title"),
                    line("Some prose,"),
                    line("    with an indented line inside."),
                ]),
                QuaiBlock::Cell(vec![line("mount lib=shelf.json;")]),
                QuaiBlock::Cell(vec![line("/lib/books/*"), line("| ::title")]),
                QuaiBlock::Prose(vec![line("More prose.")]),
                QuaiBlock::Cell(vec![line("= 1 + 1")]),
            ]
        );
        // a line of white space alone closes a block, as an empty one
        assert_eq!(
            quai_blocks("    a\n   \n    b\n"),
            [
                QuaiBlock::Cell(vec![line("a")]),
                QuaiBlock::Cell(vec![line("b")]),
            ]
        );
        assert!(quai_blocks("").is_empty());
    }
}
