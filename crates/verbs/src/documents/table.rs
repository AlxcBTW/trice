//! Cells and tables: cell references, comma-separated text, and workbooks
//! as `calamine` reads them.

use std::io::Cursor;

use calamine::{DataRef, Reader, SheetVisible, Xlsx};

use super::{Part, cut};

/// The most rows a spreadsheet has.
pub(crate) const MOST_ROWS: u32 = 1_048_576;

/// The most columns a spreadsheet has: A to XFD.
pub(crate) const MOST_COLUMNS: u32 = 16_384;

/// The most characters of one cell that Trice shows.
const CELL: usize = 400;

/// The name of column `column`, counted from 0: 0 is A, 26 is AA.
pub(crate) fn column_name(column: u32) -> String {
    let mut name = Vec::new();
    let mut n = column + 1;
    while n > 0 {
        n -= 1;
        name.push(b'A' + (n % 26) as u8);
        n /= 26;
    }
    name.reverse();
    String::from_utf8_lossy(&name).into_owned()
}

/// The column named `name`, such as "C" or "aa", counted from 0.
pub(crate) fn column_number(name: &str) -> Option<u32> {
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphabetic()) || name.len() > 3 {
        return None;
    }
    let number = name.bytes().fold(0u32, |n, b| {
        n * 26 + u32::from(b.to_ascii_uppercase() - b'A' + 1)
    });
    (number <= MOST_COLUMNS).then(|| number - 1)
}

/// A cell's place: its row counted from 1 and its column from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Cell {
    pub row: u32,
    pub column: u32,
}

impl Cell {
    /// The cell `reference` names, such as "B12" or "$B$12".
    pub(crate) fn parse(reference: &str) -> Result<Self, String> {
        let plain = reference.trim().replace('$', "");
        let letters = plain.chars().take_while(char::is_ascii_alphabetic).count();
        let (name, digits) = plain.split_at(letters);
        let column = column_number(name);
        let row = digits
            .parse::<u32>()
            .ok()
            .filter(|row| (1..=MOST_ROWS).contains(row));
        match (column, row) {
            (Some(column), Some(row)) if !digits.starts_with('+') => Ok(Self { row, column }),
            _ => Err(format!(
                "{reference:?} is not a cell; name one such as B12 (columns A to XFD, rows 1 to {MOST_ROWS})."
            )),
        }
    }

    /// The reference, such as "B12".
    pub(crate) fn name(self) -> String {
        format!("{}{}", column_name(self.column), self.row)
    }
}

/// The comma-separated text `text`, as rows of fields. The separator is
/// `delimiter`; fields may be quoted, hold the separator, quotes doubled,
/// and line breaks.
pub(crate) fn parse_csv(text: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut began = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        began = true;
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            (true, '"') => quoted = false,
            (true, c) => field.push(c),
            (false, '"') if field.is_empty() => quoted = true,
            (false, c) if c == delimiter => row.push(std::mem::take(&mut field)),
            (false, '\r') if chars.peek() == Some(&'\n') => {}
            (false, '\n' | '\r') => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                began = false;
            }
            (false, c) => field.push(c),
        }
    }
    if began {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// The separator `text` most likely uses.
pub(crate) fn sniff_delimiter(text: &str) -> char {
    let first = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    let mut best = (',', 0);
    for candidate in [',', ';', '\t'] {
        let count = first.matches(candidate).count();
        if count > best.1 {
            best = (candidate, count);
        }
    }
    best.0
}

/// `rows` as comma-separated text with `delimiter` between fields and
/// `end` after each row. A field is quoted where it needs to be.
pub(crate) fn write_csv(rows: &[Vec<String>], delimiter: char, end: &str) -> String {
    let mut out = String::new();
    for row in rows {
        for (n, field) in row.iter().enumerate() {
            if n > 0 {
                out.push(delimiter);
            }
            let plain = !field.contains([delimiter, '"', '\n', '\r'])
                && field.trim() == field
                && !field.is_empty()
                || field.is_empty();
            match plain {
                true => out.push_str(field),
                false => {
                    out.push('"');
                    out.push_str(&field.replace('"', "\"\""));
                    out.push('"');
                }
            }
        }
        out.push_str(end);
    }
    out
}

/// What a cell shows. Numbers are written as numbers, never as dates.
fn shown(value: &DataRef<'_>) -> Option<String> {
    let text = match value {
        DataRef::Empty => return None,
        DataRef::String(s) => s.clone(),
        DataRef::SharedString(s) => (*s).to_owned(),
        DataRef::Int(n) => n.to_string(),
        DataRef::Float(f) => number(*f),
        DataRef::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        DataRef::DateTime(date) if date.is_duration() => {
            format!("{} days", number(date.as_f64()))
        }
        DataRef::DateTime(date) => {
            let (y, mo, d, h, mi, s, _) = date.to_ymd_hms_milli();
            match (h, mi, s) {
                (0, 0, 0) => format!("{y:04}-{mo:02}-{d:02}"),
                _ => format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}"),
            }
        }
        DataRef::DateTimeIso(s) | DataRef::DurationIso(s) => s.clone(),
        DataRef::Error(e) => e.to_string(),
    };
    (!text.is_empty()).then_some(text)
}

