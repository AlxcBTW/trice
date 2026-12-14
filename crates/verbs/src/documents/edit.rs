//! Changing spreadsheets: what the model may ask for, applied the same way
//! to a workbook and to a CSV file, and read back before anything is
//! written.

use serde::Deserialize;
use serde_json::Value as Json;

use super::files::{self, Folders, Kept, MOST_BYTES};
use super::formula::{Formula, Input};
use super::table::{self, Cell, MOST_COLUMNS, MOST_ROWS};
use super::{decode, xlsx};
use crate::{ActionClass, Ask, Consent};

/// The most cells one call may write.
const MOST_CELLS: usize = 20_000;

/// The most edits one call may make.
const MOST_EDITS: usize = 200;

/// The most rows and columns a CSV file is grown to.
const CSV_ROWS: u32 = 200_000;
const CSV_COLUMNS: u32 = 1_000;

/// The most characters a cell holds, as in Excel.
const MOST_TEXT: usize = 32_767;

/// What one call asks for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    path: String,
    sheet: Option<String>,
    #[serde(default)]
    new: bool,
    #[serde(default)]
    replace: bool,
    edits: Vec<Edit>,
}

/// One change, as the model writes it.
#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case", deny_unknown_fields)]
enum Edit {
    /// Rows after the last one that holds anything.
    AppendRows { rows: Vec<Vec<Json>> },
    /// One cell.
    Set { cell: String, value: Json },
    /// A formula in one cell, or filled across a range of them.
    Formula { cell: String, formula: String },
    /// A column after the last one that holds anything, or at `column`.
    AddColumn {
        header: Option<String>,
        column: Option<String>,
        values: Vec<Json>,
    },
    /// A fill, so the cells stand out.
    Mark {
        cells: Vec<String>,
        color: Option<String>,
    },
}

/// What a cell holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    /// Text, which is never taken for a formula.
    Text(String),
    /// A number.
    Number(f64),
    /// Yes or no.
    Bool(bool),
    /// A formula, without its `=`, and what Trice worked out it comes to.
    Formula { text: String, value: f64 },
    /// Nothing.
    Empty,
}

impl Value {
    fn of(json: &Json, at: &str) -> Result<Self, String> {
        match json {
            Json::Null => Ok(Self::Empty),
            Json::Bool(b) => Ok(Self::Bool(*b)),
            Json::Number(n) => n
                .as_f64()
                .filter(|n| n.is_finite())
                .map(Self::Number)
                .ok_or_else(|| format!("{at}: {n} is not a number a spreadsheet can hold.")),
            Json::String(s) if s.is_empty() => Ok(Self::Empty),
            Json::String(s) if s.chars().count() > MOST_TEXT => Err(format!(
                "{at}: a cell holds at most {MOST_TEXT} characters."
            )),
            Json::String(s) => Ok(Self::Text(s.clone())),
            _ => Err(format!(
                "{at}: a cell holds text, a number, true, false or null, not a list or an object."
            )),
        }
    }

    /// The text of the value in a CSV file.
    fn csv(&self) -> String {
        match self {
            // A field that a spreadsheet would run as a formula is made
            // text by a quote before it.
            Self::Text(text) if text.starts_with(['=', '@', '\t', '\r']) => format!("'{text}"),
            Self::Text(text) if text.starts_with(['+', '-']) && text.parse::<f64>().is_err() => {
                format!("'{text}")
            }
            Self::Text(text) => text.clone(),
            Self::Number(n) => table::number(*n),
            Self::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
            // A CSV file keeps no formulas, only what they come to.
            Self::Formula { value, .. } => table::number(*value),
            Self::Empty => String::new(),
        }
    }

    /// What reading the cell back shows.
    pub(crate) fn shown(&self) -> Option<String> {
        match self {
            Self::Text(text) => Some(text.clone()),
            Self::Number(n) => Some(table::number(*n)),
            Self::Bool(b) => Some(if *b { "TRUE" } else { "FALSE" }.into()),
            Self::Formula { text, value } => Some(format!("{} (={text})", table::number(*value))),
            Self::Empty => None,
        }
    }
}

