//! The text of a Word document, and a small one to write.

use std::io::{Cursor, Read};

use super::Part;
use super::xml::{self, Token, attr, local, unescape};

/// The most bytes of XML Trice unpacks from one part of an Office file.
pub(crate) const MOST_XML: u64 = 64 << 20;

/// The text of the part `name` of the zip `bytes`, unpacked up to
/// [`MOST_XML`].
pub(crate) fn entry(bytes: &[u8], name: &str) -> Result<String, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("it is not an Office file Trice can open: {e}"))?;
    let file = zip
        .by_name(name)
        .map_err(|_| format!("it has no {name}, so it is not the kind of file it says"))?;
    let mut text = String::new();
    file.take(MOST_XML + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("{name} cannot be read: {e}"))?;
    match text.len() as u64 > MOST_XML {
        true => Err(format!("{name} is too large to read")),
        false => Ok(text),
    }
}

/// The paragraphs and tables of the Word document `bytes`, as one part.
pub(crate) fn document(bytes: &[u8]) -> Result<Vec<Part>, String> {
    let lines = paragraphs(&entry(bytes, "word/document.xml")?)?;
    Ok(vec![Part {
        label: "the document".into(),
        name: "document".into(),
        number: 1,
        extent: format!("{} paragraphs", lines.len()),
        lines: (1..).zip(lines).collect(),
        hidden: false,
    }])
}

/// One table being read: its finished cells in this row, and the text of
/// the cell being read.
#[derive(Default)]
struct Table {
    cells: Vec<String>,
    cell: String,
}

/// The lines of the Word XML `xml`: a paragraph a line, headings with
/// `#`, list items with `-`, and a table row a line of `| a | b |`.
fn paragraphs(xml: &str) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    let mut tables: Vec<Table> = Vec::new();
    let mut text = String::new();
    let (mut prefix, mut in_text) = (String::new(), false);
    for token in xml::tokens(xml) {
        match token? {
            Token::Open {
                name, attrs, empty, ..
            } => match local(name) {
                "p" => {
                    text.clear();
                    prefix.clear();
                }
                "pStyle" => {
                    let style = attr(attrs, "w:val").unwrap_or_default().to_lowercase();
                    let level = style
                        .strip_prefix("heading")
                        .and_then(|n| n.trim().parse::<usize>().ok());
                    match (level, style.as_str()) {
                        (Some(level), _) => prefix = format!("{} ", "#".repeat(level.clamp(1, 6))),
                        (None, "title") => prefix = "# ".into(),
                        _ => {}
                    }
                }
                "numPr" => prefix = "- ".into(),
                "tab" => text.push('\t'),
                "br" | "cr" => text.push(' '),
                "tbl" => tables.push(Table::default()),
                "tc" => {
                    if let Some(table) = tables.last_mut() {
                        table.cell.clear();
                    }
                }
                "t" => in_text = !empty,
                _ => {}
            },
            Token::Close { name, .. } => match local(name) {
                "t" => in_text = false,
                "p" => {
                    let paragraph = text.trim().to_owned();
                    match tables.last_mut() {
                        Some(table) => {
                            if !paragraph.is_empty() {
                                if !table.cell.is_empty() {
                                    table.cell.push(' ');
                                }
                                table.cell.push_str(&paragraph);
                            }
                        }
                        None if paragraph.is_empty() => lines.push(String::new()),
                        None => lines.push(format!("{prefix}{paragraph}")),
                    }
                }
                "tc" => {
                    if let Some(table) = tables.last_mut() {
                        let cell = std::mem::take(&mut table.cell);
                        table.cells.push(cell);
                    }
                }
                "tr" => {
                    if let Some(table) = tables.last_mut() {
                        let row = format!("| {} |", std::mem::take(&mut table.cells).join(" | "));
                        match tables.len() {
                            1 => lines.push(row),
                            // A table inside a cell reads as that cell's text.
                            _ => {
                                let outer = tables.len() - 2;
                                let cell = &mut tables[outer].cell;
                                if !cell.is_empty() {
                                    cell.push(' ');
                                }
                                cell.push_str(&row);
                            }
                        }
                    }
                }
                "tbl" => {
                    tables.pop();
                }
                _ => {}
            },
            Token::Text { raw, .. } if in_text => text.push_str(&unescape(raw)),
            _ => {}
        }
    }
    // Paragraphs that hold nothing are the document's spacing.
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        let blank = line.is_empty();
        if blank && out.last().is_none_or(String::is_empty) {
            continue;
        }
        out.push(if blank { String::new() } else { line });
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_headings_lists_and_tables_read_as_lines() {
        let xml = r#"<w:document xmlns:w="x"><w:body>
            <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Lease &amp; terms</w:t></w:r></w:p>
            <w:p><w:r><w:t xml:space="preserve">Rent is </w:t></w:r><w:r><w:t>900</w:t></w:r></w:p>
            <w:p></w:p><w:p></w:p>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t>Pay by the 3rd</w:t></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Item</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Date</w:t></w:r></w:p></w:tc></w:tr>
            <w:tr><w:tc><w:p><w:r><w:t>Notice</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>2027-03-31</w:t></w:r><w:r><w:tab/><w:t>!</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            </w:body></w:document>"#;
        assert_eq!(
            paragraphs(xml).unwrap(),
            [
                "# Lease & terms",
                "Rent is 900",
                "",
                "- Pay by the 3rd",
                "| Item | Date |",
                "| Notice | 2027-03-31\t! |"
            ]
        );
    }
}
