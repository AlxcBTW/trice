//! Workbooks: a new one, and changes to an existing one that leave
//! everything else in it as it was, byte for byte.
//!
//! A workbook is a zip of XML parts. Changing a cell means changing the
//! sheet's part, and filling one means adding to the styles part; every
//! other part, with its charts, macros, tables and formulas, is copied
//! across without being opened. The sheet and styles parts are changed
//! where the edit is and nowhere else, then read back before the file is
//! written.

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Write};
use std::ops::Range;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::docx::entry;
use super::edit::{Color, Done, Grid, Op, Value, apply};
use super::formula::Input;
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
        let Some(raw) = self.sheet.cell(cell) else {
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

    fn bounds(&self) -> Option<(u32, u32, u32)> {
        let mut found: Option<(u32, u32, u32)> = None;
        for (row, r) in &self.sheet.rows {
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
    let done = apply(&mut grid, ops)?;

    let mut changes = HashMap::new();
    changes.insert(path.clone(), grid.sheet.xml().into_bytes());
    let new_styles = grid.styles.as_ref().map(Styles::xml);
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