/// A fill that makes a cell stand out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Color {
    Yellow,
    Orange,
    Red,
    Green,
    Blue,
    Gray,
}

impl Color {
    fn named(name: Option<&str>) -> Result<Self, String> {
        Ok(match name.map(|n| n.trim().to_lowercase()).as_deref() {
            None | Some("yellow") => Self::Yellow,
            Some("orange") => Self::Orange,
            Some("red") => Self::Red,
            Some("green") => Self::Green,
            Some("blue") => Self::Blue,
            Some("gray" | "grey") => Self::Gray,
            Some(other) => {
                return Err(format!(
                    "{other:?} is not a colour Trice marks with; use yellow, orange, red, green, blue or gray."
                ));
            }
        })
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Yellow => "yellow",
            Self::Orange => "orange",
            Self::Red => "red",
            Self::Green => "green",
            Self::Blue => "blue",
            Self::Gray => "gray",
        }
    }

    /// The fill as Excel writes it, ARGB.
    pub(crate) fn argb(self) -> &'static str {
        match self {
            Self::Yellow => "FFFFFF00",
            Self::Orange => "FFFFC000",
            Self::Red => "FFFF7C80",
            Self::Green => "FFA9D08E",
            Self::Blue => "FFBDD7EE",
            Self::Gray => "FFD9D9D9",
        }
    }
}

/// An edit, checked.
#[derive(Debug)]
pub(crate) enum Op {
    Append(Vec<Vec<Value>>),
    Set(Cell, Value),
    /// `formula` in `first`, filled to `last`.
    Formula {
        first: Cell,
        last: Cell,
        formula: Formula,
    },
    AddColumn {
        header: Option<String>,
        column: Option<u32>,
        values: Vec<Value>,
    },
    Mark(Vec<Cell>, Color),
}

/// Somewhere cells can be put and marked.
pub(crate) trait Grid {
    /// The first and last row that hold something and the last column,
    /// counted from 0; `None` when nothing is held.
    fn bounds(&self) -> Option<(u32, u32, u32)>;
    /// What `cell` holds, as a formula reads it.
    fn input(&self, cell: Cell) -> Input;
    /// Puts `value` into `cell`.
    fn put(&mut self, cell: Cell, value: &Value) -> Result<(), String>;
    /// Fills `cell`.
    fn mark(&mut self, cell: Cell, color: Color) -> Result<(), String>;
}

/// What a set of edits did, to say so and to check it afterwards.
#[derive(Debug, Default)]
pub(crate) struct Done {
    /// What each cell written holds now, the latest write last.
    pub written: Vec<(Cell, Value)>,
    /// What each cell marked is filled with.
    pub marked: Vec<(Cell, Color)>,
    /// The rows appended, first and last.
    pub appended: Option<(u32, u32)>,
    /// The columns added, by name.
    pub columns: Vec<String>,
    /// How many cells `set` wrote.
    pub set: usize,
    /// Each formula written, in words.
    pub formulas: Vec<String>,
    /// Each formula worked out again because it reads a changed cell, with
    /// what it comes to now, such as "D12 = 428.18".
    pub worked: Vec<String>,
    /// Each formula Trice could not work out again, whose value it cleared.
    pub cleared: Vec<String>,
}

