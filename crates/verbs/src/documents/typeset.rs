//! A PDF made from the blocks of simple Markdown: A4 pages set in
//! Helvetica in the WinAnsi encoding, fonts every PDF reader has, so none
//! is embedded and only what that encoding holds can be shown. The file
//! is read back before it is handed over.

use std::fmt::Write as _;

use super::write::{Block, figures};

/// An A4 page, in points.
const PAGE: (f32, f32) = (595.28, 841.89);
/// The margin on every side.
const MARGIN: f32 = 64.0;
/// How far a list item's text sits past its marker.
const INDENT: f32 = 18.0;
/// The room inside a table cell, across and down.
const PAD: (f32, f32) = (5.0, 4.0);

/// How text is set: its face, its size and the height of its lines.
#[derive(Clone, Copy)]
struct Style {
    bold: bool,
    size: f32,
    leading: f32,
}

const BODY: Style = Style {
    bold: false,
    size: 11.0,
    leading: 15.5,
};
const CELL: Style = Style {
    bold: false,
    size: 10.0,
    leading: 13.5,
};
const HEADER: Style = Style { bold: true, ..CELL };

fn heading(level: usize) -> Style {
    let (size, leading) = match level {
        1 => (20.0, 25.0),
        2 => (15.0, 19.5),
        _ => (12.5, 16.5),
    };
    Style {
        bold: true,
        size,
        leading,
    }
}

/// The PDF `blocks` make, read back to hold what they say. Signs the
/// fonts lack but have a plain form of, such as a minus, are set in that
/// form; other text the fonts cannot show is refused rather than left out.
pub(super) fn pdf(blocks: &[Block], name: &str) -> Result<Vec<u8>, String> {
    let blocks: Vec<Block> = blocks.iter().map(plain).collect();
    let blocks = blocks.as_slice();
    let unshown = unshown(blocks);
    if !unshown.is_empty() {
        let shown: Vec<String> = unshown.iter().take(5).map(|c| format!("“{c}”")).collect();
        return Err(format!(
            "A PDF from Trice shows Latin letters only, as English, German or French \
             use, so {} cannot be in {name}. Write a .docx instead, or leave them out.",
            shown.join(", ")
        ));
    }
    let mut pages = Pages::new();
    let mut previous: Option<&Block> = None;
    let mut number = (usize::MAX, 0);
    for block in blocks {
        pages.gap(gap(previous, block));
        match block {
            Block::Heading(level, text) => {
                let style = heading(*level);
                let lines = wrap(&encode(text), style, width());
                // A heading stays with the first lines under it.
                pages.room(lines.len() as f32 * style.leading + 2.0 * BODY.leading);
                pages.lines(MARGIN, style, &lines);
            }
            Block::Paragraph(text) => {
                pages.lines(MARGIN, BODY, &wrap(&encode(text), BODY, width()))
            }
            Block::Bullet(text) => pages.item(b"\x95", text),
            Block::Numbered(text, list) => {
                number = match number {
                    (at, n) if at == *list => (at, n + 1),
                    _ => (*list, 1),
                };
                pages.item(format!("{}.", number.1).as_bytes(), text);
            }
            Block::Table(rows) => pages.table(rows)?,
        }
        previous = Some(block);
    }
    let bytes = assemble(&pages.finish(), title(blocks));
    let want = shown(blocks);
    let back = super::guarded({
        let bytes = bytes.clone();
        move || super::pdf::pages(&bytes)
    })?;
    let got: String = back
        .iter()
        .flat_map(|page| page.lines.iter().map(|(_, line)| line.as_str()))
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace())
        .collect();
    if got != want {
        return Err(format!(
            "{name} did not read back as written; nothing was written."
        ));
    }
    Ok(bytes)
}

/// The room between `previous` and `next`.
fn gap(previous: Option<&Block>, next: &Block) -> f32 {
    let item = |b: &Block| matches!(b, Block::Bullet(_) | Block::Numbered(..));
    match (previous, next) {
        (None, _) => 0.0,
        (_, Block::Heading(1, _)) => 22.0,
        (_, Block::Heading(2, _)) => 16.0,
        (_, Block::Heading(..)) => 12.0,
        (Some(Block::Heading(..)), _) => 6.0,
        (Some(before), next) if item(before) && item(next) => 3.0,
        _ => 9.0,
    }
}

/// The pages set so far, and where the next line goes on the last one.
struct Pages {
    done: Vec<String>,
    page: String,
    y: f32,
    fresh: bool,
}