/// A number as the shortest text that reads back as the same number.
pub(crate) fn number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

/// `text` with its line breaks written out, so a cell stays on one line.
pub(crate) fn flatten(text: &str) -> String {
    text.replace("\r\n", "\\n").replace(['\n', '\r'], "\\n")
}

/// One row of cells as a line: `A2=Acme | B2=1234.5`, with a formula
/// after the value it gave.
fn line(cells: &[(u32, String)], row: u32) -> String {
    let mut out = String::new();
    for (n, (column, text)) in cells.iter().enumerate() {
        if n > 0 {
            out.push_str(" | ");
        }
        out.push_str(
            &Cell {
                row,
                column: *column,
            }
            .name(),
        );
        out.push('=');
        out.push_str(&cut(&flatten(text), CELL));
    }
    out
}

/// What the cells `(row, column, text)` of a sheet come to as a part.
fn part_of(
    label: String,
    name: String,
    number: usize,
    hidden: bool,
    cells: Vec<(u32, u32, String)>,
) -> Part {
    let mut lines: Vec<(u32, String)> = Vec::new();
    let (mut first, mut last) = ((u32::MAX, u32::MAX), (0, 0));
    let mut at = 0;
    while at < cells.len() {
        let row = cells[at].0;
        let end = cells[at..].iter().take_while(|c| c.0 == row).count() + at;
        let row_cells: Vec<(u32, String)> = cells[at..end]
            .iter()
            .map(|(_, column, text)| (*column, text.clone()))
            .collect();
        for (column, _) in &row_cells {
            first = (first.0.min(row), first.1.min(*column));
            last = (last.0.max(row), last.1.max(*column));
        }
        lines.push((row, line(&row_cells, row)));
        at = end;
    }
    let extent = match lines.is_empty() {
        true => "empty".to_owned(),
        false => format!(
            "{}:{}, {} rows",
            Cell {
                row: first.0,
                column: first.1
            }
            .name(),
            Cell {
                row: last.0,
                column: last.1
            }
            .name(),
            lines.len()
        ),
    };
    Part {
        label,
        name,
        number,
        lines,
        hidden,
        extent,
    }
}

/// One sheet's cells, as read: row from 1, column from 0, and what shows.
pub(crate) struct Sheet {
    pub name: String,
    pub hidden: bool,
    pub cells: Vec<(u32, u32, String)>,
}

/// The sheets of the workbook `bytes`, each as a part.
pub(crate) fn workbook(bytes: &[u8]) -> Result<Vec<Part>, String> {
    Ok(sheets_of(bytes)?
        .into_iter()
        .enumerate()
        .map(|(index, sheet)| {
            let label = format!("Sheet {:?}", sheet.name);
            part_of(label, sheet.name, index + 1, sheet.hidden, sheet.cells)
        })
        .collect())
}

/// The cells of every sheet of the workbook `bytes`.
pub(crate) fn sheets_of(bytes: &[u8]) -> Result<Vec<Sheet>, String> {
    let mut book: Xlsx<_> = calamine::open_workbook_from_rs(Cursor::new(bytes))
        .map_err(|e| format!("it is not a workbook Trice can open: {e}"))?;
    let sheets: Vec<(String, bool)> = book
        .sheets_metadata()
        .iter()
        .map(|sheet| (sheet.name.clone(), sheet.visible != SheetVisible::Visible))
        .collect();
    let mut out = Vec::new();
    for (name, hidden) in sheets {
        let mut found: Vec<(u32, u32, String)> = Vec::new();
        // A chart sheet has no cells and no reader.
        if let Ok(mut reader) = book.worksheet_cells_reader(&name) {
            while let Some(cell) = reader
                .next_cell_with_formula()
                .map_err(|e| format!("sheet {name} cannot be read: {e}"))?
            {
                let formula = cell.formula.filter(|f| !f.is_empty());
                let text = match (shown(&cell.value), formula) {
                    (Some(text), Some(formula)) => format!("{text} (={formula})"),
                    (Some(text), None) => text,
                    // A formula whose value the file does not keep yet.
                    (None, Some(formula)) => format!("(={formula}) not worked out yet"),
                    (None, None) => continue,
                };
                found.push((cell.pos.0 + 1, cell.pos.1, text));
            }
        }
        found.sort_by_key(|(row, column, _)| (*row, *column));
        out.push(Sheet {
            name,
            hidden,
            cells: found,
        });
    }
    Ok(out)
}
