//! Writing documents: plain text and Markdown as they are, and a Word
//! document or a PDF made from simple Markdown. Like a spreadsheet change,
//! a write keeps what the file held, and a Word file or a PDF is read back
//! first.

use serde::Deserialize;

use super::edit::keep_old;
use super::files::{self, Folders, Kept};
use super::xml::escape;
use super::{docx, typeset, xlsx};
use crate::Ask;

/// The most characters one document holds.
const MOST_TEXT: usize = 200_000;

/// What one call asks for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    path: String,
    text: String,
    #[serde(default)]
    replace: bool,
}

/// One block of a Word document or a PDF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Block {
    Heading(usize, String),
    Paragraph(String),
    Bullet(String),
    /// An item and the list it belongs to, counted from 0.
    Numbered(String, usize),
    Table(Vec<Vec<String>>),
}

/// Which columns of a table hold figures, to be set at the right edge of
/// their cells so that digits line up: those whose filled cells below the
/// header all are figures, such as "41,94", "-3", "1.234,56 €" or "12 %".
/// Dates are not, as they line up already.
pub(super) fn figures(rows: &[Vec<String>]) -> Vec<bool> {
    let columns = rows.first().map_or(0, Vec::len);
    (0..columns)
        .map(|c| {
            let mut filled = rows
                .iter()
                .skip(1)
                .filter_map(|row| row.get(c))
                .map(|cell| cell.trim())
                .filter(|cell| !cell.is_empty())
                .peekable();
            filled.peek().is_some() && filled.all(|cell| figure(cell) && !date(cell))
        })
        .collect()
}

/// Whether `cell` is a number, with the signs, separators and units that
/// figures carry.
fn figure(cell: &str) -> bool {
    cell.chars().any(|c| c.is_ascii_digit())
        && cell
            .chars()
            .all(|c| c.is_ascii_digit() || " .,'+-−%€$£¥()\u{a0}\u{202f}".contains(c))
}

/// Whether `cell` is a date such as 02.12.2026, 2026-12-14 or 12/2/26.
fn date(cell: &str) -> bool {
    let parts: Vec<&str> = cell.split(['.', '-', '/']).collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 4 && p.chars().all(|c| c.is_ascii_digit()))
        && parts[1].len() <= 2
}

/// The blocks of `text`, one paragraph a line.
fn blocks(text: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut lists = 0;
    let mut in_numbers = false;
    let mut lines = text.lines().map(str::trim).peekable();
    while let Some(line) = lines.next() {
        if line.is_empty() {
            in_numbers = false;
            continue;
        }
        let hashes = line.chars().take_while(|c| *c == '#').count();
        let heading = line[hashes..].strip_prefix(' ').map(str::trim);
        let numbered = {
            let digits = line.chars().take_while(char::is_ascii_digit).count();
            let rest = &line[digits..];
            (digits > 0 && digits < 4)
                .then(|| {
                    rest.strip_prefix(['.', ')'])
                        .and_then(|r| r.strip_prefix(' '))
                })
                .flatten()
        };
        let bullet = ["- ", "* ", "• "].iter().find_map(|m| line.strip_prefix(m));
        if hashes > 0 && heading.is_some_and(|h| !h.is_empty()) {
            out.push(Block::Heading(
                hashes.min(3),
                heading.unwrap_or_default().to_owned(),
            ));
            in_numbers = false;
        } else if let Some(item) = bullet {
            out.push(Block::Bullet(item.trim().to_owned()));
            in_numbers = false;
        } else if let Some(item) = numbered {
            if !in_numbers {
                lists += 1;
                in_numbers = true;
            }
            out.push(Block::Numbered(item.trim().to_owned(), lists - 1));
        } else if line.starts_with('|') {
            let mut rows = vec![cells(line)];
            while let Some(next) = lines.next_if(|l| l.starts_with('|')) {
                rows.push(cells(next));
            }
            rows.retain(|row| !row.iter().all(|c| separator(c)));
            let width = rows.iter().map(Vec::len).max().unwrap_or(0);
            for row in &mut rows {
                row.resize(width, String::new());
            }
            if width > 0 {
                out.push(Block::Table(rows));
            }
            in_numbers = false;
        } else {
            out.push(Block::Paragraph(line.to_owned()));
            in_numbers = false;
        }
    }
    out
}

/// The cells of a table line such as `| a | b |`.
fn cells(line: &str) -> Vec<String> {
    let inner = line.trim().trim_start_matches('|');
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    inner.split('|').map(|c| c.trim().to_owned()).collect()
}

/// Whether `cell` is the dashes under a table's header, as in `:---:`.
fn separator(cell: &str) -> bool {
    let dashes = cell.trim_matches(':');
    !dashes.is_empty() && dashes.chars().all(|c| c == '-') && cell.contains('-')
}

