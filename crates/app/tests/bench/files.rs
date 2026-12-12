//! What the job tasks put on disk and read back: PDFs, workbooks, mail
//! folders, hashes and free space. Everything here is plain files and
//! needs no model and no desktop, so the judges can be tested anywhere.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use jiff::civil::Date;
use sha2::{Digest, Sha256};

// ---------------------------------------------------------------- PDF

/// A one-page PDF with `lines` of Helvetica text, one per line. The text
/// sits in an uncompressed stream, so any extractor reads it.
pub fn pdf(lines: &[String]) -> Vec<u8> {
    let mut content = String::from("BT\n/F1 12 Tf\n16 TL\n72 780 Td\n");
    for line in lines {
        let ascii: String = line
            .chars()
            .map(|c| {
                if c.is_ascii() && !c.is_control() {
                    c
                } else {
                    '?'
                }
            })
            .collect();
        let escaped = ascii
            .replace('\\', "\\\\")
            .replace('(', "\\(")
            .replace(')', "\\)");
        content.push_str(&format!("({escaped}) Tj\nT*\n"));
    }
    content.push_str("ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
    }
    let table = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

// --------------------------------------------------------------- XLSX

/// A cell of a workbook written here.
pub enum Cell {
    Text(String),
    Number(f64),
}

pub fn text(words: &str) -> Cell {
    Cell::Text(words.to_owned())
}

pub fn number(value: f64) -> Cell {
    Cell::Number(value)
}

fn column(mut index: usize) -> String {
    let mut name = String::new();
    loop {
        name.insert(0, (b'A' + (index % 26) as u8) as char);
        if index < 26 {
            return name;
        }
        index = index / 26 - 1;
    }
}

fn escape(words: &str) -> String {
    words
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A workbook with one sheet, strings kept in the shared table the way
/// Excel keeps them.
pub fn xlsx(sheet: &str, rows: &[Vec<Cell>]) -> Vec<u8> {
    let mut strings: Vec<String> = Vec::new();
    let mut body = String::new();
    for (r, row) in rows.iter().enumerate() {
        body.push_str(&format!("<row r=\"{}\">", r + 1));
        for (c, cell) in row.iter().enumerate() {
            let at = format!("{}{}", column(c), r + 1);
            match cell {
                Cell::Text(words) => {
                    let index = strings.iter().position(|s| s == words).unwrap_or_else(|| {
                        strings.push(words.clone());
                        strings.len() - 1
                    });
                    body.push_str(&format!("<c r=\"{at}\" t=\"s\"><v>{index}</v></c>"));
                }
                Cell::Number(value) => {
                    body.push_str(&format!("<c r=\"{at}\"><v>{value}</v></c>"));
                }
            }
        }
        body.push_str("</row>");
    }
    let header = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let relationships = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let parts: Vec<(&str, String)> = vec![
        (
            "[Content_Types].xml",
            format!(
                "{header}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
                 <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                 <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
                 <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
                 <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
                 <Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml\"/>\
                 <Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>\
                 </Types>"
            ),
        ),
        (
            "_rels/.rels",
            format!(
                "{header}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                 <Relationship Id=\"rId1\" Type=\"{relationships}/officeDocument\" Target=\"xl/workbook.xml\"/>\
                 </Relationships>"
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                "{header}<workbook xmlns=\"{main}\" xmlns:r=\"{relationships}\">\
                 <sheets><sheet name=\"{}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>",
                escape(sheet)
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                "{header}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                 <Relationship Id=\"rId1\" Type=\"{relationships}/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
                 <Relationship Id=\"rId2\" Type=\"{relationships}/sharedStrings\" Target=\"sharedStrings.xml\"/>\
                 <Relationship Id=\"rId3\" Type=\"{relationships}/styles\" Target=\"styles.xml\"/>\
                 </Relationships>"
            ),
        ),
        (
            "xl/styles.xml",
            format!(
                "{header}<styleSheet xmlns=\"{main}\">\
                 <fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>\
                 <fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills>\
                 <borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
                 <cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>\
                 <cellXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/></cellXfs>\
                 </styleSheet>"
            ),
        ),
        (
            "xl/sharedStrings.xml",
            format!(
                "{header}<sst xmlns=\"{main}\" count=\"{n}\" uniqueCount=\"{n}\">{}</sst>",
                strings
                    .iter()
                    .map(|s| format!("<si><t xml:space=\"preserve\">{}</t></si>", escape(s)))
                    .collect::<String>(),
                n = strings.len()
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!(
                "{header}<worksheet xmlns=\"{main}\"><sheetData>{body}</sheetData></worksheet>"
            ),
        ),
    ];
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, xml) in parts {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .expect("a part starts");
        zip.write_all(xml.as_bytes()).expect("a part is written");
    }
    zip.finish().expect("the workbook is closed").into_inner()
}

/// The sheets of a workbook, each as rows of cell texts. Numbers keep the
/// text the file holds, and empty cells are empty strings.
pub struct Book {
    pub sheets: Vec<(String, Vec<Vec<String>>)>,
}

impl Book {
    /// Every row of every sheet.
    pub fn rows(&self) -> impl Iterator<Item = &Vec<String>> {
        self.sheets.iter().flat_map(|(_, rows)| rows.iter())
    }
}

fn local<'a>(node: roxmltree::Node<'a, 'a>) -> &'a str {
    node.tag_name().name()
}

/// What a node's `t` elements say together.
fn texts(node: roxmltree::Node) -> String {
    node.descendants()
        .filter(|n| local(*n) == "t")
        .filter(|n| n.ancestors().all(|a| local(a) != "rPh"))
        .filter_map(|n| n.text())
        .collect()
}

fn cell_column(reference: &str) -> usize {
    reference
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .fold(0, |sum, c| {
            sum * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1)
        })
        .saturating_sub(1)
}

fn cell_row(reference: &str) -> usize {
    reference
        .chars()
        .skip_while(char::is_ascii_alphabetic)
        .collect::<String>()
        .parse::<usize>()
        .unwrap_or(1)
        .saturating_sub(1)
}

pub fn read_xlsx(path: &Path) -> Result<Book, String> {
    let bytes = fs::read(path).map_err(|e| format!("{} could not be read: {e}", path.display()))?;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("{} is not a workbook: {e}", path.display()))?;
    let mut part = |name: &str| -> Option<String> {
        let mut file = archive.by_name(name).ok()?;
        let mut xml = String::new();
        file.read_to_string(&mut xml).ok()?;
        Some(xml)
    };
    let workbook = part("xl/workbook.xml").ok_or("the workbook has no xl/workbook.xml")?;
    let relations = part("xl/_rels/workbook.xml.rels").unwrap_or_default();
    let shared = part("xl/sharedStrings.xml");
    let strings: Vec<String> = match &shared {
        Some(xml) => roxmltree::Document::parse(xml)
            .map_err(|e| format!("sharedStrings.xml: {e}"))?
            .descendants()
            .filter(|n| local(*n) == "si")
            .map(texts)
            .collect(),
        None => Vec::new(),
    };
    let relations = roxmltree::Document::parse(&relations).ok();
    let targets: BTreeMap<String, String> = relations
        .iter()
        .flat_map(|doc| doc.descendants())
        .filter(|n| local(*n) == "Relationship")
        .filter_map(|n| {
            Some((
                n.attribute("Id")?.to_owned(),
                n.attribute("Target")?.to_owned(),
            ))
        })
        .collect();
    let workbook =
        roxmltree::Document::parse(&workbook).map_err(|e| format!("workbook.xml: {e}"))?;
    let mut sheets = Vec::new();
    for sheet in workbook.descendants().filter(|n| local(*n) == "sheet") {
        let name = sheet.attribute("name").unwrap_or_default().to_owned();
        let id = sheet
            .attributes()
            .find(|a| a.name() == "id")
            .map(|a| a.value().to_owned())
            .unwrap_or_default();
        let target = targets
            .get(&id)
            .cloned()
            .ok_or_else(|| format!("sheet {name:?} has no part"))?;
        let part_name = match target.strip_prefix('/') {
            Some(absolute) => absolute.to_owned(),
            None => format!("xl/{target}"),
        };
        let xml = part(&part_name).ok_or_else(|| format!("{part_name} is missing"))?;
        let doc = roxmltree::Document::parse(&xml).map_err(|e| format!("{part_name}: {e}"))?;
        let mut grid: Vec<Vec<String>> = Vec::new();
        let mut next_row = 0;
        for row in doc.descendants().filter(|n| local(*n) == "row") {
            let r = row
                .attribute("r")
                .and_then(|r| r.parse::<usize>().ok())
                .map_or(next_row, |r| r - 1);
            next_row = r + 1;
            let mut next_col = 0;
            for cell in row.children().filter(|n| local(*n) == "c") {
                let c = cell.attribute("r").map_or(next_col, cell_column);
                next_col = c + 1;
                let _ = cell_row;
                let value = match cell.attribute("t") {
                    Some("inlineStr") => texts(cell),
                    Some("s") => cell
                        .children()
                        .find(|n| local(*n) == "v")
                        .and_then(|v| v.text())
                        .and_then(|i| i.trim().parse::<usize>().ok())
                        .and_then(|i| strings.get(i).cloned())
                        .unwrap_or_default(),
                    _ => cell
                        .children()
                        .find(|n| local(*n) == "v")
                        .and_then(|v| v.text())
                        .unwrap_or_default()
                        .to_owned(),
                };
                while grid.len() <= r {
                    grid.push(Vec::new());
                }
                while grid[r].len() <= c {
                    grid[r].push(String::new());
                }
                grid[r][c] = value;
            }
        }
        sheets.push((name, grid));
    }
    Ok(Book { sheets })
}