fn parse(request: Request) -> Result<(Request, Vec<Op>), String> {
    if request.edits.is_empty() || request.edits.len() > MOST_EDITS {
        return Err(format!("Give 1 to {MOST_EDITS} edits."));
    }
    let mut ops = Vec::new();
    let mut cells = 0usize;
    for (n, edit) in request.edits.iter().enumerate() {
        let at = format!("edit {}", n + 1);
        ops.push(match edit {
            Edit::AppendRows { rows } => {
                let mut out = Vec::new();
                for row in rows {
                    if row.len() as u32 > MOST_COLUMNS {
                        return Err(format!("{at}: a row has at most {MOST_COLUMNS} cells."));
                    }
                    cells += row.len();
                    out.push(
                        row.iter()
                            .map(|v| Value::of(v, &at))
                            .collect::<Result<Vec<_>, _>>()?,
                    );
                }
                Op::Append(out)
            }
            Edit::Set { cell, value } => {
                cells += 1;
                Op::Set(Cell::parse(cell)?, Value::of(value, &at)?)
            }
            Edit::Formula { cell, formula } => {
                let (first, last) = match cell.split_once(':') {
                    Some((from, to)) => (Cell::parse(from)?, Cell::parse(to)?),
                    None => (Cell::parse(cell)?, Cell::parse(cell)?),
                };
                let (first, last) = (
                    Cell {
                        row: first.row.min(last.row),
                        column: first.column.min(last.column),
                    },
                    Cell {
                        row: first.row.max(last.row),
                        column: first.column.max(last.column),
                    },
                );
                let filled =
                    u64::from(last.row - first.row + 1) * u64::from(last.column - first.column + 1);
                cells = cells.saturating_add(usize::try_from(filled).unwrap_or(usize::MAX));
                let formula = Formula::parse(formula).map_err(|e| format!("{at}: {e}"))?;
                Op::Formula {
                    first,
                    last,
                    formula,
                }
            }
            Edit::AddColumn {
                header,
                column,
                values,
            } => {
                cells += values.len() + 1;
                let column = match column {
                    Some(name) => Some(
                        table::column_number(name.trim())
                            .ok_or_else(|| format!("{at}: {name:?} is not a column such as G."))?,
                    ),
                    None => None,
                };
                Op::AddColumn {
                    header: header.clone().filter(|h| !h.is_empty()),
                    column,
                    values: values
                        .iter()
                        .map(|v| Value::of(v, &at))
                        .collect::<Result<_, _>>()?,
                }
            }
            Edit::Mark {
                cells: marked,
                color,
            } => {
                cells += marked.len();
                Op::Mark(
                    marked
                        .iter()
                        .map(|c| Cell::parse(c))
                        .collect::<Result<_, _>>()?,
                    Color::named(color.as_deref())?,
                )
            }
        });
    }
    if cells > MOST_CELLS {
        return Err(format!(
            "One call writes at most {MOST_CELLS} cells; split it up."
        ));
    }
    Ok((request, ops))
}