/// The lines reading the Word file back should give for `blocks`.
fn expected(blocks: &[Block]) -> Vec<String> {
    let mut out = Vec::new();
    for block in blocks {
        match block {
            Block::Heading(level, text) => out.push(format!("{} {text}", "#".repeat(*level))),
            Block::Paragraph(text) => out.push(text.clone()),
            Block::Bullet(text) | Block::Numbered(text, _) => out.push(format!("- {text}")),
            Block::Table(rows) => out.extend(rows.iter().map(|r| format!("| {} |", r.join(" | ")))),
        }
    }
    out
}

fn run_xml(text: &str, bold: bool) -> String {
    let props = if bold { "<w:rPr><w:b/></w:rPr>" } else { "" };
    format!(
        "<w:r>{props}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
        escape(text)
    )
}

fn paragraph_xml(style: Option<&str>, list: Option<usize>, text: &str, bold: bool) -> String {
    let mut props = String::new();
    if let Some(style) = style {
        props.push_str(&format!("<w:pStyle w:val=\"{style}\"/>"));
    }
    if let Some(id) = list {
        props.push_str(&format!(
            "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{id}\"/></w:numPr>"
        ));
    }
    let props = if props.is_empty() {
        props
    } else {
        format!("<w:pPr>{props}</w:pPr>")
    };
    format!("<w:p>{props}{}</w:p>", run_xml(text, bold))
}

/// A table cell's paragraph, at the cell's right edge for a figure.
fn cell_xml(text: &str, bold: bool, right: bool) -> String {
    let props = if right {
        "<w:pPr><w:jc w:val=\"right\"/></w:pPr>"
    } else {
        ""
    };
    format!("<w:p>{props}{}</w:p>", run_xml(text, bold))
}

/// The Word file for `blocks`.
fn docx_bytes(blocks: &[Block]) -> Result<Vec<u8>, String> {
    let mut body = String::new();
    let mut lists = 0;
    for block in blocks {
        match block {
            Block::Heading(level, text) => {
                body.push_str(&paragraph_xml(
                    Some(&format!("Heading{level}")),
                    None,
                    text,
                    false,
                ));
            }
            Block::Paragraph(text) => body.push_str(&paragraph_xml(None, None, text, false)),
            // Bullets are list 1; numbered lists are 2 and up, each its own
            // so each starts at 1.
            Block::Bullet(text) => {
                body.push_str(&paragraph_xml(Some("ListParagraph"), Some(1), text, false))
            }
            Block::Numbered(text, list) => {
                lists = lists.max(list + 1);
                body.push_str(&paragraph_xml(
                    Some("ListParagraph"),
                    Some(list + 2),
                    text,
                    false,
                ));
            }
            Block::Table(rows) => {
                let width = rows.first().map_or(1, Vec::len);
                let right = figures(rows);
                body.push_str("<w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>");
                body.push_str(&"<w:gridCol w:w=\"2000\"/>".repeat(width));
                body.push_str("</w:tblGrid>");
                for (n, row) in rows.iter().enumerate() {
                    body.push_str("<w:tr>");
                    for (cell, &right) in row.iter().zip(&right) {
                        body.push_str("<w:tc><w:tcPr><w:tcW w:w=\"0\" w:type=\"auto\"/></w:tcPr>");
                        body.push_str(&cell_xml(cell, n == 0, right));
                        body.push_str("</w:tc>");
                    }
                    body.push_str("</w:tr>");
                }
                // Word wants a paragraph after a table.
                body.push_str("</w:tbl><w:p/>");
            }
        }
    }
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let pkg = "http://schemas.openxmlformats.org/package/2006/relationships";
    let decl = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
    let document = format!(
        "{decl}<w:document xmlns:w=\"{w}\"><w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1417\" w:right=\"1417\" w:bottom=\"1417\" w:left=\"1417\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let style = |id: &str, name: &str, size: u32, before: u32| {
        format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before=\"{before}\" w:after=\"120\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"{size}\"/></w:rPr></w:style>"
        )
    };
    let styles = format!(
        "{decl}<w:styles xmlns:w=\"{w}\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:cs=\"Calibri\"/><w:sz w:val=\"22\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"120\" w:line=\"264\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>{}{}{}<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:spacing w:after=\"40\"/><w:ind w:left=\"720\"/></w:pPr></w:style><w:style w:type=\"table\" w:styleId=\"TableGrid\"><w:name w:val=\"Table Grid\"/><w:tblPr><w:tblBorders><w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"808080\"/><w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"808080\"/><w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"808080\"/><w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"808080\"/><w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"808080\"/><w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"808080\"/></w:tblBorders><w:tblCellMar><w:left w:w=\"100\" w:type=\"dxa\"/><w:right w:w=\"100\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style></w:styles>",
        style("Heading1", "heading 1", 32, 240),
        style("Heading2", "heading 2", 28, 200),
        style("Heading3", "heading 3", 24, 160),
    );
    let mut numbering = format!(
        "{decl}<w:numbering xmlns:w=\"{w}\"><w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{2022}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum><w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"hybridMultilevel\"/><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>"
    );
    for list in 0..lists {
        numbering.push_str(&format!(
            "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>",
            list + 2
        ));
    }
    numbering.push_str("</w:numbering>");
    let types = format!(
        "{decl}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/></Types>"
    );
    let root = format!(
        "{decl}<Relationships xmlns=\"{pkg}\"><Relationship Id=\"rId1\" Type=\"{rel}/officeDocument\" Target=\"word/document.xml\"/></Relationships>"
    );
    let doc_rels = format!(
        "{decl}<Relationships xmlns=\"{pkg}\"><Relationship Id=\"rId1\" Type=\"{rel}/styles\" Target=\"styles.xml\"/><Relationship Id=\"rId2\" Type=\"{rel}/numbering\" Target=\"numbering.xml\"/></Relationships>"
    );
    xlsx::pack(&[
        ("[Content_Types].xml", types),
        ("_rels/.rels", root),
        ("word/document.xml", document),
        ("word/_rels/document.xml.rels", doc_rels),
        ("word/styles.xml", styles),
        ("word/numbering.xml", numbering),
    ])
}