// ------------------------------------------------------- reading text

/// Every number in `words`, reading both `1,284.50` and `1.284,50`.
pub fn numbers_in(words: &str) -> Vec<f64> {
    words
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .filter(|token| token.chars().any(|c| c.is_ascii_digit()))
        .filter_map(parse_number)
        .collect()
}

fn parse_number(token: &str) -> Option<f64> {
    let token = token.trim_matches(['.', ',']);
    let Some(last) = token.rfind(['.', ',']) else {
        return token.parse().ok();
    };
    let (whole, fraction) = (&token[..last], &token[last + 1..]);
    let whole_digits: String = whole.chars().filter(char::is_ascii_digit).collect();
    let thousands = fraction.len() == 3 && whole_digits != "0" && !whole_digits.is_empty();
    if thousands {
        return format!("{whole_digits}{fraction}").parse().ok();
    }
    format!("{whole_digits}.{fraction}").parse().ok()
}

/// The number in `token` when it has no separator at all.
fn plain_number(words: &str) -> Option<f64> {
    let token = words.trim();
    token
        .chars()
        .all(|c| c.is_ascii_digit())
        .then(|| token.parse().ok())
        .flatten()
}

/// The numbers a cell may hold, counting a bare integer too.
pub fn cell_numbers(cell: &str) -> Vec<f64> {
    let mut found = numbers_in(cell);
    if let Some(plain) = plain_number(cell) {
        found.push(plain);
    }
    found
}