impl Pages {
    fn new() -> Self {
        Self {
            done: Vec::new(),
            page: String::new(),
            y: PAGE.1 - MARGIN,
            fresh: true,
        }
    }

    /// Moves down by `gap`, unless at the top of a page.
    fn gap(&mut self, gap: f32) {
        if !self.fresh {
            self.y -= gap;
        }
    }

    /// Starts a new page unless `height` still fits on this one.
    fn room(&mut self, height: f32) {
        if !self.fresh && self.y - height < MARGIN {
            self.done.push(std::mem::take(&mut self.page));
            self.y = PAGE.1 - MARGIN;
            self.fresh = true;
        }
    }

    /// Sets `bytes` with the left of its first letter at `x` and the top
    /// of its line at `top`.
    fn text(&mut self, x: f32, top: f32, style: Style, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let baseline = top - (style.leading - style.size) / 2.0 - 0.75 * style.size;
        let font = if style.bold { 2 } else { 1 };
        let _ = writeln!(
            self.page,
            "BT /F{font} {} Tf {x:.2} {baseline:.2} Td {} Tj ET",
            style.size,
            literal(bytes)
        );
    }

    /// Sets `lines` one under the other, starting at `x`.
    fn lines(&mut self, x: f32, style: Style, lines: &[Vec<u8>]) {
        for line in lines {
            self.room(style.leading);
            self.text(x, self.y, style, line);
            self.y -= style.leading;
            self.fresh = false;
        }
    }

    /// Sets a list item: its marker, and its text indented past it.
    fn item(&mut self, marker: &[u8], text: &str) {
        let lines = wrap(&encode(text), BODY, width() - INDENT);
        self.room(BODY.leading);
        self.text(MARGIN, self.y, BODY, marker);
        self.lines(MARGIN + INDENT, BODY, &lines);
    }

    /// Sets a table across the page, its first row as the header, its
    /// columns as wide as what they hold asks.
    fn table(&mut self, rows: &[Vec<String>]) -> Result<(), String> {
        let style = |r: usize| if r == 0 { HEADER } else { CELL };
        let columns = rows.first().map_or(0, Vec::len);
        let natural: Vec<f32> = (0..columns)
            .map(|c| {
                let widest = rows
                    .iter()
                    .enumerate()
                    .map(|(r, row)| measure(&encode(&row[c]), style(r)))
                    .fold(0.0, f32::max);
                widest.clamp(24.0, width()) + 2.0 * PAD.0
            })
            .collect();
        let total: f32 = natural.iter().sum();
        let widths: Vec<f32> = natural.iter().map(|w| w * width() / total).collect();
        let right = figures(rows);
        for (r, row) in rows.iter().enumerate() {
            let style = style(r);
            let cells: Vec<Vec<Vec<u8>>> = row
                .iter()
                .zip(&widths)
                .map(|(cell, w)| wrap(&encode(cell), style, w - 2.0 * PAD.0))
                .collect();
            let most = cells.iter().map(Vec::len).max().unwrap_or(1);
            let height = most as f32 * style.leading + 2.0 * PAD.1;
            if height > PAGE.1 - 2.0 * MARGIN {
                return Err(
                    "A table row is too long for one page; write it as paragraphs instead.".into(),
                );
            }
            self.room(height);
            let (top, bottom) = (self.y, self.y - height);
            if r == 0 {
                let _ = writeln!(
                    self.page,
                    "0.94 g {MARGIN:.2} {bottom:.2} {:.2} {height:.2} re f 0 g",
                    width()
                );
            }
            let mut x = MARGIN;
            for ((cell, w), &right) in cells.iter().zip(&widths).zip(&right) {
                for (i, line) in cell.iter().enumerate() {
                    let at = match right {
                        true => x + w - PAD.0 - measure(line, style),
                        false => x + PAD.0,
                    };
                    self.text(at, top - PAD.1 - i as f32 * style.leading, style, line);
                }
                x += w;
            }
            let _ = write!(
                self.page,
                "0.5 w 0.7 G {MARGIN:.2} {bottom:.2} {:.2} {height:.2} re",
                width()
            );
            let mut x = MARGIN;
            for w in &widths[..widths.len().saturating_sub(1)] {
                x += w;
                let _ = write!(self.page, " {x:.2} {bottom:.2} m {x:.2} {top:.2} l");
            }
            let _ = writeln!(self.page, " S 0 G");
            self.y = bottom;
            self.fresh = false;
        }
        Ok(())
    }