/// Says what a Word document holds, in counts.
fn counts(blocks: &[Block]) -> String {
    let n = |f: fn(&Block) -> bool| blocks.iter().filter(|b| f(b)).count();
    let mut parts = Vec::new();
    for (count, what) in [
        (n(|b| matches!(b, Block::Heading(..))), "heading"),
        (n(|b| matches!(b, Block::Paragraph(_))), "paragraph"),
        (
            n(|b| matches!(b, Block::Bullet(_) | Block::Numbered(..))),
            "list item",
        ),
        (n(|b| matches!(b, Block::Table(_))), "table"),
    ] {
        if count > 0 {
            parts.push(format!(
                "{count} {what}{}",
                if count == 1 { "" } else { "s" }
            ));
        }
    }
    parts.join(", ")
}

/// Writes the document `input`, JSON, asks for, and returns what was said
/// and the means to put the file back.
pub(crate) fn run(
    folders: &Folders,
    input: &str,
    ask: &Ask,
    keep: u64,
) -> Result<(String, Option<Kept>), String> {
    let request: Request = serde_json::from_str(input)
        .map_err(|e| format!("Expected {{\"path\": ..., \"text\": ..., \"replace\": ...}}: {e}"))?;
    if request.text.trim().is_empty() || request.text.chars().count() > MOST_TEXT {
        return Err(format!("Give a text of 1 to {MOST_TEXT} characters."));
    }
    let path = folders.resolve(&request.path, false)?;
    let name = files::name(&path);
    let extension = files::extension(&path);
    if !matches!(
        extension.as_str(),
        "txt" | "md" | "markdown" | "docx" | "pdf"
    ) {
        return Err(format!(
            "write-document writes .txt, .md, .docx and .pdf files; {name} is a .{extension} file."
        ));
    }
    let exists = path.exists();
    if exists && !request.replace {
        return Err(format!(
            "{name} already exists. Say replace to write over it; what it holds is kept so the user can undo."
        ));
    }
    let (bytes, what) = match extension.as_str() {
        "docx" => {
            let blocks = blocks(&request.text);
            if blocks.is_empty() {
                return Err("There is nothing to write.".into());
            }
            let bytes = docx_bytes(&blocks)?;
            // Read it back: the file must say what was asked.
            let want: Vec<String> = expected(&blocks);
            let back = super::guarded({
                let bytes = bytes.clone();
                move || docx::document(&bytes)
            })?;
            let got: Vec<String> = back
                .iter()
                .flat_map(|part| part.lines.iter().map(|(_, l)| l.clone()))
                .filter(|l| !l.is_empty())
                .collect();
            if got
                != want
                    .into_iter()
                    .filter(|l| !l.is_empty())
                    .collect::<Vec<_>>()
            {
                return Err(format!(
                    "{name} did not read back as written; nothing was written."
                ));
            }
            (bytes, counts(&blocks))
        }
        "pdf" => {
            let blocks = blocks(&request.text);
            if blocks.is_empty() {
                return Err("There is nothing to write.".into());
            }
            (typeset::pdf(&blocks, &name)?, counts(&blocks))
        }
        _ => {
            // Exactly the text asked for: "only the number" means no added newline.
            let text = request.text.replace("\r\n", "\n");
            let lines = text.lines().count();
            (
                text.into_bytes(),
                format!("{lines} line{}", if lines == 1 { "" } else { "s" }),
            )
        }
    };
    let before = keep_old(&path, &name, true, ask, keep)?;
    let kept = folders.save(&path, &bytes, before)?;
    let verb = if exists { "Replaced" } else { "Created" };
    let made = kept.made();
    Ok((format!("{verb} {name}: {what}.{made}"), Some(kept)))
}