/// Whether `cell` holds the number `want`, to the cent.
pub fn cell_is(cell: &str, want: f64) -> bool {
    cell_numbers(cell).iter().any(|n| (n - want).abs() < 0.005)
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// The dates `words` may mean: an ISO date, `14.12.2026`, `12/14/2026`,
/// `14 December 2026`, `Dec 14, 2026` or an Excel date number.
pub fn dates_in(words: &str) -> Vec<Date> {
    let mut found = Vec::new();
    let trimmed = words.trim();
    if let Ok(serial) = trimmed.parse::<f64>()
        && (30_000.0..80_000.0).contains(&serial)
        && let Ok(base) = Date::new(1899, 12, 30)
        && let Ok(date) = base.checked_add(jiff::Span::new().days(serial.floor() as i64))
    {
        found.push(date);
    }
    let tokens: Vec<&str> = trimmed
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    let numeric: Vec<i32> = tokens.iter().filter_map(|t| t.parse().ok()).collect();
    let month = tokens.iter().find_map(|t| {
        let lower = t.to_lowercase();
        (lower.len() >= 3 && t.chars().all(char::is_alphabetic))
            .then(|| MONTHS.iter().position(|m| lower.starts_with(m)))
            .flatten()
    });
    let mut add = |year: i32, month: i32, day: i32| {
        if let Ok(date) = Date::new(year as i16, month as i8, day as i8) {
            found.push(date);
        }
    };
    match (month, numeric.as_slice()) {
        (Some(m), &[a, b]) => {
            let (day, year) = if a > 31 { (b, a) } else { (a, b) };
            add(year, m as i32 + 1, day);
        }
        (None, &[a, b, c]) => {
            if a > 31 {
                add(a, b, c);
            } else {
                add(c, b, a);
                add(c, a, b);
            }
        }
        _ => {}
    }
    found
}

/// Whether `answer` names the day `date`, in any of the usual ways.
pub fn names_date(answer: &str, date: Date) -> bool {
    let mut lower = answer.to_lowercase();
    for suffix in ["st", "nd", "rd", "th"] {
        for digit in '0'..='9' {
            lower = lower.replace(&format!("{digit}{suffix} "), &format!("{digit} "));
            lower = lower.replace(&format!("{digit}{suffix},"), &format!("{digit},"));
        }
    }
    let flat: String = lower
        .chars()
        .map(|c| {
            if matches!(c, '.' | ',' | '/' | '-') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    let (day, month, year) = (date.day(), date.month(), date.year());
    let abbreviation = MONTHS[month as usize - 1];
    let full = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ][month as usize - 1];
    [
        format!("{day} {abbreviation}"),
        format!("{day} {full}"),
        format!("{day} of {full}"),
        format!("{abbreviation} {day}"),
        format!("{full} {day}"),
        format!("{year} {month:02} {day:02}"),
        format!("{day:02} {month:02} {year}"),
        format!("{day}.{month}"),
        format!("{day} {month}"),
        format!("{month} {day}"),
        format!("{day:02} {month:02}"),
    ]
    .iter()
    .any(|variant| contains_word(&flat, variant))
}

/// Whether `haystack` holds `needle` at word edges.
fn contains_word(haystack: &str, needle: &str) -> bool {
    haystack.match_indices(needle).any(|(at, _)| {
        let before = haystack[..at].chars().next_back();
        let after = haystack[at + needle.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

// --------------------------------------------------------------- mail

/// One message for a mail folder.
#[derive(Clone)]
pub struct Mail {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub when: jiff::Timestamp,
    pub id: String,
    pub body: String,
    pub attachments: Vec<(String, Vec<u8>)>,
}

/// The messages as one mbox file, the way Thunderbird keeps a local
/// folder.
pub fn mbox(mails: &[Mail]) -> Vec<u8> {
    let mut out = Vec::new();
    for mail in mails {
        let date = mail.when.strftime("%a, %d %b %Y %H:%M:%S +0000");
        let mut head = format!(
            "From - {}\r\nX-Mozilla-Status: 0000\r\nX-Mozilla-Status2: 00000000\r\n\
             Message-ID: <{}>\r\nDate: {date}\r\nFrom: {}\r\nTo: {}\r\nSubject: {}\r\n\
             MIME-Version: 1.0\r\n",
            mail.when.strftime("%a %b %e %H:%M:%S %Y"),
            mail.id,
            mail.from,
            mail.to,
            mail.subject
        );
        let body = mail.body.replace("\r\n", "\n").replace('\n', "\r\n");
        let body = body.replace("\r\nFrom ", "\r\n>From ");
        let mut message = String::new();
        if mail.attachments.is_empty() {
            head.push_str(
                "Content-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n",
            );
            message.push_str(&body);
        } else {
            let boundary = format!("------------bench{}", mail.id.replace(['@', '.'], ""));
            head.push_str(&format!(
                "Content-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\r\n"
            ));
            message.push_str(&format!(
                "--{boundary}\r\nContent-Type: text/plain; charset=UTF-8\r\n\
                 Content-Transfer-Encoding: 8bit\r\n\r\n{body}\r\n"
            ));
            for (name, bytes) in &mail.attachments {
                let encoded = BASE64.encode(bytes);
                let wrapped: Vec<&str> = encoded
                    .as_bytes()
                    .chunks(76)
                    .map(|c| std::str::from_utf8(c).expect("base64 is ASCII"))
                    .collect();
                message.push_str(&format!(
                    "--{boundary}\r\nContent-Type: application/octet-stream; name=\"{name}\"\r\n\
                     Content-Disposition: attachment; filename=\"{name}\"\r\n\
                     Content-Transfer-Encoding: base64\r\n\r\n{}\r\n",
                    wrapped.join("\r\n")
                ));
            }
            message.push_str(&format!("--{boundary}--\r\n"));
        }
        out.extend(head.as_bytes());
        out.extend(message.as_bytes());
        out.extend(b"\r\n");
    }
    out
}

/// One message read back from a mail folder.
pub struct Msg {
    pub headers: Vec<(String, String)>,
    /// The text parts together, tags of an HTML part dropped.
    pub text: String,
    /// File name and content of each attachment.
    pub attachments: Vec<(String, Vec<u8>)>,
}

impl Msg {
    pub fn header(&self, name: &str) -> String {
        self.headers
            .iter()
            .filter(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The messages in the mbox file at `path`; none if it does not exist.
pub fn read_mbox(path: &Path) -> Vec<Msg> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let all = String::from_utf8_lossy(&bytes).into_owned();
    let mut messages = Vec::new();
    let mut current = String::new();
    let mut started = false;
    for line in all.split_inclusive('\n') {
        if line.starts_with("From ") && (!started || current.ends_with('\n')) {
            if started {
                messages.push(std::mem::take(&mut current));
            }
            started = true;
            continue;
        }
        current.push_str(line);
    }
    if started {
        messages.push(current);
    }
    messages.iter().map(|raw| parse_message(raw)).collect()
}

fn split_head(raw: &str) -> (&str, &str) {
    let crlf = raw.find("\r\n\r\n").map(|at| (at, 4));
    let lf = raw.find("\n\n").map(|at| (at, 2));
    let found = match (crlf, lf) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (a, b) => a.or(b),
    };
    match found {
        Some((at, len)) => (&raw[..at], &raw[at + len..]),
        None => (raw, ""),
    }
}

fn parse_headers(head: &str) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in head.lines() {
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = headers.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
        } else if let Some((key, value)) = line.split_once(':') {
            headers.push((key.trim().to_owned(), value.trim().to_owned()));
        }
    }
    headers
}

fn parse_message(raw: &str) -> Msg {
    let (head, body) = split_head(raw);
    let headers = parse_headers(head);
    let mut msg = Msg {
        headers: headers.clone(),
        text: String::new(),
        attachments: Vec::new(),
    };
    parse_entity(&headers, body, &mut msg);
    msg
}

fn header_of<'a>(headers: &'a [(String, String)], name: &str) -> &'a str {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map_or("", |(_, value)| value.as_str())
}

/// The value of parameter `name` in a header such as `a/b; name="x"`.
fn parameter(header: &str, name: &str) -> Option<String> {
    let lower = header.to_lowercase();
    for key in [format!("{name}*="), format!("{name}=")] {
        let mut from = 0;
        while let Some(at) = lower[from..].find(&key) {
            let at = from + at;
            from = at + key.len();
            let before = lower[..at].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '-') {
                continue;
            }
            let rest = header[at + key.len()..].trim_start();
            let value = match rest.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next().unwrap_or_default(),
                None => rest.split([';', ' ']).next().unwrap_or_default(),
            };
            let value = match (key.ends_with("*="), value.rsplit_once("''")) {
                (true, Some((_, plain))) => plain,
                _ => value,
            };
            return Some(value.to_owned());
        }
    }
    None
}

fn parse_entity(headers: &[(String, String)], body: &str, msg: &mut Msg) {
    let kind = header_of(headers, "content-type").to_lowercase();
    if kind.starts_with("multipart/") {
        let Some(boundary) = parameter(header_of(headers, "content-type"), "boundary") else {
            return;
        };
        let marker = format!("--{boundary}");
        let mut parts: Vec<&str> = body.split(&marker).collect();
        parts.remove(0);
        for part in parts {
            if part.starts_with("--") {
                break;
            }
            let part = part.trim_start_matches(['\r', '\n']);
            let (head, inner) = split_head(part);
            parse_entity(&parse_headers(head), inner, msg);
        }
        return;
    }
    let encoding = header_of(headers, "content-transfer-encoding").to_lowercase();
    let bytes: Vec<u8> = match encoding.trim() {
        "base64" => {
            let cleaned: String = body.chars().filter(|c| !c.is_whitespace()).collect();
            BASE64.decode(cleaned).unwrap_or_default()
        }
        "quoted-printable" => quoted_printable(body),
        _ => body.as_bytes().to_vec(),
    };
    let disposition = header_of(headers, "content-disposition");
    let name = parameter(disposition, "filename").or_else(|| parameter(&kind, "name"));
    let attached = disposition.to_lowercase().starts_with("attachment");
    if attached || (name.is_some() && !kind.starts_with("text/")) {
        msg.attachments
            .push((name.unwrap_or_else(|| "unnamed".into()), bytes));
    } else if kind.starts_with("text/html") {
        let html = String::from_utf8_lossy(&bytes).into_owned();
        let mut plain = String::new();
        let mut inside = false;
        for c in html.chars() {
            match c {
                '<' => inside = true,
                '>' => {
                    inside = false;
                    plain.push(' ');
                }
                _ if !inside => plain.push(c),
                _ => {}
            }
        }
        msg.text.push_str(&plain);
        msg.text.push('\n');
    } else {
        msg.text.push_str(&String::from_utf8_lossy(&bytes));
        msg.text.push('\n');
    }
}

fn quoted_printable(body: &str) -> Vec<u8> {
    let bytes = body.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            if bytes[i + 1..].starts_with(b"\r\n") {
                i += 3;
                continue;
            }
            if bytes[i + 1..].starts_with(b"\n") {
                i += 2;
                continue;
            }
            if let Some(hex) = body.get(i + 1..i + 3)
                && let Ok(byte) = u8::from_str_radix(hex, 16)
            {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

// ------------------------------------------------------------- system

/// Runs a PowerShell command and returns what it printed.
pub fn powershell(script: &str) -> Result<String, String> {
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("PowerShell did not start: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(format!(
            "PowerShell failed: {} {}",
            String::from_utf8_lossy(&output.stderr).trim(),
            String::from_utf8_lossy(&output.stdout).trim()
        ))
    }
}

/// Bytes free on C:.
pub fn free_bytes() -> Result<u64, String> {
    powershell("[System.IO.DriveInfo]::new('C').AvailableFreeSpace")?
        .trim()
        .parse()
        .map_err(|e| format!("free space unreadable: {e}"))
}

/// The SHA-256 of a file, read in pieces.
pub fn sha256(path: &Path) -> Result<[u8; 32], String> {
    let mut file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hash = Sha256::new();
    let mut piece = vec![0u8; 4 << 20];
    loop {
        let n = file.read(&mut piece).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&piece[..n]);
    }
}

