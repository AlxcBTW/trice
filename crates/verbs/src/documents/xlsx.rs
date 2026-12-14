//! Workbooks: a new one, and changes to an existing one that leave
//! everything else in it as it was, byte for byte.
//!
//! A workbook is a zip of XML parts. Changing a cell means changing the
//! sheet's part, and filling one means adding to the styles part. A formula
//! that reads a changed cell gets its value again, on any sheet, and where
//! Trice cannot work one out, the workbook part is marked for the app to
//! (ADR 0046). Every other part, with its charts, macros and tables, is
//! copied across without being opened. The parts are changed where the
//! edit reaches and nowhere else, then read back before the file is
//! written.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{Cursor, Write};
use std::ops::Range;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::docx::entry;
use super::edit::{Color, Done, Grid, Op, Value, apply};
use super::formula::{self, Area, Formula, Input};
use super::table::{self, Cell};
use super::xml::{self, Token, attr, escape, local, with_attr, without_attr};

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const DOC_RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A workbook with one empty sheet called `sheet`.
pub(crate) fn empty(sheet: &str) -> Result<Vec<u8>, String> {
    let name = sheet.trim();
    if name.is_empty()
        || name.chars().count() > 31
        || name.contains(['[', ']', ':', '*', '?', '/', '\\'])
        || name.starts_with('\'')
        || name.ends_with('\'')
    {
        return Err(format!(
            "{sheet:?} is not a sheet name: 1 to 31 characters, none of [ ] : * ? / \\."
        ));
    }
    let decl = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
    let parts: [(&str, String); 6] = [
        (
            "[Content_Types].xml",
            format!(
                r#"{decl}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#
            ),
        ),
        (
            "_rels/.rels",
            format!(
                r#"{decl}<Relationships xmlns="{RELS}"><Relationship Id="rId1" Type="{DOC_RELS}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"{decl}<workbook xmlns="{NS}" xmlns:r="{DOC_RELS}"><sheets><sheet name="{}" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
                escape(name)
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"{decl}<Relationships xmlns="{RELS}"><Relationship Id="rId1" Type="{DOC_RELS}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{DOC_RELS}/styles" Target="styles.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!(r#"{decl}<worksheet xmlns="{NS}"><sheetData/></worksheet>"#),
        ),
        (
            "xl/styles.xml",
            format!(
                r#"{decl}<styleSheet xmlns="{NS}"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#
            ),
        ),
    ];
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, text) in parts {
        out.start_file(name, options).map_err(zipped)?;
        out.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(out.finish().map_err(zipped)?.into_inner())
}

/// A zip of these parts, in this order, compressed.
pub(crate) fn pack(parts: &[(&str, String)]) -> Result<Vec<u8>, String> {
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, text) in parts {
        out.start_file(*name, options).map_err(zipped)?;
        out.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(out.finish().map_err(zipped)?.into_inner())
}

fn zipped(e: zip::result::ZipError) -> String {
    format!("the workbook could not be packed: {e}")
}

/// The sheets of the workbook `bytes` and the part each is kept in.
fn sheets(bytes: &[u8]) -> Result<Vec<(String, String)>, String> {
    let book = entry(bytes, "xl/workbook.xml")?;
    let rels = entry(bytes, "xl/_rels/workbook.xml.rels")?;
    let mut targets = HashMap::new();
    for token in xml::tokens(&rels) {
        if let Token::Open { name, attrs, .. } = token?
            && local(name) == "Relationship"
            && let (Some(id), Some(target)) = (attr(attrs, "Id"), attr(attrs, "Target"))
        {
            targets.insert(id, target);
        }
    }
    let mut found = Vec::new();
    for token in xml::tokens(&book) {
        let Token::Open { name, attrs, .. } = token? else {
            continue;
        };
        if local(name) != "sheet" {
            continue;
        }
        let id = xml::attributes(attrs)
            .into_iter()
            .find(|(key, _, _)| local(key) == "id")
            .map(|(_, _, value)| xml::unescape(&attrs[value]).into_owned());
        let (Some(sheet), Some(target)) = (attr(attrs, "name"), id.and_then(|id| targets.get(&id)))
        else {
            continue;
        };
        let path = match target.strip_prefix('/') {
            Some(absolute) => absolute.to_owned(),
            None => match target.strip_prefix("../") {
                Some(up) => up.to_owned(),
                None => format!("xl/{target}"),
            },
        };
        found.push((sheet, path));
    }
    match found.is_empty() {
        true => Err("it has no sheets".into()),
        false => Ok(found),
    }
}

/// One cell as the XML holds it.
#[derive(Debug, Clone)]
struct RawCell {
    xml: String,
    style: Option<u32>,
    /// Whether it holds a value or a formula.
    used: bool,
    formula: bool,
}

/// One row: its opening tag, which has no `/` at its end, and its cells.
#[derive(Debug, Clone)]
struct Row {
    open: String,
    cells: BTreeMap<u32, RawCell>,
}

/// A sheet's XML, with its rows taken apart and everything around them
/// kept as it was.
#[derive(Debug)]
struct SheetXml {
    head: String,
    tail: String,
    rows: BTreeMap<u32, Row>,
}

impl SheetXml {
    fn parse(text: &str) -> Result<Self, String> {
        let toks: Vec<Token> = xml::tokens(text).collect::<Result<_, _>>()?;
        let at = toks
            .iter()
            .position(|t| matches!(t, Token::Open { name, .. } if local(name) == "sheetData"))
            .ok_or("the sheet has no sheetData")?;
        let Token::Open {
            name, empty, span, ..
        } = &toks[at]
        else {
            unreachable!("found as an open tag")
        };
        if name.contains(':') {
            return Err("the sheet uses prefixed names, which Trice does not change".into());
        }
        let head = text[..span.start].to_owned();
        let mut rows = BTreeMap::new();
        if *empty {
            return Ok(Self {
                head,
                tail: text[span.end..].to_owned(),
                rows,
            });
        }
        let (mut i, mut next_row) = (at + 1, 1);
        let tail = loop {
            match toks.get(i).ok_or("the sheet's data is not closed")? {
                Token::Close { name, span } if local(name) == "sheetData" => {
                    break text[span.end..].to_owned();
                }
                Token::Open {
                    name,
                    attrs,
                    empty,
                    span,
                } if local(name) == "row" => {
                    let number = attr(attrs, "r")
                        .and_then(|r| r.parse::<u32>().ok())
                        .unwrap_or(next_row);
                    next_row = number + 1;
                    let mut open = text[span.clone()].to_owned();
                    if *empty {
                        open.truncate(open.len() - 2);
                        open.push('>');
                    }
                    let mut cells = BTreeMap::new();
                    i += 1;
                    let mut next_column = 0;
                    loop {
                        if *empty {
                            break;
                        }
                        match toks.get(i).ok_or("a row is not closed")? {
                            Token::Close { name, .. } if local(name) == "row" => {
                                i += 1;
                                break;
                            }
                            Token::Open {
                                name,
                                attrs,
                                empty,
                                span,
                            } if local(name) == "c" => {
                                let column = attr(attrs, "r")
                                    .and_then(|r| Cell::parse(&r).ok())
                                    .map_or(next_column, |cell| cell.column);
                                next_column = column + 1;
                                let (mut used, mut formula) = (false, false);
                                let mut end = span.end;
                                i += 1;
                                if !*empty {
                                    loop {
                                        match toks.get(i).ok_or("a cell is not closed")? {
                                            Token::Close { name, span } if local(name) == "c" => {
                                                end = span.end;
                                                i += 1;
                                                break;
                                            }
                                            Token::Open { name, .. } => {
                                                match local(name) {
                                                    "v" | "is" => used = true,
                                                    "f" => (used, formula) = (true, true),
                                                    _ => {}
                                                }
                                                i += 1;
                                            }
                                            _ => i += 1,
                                        }
                                    }
                                }
                                cells.insert(
                                    column,
                                    RawCell {
                                        xml: text[span.start..end].to_owned(),
                                        style: attr(attrs, "s").and_then(|s| s.parse().ok()),
                                        used,
                                        formula,
                                    },
                                );
                            }
                            _ => i += 1,
                        }
                    }
                    if rows.insert(number, Row { open, cells }).is_some() {
                        return Err(format!("row {number} is there twice"));
                    }
                }
                _ => i += 1,
            }
        };
        Ok(Self { head, tail, rows })
    }

    /// The sheet's XML again.
    fn xml(&self) -> String {
        let mut out = String::with_capacity(self.head.len() + self.tail.len() + 1024);
        out.push_str(&self.head_with_dimension());
        out.push_str("<sheetData>");
        for row in self.rows.values() {
            out.push_str(&row.open);
            for cell in row.cells.values() {
                out.push_str(&cell.xml);
            }
            out.push_str("</row>");
        }
        out.push_str("</sheetData>");
        out.push_str(&self.tail);
        out
    }

    /// The head with its `dimension` set to the cells there are.
    fn head_with_dimension(&self) -> String {
        let dimension = xml::tokens(&self.head).find_map(|token| match token {
            Ok(Token::Open { name, span, .. }) if local(name) == "dimension" => Some(span),
            _ => None,
        });
        let Some(span) = dimension else {
            return self.head.clone();
        };
        let cells = self
            .rows
            .iter()
            .flat_map(|(row, r)| r.cells.keys().map(move |c| (*row, *c)));
        let (mut first, mut last) = ((u32::MAX, u32::MAX), (0, 0));
        for (row, column) in cells {
            first = (first.0.min(row), first.1.min(column));
            last = (last.0.max(row), last.1.max(column));
        }
        let reference = match first.0 == u32::MAX {
            true => "A1".to_owned(),
            false => format!(
                "{}:{}",
                Cell {
                    row: first.0,
                    column: first.1
                }
                .name(),
                Cell {
                    row: last.0,
                    column: last.1
                }
                .name()
            ),
        };
        let tag = format!("<dimension ref=\"{reference}\"/>");
        format!(
            "{}{}{}",
            &self.head[..span.start],
            tag,
            &self.head[span.end..]
        )
    }

    /// What `cell` holds, as a formula reads it.
    fn input(&self, cell: Cell) -> Input {
        let Some(raw) = self.cell(cell) else {
            return Input::Empty;
        };
        let toks: Vec<Token> = xml::tokens(&raw.xml).filter_map(Result::ok).collect();
        let mut kind = None;
        let mut value = None;
        for (at, tok) in toks.iter().enumerate() {
            match tok {
                Token::Open { name, attrs, .. } if local(name) == "c" => kind = attr(attrs, "t"),
                Token::Open {
                    name, empty: false, ..
                } if local(name) == "v" => {
                    if let Some(Token::Text { raw, .. }) = toks.get(at + 1) {
                        value = Some(xml::unescape(raw).trim().to_owned());
                    }
                }
                _ => {}
            }
        }
        let value = value.filter(|v| !v.is_empty());
        let name = cell.name();
        match (kind.as_deref(), value) {
            (Some("s" | "inlineStr" | "str"), _) => Input::Text,
            (_, None) if raw.formula => Input::Unknown(format!(
                "{name} holds a formula whose value the file does not keep yet; open and save it in the app first."
            )),
            (_, None) => Input::Empty,
            (Some("b"), Some(v)) => Input::Bool(v == "1"),
            (Some("e"), Some(v)) => Input::Unknown(format!("{name} holds the error {v}.")),
            (None | Some("n"), Some(v)) => match v.parse::<f64>() {
                Ok(n) if n.is_finite() => Input::Number(n),
                _ => Input::Unknown(format!("{name} holds {v:?}, which is not a number.")),
            },
            (Some(_), Some(_)) => {
                Input::Unknown(format!("{name} holds a value Trice cannot count with."))
            }
        }
    }

    /// The first and last row that hold something and the last column.
    fn bounds(&self) -> Option<(u32, u32, u32)> {
        let mut found: Option<(u32, u32, u32)> = None;
        for (row, r) in &self.rows {
            let Some(last) = r.cells.iter().rev().find(|(_, c)| c.used).map(|(c, _)| *c) else {
                continue;
            };
            found = Some(match found {
                None => (*row, *row, last),
                Some((first, _, width)) => (first, *row, width.max(last)),
            });
        }
        found
    }

    /// Gives the formula in `cell` the value `value`, or none; whether its
    /// XML changed.
    fn give(&mut self, cell: Cell, value: Option<f64>) -> bool {
        let raw = self
            .rows
            .get_mut(&cell.row)
            .and_then(|row| row.cells.get_mut(&cell.column));
        match raw.and_then(|raw| Some((valued(&raw.xml, value)?, raw))) {
            Some((xml, raw)) if xml != raw.xml => {
                raw.xml = xml;
                true
            }
            _ => false,
        }
    }

    fn cell(&self, cell: Cell) -> Option<&RawCell> {
        self.rows.get(&cell.row)?.cells.get(&cell.column)
    }

    /// The row `number`, made if it is not there, ready to be changed.
    fn row_mut(&mut self, number: u32) -> &mut Row {
        let row = self.rows.entry(number).or_insert_with(|| Row {
            open: format!("<row r=\"{number}\">"),
            cells: BTreeMap::new(),
        });
        // The row's span of columns is a hint that no longer holds.
        row.open = without_attr(&row.open, "spans");
        row
    }
}

/// How a number goes into a cell.
fn number_xml(value: f64) -> String {
    if value.abs() >= 1e15 || (value != 0.0 && value.abs() < 1e-6) {
        format!("{value:e}")
    } else {
        table::number(value)
    }
}

/// The styles part: where its fills and cell formats are, and what is to
/// be added to them.
#[derive(Debug)]
struct Styles {
    xml: String,
    /// The `fills` tag, where it closes, and each fill.
    fills: Section,
    /// The `cellXfs` tag, where it closes, and each format.
    xfs: Section,
    new_fills: Vec<String>,
    new_xfs: Vec<String>,
    fill_ids: HashMap<Color, u32>,
    xf_ids: HashMap<(u32, Color), u32>,
}

/// A list in the styles part.
#[derive(Debug, Default)]
struct Section {
    open: Range<usize>,
    close: usize,
    items: Vec<Range<usize>>,
}

impl Styles {
    fn parse(text: &str) -> Result<Self, String> {
        let unusual =
            || "the workbook's styles are unusual, so Trice cannot mark cells in it".to_owned();
        let mut fills = Section::default();
        let mut xfs = Section::default();
        // Which list is open, and where the item being read began.
        let (mut inside, mut item) = (None, None::<usize>);
        for token in xml::tokens(text) {
            match token? {
                Token::Open {
                    name, empty, span, ..
                } => match (local(name), inside) {
                    ("fills", None) => {
                        fills.open = span.clone();
                        inside = Some("fills");
                    }
                    ("cellXfs", None) => {
                        xfs.open = span.clone();
                        inside = Some("cellXfs");
                    }
                    ("fill", Some("fills")) | ("xf", Some("cellXfs")) => {
                        let target = if inside == Some("fills") {
                            &mut fills
                        } else {
                            &mut xfs
                        };
                        match empty {
                            true => target.items.push(span),
                            false => item = Some(span.start),
                        }
                    }
                    _ => {}
                },
                Token::Close { name, span } => match (local(name), inside) {
                    ("fills", Some("fills")) => {
                        fills.close = span.start;
                        inside = None;
                    }
                    ("cellXfs", Some("cellXfs")) => {
                        xfs.close = span.start;
                        inside = None;
                    }
                    ("fill", Some("fills")) | ("xf", Some("cellXfs")) => {
                        if let Some(start) = item.take() {
                            let target = if inside == Some("fills") {
                                &mut fills
                            } else {
                                &mut xfs
                            };
                            target.items.push(start..span.end);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        if fills.close == 0 || xfs.close == 0 || xfs.items.is_empty() {
            return Err(unusual());
        }
        Ok(Self {
            xml: text.to_owned(),
            fills,
            xfs,
            new_fills: Vec::new(),
            new_xfs: Vec::new(),
            fill_ids: HashMap::new(),
            xf_ids: HashMap::new(),
        })
    }

    /// The format that is format `base` with the fill `color`.
    fn filled(&mut self, base: u32, color: Color) -> Result<u32, String> {
        if let Some(id) = self.xf_ids.get(&(base, color)) {
            return Ok(*id);
        }
        let fill = match self.fill_ids.get(&color) {
            Some(id) => *id,
            None => {
                let id = (self.fills.items.len() + self.new_fills.len()) as u32;
                self.new_fills.push(format!(
                    "<fill><patternFill patternType=\"solid\"><fgColor rgb=\"{}\"/><bgColor indexed=\"64\"/></patternFill></fill>",
                    color.argb()
                ));
                self.fill_ids.insert(color, id);
                id
            }
        };
        let range = self.xfs.items.get(base as usize).ok_or_else(|| {
            format!("the cell has a format, {base}, that the workbook does not have")
        })?;
        let raw = &self.xml[range.clone()];
        let first = xml::tokens(raw)
            .next()
            .and_then(Result::ok)
            .and_then(|token| match token {
                Token::Open { span, .. } => Some(span),
                _ => None,
            })
            .ok_or("a format of the workbook is unreadable")?;
        let tag = with_attr(
            &with_attr(&raw[first.clone()], "fillId", &fill.to_string()),
            "applyFill",
            "1",
        );
        let id = (self.xfs.items.len() + self.new_xfs.len()) as u32;
        self.new_xfs.push(format!("{tag}{}", &raw[first.end..]));
        self.xf_ids.insert((base, color), id);
        Ok(id)
    }

    /// The styles part again, with what was added.
    fn xml(&self) -> String {
        if self.new_fills.is_empty() && self.new_xfs.is_empty() {
            return self.xml.clone();
        }
        // Back to front, so the places stay where they were.
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        for (section, added) in [(&self.xfs, &self.new_xfs), (&self.fills, &self.new_fills)] {
            if added.is_empty() {
                continue;
            }
            let tag = &self.xml[section.open.clone()];
            let count = (section.items.len() + added.len()).to_string();
            edits.push((section.close..section.close, added.concat()));
            edits.push((section.open.clone(), with_attr(tag, "count", &count)));
        }
        edits.sort_by_key(|(range, _)| std::cmp::Reverse((range.start, range.end)));
        let mut out = self.xml.clone();
        for (range, text) in edits {
            out.replace_range(range, &text);
        }
        out
    }

    /// The fill colour of format `xf` in the styles part `text`.
    fn fill_of(text: &str, xf: u32) -> Option<String> {
        let styles = Self::parse(text).ok()?;
        let raw = &text[styles.xfs.items.get(xf as usize)?.clone()];
        let tag = xml::tokens(raw).next()?.ok()?;
        let Token::Open { attrs, .. } = tag else {
            return None;
        };
        let id = attr(attrs, "fillId")?.parse::<usize>().ok()?;
        let fill = &text[styles.fills.items.get(id)?.clone()];
        let at = fill.find("rgb=\"")? + 5;
        Some(fill[at..at + fill[at..].find('"')?].to_owned())
    }
}

/// A sheet being changed.
struct SheetGrid {
    sheet: SheetXml,
    styles: Option<Styles>,
}

impl Grid for SheetGrid {
    fn input(&self, cell: Cell) -> Input {
        self.sheet.input(cell)
    }

    fn bounds(&self) -> Option<(u32, u32, u32)> {
        self.sheet.bounds()
    }

    fn put(&mut self, cell: Cell, value: &Value) -> Result<(), String> {
        let existing = self.sheet.cell(cell).cloned();
        if existing.as_ref().is_some_and(|c| c.formula) {
            return Err(format!(
                "{} holds a formula, and Trice does not write over formulas.",
                cell.name()
            ));
        }
        let style = existing.and_then(|c| c.style);
        let s = style.map_or(String::new(), |s| format!(" s=\"{s}\""));
        let name = cell.name();
        let xml = match value {
            Value::Empty => match style {
                Some(_) => format!("<c r=\"{name}\"{s}/>"),
                None => {
                    if let Some(row) = self.sheet.rows.get_mut(&cell.row) {
                        row.cells.remove(&cell.column);
                    }
                    return Ok(());
                }
            },
            Value::Text(text) => format!(
                "<c r=\"{name}\"{s} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                escape(text)
            ),
            Value::Number(n) => format!("<c r=\"{name}\"{s}><v>{}</v></c>", number_xml(*n)),
            Value::Bool(b) => format!("<c r=\"{name}\"{s} t=\"b\"><v>{}</v></c>", u8::from(*b)),
            Value::Formula { text, value } => format!(
                "<c r=\"{name}\"{s}><f>{}</f><v>{}</v></c>",
                escape(text),
                number_xml(*value)
            ),
        };
        let used = *value != Value::Empty;
        let formula = matches!(value, Value::Formula { .. });
        self.sheet.row_mut(cell.row).cells.insert(
            cell.column,
            RawCell {
                xml,
                style,
                used,
                formula,
            },
        );
        Ok(())
    }

    fn mark(&mut self, cell: Cell, color: Color) -> Result<(), String> {
        let styles = self
            .styles
            .as_mut()
            .ok_or("the workbook has no styles Trice can add a fill to")?;
        let existing = self.sheet.cell(cell).cloned();
        let base = existing.as_ref().and_then(|c| c.style).unwrap_or(0);
        let style = styles.filled(base, color)?;
        let raw = match existing {
            Some(existing) => {
                let first = xml::tokens(&existing.xml).next().and_then(Result::ok);
                let Some(Token::Open { span, .. }) = first else {
                    return Err(format!("{} is unreadable", cell.name()));
                };
                let tag = with_attr(&existing.xml[span.clone()], "s", &style.to_string());
                RawCell {
                    xml: format!("{tag}{}", &existing.xml[span.end..]),
                    style: Some(style),
                    ..existing
                }
            }
            None => RawCell {
                xml: format!("<c r=\"{}\" s=\"{style}\"/>", cell.name()),
                style: Some(style),
                used: false,
                formula: false,
            },
        };
        self.sheet.row_mut(cell.row).cells.insert(cell.column, raw);
        Ok(())
    }
}

/// A formula in one of a workbook's sheets.
struct Held {
    sheet: usize,
    cell: Cell,
    /// The cells it may read, each on a sheet by its place in the
    /// workbook; `None` when nothing bounds them.
    reach: Option<Vec<(usize, Area)>>,
    /// The formula, where Trice can work it out.
    formula: Option<Formula>,
}

/// The `<f>` of a cell: what follows its name, and its text.
fn formula_of(xml: &str) -> Option<(String, String)> {
    let toks: Vec<Token> = xml::tokens(xml).filter_map(Result::ok).collect();
    let at = toks
        .iter()
        .position(|t| matches!(t, Token::Open { name, .. } if local(name) == "f"))?;
    let Token::Open { attrs, empty, .. } = &toks[at] else {
        return None;
    };
    let text = match (empty, toks.get(at + 1)) {
        (false, Some(Token::Text { raw, .. })) => xml::unescape(raw).into_owned(),
        _ => String::new(),
    };
    Some((attrs.to_string(), text))
}

/// Every formula in `sheets`, which are called `names`.
fn formulas(sheets: &[Option<SheetXml>], names: &[String]) -> Vec<Held> {
    let place = |name: &str| names.iter().position(|n| n.eq_ignore_ascii_case(name));
    let mut held = Vec::new();
    for (s, sheet) in sheets.iter().enumerate() {
        let Some(sheet) = sheet else {
            continue;
        };
        let mut found = Vec::new();
        let mut groups: HashMap<String, (Cell, String)> = HashMap::new();
        for (row, r) in &sheet.rows {
            for (column, raw) in r.cells.iter().filter(|(_, raw)| raw.formula) {
                let Some((attrs, text)) = formula_of(&raw.xml) else {
                    continue;
                };
                let cell = Cell {
                    row: *row,
                    column: *column,
                };
                let (kind, group) = (attr(&attrs, "t"), attr(&attrs, "si"));
                if let (Some("shared"), Some(group), false) =
                    (kind.as_deref(), &group, text.is_empty())
                {
                    groups.insert(group.clone(), (cell, text.clone()));
                }
                found.push((cell, kind, group, text));
            }
        }
        for (cell, kind, group, text) in found {
            // A shared formula is written once, where its group starts, and
            // moves along from there as a fill does.
            let (text, moved) = match (kind.as_deref(), text.is_empty()) {
                (Some("shared"), true) => match group.and_then(|g| groups.get(&g)) {
                    Some((from, text)) if from.row <= cell.row && from.column <= cell.column => (
                        text.clone(),
                        Some((cell.row - from.row, cell.column - from.column)),
                    ),
                    _ => (String::new(), None),
                },
                _ => (text, Some((0, 0))),
            };
            let reach = match (kind.as_deref(), moved) {
                (Some("dataTable"), _) | (_, None) => None,
                (_, Some((rows, columns))) => formula::reach(&text).map(|areas| {
                    areas
                        .into_iter()
                        .filter_map(|area| {
                            let on = match &area.sheet {
                                None => s,
                                Some(name) => place(name)?,
                            };
                            // Moved along, it may read as far as it moved.
                            let last = Cell {
                                row: (area.last.row + rows).min(table::MOST_ROWS),
                                column: (area.last.column + columns).min(table::MOST_COLUMNS - 1),
                            };
                            Some((on, Area { last, ..area }))
                        })
                        .collect()
                }),
            };
            let formula = match (kind.as_deref(), moved) {
                (None | Some("normal" | "shared"), Some((rows, columns))) if !text.is_empty() => {
                    Formula::parse(&text)
                        .and_then(|f| f.moved(rows, columns))
                        .ok()
                }
                _ => None,
            };
            held.push(Held {
                sheet: s,
                cell,
                reach,
                formula,
            });
        }
    }
    held
}

/// What settling a workbook's formulas did.
#[derive(Debug, Default)]
struct Settled {
    /// The formulas worked out again whose values changed, with their new ones.
    worked: Vec<(usize, Cell, f64)>,
    /// The formulas Trice could not work out, whose values it cleared.
    cleared: Vec<(usize, Cell)>,
    /// The sheets whose XML changed.
    sheets: BTreeSet<usize>,
}

/// The most checks of what formulas read; past them every formula is taken
/// to read what changed, and none is worked out.
const MOST_CHECKS: u64 = 20_000_000;

/// Works out again every formula in `sheets` that reads one of the
/// `changed` cells of the sheet `edited`, directly or through other
/// formulas, so that no formula keeps a value from before the change. One
/// that Trice cannot work out loses its value instead, for the app to work
/// out when it opens the file (ADR 0046).
fn settle(
    sheets: &mut [Option<SheetXml>],
    names: &[String],
    edited: usize,
    changed: &[Cell],
) -> Settled {
    let held = formulas(sheets, names);
    let mut hit: HashSet<(usize, Cell)> = changed.iter().map(|c| (edited, *c)).collect();
    let mut queue: Vec<(usize, Cell)> = hit.iter().copied().collect();
    let mut affected = vec![false; held.len()];
    let mut checks = 0u64;
    while let Some((s, cell)) = queue.pop() {
        for (k, h) in held.iter().enumerate() {
            if affected[k] {
                continue;
            }
            checks += 1;
            let reads = checks > MOST_CHECKS
                || match &h.reach {
                    None => true,
                    Some(areas) => areas.iter().any(|(on, area)| *on == s && area.holds(cell)),
                };
            if reads {
                affected[k] = true;
                if hit.insert((h.sheet, h.cell)) {
                    queue.push((h.sheet, h.cell));
                }
            }
        }
    }
    let nodes: Vec<&Held> = held
        .iter()
        .zip(&affected)
        .filter(|(_, a)| **a)
        .map(|(h, _)| h)
        .collect();
    let at: HashMap<(usize, Cell), usize> = nodes
        .iter()
        .enumerate()
        .map(|(n, h)| ((h.sheet, h.cell), n))
        .collect();
    // Each formula is worked out after those it reads.
    let mut waits = vec![0usize; nodes.len()];
    let mut readers: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    for (n, h) in nodes.iter().enumerate() {
        let mut reads = BTreeSet::new();
        for (on, area) in h.reach.iter().flatten() {
            let size = u64::from(area.last.row - area.first.row + 1)
                * u64::from(area.last.column - area.first.column + 1);
            if size <= nodes.len() as u64 {
                checks += size;
                for row in area.first.row..=area.last.row {
                    for column in area.first.column..=area.last.column {
                        if let Some(&m) = at.get(&(*on, Cell { row, column })) {
                            reads.insert(m);
                        }
                    }
                }
            } else {
                checks += nodes.len() as u64;
                for (m, other) in nodes.iter().enumerate() {
                    if other.sheet == *on && area.holds(other.cell) {
                        reads.insert(m);
                    }
                }
            }
        }
        waits[n] = reads.len();
        for m in reads {
            readers[m].push(n);
        }
    }
    if checks > MOST_CHECKS {
        waits.fill(usize::MAX);
    }
    let bounds: Vec<Option<(u32, u32)>> = sheets
        .iter()
        .map(|s| s.as_ref()?.bounds().map(|(_, last, width)| (last, width)))
        .collect();
    let mut settled = Settled::default();
    let mut ready: Vec<usize> = (0..nodes.len()).filter(|&n| waits[n] == 0).collect();
    let mut done = vec![false; nodes.len()];
    let mut give = |sheets: &mut [Option<SheetXml>], h: &Held, value: Option<f64>| {
        let Some(sheet) = sheets[h.sheet].as_mut() else {
            return;
        };
        let before = sheet.input(h.cell);
        if sheet.give(h.cell, value) {
            settled.sheets.insert(h.sheet);
        }
        match value {
            Some(v) if before != Input::Number(v) => settled.worked.push((h.sheet, h.cell, v)),
            Some(_) => {}
            None => settled.cleared.push((h.sheet, h.cell)),
        }
    };
    while let Some(n) = ready.pop() {
        done[n] = true;
        let h = nodes[n];
        let value = match (&h.formula, sheets[h.sheet].as_ref()) {
            (Some(formula), Some(sheet)) => formula
                .value(&|cell| sheet.input(cell), bounds[h.sheet])
                .ok(),
            _ => None,
        };
        give(sheets, h, value);
        for &m in &readers[n] {
            waits[m] -= 1;
            if waits[m] == 0 {
                ready.push(m);
            }
        }
    }
    // What is left reads itself, through other formulas or directly.
    for (n, h) in nodes.iter().enumerate() {
        if !done[n] {
            give(sheets, h, None);
        }
    }
    settled
}

/// The formula cell `xml` with the value `value`, or with none.
fn valued(xml: &str, value: Option<f64>) -> Option<String> {
    let toks: Vec<Token> = xml::tokens(xml).collect::<Result<_, _>>().ok()?;
    let Some(Token::Open {
        span: open,
        empty: false,
        ..
    }) = toks.first()
    else {
        return None;
    };
    let mut out = without_attr(&xml[open.clone()], "t");
    let mut child = |name: &str, part: &str| match name {
        "v" => {}
        "f" => {
            out.push_str(part);
            if let Some(value) = value {
                out.push_str(&format!("<v>{}</v>", number_xml(value)));
            }
        }
        _ => out.push_str(part),
    };
    let (mut depth, mut start, mut name) = (0usize, 0usize, "");
    for tok in &toks[1..] {
        match tok {
            Token::Open {
                name: n,
                empty: true,
                span,
                ..
            } if depth == 0 => child(local(n), &xml[span.clone()]),
            Token::Open { name: n, span, .. } if depth == 0 => {
                (depth, start, name) = (1, span.start, local(n));
            }
            Token::Open { empty: false, .. } => depth += 1,
            Token::Close { span, .. } if depth == 1 => {
                child(name, &xml[start..span.end]);
                depth = 0;
            }
            Token::Close { span, .. } if depth == 0 => {
                drop(child);
                out.push_str(&xml[span.clone()]);
                return Some(out);
            }
            Token::Close { .. } => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The workbook part `text`, marked for the app to work out every formula
/// when it next opens the file.
fn calculated_on_load(text: &str) -> Option<String> {
    let toks: Vec<Token> = xml::tokens(text).collect::<Result<_, _>>().ok()?;
    let calc = toks.iter().find_map(|t| match t {
        Token::Open { name, span, .. } if local(name) == "calcPr" => Some(span.clone()),
        _ => None,
    });
    if let Some(span) = calc {
        let tag = with_attr(&text[span.clone()], "fullCalcOnLoad", "1");
        return Some(format!("{}{tag}{}", &text[..span.start], &text[span.end..]));
    }
    // calcPr comes after these, in this order, when they are there.
    let mut after = None;
    for tok in &toks {
        match tok {
            Token::Open {
                name,
                empty: true,
                span,
                ..
            }
            | Token::Close { name, span }
                if matches!(
                    local(name),
                    "sheets" | "functionGroups" | "externalReferences" | "definedNames"
                ) =>
            {
                let prefix = name.rsplit_once(':').map_or("", |(p, _)| p);
                after = Some((span.end, prefix));
            }
            _ => {}
        }
    }
    let (at, prefix) = after?;
    let tag = match prefix.is_empty() {
        true => "calcPr".to_owned(),
        false => format!("{prefix}:calcPr"),
    };
    Some(format!(
        "{}<{tag} fullCalcOnLoad=\"1\"/>{}",
        &text[..at],
        &text[at..]
    ))
}

/// Changes the workbook `bytes` by `ops`, in the sheet called `sheet` or
/// else the first one, and returns the new workbook, what was done and the
/// sheet's name. The result is read back, and an edit that does not read
/// back as asked is an error, so nothing wrong is ever written.
pub(crate) fn change(
    bytes: &[u8],
    sheet: Option<&str>,
    ops: &[Op],
) -> Result<(Vec<u8>, Done, String), String> {
    let all = sheets(bytes)?;
    let (name, path) = match sheet.map(str::trim).filter(|s| !s.is_empty()) {
        None => all[0].clone(),
        Some(wanted) => all
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
            .or_else(|| {
                wanted
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| all.get(n.checked_sub(1)?))
            })
            .cloned()
            .ok_or_else(|| {
                let names: Vec<String> = all.iter().map(|(n, _)| format!("{n:?}")).collect();
                format!(
                    "there is no sheet {wanted:?}; the sheets are {}. Trice cannot add a sheet \
                     to a workbook: add it in the app first",
                    names.join(", ")
                )
            })?,
    };
    let wants_fill = ops.iter().any(|op| matches!(op, Op::Mark(..)));
    let styles = match wants_fill {
        true => Some(Styles::parse(&entry(bytes, "xl/styles.xml")?)?),
        false => None,
    };
    let mut grid = SheetGrid {
        sheet: SheetXml::parse(&entry(bytes, &path)?)?,
        styles,
    };
    let mut done = apply(&mut grid, ops)?;
    let SheetGrid { sheet, styles } = grid;

    // Every formula that reads what changed is worked out again, on this
    // sheet and on the others.
    let mut changes = HashMap::new();
    let edited = all.iter().position(|(_, p)| *p == path).unwrap_or(0);
    let names: Vec<String> = all.iter().map(|(name, _)| name.clone()).collect();
    let mut book: Vec<Option<SheetXml>> = Vec::with_capacity(all.len());
    let mut unread = false;
    for (at, (_, part)) in all.iter().enumerate() {
        if at == edited {
            book.push(None);
            continue;
        }
        let text = entry(bytes, part).unwrap_or_default();
        let parsed = SheetXml::parse(&text).ok();
        // A sheet Trice cannot take apart may hold formulas that read this one.
        unread |= parsed.is_none() && text.contains("<f");
        book.push(parsed);
    }
    book[edited] = Some(sheet);
    let changed: Vec<Cell> = done.written.iter().map(|(cell, _)| *cell).collect();
    let settled = match changed.is_empty() {
        true => Settled::default(),
        false => settle(&mut book, &names, edited, &changed),
    };
    let place = |s: usize, cell: Cell| match s == edited {
        true => cell.name(),
        false => format!("{}!{}", names[s], cell.name()),
    };
    for (s, cell, value) in &settled.worked {
        if *s == edited {
            for (written, held) in done.written.iter_mut() {
                if let (true, Value::Formula { value: old, .. }) = (written == cell, held) {
                    *old = *value;
                }
            }
        }
        done.worked
            .push(format!("{} = {}", place(*s, *cell), table::number(*value)));
    }
    done.cleared = settled
        .cleared
        .iter()
        .map(|(s, cell)| place(*s, *cell))
        .collect();
    for s in settled.sheets.iter().filter(|s| **s != edited) {
        if let Some(sheet) = &book[*s] {
            changes.insert(all[*s].1.clone(), sheet.xml().into_bytes());
        }
    }
    if !settled.cleared.is_empty() || (unread && !changed.is_empty()) {
        let marked = entry(bytes, "xl/workbook.xml")
            .ok()
            .and_then(|text| calculated_on_load(&text));
        if let Some(marked) = marked {
            changes.insert("xl/workbook.xml".to_owned(), marked.into_bytes());
        }
    }
    let Some(sheet) = book.swap_remove(edited) else {
        return Err("the sheet was lost while it was changed; nothing was changed".into());
    };
    changes.insert(path.clone(), sheet.xml().into_bytes());
    let new_styles = styles.as_ref().map(Styles::xml);
    if let Some(styles) = &new_styles {
        changes.insert("xl/styles.xml".to_owned(), styles.clone().into_bytes());
    }
    let out = rewrite(bytes, &changes)?;

    // Read it back: what was written is there, and what was marked has
    // its fill.
    let read = table::sheets_of(&out)
        .map_err(|e| format!("the changed workbook does not open ({e}); nothing was changed"))?;
    let read = read
        .into_iter()
        .find(|s| s.name == name)
        .ok_or("the changed workbook lost the sheet; nothing was changed")?;
    let found: HashMap<(u32, u32), &str> = read
        .cells
        .iter()
        .map(|(row, column, text)| ((*row, *column), text.as_str()))
        .collect();
    let mut last: HashMap<Cell, &Value> = HashMap::new();
    for (cell, value) in &done.written {
        last.insert(*cell, value);
    }
    // A formula whose value was cleared is the app's to work out.
    for (s, cell) in &settled.cleared {
        if *s == edited {
            last.remove(cell);
        }
    }
    for (cell, value) in last {
        let there = found.get(&(cell.row, cell.column)).copied();
        if there != value.shown().as_deref() {
            return Err(format!(
                "{} did not read back as written; nothing was changed.",
                cell.name()
            ));
        }
    }
    if let (Some(styles), true) = (&new_styles, !done.marked.is_empty()) {
        let again = SheetXml::parse(&String::from_utf8_lossy(&changes[&path]))?;
        for (cell, color) in &done.marked {
            let xf = again.cell(*cell).and_then(|c| c.style);
            let fill = xf.and_then(|xf| Styles::fill_of(styles, xf));
            if fill.as_deref() != Some(color.argb()) {
                return Err(format!(
                    "{} did not take its fill; nothing was changed.",
                    cell.name()
                ));
            }
        }
    }
    Ok((out, done, name))
}

/// The zip `bytes` with the parts in `changes` replaced and all others
/// copied across as they were.
fn rewrite(bytes: &[u8], changes: &HashMap<String, Vec<u8>>) -> Result<Vec<u8>, String> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(zipped)?;
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for at in 0..zip.len() {
        let file = zip.by_index_raw(at).map_err(zipped)?;
        let name = file.name().map_err(zipped)?.into_owned();
        match changes.get(&name) {
            Some(new) => {
                drop(file);
                out.start_file(name, options).map_err(zipped)?;
                out.write_all(new).map_err(|e| e.to_string())?;
            }
            None => out.raw_copy_file(file).map_err(zipped)?,
        }
    }
    Ok(out.finish().map_err(zipped)?.into_inner())
}