/// Applies `ops` to `grid`.
pub(crate) fn apply(grid: &mut dyn Grid, ops: &[Op]) -> Result<Done, String> {
    let mut done = Done::default();
    let write = |grid: &mut dyn Grid, cell: Cell, value: Value, done: &mut Done| {
        grid.put(cell, &value)?;
        done.written.push((cell, value));
        Ok::<(), String>(())
    };
    for op in ops {
        match op {
            Op::Append(rows) => {
                let first = grid.bounds().map_or(1, |(_, last, _)| last + 1);
                let last = first + rows.len() as u32 - 1;
                if rows.is_empty() {
                    continue;
                }
                if last > MOST_ROWS {
                    return Err(format!("A spreadsheet has at most {MOST_ROWS} rows."));
                }
                for (n, row) in rows.iter().enumerate() {
                    for (column, value) in row.iter().enumerate() {
                        let cell = Cell {
                            row: first + n as u32,
                            column: column as u32,
                        };
                        write(grid, cell, value.clone(), &mut done)?;
                    }
                }
                done.appended = match done.appended {
                    Some((a, _)) => Some((a, last)),
                    None => Some((first, last)),
                };
            }
            Op::Set(cell, value) => {
                write(grid, *cell, value.clone(), &mut done)?;
                done.set += 1;
            }
            Op::Formula {
                first,
                last,
                formula,
            } => {
                // Cells past what the sheet holds are empty; the formulas
                // written here are read as they are written.
                let used = grid
                    .bounds()
                    .map_or((last.row, last.column), |(_, row, column)| {
                        (row.max(last.row), column.max(last.column))
                    });
                for row in first.row..=last.row {
                    for column in first.column..=last.column {
                        let cell = Cell { row, column };
                        let moved = formula
                            .moved(row - first.row, column - first.column)
                            .map_err(|e| format!("{}: ={} {e}", cell.name(), formula.text()))?;
                        let text = moved.text();
                        if moved.reads(cell) {
                            return Err(format!(
                                "{}: ={text} refers to its own cell; a total goes below or beside what it adds up.",
                                cell.name()
                            ));
                        }
                        let value = moved.value(&|at| grid.input(at), Some(used)).map_err(|e| {
                            format!("{}: ={text} cannot be worked out: {e}", cell.name())
                        })?;
                        write(grid, cell, Value::Formula { text, value }, &mut done)?;
                    }
                }
                done.formulas.push(match first == last {
                    true => match done.written.last() {
                        Some((_, Value::Formula { text, value })) => format!(
                            "put ={text} in {}, which comes to {}",
                            first.name(),
                            table::number(*value)
                        ),
                        _ => format!("put a formula in {}", first.name()),
                    },
                    false => format!(
                        "put ={} in {} and filled it to {}",
                        formula.text(),
                        first.name(),
                        last.name()
                    ),
                });
            }
            Op::AddColumn {
                header,
                column,
                values,
            } => {
                let (header_row, column) = match grid.bounds() {
                    Some((first, _, last)) => (first, column.unwrap_or(last + 1)),
                    None => (1, column.unwrap_or(0)),
                };
                if column >= MOST_COLUMNS {
                    return Err(format!("A spreadsheet has at most {MOST_COLUMNS} columns."));
                }
                if let Some(header) = header {
                    let cell = Cell {
                        row: header_row,
                        column,
                    };
                    write(grid, cell, Value::Text(header.clone()), &mut done)?;
                }
                for (n, value) in values.iter().enumerate() {
                    let cell = Cell {
                        row: header_row + 1 + n as u32,
                        column,
                    };
                    if cell.row > MOST_ROWS {
                        return Err(format!("A spreadsheet has at most {MOST_ROWS} rows."));
                    }
                    write(grid, cell, value.clone(), &mut done)?;
                }
                done.columns.push(table::column_name(column));
            }
            Op::Mark(cells, color) => {
                for cell in cells {
                    grid.mark(*cell, *color)?;
                    done.marked.push((*cell, *color));
                }
            }
        }
    }
    Ok(done)
}

/// A CSV file as rows of fields.
struct Csv {
    rows: Vec<Vec<String>>,
}

impl Grid for Csv {
    fn input(&self, cell: Cell) -> Input {
        let field = self
            .rows
            .get(cell.row as usize - 1)
            .and_then(|row| row.get(cell.column as usize))
            .map_or("", |field| field.trim());
        match field {
            "" => Input::Empty,
            "TRUE" => Input::Bool(true),
            "FALSE" => Input::Bool(false),
            _ => match field.parse::<f64>() {
                Ok(n) if n.is_finite() => Input::Number(n),
                // A number written another way, such as 1.234,56, would
                // be left out of a total without a word: say so instead.
                _ if field.bytes().any(|b| b.is_ascii_digit())
                    && field
                        .bytes()
                        .all(|b| b.is_ascii_digit() || b".,+- ".contains(&b)) =>
                {
                    Input::Unknown(format!(
                        "{} holds {field}, which Trice cannot read as one number for sure; write it as 1234.56.",
                        cell.name()
                    ))
                }
                _ => Input::Text,
            },
        }
    }

    fn bounds(&self) -> Option<(u32, u32, u32)> {
        let used = |row: &Vec<String>| row.iter().any(|f| !f.is_empty());
        let first = self.rows.iter().position(used)?;
        let last = self.rows.iter().rposition(used)?;
        let width = self
            .rows
            .iter()
            .filter_map(|row| row.iter().rposition(|f| !f.is_empty()))
            .max()?;
        Some((first as u32 + 1, last as u32 + 1, width as u32))
    }