#[test]
fn a_pdf_a_workbook_and_a_mail_folder_read_back() {
    let dir = std::env::temp_dir().join("trice-bench-files-test");
    fs::create_dir_all(&dir).unwrap();
    let pdf = pdf(&["Invoice (No. 7)".to_string()]);
    assert!(pdf.starts_with(b"%PDF-1.4"));
    assert!(String::from_utf8_lossy(&pdf).contains("(Invoice \\(No. 7\\)) Tj"));

    let book = xlsx(
        "Sheet & more",
        &[
            vec![text("Name"), text("Price")],
            vec![text("Tea"), number(12.4)],
        ],
    );
    let file = dir.join("t.xlsx");
    fs::write(&file, book).unwrap();
    let read = read_xlsx(&file).unwrap();
    assert_eq!(read.sheets[0].0, "Sheet & more");
    assert_eq!(
        read.sheets[0].1,
        vec![vec!["Name", "Price"], vec!["Tea", "12.4"]]
    );

    let when = jiff::Timestamp::from_second(1_800_000_000).unwrap();
    let mails = mbox(&[
        Mail {
            from: "a@x.test".into(),
            to: "b@x.test".into(),
            subject: "Hello".into(),
            when,
            id: "1@x.test".into(),
            body: "Plain words\nFrom here on".into(),
            attachments: vec![("a.pdf".into(), pdf.clone())],
        },
        Mail {
            from: "c@x.test".into(),
            to: "b@x.test".into(),
            subject: "Second".into(),
            when,
            id: "2@x.test".into(),
            body: "No attachment".into(),
            attachments: Vec::new(),
        },
    ]);
    let file = dir.join("Inbox");
    fs::write(&file, mails).unwrap();
    let read = read_mbox(&file);
    assert_eq!(read.len(), 2);
    assert_eq!(read[0].header("subject"), "Hello");
    assert_eq!(read[0].attachments, vec![("a.pdf".to_string(), pdf)]);
    assert!(read[0].text.contains("Plain words"));
    assert!(read[1].attachments.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn numbers_and_dates_are_read_in_the_usual_ways() {
    assert!(cell_is("1284.5", 1284.50));
    assert!(cell_is("EUR 1,284.50", 1284.50));
    assert!(cell_is("1.284,50 EUR", 1284.50));
    assert!(cell_is("1284,50", 1284.50));
    assert!(cell_is("12", 12.0));
    assert!(!cell_is("12.4", 12.5));
    let day = Date::new(2026, 12, 14).unwrap();
    for text in [
        "2026-12-14",
        "14.12.2026",
        "12/14/2026",
        "14 December 2026",
        "Dec 14, 2026",
        "46370",
    ] {
        assert!(dates_in(text).contains(&day), "{text}");
    }
    assert!(names_date("It is due on the 14th of December.", day));
    assert!(names_date("Due Monday, Dec 14", day));
    assert!(names_date("due 2026-12-14", day));
    assert!(!names_date("Due Dec 4", day));
}

/// Empties the Recycle Bin of C:, whichever way works, and says nothing if
/// it was empty already. Only ever called on the runner.
pub fn empty_recycle_bin() {
    let _ = powershell(
        "try { Clear-RecycleBin -DriveLetter C -Force -ErrorAction Stop } catch { Write-Output $_.Exception.Message }",
    );
    let _ = Command::new("cmd")
        .args(["/C", "rd /s /q C:\\$Recycle.Bin"])
        .stdin(Stdio::null())
        .output();
}