    /// The pages' contents, the last one with them.
    fn finish(mut self) -> Vec<String> {
        if !self.page.is_empty() || self.done.is_empty() {
            self.done.push(self.page);
        }
        self.done
    }
}

/// The width text may take on a page.
fn width() -> f32 {
    PAGE.0 - 2.0 * MARGIN
}

/// `bytes` broken into lines no wider than `width`: at spaces, and inside
/// a word only where the word alone is wider.
fn wrap(bytes: &[u8], style: Style, width: f32) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    let mut line: Vec<u8> = Vec::new();
    for mut word in bytes.split(|b| *b == b' ').filter(|w| !w.is_empty()) {
        loop {
            let with = match line.is_empty() {
                true => measure(word, style),
                false => measure(&line, style) + measure(b" ", style) + measure(word, style),
            };
            if with <= width {
                if !line.is_empty() {
                    line.push(b' ');
                }
                line.extend_from_slice(word);
                break;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                continue;
            }
            let mut fits = 0;
            while fits < word.len() && measure(&word[..=fits], style) <= width {
                fits += 1;
            }
            let fits = fits.max(1);
            lines.push(word[..fits].to_vec());
            word = &word[fits..];
            if word.is_empty() {
                break;
            }
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// How wide `bytes` are when set in `style`.
fn measure(bytes: &[u8], style: Style) -> f32 {
    let widths = if style.bold { &BOLD } else { &REGULAR };
    let thousandths: u32 = bytes
        .iter()
        .map(|b| u32::from(widths[usize::from(b.saturating_sub(32))]))
        .sum();
    thousandths as f32 * style.size / 1000.0
}

/// `block` with the signs the fonts lack in the plain form they have.
fn plain(block: &Block) -> Block {
    let text = |text: &str| -> String {
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            match c {
                '\u{2212}' | '\u{2010}' | '\u{2011}' => out.push('-'),
                '\u{2002}'..='\u{200A}' | '\u{202F}' | '\u{205F}' => out.push(' '),
                '\u{200B}' | '\u{2060}' | '\u{FEFF}' => {}
                '\u{2192}' => out.push_str("->"),
                '\u{2190}' => out.push_str("<-"),
                '\u{2264}' => out.push_str("<="),
                '\u{2265}' => out.push_str(">="),
                '\u{2248}' => out.push('~'),
                c => out.push(c),
            }
        }
        out
    };
    match block {
        Block::Heading(level, t) => Block::Heading(*level, text(t)),
        Block::Paragraph(t) => Block::Paragraph(text(t)),
        Block::Bullet(t) => Block::Bullet(text(t)),
        Block::Numbered(t, list) => Block::Numbered(text(t), *list),
        Block::Table(rows) => Block::Table(
            rows.iter()
                .map(|row| row.iter().map(|cell| text(cell)).collect())
                .collect(),
        ),
    }
}

/// The WinAnsi code of `c`, where it has a glyph.
fn code(c: char) -> Option<u8> {
    if c.is_control() {
        return None;
    }
    let mut buffer = [0; 4];
    let (bytes, _, unmappable) = encoding_rs::WINDOWS_1252.encode(c.encode_utf8(&mut buffer));
    match (&*bytes, unmappable) {
        ([byte], false) if *byte >= 32 => Some(*byte),
        _ => None,
    }
}

/// `text` in WinAnsi: a tab as a space, a soft hyphen left out.
fn encode(text: &str) -> Vec<u8> {
    text.chars()
        .filter_map(|c| match c {
            '\t' => Some(b' '),
            '\u{AD}' => None,
            c => code(c),
        })
        .collect()
}

/// The characters of `blocks` the fonts cannot show, each once.
fn unshown(blocks: &[Block]) -> Vec<char> {
    let mut out = Vec::new();
    for c in texts(blocks).flat_map(str::chars) {
        if !matches!(c, '\t' | '\u{AD}') && code(c).is_none() && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// The texts of `blocks`, in order.
fn texts(blocks: &[Block]) -> impl Iterator<Item = &str> {
    blocks.iter().flat_map(|block| match block {
        Block::Heading(_, text)
        | Block::Paragraph(text)
        | Block::Bullet(text)
        | Block::Numbered(text, _) => vec![text.as_str()],
        Block::Table(rows) => rows.iter().flatten().map(String::as_str).collect(),
    })
}

/// What reading the PDF back must give for `blocks`, without the spaces.
fn shown(blocks: &[Block]) -> String {
    let mut out = String::new();
    let mut number = (usize::MAX, 0);
    for block in blocks {
        match block {
            Block::Bullet(_) => out.push('•'),
            Block::Numbered(_, list) => {
                number = match number {
                    (at, n) if at == *list => (at, n + 1),
                    _ => (*list, 1),
                };
                let _ = write!(out, "{}.", number.1);
            }
            _ => {}
        }
        for text in texts(std::slice::from_ref(block)) {
            out.extend(
                text.chars()
                    .filter(|c| !c.is_whitespace() && *c != '\u{AD}'),
            );
        }
    }
    out
}

/// The first heading, which names the document in a PDF reader.
fn title(blocks: &[Block]) -> Option<&str> {
    blocks.iter().find_map(|block| match block {
        Block::Heading(_, text) => Some(text.as_str()),
        _ => None,
    })
}

/// `bytes` as a PDF string, everything outside printable ASCII escaped.
fn literal(bytes: &[u8]) -> String {
    let mut out = String::from("(");
    for &byte in bytes {
        match byte {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(char::from(byte));
            }
            32..=126 => out.push(char::from(byte)),
            _ => {
                let _ = write!(out, "\\{byte:03o}");
            }
        }
    }
    out.push(')');
    out
}

/// The PDF file of `pages`, each the content of one page.
fn assemble(pages: &[String], title: Option<&str>) -> Vec<u8> {
    let font = |base: &str, widths: &[u16; 224]| {
        let widths: Vec<String> = widths.iter().map(u16::to_string).collect();
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /{base} /Encoding /WinAnsiEncoding \
             /FirstChar 32 /LastChar 255 /Widths [{}] >>",
            widths.join(" ")
        )
    };
    let kids: Vec<String> = (0..pages.len())
        .map(|i| format!("{} 0 R", 6 + 2 * i))
        .collect();
    let title = title.map_or(String::new(), |title| {
        let units: String = title.encode_utf16().map(|u| format!("{u:04X}")).collect();
        format!(" /Title <FEFF{units}>")
    });
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        ),
        font("Helvetica", &REGULAR),
        font("Helvetica-Bold", &BOLD),
        format!("<< /Producer (Trice){title} >>"),
    ];
    for (i, content) in pages.iter().enumerate() {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] \
             /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
            PAGE.0,
            PAGE.1,
            7 + 2 * i
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets {
        let _ = writeln!(table, "{offset:010} 00000 n ");
    }
    let _ = write!(
        table,
        "trailer\n<< /Size {} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    );
    out.extend_from_slice(table.as_bytes());
    out
}