    fn put(&mut self, cell: Cell, value: &Value) -> Result<(), String> {
        if cell.row > CSV_ROWS || cell.column >= CSV_COLUMNS {
            return Err(format!(
                "{} is outside what Trice writes to a CSV file ({CSV_ROWS} rows, {CSV_COLUMNS} columns).",
                cell.name()
            ));
        }
        let row = cell.row as usize - 1;
        if self.rows.len() <= row {
            self.rows.resize_with(row + 1, Vec::new);
        }
        let fields = &mut self.rows[row];
        if fields.len() <= cell.column as usize {
            fields.resize(cell.column as usize + 1, String::new());
        }
        fields[cell.column as usize] = value.csv();
        Ok(())
    }

    fn mark(&mut self, _: Cell, _: Color) -> Result<(), String> {
        Err(
            "A CSV file has no colours; put a note in a column of its own with add-column, \
             or use an XLSX file."
                .into(),
        )
    }
}

/// Changes the CSV text `text` by `ops`, keeping its separator, line ends
/// and byte order mark. Returns the new bytes.
fn change_csv(bytes: &[u8], ops: &[Op]) -> Result<(Vec<u8>, Done), String> {
    let bom = bytes.starts_with(b"\xEF\xBB\xBF");
    let text = decode(bytes);
    let delimiter = table::sniff_delimiter(&text);
    let end = if text.contains("\r\n") || text.is_empty() {
        "\r\n"
    } else {
        "\n"
    };
    let mut csv = Csv {
        rows: table::parse_csv(&text, delimiter),
    };
    let done = apply(&mut csv, ops)?;
    // Rows that grew are padded to the width of the file, as spreadsheets
    // write them.
    let width = csv.rows.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut csv.rows {
        row.resize(width, String::new());
    }
    let mut out = Vec::new();
    if bom {
        out.extend_from_slice(b"\xEF\xBB\xBF");
    }
    out.extend_from_slice(table::write_csv(&csv.rows, delimiter, end).as_bytes());
    // What was not asked to change must read back the same.
    let again = table::parse_csv(&decode(&out), delimiter);
    for (cell, value) in &done.written {
        let read = again
            .get(cell.row as usize - 1)
            .and_then(|row| row.get(cell.column as usize))
            .map_or("", String::as_str);
        if read != value.csv() {
            return Err(format!(
                "{} did not read back as written; nothing was changed.",
                cell.name()
            ));
        }
    }
    Ok((out, done))
}

/// What a finished edit says, in words.
/// `items` joined for a sentence, the first ten of them.
fn listed(items: &[String]) -> String {
    const MOST: usize = 10;
    let shown = items[..items.len().min(MOST)].join(", ");
    match items.len() > MOST {
        true => format!("{shown} and {} more", items.len() - MOST),
        false => shown,
    }
}

fn said(name: &str, sheet: Option<&str>, created: bool, replaced: bool, done: &Done) -> String {
    let mut parts = Vec::new();
    if let Some((first, last)) = done.appended {
        let rows = last - first + 1;
        let range = match last > first {
            true => format!("rows {first}-{last}"),
            false => format!("row {first}"),
        };
        parts.push(format!(
            "appended {rows} row{} ({range})",
            if rows == 1 { "" } else { "s" }
        ));
    }
    if done.set > 0 {
        let plural = if done.set == 1 { "" } else { "s" };
        parts.push(format!("set {} cell{plural}", done.set));
    }
    for column in &done.columns {
        parts.push(format!("added column {column}"));
    }
    parts.extend(done.formulas.iter().cloned());
    if sheet.is_none() && !done.formulas.is_empty() {
        parts.push("a CSV file keeps no formulas, so the cells hold what they come to".into());
    }
    if !done.worked.is_empty() {
        parts.push(format!(
            "worked out again the formulas that read the changed cells: {}",
            listed(&done.worked)
        ));
    }
    if !done.cleared.is_empty() {
        parts.push(format!(
            "cleared what {} came to, as Trice cannot work out {}; the app works {} out \
             again when it opens the file",
            listed(&done.cleared),
            if done.cleared.len() == 1 {
                "its formula"
            } else {
                "their formulas"
            },
            if done.cleared.len() == 1 {
                "it"
            } else {
                "them"
            },
        ));
    }
    if !done.marked.is_empty() {
        let mut colors: Vec<&str> = done.marked.iter().map(|(_, c)| c.name()).collect();
        colors.dedup();
        let n = done.marked.len();
        parts.push(format!(
            "marked {n} cell{} {}",
            if n == 1 { "" } else { "s" },
            colors.join("/")
        ));
    }
    let verb = match (created, replaced) {
        (true, true) => "Replaced",
        (true, false) => "Created",
        _ => "Changed",
    };
    let sheet = sheet.map_or(String::new(), |s| format!(", sheet {s:?}"));
    format!("{verb} {name}{sheet}: {}.", parts.join(", "))
}

/// What the file at `path` holds, to put it back: nothing if it is not
/// there. Where `starting_over` and the old file is too large to keep or
/// cannot be read, starting over cannot be undone, so the user decides
/// (ADR 0013); a no leaves everything as it was.
pub(crate) fn keep_old(
    path: &std::path::Path,
    name: &str,
    starting_over: bool,
    ask: &Ask,
    keep: u64,
) -> Result<Option<Vec<u8>>, String> {
    if !path.exists() {
        return Ok(None);
    }
    match files::read(path, keep.min(MOST_BYTES)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(why) if starting_over => {
            let consent = Consent {
                question: format!("Replace {name}?"),
                consequence: format!(
                    "Trice cannot keep a copy of what is in it ({why}), so this cannot be undone."
                ),
                act: "Replace file".into(),
                class: ActionClass::Irreversible,
                exact: None,
                outside: false,
                changeable: None,
                changed: Default::default(),
            };
            match ask(&consent) {
                true => Ok(None),
                false => Err(format!(
                    "The user chose not to replace {name}, so nothing was changed."
                )),
            }
        }
        Err(why) => Err(why),
    }
}

/// Does what `input`, JSON, asks of a spreadsheet, with `ask` for the one
/// case that cannot be undone, and returns what was said and the means to
/// put the file back.
pub(crate) fn run(
    folders: &Folders,
    input: &str,
    ask: &Ask,
    keep: u64,
) -> Result<(String, Option<Kept>), String> {
    let request: Request = serde_json::from_str(input).map_err(|e| {
        format!(
            "Expected {{\"path\": ..., \"edits\": [...]}} with edits whose op is append-rows, set, formula, add-column or mark: {e}"
        )
    })?;
    let (request, ops) = parse(request)?;
    let path = folders.resolve(&request.path, !request.new)?;
    let name = files::name(&path);
    let extension = files::extension(&path);
    if !matches!(extension.as_str(), "xlsx" | "xlsm" | "csv") {
        return Err(format!(
            "edit-spreadsheet changes .xlsx and .csv files; {name} is a .{extension} file."
        ));
    }
    let exists = path.exists();
    if request.new && exists && !request.replace {
        return Err(format!(
            "{name} already exists. Change what is in it with edits and no new, or say replace to start it over."
        ));
    }
    if !request.new && request.replace {
        return Err("replace goes with new: it starts the file over.".into());
    }
    let before = keep_old(&path, &name, request.new, ask, keep)?;
    let replaced = request.new && exists;
    let (bytes, done, sheet) = match extension.as_str() {
        "csv" => {
            let base = match request.new {
                true => Vec::new(),
                false => before.clone().unwrap_or_default(),
            };
            let (bytes, done) = change_csv(&base, &ops)?;
            (bytes, done, None)
        }
        _ => {
            let base = match request.new {
                true => xlsx::empty(request.sheet.as_deref().unwrap_or("Sheet1"))?,
                false => before.clone().unwrap_or_default(),
            };
            let target = request.sheet.clone().filter(|_| !request.new);
            let (bytes, done, sheet) =
                super::guarded(move || xlsx::change(&base, target.as_deref(), &ops))?;
            (bytes, done, Some(sheet))
        }
    };
    let kept = folders.save(&path, &bytes, before)?;
    let said = said(&name, sheet.as_deref(), request.new, replaced, &done);
    Ok((format!("{said}{}", kept.made()), Some(kept)))
}