/// The widths of Helvetica's glyphs for WinAnsi codes 32 to 255, in
/// thousandths of the font size; 0 where the code has no glyph.
const REGULAR: [u16; 224] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
    350, 556, 350, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 350, 611, 350, 350,
    222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 350, 500, 667, 278, 333, 556,
    556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333, 400, 584, 333, 333, 333, 556,
    537, 278, 333, 333, 365, 556, 834, 834, 834, 611, 667, 667, 667, 667, 667, 667, 1000, 722, 667,
    667, 667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722,
    722, 667, 667, 611, 556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278,
    278, 556, 556, 556, 556, 556, 556, 556, 584, 611, 556, 556, 556, 556, 500, 556, 500,
];

/// The widths of Helvetica-Bold's glyphs for WinAnsi codes 32 to 255, in
/// thousandths of the font size; 0 where the code has no glyph.
const BOLD: [u16; 224] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667,
    611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556,
    278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
    350, 556, 350, 278, 556, 500, 1000, 556, 556, 333, 1000, 667, 333, 1000, 350, 611, 350, 350,
    278, 278, 500, 500, 350, 556, 1000, 333, 1000, 556, 333, 944, 350, 500, 667, 278, 333, 556,
    556, 556, 556, 280, 556, 333, 737, 370, 556, 584, 333, 737, 333, 400, 584, 333, 333, 333, 611,
    556, 278, 333, 333, 365, 556, 834, 834, 834, 611, 722, 722, 722, 722, 722, 722, 1000, 722, 667,
    667, 667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722,
    722, 667, 667, 611, 556, 556, 556, 556, 556, 556, 889, 556, 556, 556, 556, 556, 278, 278, 278,
    278, 611, 611, 611, 611, 611, 611, 611, 584, 611, 611, 611, 611, 611, 556, 611, 556,
];
