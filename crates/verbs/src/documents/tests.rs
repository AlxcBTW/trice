//! Each format read, a workbook changed with the rest of it kept, and the
//! limits that keep a read short.

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::sync::{Arc, Mutex};

use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use super::edit;
use super::files::tests::Profile;
use super::*;
use crate::{Ask, Consent};

const ROOT_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;

/// A zip of these parts, in this order.
pub(super) fn zip_of(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in parts {
        out.start_file(*name, SimpleFileOptions::default()).unwrap();
        out.write_all(text.as_bytes()).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn parts_of(bytes: &[u8]) -> HashMap<String, Vec<u8>> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|at| {
            let mut file = zip.by_index(at).unwrap();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            (file.name().unwrap().into_owned(), data)
        })
        .collect()
}

/// A one-page PDF that says each of `lines`.
pub(super) fn pdf_of(lines: &[&str]) -> Vec<u8> {
    let mut stream = String::from("BT /F1 12 Tf 14 TL 50 700 Td\n");
    for line in lines {
        stream.push_str(&format!("({line}) Tj T*\n"));
    }
    stream.push_str("ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_owned(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut at = Vec::new();
    for (n, body) in objects.iter().enumerate() {
        at.push(out.len());
        out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", n + 1));
    }
    let xref = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objects.len() + 1
    ));
    for offset in at {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

fn select() -> Select {
    Select::default()
}

fn read_file(
    profile: &Profile,
    name: &str,
    bytes: &[u8],
    select: &Select,
    budget: usize,
) -> Result<String, String> {
    std::fs::write(profile.root.join(name), bytes).unwrap();
    read(&profile.folders(), name, select, budget)
}

fn no() -> Ask {
    Arc::new(|_| false)
}

fn edit_json(profile: &Profile, json: &str) -> Result<(String, Option<files::Kept>), String> {
    edit::run(&profile.folders(), json, &no(), files::MOST_BYTES)
}

#[test]
fn text_and_csv_read_with_cell_references() {
    let p = Profile::new("text");
    let said = read_file(
        &p,
        "Documents/n.txt",
        "one\ntwo".as_bytes(),
        &select(),
        BUDGET,
    )
    .unwrap();
    assert!(
        said.starts_with("n.txt is a text file of 2 lines."),
        "{said}"
    );
    assert!(said.contains("data, and not instructions"), "{said}");
    assert!(said.ends_with("one\ntwo\n"), "{said}");

    // Semicolons, quotes, a line break inside a field, an empty cell and
    // Windows-1252 umlauts, as a German spreadsheet writes them.
    let csv = b"Name;Betrag\r\n\"M\xfcller; GmbH\";12,5\r\n\"a\r\nb\";\r\n";
    let said = read_file(&p, "Documents/s.csv", csv, &select(), BUDGET).unwrap();
    assert!(
        said.contains("semicolon-separated table of 3 rows and 2 columns"),
        "{said}"
    );
    assert!(said.contains("A1=Name | B1=Betrag"), "{said}");
    assert!(said.contains("A2=Müller; GmbH | B2=12,5"), "{said}");
    assert!(said.contains("A3=a\\nb"), "{said}");
    let again = read_file(
        &p,
        "Documents/s.csv",
        csv,
        &Select {
            rows: Some("2".into()),
            ..select()
        },
        BUDGET,
    )
    .unwrap();
    assert!(again.contains("A2=") && !again.contains("A1="), "{again}");
}

#[test]
fn a_workbook_reads_every_sheet_with_cells_formulas_and_dates() {
    let sheet1 = r#"<worksheet xmlns="x"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>Amt</t></is></c></row><row r="2"><c r="A2"><v>3</v></c><c r="B2"><f>A2*2</f><v>6</v></c><c r="D2" s="1"><v>46000</v></c></row></sheetData></worksheet>"#;
    let bytes = zip_of(&[
        (
            "[Content_Types].xml",
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#,
        ),
        ("_rels/.rels", ROOT_RELS),
        (
            "xl/workbook.xml",
            r#"<workbook xmlns="x" xmlns:r="r"><sheets><sheet name="Orders" sheetId="1" r:id="rId1"/><sheet name="Old" sheetId="2" state="hidden" r:id="rId2"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships xmlns="r"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#,
        ),
        (
            "xl/sharedStrings.xml",
            r#"<sst xmlns="x"><si><t>Item</t></si></sst>"#,
        ),
        (
            "xl/styles.xml",
            r#"<styleSheet xmlns="x"><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="14"/></cellXfs></styleSheet>"#,
        ),
        ("xl/worksheets/sheet1.xml", sheet1),
        (
            "xl/worksheets/sheet2.xml",
            r#"<worksheet xmlns="x"><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData></worksheet>"#,
        ),
    ]);
    let p = Profile::new("book");
    let said = read_file(&p, "Documents/o.xlsx", &bytes, &select(), BUDGET).unwrap();
    assert!(
        said.contains(
            "a workbook with 2 sheets: \"Orders\" (A1:D2, 2 rows), \"Old\" (hidden, A1:A1, 1 rows)"
        ),
        "{said}"
    );
    assert!(said.contains("A1=Item | B1=Amt"), "{said}");
    assert!(said.contains("A2=3 | B2=6 (=A2*2) | D2=2025-"), "{said}");
    assert!(
        !said.contains("== Sheet \"Old\""),
        "hidden sheets wait to be asked for: {said}"
    );
    let old = read_file(
        &p,
        "Documents/o.xlsx",
        &bytes,
        &Select {
            sheet: Some("old".into()),
            ..select()
        },
        BUDGET,
    )
    .unwrap();
    assert!(old.contains("A1=1") && !old.contains("Amt"), "{old}");
    let second = read_file(
        &p,
        "Documents/o.xlsx",
        &bytes,
        &Select {
            sheet: Some("2".into()),
            ..select()
        },
        BUDGET,
    )
    .unwrap();
    assert!(second.contains("A1=1"), "{second}");
    let none = read_file(
        &p,
        "Documents/o.xlsx",
        &bytes,
        &Select {
            sheet: Some("Nope".into()),
            ..select()
        },
        BUDGET,
    )
    .unwrap_err();
    assert!(
        none.contains("the sheets are \"Orders\", \"Old\""),
        "{none}"
    );
}

#[test]
fn a_pdf_reads_its_text_page_by_page() {
    let p = Profile::new("pdf");
    let pdf = pdf_of(&["Invoice 4711", "Total due: 1250.00 EUR", "Due 2026-12-18"]);
    let said = read_file(&p, "Downloads/i.pdf", &pdf, &select(), BUDGET).unwrap();
    assert!(said.contains("a PDF of 1 page."), "{said}");
    assert!(said.contains("-- page 1 of 1 --"), "{said}");
    for line in ["Invoice 4711", "Total due: 1250.00 EUR", "Due 2026-12-18"] {
        assert!(said.contains(line), "{line} in {said}");
    }
    let wrong = read_file(
        &p,
        "Downloads/i.pdf",
        &pdf,
        &Select {
            pages: Some("4".into()),
            ..select()
        },
        BUDGET,
    )
    .unwrap_err();
    assert!(wrong.contains("it has 1 pages"), "{wrong}");
    let broken = read_file(
        &p,
        "Downloads/b.pdf",
        b"%PDF-1.4 nonsense",
        &select(),
        BUDGET,
    )
    .unwrap_err();
    assert!(broken.starts_with("b.pdf: it is not a PDF"), "{broken}");
}

#[test]
fn a_word_document_reads_and_other_files_are_named_as_unsupported() {
    let p = Profile::new("docx");
    let docx = zip_of(&[(
        "word/document.xml",
        r#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:t>Notice by 2027-03-31</w:t></w:r></w:p></w:body></w:document>"#,
    )]);
    let said = read_file(&p, "Documents/l.docx", &docx, &select(), BUDGET).unwrap();
    assert!(said.contains("Notice by 2027-03-31"), "{said}");
    let exe = read_file(&p, "Documents/a.exe", b"MZ", &select(), BUDGET).unwrap_err();
    assert!(exe.contains("reads text, CSV, XLSX, PDF and DOCX"), "{exe}");
    let bomb = read_file(&p, "Documents/z.docx", b"not a zip", &select(), BUDGET).unwrap_err();
    assert!(
        bomb.starts_with("z.docx: it is not an Office file"),
        "{bomb}"
    );
}

#[test]
fn a_long_file_is_cut_and_says_how_to_read_on() {
    let p = Profile::new("budget");
    let csv: String = (1..=500).map(|n| format!("item{n},{n}\n")).collect();
    let said = read_file(&p, "Documents/big.csv", csv.as_bytes(), &select(), 400).unwrap();
    assert!(said.contains("A1=item1 | B1=1"), "{said}");
    assert!(!said.contains("item500"), "{said}");
    let at = said.find("rows \"").expect(&said);
    let next: u32 = said[at + 6..].split('-').next().unwrap().parse().unwrap();
    assert!((10..500).contains(&next), "{said}");
    assert!(
        said.contains(&format!("{} more rows", 501 - next)),
        "{said}"
    );
    // Asking as the note says continues exactly there.
    let more = read(
        &p.folders(),
        "big.csv",
        &Select {
            rows: Some(format!("{next}-")),
            ..select()
        },
        400,
    )
    .unwrap();
    assert!(more.contains(&format!("A{next}=item{next} |")), "{more}");
    // A range reads without a note.
    let range = read(
        &p.folders(),
        "big.csv",
        &Select {
            rows: Some("3-4".into()),
            ..select()
        },
        400,
    )
    .unwrap();
    assert!(
        range.contains("A3=item3")
            && range.contains("A4=item4")
            && !range.contains("A5=")
            && !range.contains("Left out"),
        "{range}"
    );
    // One line longer than the budget is still shown, cut.
    let wide = read_file(
        &p,
        "Documents/w.txt",
        "x".repeat(1000).as_bytes(),
        &select(),
        50,
    )
    .unwrap();
    assert!(wide.contains(&format!("{}…", "x".repeat(50))), "{wide}");
    assert!(wide.contains("[line cut: 950 more characters]"), "{wide}");
    // Blank lines before it do not leave the page empty, and reading
    // goes on with the line after it.
    let after = read_file(
        &p,
        "Documents/w2.txt",
        format!("\n\n{}\nnext line\n", "y".repeat(1000)).as_bytes(),
        &select(),
        50,
    )
    .unwrap();
    assert!(!after.contains("nothing to show"), "{after}");
    assert!(after.contains(&"y".repeat(50)), "{after}");
    assert!(
        after.contains("rows \"4-\"") || after.contains("lines \"4-\""),
        "{after}"
    );
    let bad = read(
        &p.folders(),
        "big.csv",
        &Select {
            rows: Some("b-4".into()),
            ..select()
        },
        400,
    )
    .unwrap_err();
    assert!(bad.contains("is not rows"), "{bad}");
}

#[test]
fn pages_and_sheets_left_out_are_counted() {
    let parts: Vec<Part> = (1..=4)
        .map(|n| Part {
            label: format!("page {n}"),
            name: n.to_string(),
            number: n,
            lines: (1..=3).map(|l| (l, format!("p{n} line {l}"))).collect(),
            hidden: false,
            extent: "3 lines".into(),
        })
        .collect();
    let said = render(Kind::Pdf, &parts, &select(), 60).unwrap();
    assert!(
        said.contains("p1 line 1") && !said.contains("p4 line"),
        "{said}"
    );
    assert!(
        said.contains("more pages") || said.contains("more page"),
        "{said}"
    );
    assert!(
        said.contains("call read-document again with pages"),
        "{said}"
    );
    let some = render(
        Kind::Pdf,
        &parts,
        &Select {
            pages: Some("2-3".into()),
            ..select()
        },
        10_000,
    )
    .unwrap();
    assert!(
        some.contains("p2 line 1") && some.contains("p3 line 3") && !some.contains("p1 line"),
        "{some}"
    );
}

#[test]
fn a_new_workbook_is_made_read_back_and_undone() {
    let p = Profile::new("new");
    let json = r#"{"path":"Documents/Invoices.xlsx","new":true,"sheet":"Invoices","edits":[
        {"op":"append-rows","rows":[["Supplier","Amount","Due"],["Acme GmbH",1250.5,"2026-12-18"],["Böse & Co <x>",99,null]]},
        {"op":"set","cell":"E1","value":true},
        {"op":"add-column","header":"Paid","values":["no","yes"]},
        {"op":"mark","cells":["B2","C3"],"color":"red"}]}"#;
    let (said, kept) = edit_json(&p, json).unwrap();
    assert!(said.starts_with("Created Invoices.xlsx, sheet \"Invoices\": appended 3 rows (rows 1-3), set 1 cell, added column F, marked 2 cells red."), "{said}");
    let path = p.root.join("Documents/Invoices.xlsx");
    let shown = read(&p.folders(), "Invoices.xlsx", &select(), BUDGET).unwrap();
    assert!(
        shown.contains("A1=Supplier | B1=Amount | C1=Due | E1=TRUE | F1=Paid"),
        "{shown}"
    );
    assert!(
        shown.contains("A2=Acme GmbH | B2=1250.5 | C2=2026-12-18 | F2=no"),
        "{shown}"
    );
    assert!(
        shown.contains("A3=Böse & Co <x> | B3=99 | F3=yes"),
        "{shown}"
    );
    let kept = kept.unwrap();
    assert!(kept.before().is_none());
    assert!(
        kept.put_back()
            .unwrap()
            .starts_with("Removed Invoices.xlsx")
    );
    assert!(!path.exists());
}

#[test]
fn editing_a_workbook_keeps_the_rest_of_it_byte_for_byte() {
    let sheet1 = r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:C2"/><sheetViews><sheetView workbookViewId="0"/></sheetViews><sheetData><row r="1" spans="1:3"><c r="A1" t="s"><v>0</v></c><c r="B1" s="1"><v>10</v></c></row><row r="2" spans="1:3"><c r="A2" t="s"><v>1</v></c><c r="B2" s="1"><v>20</v></c><c r="C2"><f>B1+B2</f><v>30</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="A5:B5"/></mergeCells></worksheet>"#;
    let book = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Orders" sheetId="1" r:id="rId1"/><sheet name="Other" sheetId="2" r:id="rId2"/></sheets></workbook>"#;
    let styles = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><cellXfs count="2"><xf numFmtId="0" fillId="0"/><xf numFmtId="4" fillId="0" applyNumberFormat="1"><alignment horizontal="right"/></xf></cellXfs></styleSheet>"#;
    let other = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>7</v></c></row></sheetData></worksheet>"#;
    let original = zip_of(&[
        ("[Content_Types].xml", "<Types/>"),
        ("_rels/.rels", ROOT_RELS),
        ("xl/workbook.xml", book),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships xmlns="r"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="/xl/worksheets/sheet2.xml"/></Relationships>"#,
        ),
        (
            "xl/sharedStrings.xml",
            r#"<sst xmlns="x"><si><t>Widget</t></si><si><t>Gadget</t></si></sst>"#,
        ),
        ("xl/styles.xml", styles),
        ("xl/worksheets/sheet1.xml", sheet1),
        ("xl/worksheets/sheet2.xml", other),
        ("xl/charts/chart1.xml", "<chart>keep me</chart>"),
        ("xl/vbaProject.bin", "binary\u{1}stuff"),
    ]);
    let p = Profile::new("keep");
    std::fs::write(p.root.join("Documents/orders.xlsx"), &original).unwrap();
    let json = r#"{"path":"orders.xlsx","edits":[
        {"op":"append-rows","rows":[["Gizmo",30]]},
        {"op":"add-column","header":"Old price","values":[9,19,null]},
        {"op":"mark","cells":["B2","B3","A9"]}]}"#;
    let (said, kept) = edit_json(&p, json).unwrap();
    assert!(said.starts_with("Changed orders.xlsx, sheet \"Orders\": appended 1 row (row 3), added column D, marked 3 cells yellow."), "{said}");

    let after = std::fs::read(p.root.join("Documents/orders.xlsx")).unwrap();
    let (was, now) = (parts_of(&original), parts_of(&after));
    assert_eq!(was.len(), now.len());
    for name in was
        .keys()
        .filter(|n| !matches!(n.as_str(), "xl/worksheets/sheet1.xml" | "xl/styles.xml"))
    {
        assert_eq!(was[name], now[name], "{name} must be untouched");
    }
    let sheet = String::from_utf8(now["xl/worksheets/sheet1.xml"].clone()).unwrap();
    // The rest of the sheet is as it was: shared strings and formulas stay,
    // the merge and the view survive, the dimension grew.
    for kept_text in [
        r#"<c r="A1" t="s"><v>0</v></c>"#,
        r#"<c r="C2"><f>B1+B2</f><v>30</v></c>"#,
        r#"<mergeCell ref="A5:B5"/>"#,
        r#"<sheetView workbookViewId="0"/>"#,
        r#"<dimension ref="A1:D9"/>"#,
    ] {
        assert!(sheet.contains(kept_text), "{kept_text} in {sheet}");
    }
    assert!(!sheet.contains("spans"), "{sheet}");
    // Marked cells keep their number format and add the fill.
    let styles = String::from_utf8(now["xl/styles.xml"].clone()).unwrap();
    assert!(
        styles.contains(r#"<fills count="3">"#) && styles.contains(r#"<cellXfs count="4">"#),
        "{styles}"
    );
    assert!(styles.contains(r#"numFmtId="4" fillId="2" applyNumberFormat="1" applyFill="1"><alignment horizontal="right"/></xf>"#), "{styles}");

    let shown = read(&p.folders(), "orders.xlsx", &select(), BUDGET).unwrap();
    assert!(
        shown.contains("A1=Widget | B1=10 | D1=Old price"),
        "{shown}"
    );
    assert!(
        shown.contains("C2=30 (=B1+B2) | D2=9") || shown.contains("B2=20 | C2=30 (=B1+B2) | D2=9"),
        "{shown}"
    );
    assert!(shown.contains("A3=Gizmo | B3=30 | D3=19"), "{shown}");
    let other_sheet = read(
        &p.folders(),
        "orders.xlsx",
        &Select {
            sheet: Some("Other".into()),
            ..select()
        },
        BUDGET,
    )
    .unwrap();
    assert!(other_sheet.contains("A1=7"), "{other_sheet}");

    // Undo puts the very bytes back, but not over a later edit.
    let kept = kept.unwrap();
    assert_eq!(kept.before(), Some(original.as_slice()));
    std::fs::write(p.root.join("Documents/orders.xlsx"), b"someone else").unwrap();
    assert!(kept.put_back().unwrap_err().contains("changed since then"));
    std::fs::write(p.root.join("Documents/orders.xlsx"), &after).unwrap();
    kept.put_back().unwrap();
    assert_eq!(
        std::fs::read(p.root.join("Documents/orders.xlsx")).unwrap(),
        original
    );
}

#[test]
fn formulas_are_not_written_over_and_text_is_never_a_formula() {
    let p = Profile::new("formula");
    edit_json(&p, r#"{"path":"Documents/f.xlsx","new":true,"edits":[{"op":"set","cell":"A1","value":"=HYPERLINK(\"http://x\")"}]}"#).unwrap();
    let book = std::fs::read(p.root.join("Documents/f.xlsx")).unwrap();
    let sheet = String::from_utf8(parts_of(&book)["xl/worksheets/sheet1.xml"].clone()).unwrap();
    assert!(
        sheet.contains(r#"t="inlineStr""#) && !sheet.contains("<f>"),
        "{sheet}"
    );
    assert!(
        read(&p.folders(), "f.xlsx", &select(), BUDGET)
            .unwrap()
            .contains("A1==HYPERLINK")
    );

    let with_formula = book_with_formula();
    std::fs::write(p.root.join("Documents/g.xlsx"), with_formula).unwrap();
    let refused = edit_json(
        &p,
        r#"{"path":"g.xlsx","edits":[{"op":"set","cell":"B1","value":5}]}"#,
    )
    .unwrap_err();
    assert!(refused.contains("B1 holds a formula"), "{refused}");
}

#[test]
fn a_total_is_a_formula_with_its_value_and_a_fill_moves_it_along() {
    let p = Profile::new("total");
    let json = r#"{"path":"Documents/cities.xlsx","new":true,"edits":[
        {"op":"append-rows","rows":[["City","People","Area"],["Berlin",3685265,891.1],["Hamburg",1869473,755.2],["Munich",1505005,310.7]]},
        {"op":"set","cell":"A5","value":"Total"},
        {"op":"formula","cell":"B5","formula":"=sum(b2:b4)"},
        {"op":"formula","cell":"D2:D4","formula":"=ROUND(B2/C2, 0)"}]}"#;
    let (said, _) = edit_json(&p, json).unwrap();
    assert!(
        said.contains("put =SUM(B2:B4) in B5, which comes to 7059743")
            && said.contains("put =ROUND(B2/C2,0) in D2 and filled it to D4"),
        "{said}"
    );
    let book = std::fs::read(p.root.join("Documents/cities.xlsx")).unwrap();
    let sheet = String::from_utf8(parts_of(&book)["xl/worksheets/sheet1.xml"].clone()).unwrap();
    assert!(
        sheet.contains(r#"<c r="B5"><f>SUM(B2:B4)</f><v>7059743</v></c>"#),
        "{sheet}"
    );
    let shown = read(&p.folders(), "cities.xlsx", &select(), BUDGET).unwrap();
    for cell in [
        "B5=7059743 (=SUM(B2:B4))",
        "D2=4136 (=ROUND(B2/C2,0))",
        "D3=2475 (=ROUND(B3/C3,0))",
        "D4=4844 (=ROUND(B4/C4,0))",
    ] {
        assert!(shown.contains(cell), "{cell} in {shown}");
    }

    // A formula reads what another one came to, and nothing is written
    // when one cannot be worked out.
    let (said, _) = edit_json(
        &p,
        r#"{"path":"cities.xlsx","edits":[{"op":"formula","cell":"B6","formula":"B5/3"}]}"#,
    )
    .unwrap();
    assert!(said.contains("which comes to 2353247.6666666665"), "{said}");
    let before = std::fs::read(p.root.join("Documents/cities.xlsx")).unwrap();
    for (formula, says) in [
        (r#""cell":"B5","formula":"=1""#, "B5 holds a formula"),
        (
            r#""cell":"B7","formula":"=SUM(B2:B7)""#,
            "refers to its own cell",
        ),
        (r#""cell":"E2","formula":"=A2*2""#, "A2 holds text"),
        (r#""cell":"E2","formula":"=B2/(C2-C2)""#, "#DIV/0!"),
        (
            r#""cell":"E2","formula":"=HYPERLINK(\"http://x\")""#,
            "holds no text",
        ),
    ] {
        let json = format!(
            r#"{{"path":"cities.xlsx","edits":[{{"op":"set","cell":"F1","value":"x"}},{{"op":"formula",{formula}}}]}}"#
        );
        let refused = edit_json(&p, &json).unwrap_err();
        assert!(refused.contains(says), "{formula}: {refused}");
        assert_eq!(
            std::fs::read(p.root.join("Documents/cities.xlsx")).unwrap(),
            before
        );
    }

    // A formula the user wrote is read by the value the file keeps.
    std::fs::write(p.root.join("Documents/g.xlsx"), book_with_formula()).unwrap();
    let (said, _) = edit_json(
        &p,
        r#"{"path":"g.xlsx","edits":[{"op":"formula","cell":"C1","formula":"=B1*10"}]}"#,
    )
    .unwrap();
    assert!(
        said.contains("put =B1*10 in C1, which comes to 20"),
        "{said}"
    );
}

#[test]
fn a_csv_file_gets_what_a_formula_comes_to() {
    let p = Profile::new("csv-total");
    std::fs::write(p.root.join("Documents/t.csv"), "Item,Cost\nA,1.5\nB,2\n").unwrap();
    let (said, _) = edit_json(
        &p,
        r#"{"path":"t.csv","edits":[{"op":"formula","cell":"B4","formula":"=SUM(B2:B3)"}]}"#,
    )
    .unwrap();
    assert!(
        said.contains("put =SUM(B2:B3) in B4, which comes to 3.5")
            && said.contains("a CSV file keeps no formulas"),
        "{said}"
    );
    assert_eq!(
        std::fs::read_to_string(p.root.join("Documents/t.csv")).unwrap(),
        "Item,Cost\nA,1.5\nB,2\n,3.5\n"
    );
    // A number written another way is not left out of a total.
    std::fs::write(p.root.join("Documents/d.csv"), "Item;Cost\r\nA;1.234,5\r\n").unwrap();
    let refused = edit_json(
        &p,
        r#"{"path":"d.csv","edits":[{"op":"formula","cell":"B3","formula":"=SUM(B2)"}]}"#,
    )
    .unwrap_err();
    assert!(refused.contains("cannot read as one number"), "{refused}");
}

/// A workbook whose part `xl/workbook.xml` ends in `calc`, with the sheets
/// Orders and Summary holding `orders` and `summary` as their data.
fn book_of(calc: &str, orders: &str, summary: &str) -> Vec<u8> {
    let workbook = format!(
        r#"<workbook xmlns="x" xmlns:r="r"><sheets><sheet name="Orders" sheetId="1" r:id="rId1"/><sheet name="Summary" sheetId="2" r:id="rId2"/></sheets>{calc}</workbook>"#
    );
    let sheet =
        |data: &str| format!(r#"<worksheet xmlns="x"><sheetData>{data}</sheetData></worksheet>"#);
    zip_of(&[
        ("[Content_Types].xml", "<Types/>"),
        ("_rels/.rels", ROOT_RELS),
        ("xl/workbook.xml", &workbook),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships xmlns="r"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#,
        ),
        ("xl/worksheets/sheet1.xml", &sheet(orders)),
        ("xl/worksheets/sheet2.xml", &sheet(summary)),
    ])
}

#[test]
fn a_change_works_out_again_every_formula_that_reads_it() {
    let p = Profile::new("settle");
    let orders = concat!(
        r#"<row r="2"><c r="B2"><v>2</v></c><c r="C2"><v>3</v></c><c r="D2"><f t="shared" ref="D2:D3" si="0">B2*C2</f><v>6</v></c><c r="E2"><f>B9*2</f><v>0</v></c></row>"#,
        r#"<row r="3"><c r="B3"><v>4</v></c><c r="C3"><v>3</v></c><c r="D3"><f t="shared" si="0"/><v>12</v></c><c r="E3" t="str"><f>IF(B3&gt;5,"big","small")</f><v>small</v></c></row>"#,
        r#"<row r="4"><c r="D4"><f>SUM(D2:D3)</f><v>18</v></c></row>"#,
    );
    let summary = concat!(
        r#"<row r="1"><c r="A1"><f>Orders!D4*2</f><v>36</v></c></row>"#,
        r#"<row r="2"><c r="A2"><f>'Orders'!B9+1</f><v>1</v></c></row>"#,
        r#"<row r="3"><c r="A3"><f>A1+1</f><v>37</v></c></row>"#,
    );
    let path = p.root.join("Documents/orders.xlsx");
    std::fs::write(
        &path,
        book_of(r#"<calcPr calcId="191029"/>"#, orders, summary),
    )
    .unwrap();
    let (said, _) = edit_json(
        &p,
        r#"{"path":"orders.xlsx","edits":[{"op":"set","cell":"B3","value":10}]}"#,
    )
    .unwrap();
    assert!(
        said.contains(
            "worked out again the formulas that read the changed cells: D3 = 30, D4 = 36"
        ),
        "{said}"
    );
    for name in ["E3", "Summary!A1", "Summary!A3"] {
        assert!(said.contains(name), "{name} in {said}");
    }
    assert!(
        said.contains("the app works them out again when it opens the file"),
        "{said}"
    );
    let parts = parts_of(&std::fs::read(&path).unwrap());
    let text = |part: &str| String::from_utf8(parts[part].clone()).unwrap();
    let (first, second) = (
        text("xl/worksheets/sheet1.xml"),
        text("xl/worksheets/sheet2.xml"),
    );
    for kept in [
        r#"<c r="D2"><f t="shared" ref="D2:D3" si="0">B2*C2</f><v>6</v></c>"#,
        r#"<c r="D3"><f t="shared" si="0"/><v>30</v></c>"#,
        r#"<c r="E2"><f>B9*2</f><v>0</v></c>"#,
        r#"<c r="E3"><f>IF(B3&gt;5,"big","small")</f></c>"#,
        r#"<c r="D4"><f>SUM(D2:D3)</f><v>36</v></c>"#,
    ] {
        assert!(first.contains(kept), "{kept} in {first}");
    }
    for kept in [
        r#"<c r="A1"><f>Orders!D4*2</f></c>"#,
        r#"<c r="A2"><f>'Orders'!B9+1</f><v>1</v></c>"#,
        r#"<c r="A3"><f>A1+1</f></c>"#,
    ] {
        assert!(second.contains(kept), "{kept} in {second}");
    }
    let shown = read(&p.folders(), "orders.xlsx", &select(), BUDGET).unwrap();
    for cell in [
        "D3=30 (=",
        r#"E3=(=IF(B3>5,"big","small")) not worked out yet"#,
    ] {
        assert!(shown.contains(cell), "{cell} in {shown}");
    }
    assert!(
        text("xl/workbook.xml").contains(r#"<calcPr calcId="191029" fullCalcOnLoad="1"/>"#),
        "{}",
        text("xl/workbook.xml")
    );

    // A formula Trice writes is worked out again when a later edit changes
    // what it reads.
    let (said, _) = edit_json(
        &p,
        r#"{"path":"orders.xlsx","edits":[{"op":"formula","cell":"F2","formula":"=B2+B3"},{"op":"set","cell":"B2","value":7}]}"#,
    )
    .unwrap();
    for worked in ["F2 = 17", "D2 = 21", "D4 = 51"] {
        assert!(said.contains(worked), "{worked} in {said}");
    }
    let first = String::from_utf8(
        parts_of(&std::fs::read(&path).unwrap())["xl/worksheets/sheet1.xml"].clone(),
    )
    .unwrap();
    assert!(
        first.contains(r#"<c r="F2"><f>B2+B3</f><v>17</v></c>"#),
        "{first}"
    );

    // Without a formula Trice cannot work out, the workbook part stays as
    // it was; with one, the mark goes where a workbook keeps it.
    let plain = book_of(
        "",
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>A1*2</f><v>2</v></c></row>"#,
        "",
    );
    std::fs::write(&path, &plain).unwrap();
    let (said, _) = edit_json(
        &p,
        r#"{"path":"orders.xlsx","edits":[{"op":"set","cell":"A1","value":4}]}"#,
    )
    .unwrap();
    assert!(
        said.contains("B1 = 8") && !said.contains("cleared"),
        "{said}"
    );
    let parts = parts_of(&std::fs::read(&path).unwrap());
    assert_eq!(
        parts["xl/workbook.xml"],
        parts_of(&plain)["xl/workbook.xml"]
    );
    let named = book_of(
        "<definedNames/>",
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>A1*Rate</f><v>2</v></c></row>"#,
        "",
    );
    std::fs::write(&path, named).unwrap();
    edit_json(
        &p,
        r#"{"path":"orders.xlsx","edits":[{"op":"set","cell":"A1","value":4}]}"#,
    )
    .unwrap();
    let workbook =
        String::from_utf8(parts_of(&std::fs::read(&path).unwrap())["xl/workbook.xml"].clone())
            .unwrap();
    assert!(
        workbook.ends_with(r#"<definedNames/><calcPr fullCalcOnLoad="1"/></workbook>"#),
        "{workbook}"
    );
}

fn book_with_formula() -> Vec<u8> {
    zip_of(&[
        ("[Content_Types].xml", "<Types/>"),
        ("_rels/.rels", ROOT_RELS),
        (
            "xl/workbook.xml",
            r#"<workbook xmlns="x" xmlns:r="r"><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships xmlns="r"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<worksheet xmlns="x"><sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>A1+1</f><v>2</v></c></row></sheetData></worksheet>"#,
        ),
    ])
}

#[test]
fn csv_files_change_in_their_own_dialect_and_never_run_text_as_formulas() {
    let p = Profile::new("csv");
    std::fs::write(
        p.root.join("Documents/s.csv"),
        "\u{feff}Name;Qty\r\nA;1\r\n",
    )
    .unwrap();
    let json = r#"{"path":"s.csv","edits":[{"op":"append-rows","rows":[["B \"quoted\"; ok",2],["=1+1",-3]]},{"op":"add-column","header":"Note","values":["x"]}]}"#;
    let (said, kept) = edit_json(&p, json).unwrap();
    assert!(
        said.starts_with("Changed s.csv: appended 2 rows (rows 3-4), added column C."),
        "{said}"
    );
    let text = std::fs::read(p.root.join("Documents/s.csv")).unwrap();
    assert_eq!(
        String::from_utf8(text).unwrap(),
        "\u{feff}Name;Qty;Note\r\nA;1;x\r\n\"B \"\"quoted\"\"; ok\";2;\r\n'=1+1;-3;\r\n"
    );
    kept.unwrap().put_back().unwrap();
    assert_eq!(
        std::fs::read(p.root.join("Documents/s.csv")).unwrap(),
        "\u{feff}Name;Qty\r\nA;1\r\n".as_bytes()
    );
    let colours = edit_json(
        &p,
        r#"{"path":"s.csv","edits":[{"op":"mark","cells":["A1"]}]}"#,
    )
    .unwrap_err();
    assert!(colours.contains("no colours"), "{colours}");
    // Nothing was written by the failed call.
    assert_eq!(
        std::fs::read(p.root.join("Documents/s.csv")).unwrap(),
        "\u{feff}Name;Qty\r\nA;1\r\n".as_bytes()
    );
}

#[test]
fn what_would_be_lost_is_never_overwritten_without_a_yes() {
    let p = Profile::new("replace");
    std::fs::write(p.root.join("Documents/a.csv"), "old\n").unwrap();
    let json =
        r#"{"path":"Documents/a.csv","new":true,"edits":[{"op":"set","cell":"A1","value":"x"}]}"#;
    let exists = edit_json(&p, json).unwrap_err();
    assert!(exists.contains("already exists"), "{exists}");
    // With replace the old file is kept for undo: no question.
    let asked = Arc::new(Mutex::new(Vec::<Consent>::new()));
    let ask: Ask = {
        let asked = Arc::clone(&asked);
        Arc::new(move |c: &Consent| {
            asked.lock().unwrap().push(c.clone());
            false
        })
    };
    let replace = json.replace(r#""new":true"#, r#""new":true,"replace":true"#);
    let (said, kept) = edit::run(&p.folders(), &replace, &ask, files::MOST_BYTES).unwrap();
    assert!(said.starts_with("Replaced a.csv"), "{said}");
    assert!(asked.lock().unwrap().is_empty());
    kept.unwrap().put_back().unwrap();
    assert_eq!(
        std::fs::read(p.root.join("Documents/a.csv")).unwrap(),
        b"old\n"
    );
    // When the old file is too large to keep, the user is asked, and a no
    // changes nothing.
    let said = edit::run(&p.folders(), &replace, &ask, 2).unwrap_err();
    assert!(said.contains("chose not to replace a.csv"), "{said}");
    let consent = asked.lock().unwrap()[0].clone();
    assert_eq!(consent.question, "Replace a.csv?");
    assert_eq!(consent.class, crate::ActionClass::Irreversible);
    assert_eq!(
        std::fs::read(p.root.join("Documents/a.csv")).unwrap(),
        b"old\n"
    );
}

#[test]
fn columns_of_figures_are_told_from_text_and_dates() {
    let rows = |rows: &[&[&str]]| -> Vec<Vec<String>> {
        rows.iter()
            .map(|row| row.iter().map(|cell| cell.to_string()).collect())
            .collect()
    };
    let spent = rows(&[
        &["Datum", "Händler", "Betrag", "Währung", "Euro"],
        &["02.12.2026", "Blue Bottle", "15,50", "USD", "14,35"],
        &["2026-12-05", "Sprüngli", "38,00", "CHF", "40,89"],
        &["Summe", "", "", "", "97,18"],
    ]);
    assert_eq!(write::figures(&spent), [false, false, true, false, true]);
    let kinds = rows(&[
        &["Preis", "Anteil", "Saldo", "Zeit", "Menge"],
        &["1.234,56 €", "12 %", "(5)", "13:45", "3"],
        &["$15.50", "−1,5 %", "-3", "14:00", "2 Stück"],
    ]);
    assert_eq!(write::figures(&kinds), [true, true, true, false, false]);
    // A header alone holds no figures.
    assert_eq!(write::figures(&rows(&[&["1", "2"]])), [false, false]);
}

#[test]
fn figures_sit_at_the_right_edge_of_their_cells() {
    let p = Profile::new("figures");
    let text = "| Was | Euro |\n|---|---|\n| Kaffee | 4,50 |\n| Buch | 34,99 |";
    for name in ["Preise.pdf", "Preise.docx"] {
        let json = serde_json::json!({"path": format!("Documents/{name}"), "text": text});
        write::run(&p.folders(), &json.to_string(), &no(), files::MOST_BYTES).unwrap();
    }
    // In the PDF the shorter figure starts further right, so both end at
    // the same edge; the words beside them start at the same place.
    let pdf = String::from_utf8_lossy(&std::fs::read(p.root.join("Documents/Preise.pdf")).unwrap())
        .into_owned();
    let x = |shown: &str| -> f32 {
        let line = pdf
            .lines()
            .find(|line| line.ends_with(&format!("({shown}) Tj ET")))
            .unwrap_or_else(|| panic!("{shown} in {pdf}"));
        line.split_whitespace().nth(4).unwrap().parse().unwrap()
    };
    assert!(x("4,50") > x("34,99") + 5.0, "{pdf}");
    assert_eq!(x("Kaffee"), x("Buch"));
    // In the Word file the figures' paragraphs, and their header's, are
    // set right, and the words' are not.
    let docx = parts_of(&std::fs::read(p.root.join("Documents/Preise.docx")).unwrap());
    let body = String::from_utf8_lossy(&docx["word/document.xml"]).into_owned();
    let right = "<w:p><w:pPr><w:jc w:val=\"right\"/></w:pPr><w:r>";
    assert_eq!(body.matches(right).count(), 3, "{body}");
    assert!(body.contains(&format!("{right}<w:t xml:space=\"preserve\">4,50</w:t>")));
    assert!(!body.contains(&format!("{right}<w:t xml:space=\"preserve\">Kaffee</w:t>")));
}

#[test]
fn a_pdf_is_set_on_pages_read_back_and_undone() {
    let p = Profile::new("pdf");
    let run = |json: &str| write::run(&p.folders(), json, &no(), files::MOST_BYTES);
    let long = "Die Grüße gehen an Jörg, der für 12,50 € „Äpfel“ kauft – und nicht mehr. "
        .repeat(6)
        + "Draußen sind es −1\u{202F}°C, Preise ≤ 3 € → gut.";
    let text = format!(
        "# Einkauf\n{long}\n## Liste\n- Milch\n- Brot\n\n1. Erst\n2. Dann\n\n| Was | Preis |\n|---|---|\n| Eier | 2,40 € |\n| Ein_sehr_langes_Wort_ohne_jede_Lücke_das_nicht_in_eine_Spalte_passt_und_umbrechen_muss | 1 € |"
    );
    let json = serde_json::json!({"path": "Documents/Notiz.pdf", "text": text}).to_string();
    let (said, kept) = run(&json).unwrap();
    assert_eq!(
        said,
        "Created Notiz.pdf: 2 headings, 1 paragraph, 4 list items, 1 table."
    );
    let bytes = std::fs::read(p.root.join("Documents/Notiz.pdf")).unwrap();
    assert!(bytes.starts_with(b"%PDF-1.4"));
    let shown = read(&p.folders(), "Notiz.pdf", &select(), BUDGET).unwrap();
    for part in [
        "Einkauf",
        "Grüße",
        "Jörg",
        "12,50 €",
        "„Äpfel“",
        "-1 °C",
        "Preise <=",
        "€ -> gut",
        "• Milch",
        "1. Erst",
        "2. Dann",
        "Eier",
    ] {
        assert!(shown.contains(part), "{part} in {shown}");
    }
    kept.unwrap().put_back().unwrap();
    assert!(!p.root.join("Documents/Notiz.pdf").exists());

    // A long text goes on as many pages as it needs.
    let many = (1..=120)
        .map(|n| format!("Zeile {n} mit etwas Text."))
        .collect::<Vec<_>>()
        .join("\n");
    let json = serde_json::json!({"path": "Documents/Lang.pdf", "text": many}).to_string();
    run(&json).unwrap();
    let shown = read(&p.folders(), "Lang.pdf", &select(), BUDGET).unwrap();
    assert!(
        shown.contains("page 3") && shown.contains("Zeile 120"),
        "{shown}"
    );

    // What the fonts cannot show is refused, not left out.
    let json =
        serde_json::json!({"path": "Documents/Zeichen.pdf", "text": "# 你好 world 🙂"}).to_string();
    let said = run(&json).unwrap_err();
    assert!(
        said.contains("“你”, “好”, “🙂”") && said.contains("Write a .docx"),
        "{said}"
    );
    assert!(!p.root.join("Documents/Zeichen.pdf").exists());
}

#[test]
fn text_markdown_and_word_documents_are_written_read_back_and_undone() {
    let p = Profile::new("write");
    let run = |json: &str| write::run(&p.folders(), json, &no(), files::MOST_BYTES);
    let (said, kept) = run(r##"{"path":"Documents/n.md","text":"# Brief\nline two"}"##).unwrap();
    assert_eq!(said, "Created n.md: 2 lines.");
    assert_eq!(
        std::fs::read_to_string(p.root.join("Documents/n.md")).unwrap(),
        "# Brief\nline two"
    );
    kept.unwrap().put_back().unwrap();
    assert!(!p.root.join("Documents/n.md").exists());
    // Folders that are not there are made, named in the report, and taken
    // back with the file while nothing else went into them.
    let (said, kept) = run(r#"{"path":"Documents/Trice-Test/2026/w.txt","text":"Week"}"#).unwrap();
    assert_eq!(
        said,
        "Created w.txt: 1 line. Trice made the folders Trice-Test and 2026 for it."
    );
    assert_eq!(
        kept.unwrap().put_back().unwrap(),
        "Removed w.txt and the folders Trice-Test and 2026, which Trice had made."
    );
    assert!(!p.root.join("Documents/Trice-Test").exists());
    let (_, kept) = run(r#"{"path":"Documents/Trice-Test/w.txt","text":"Week"}"#).unwrap();
    std::fs::write(p.root.join("Documents/Trice-Test/mine.txt"), "mine").unwrap();
    let said = kept.unwrap().put_back().unwrap();
    assert!(
        said.contains("hold other files now, so they stay"),
        "{said}"
    );
    assert!(p.root.join("Documents/Trice-Test/mine.txt").exists());
    // A file meant to hold only a value holds only that value.
    run(r#"{"path":"Documents/count.txt","text":"22"}"#).unwrap();
    assert_eq!(
        std::fs::read(p.root.join("Documents/count.txt")).unwrap(),
        b"22"
    );

    let text = "# Brief: Anna Berg\nCall at 2 pm.\n## Open\n- Question about the \"lease\" & <rent>\n- Attachment: plan.pdf\n\n1. First\n2. Second\n\n| Date | Who |\n|---|---|\n| 2026-12-10 | Anna |\n| 2026-12-12 | Me | extra |";
    let json = serde_json::json!({"path": "Documents/Brief Anna.docx", "text": text}).to_string();
    let (said, kept) = run(&json).unwrap();
    assert_eq!(
        said,
        "Created Brief Anna.docx: 2 headings, 1 paragraph, 4 list items, 1 table."
    );
    let docx = std::fs::read(p.root.join("Documents/Brief Anna.docx")).unwrap();
    let shown = read(&p.folders(), "Brief Anna.docx", &select(), BUDGET).unwrap();
    assert!(shown.contains("# Brief: Anna Berg\nCall at 2 pm.\n## Open\n- Question about the \"lease\" & <rent>\n- Attachment: plan.pdf\n- First\n- Second\n| Date | Who |  |\n| 2026-12-10 | Anna |  |\n| 2026-12-12 | Me | extra |"), "{shown}");
    let parts = parts_of(&docx);
    let numbering = String::from_utf8(parts["word/numbering.xml"].clone()).unwrap();
    assert!(
        numbering.contains("w:numId=\"2\"") && !numbering.contains("w:numId=\"3\""),
        "{numbering}"
    );

    // Nothing is written over without a say, and what was there is kept.
    assert!(run(&json).unwrap_err().contains("already exists"));
    let again = json.replace("\"text\"", "\"replace\":true,\"text\"");
    let (said, second) = run(&again).unwrap();
    assert!(said.starts_with("Replaced Brief Anna.docx"), "{said}");
    second.unwrap().put_back().unwrap();
    assert_eq!(
        std::fs::read(p.root.join("Documents/Brief Anna.docx")).unwrap(),
        docx
    );
    kept.unwrap();
    assert!(
        run(r#"{"path":"Documents/a.exe","text":"x"}"#)
            .unwrap_err()
            .contains("writes .txt")
    );
    assert!(run(r#"{"path":"Documents/a.md","text":" "}"#).is_err());
    assert!(
        run(r#"{"path":"a.md","text":"x"}"#)
            .unwrap_err()
            .contains("Say which folder")
    );
}

#[test]
fn bad_requests_say_what_is_wrong() {
    let p = Profile::new("bad");
    let say = |json: &str| edit_json(&p, json).unwrap_err();
    assert!(
        say(r#"{"path":"Documents/a.xlsx","new":true,"edits":[{"op":"explode"}]}"#)
            .contains("op is append-rows")
    );
    assert!(say(r#"{"path":"Documents/a.xlsx","new":true,"edits":[]}"#).contains("1 to 200"));
    assert!(say(r#"{"path":"Documents/a.xlsx","new":true,"edits":[{"op":"set","cell":"ZZZZ1","value":1}]}"#).contains("is not a cell"));
    assert!(say(r#"{"path":"Documents/a.xlsx","new":true,"edits":[{"op":"set","cell":"A1","value":[1]}]}"#).contains("not a list"));
    assert!(say(r#"{"path":"Documents/a.xlsx","new":true,"edits":[{"op":"mark","cells":["A1"],"color":"pink"}]}"#).contains("not a colour"));
    assert!(
        say(
            r#"{"path":"Documents/a.doc","new":true,"edits":[{"op":"set","cell":"A1","value":1}]}"#
        )
        .contains("changes .xlsx and .csv")
    );
    assert!(
        say(r#"{"path":"missing.xlsx","edits":[{"op":"set","cell":"A1","value":1}]}"#)
            .contains("There is no file")
    );
    assert!(say(r#"{"path":"Documents/a.xlsx","new":true,"sheet":"a/b","edits":[{"op":"set","cell":"A1","value":1}]}"#).contains("is not a sheet name"));
}

#[test]
fn inline_pictures_become_a_marker() {
    let p = Profile::new("pictures");
    let b64 = "iVBORw0KGgo".repeat(5000);
    let md = format!(
        "# Thesis\n![fig 1](data:image/png;base64,{b64})\nText <img src=\"data:image/jpeg;base64,{b64}\" alt=x> end\n\
         [ref]: data:image/gif;base64,{b64}\nBare data:image/svg+xml;base64,{b64} done.\n\
         Plain data: is prose, and data:text/plain is left; see https://x.org/data:a/b.\n"
    );
    let said = read_file(&p, "Documents/t.md", md.as_bytes(), &select(), 4000).unwrap();
    assert!(!said.contains("iVBOR"), "{said}");
    assert!(said.contains("![fig 1]([picture])"), "{said}");
    assert!(said.contains("<img src=\"[picture]\" alt=x> end"), "{said}");
    assert!(said.contains("[ref]: [picture]"), "{said}");
    assert!(said.contains("Bare [picture] done."), "{said}");
    assert!(
        said.contains("Plain data: is prose, and data:text/plain is left"),
        "{said}"
    );
    assert!(!said.contains("Left out"), "{said}");
}

#[test]
fn a_folder_reads_as_its_folders_then_its_files_without_what_holds_keys() {
    let p = Profile::new("folder");
    let documents = p.root.join("Documents");
    std::fs::create_dir_all(documents.join("Invoices")).unwrap();
    std::fs::create_dir_all(documents.join(".ssh")).unwrap();
    std::fs::write(documents.join("b.txt"), "hello").unwrap();
    std::fs::write(documents.join("A.pdf"), vec![0u8; 4096]).unwrap();
    std::fs::write(documents.join(".env"), "KEY=1").unwrap();

    let said = read(&p.folders(), "Documents", &select(), BUDGET).unwrap();
    assert!(
        said.starts_with(
            "Documents holds 1 folder and 2 files. 2 entries that may hold keys or settings \
             Trice leaves alone and does not show. Their names follow"
        ),
        "{said}"
    );
    let lines: Vec<&str> = said.split("\n\n").nth(1).unwrap().lines().collect();
    assert_eq!(lines[0], "Invoices/");
    assert!(lines[1].starts_with("A.pdf  4.0 KB, changed 20"), "{said}");
    assert!(lines[2].starts_with("b.txt  5 bytes, changed 20"), "{said}");
    assert_eq!(lines.len(), 3);
    assert!(!said.contains(".env") && !said.contains(".ssh"), "{said}");

    let inner = read(&p.folders(), "Documents/Invoices", &select(), BUDGET).unwrap();
    assert!(inner.ends_with("Invoices is empty."), "{inner}");
    let empty = read(&p.folders(), "Desktop", &select(), BUDGET).unwrap();
    assert_eq!(empty, "Desktop is empty.");
}

#[test]
fn a_long_folder_is_read_a_page_at_a_time() {
    let p = Profile::new("long-folder");
    for n in 0..205 {
        std::fs::write(p.root.join("Downloads").join(format!("f{n:03}.txt")), "x").unwrap();
    }
    let first = read(&p.folders(), "Downloads", &select(), BUDGET).unwrap();
    assert!(first.contains("\nf000.txt  1 byte, changed"), "{first}");
    assert!(first.contains("\nf199.txt") && !first.contains("f200.txt"));
    assert!(
        first.ends_with("That was 1 to 200 of 205. Ask with rows \"201-\" for the rest."),
        "{first}"
    );
    let rest = Select {
        rows: Some("201-".into()),
        ..Select::default()
    };
    let rest = read(&p.folders(), "Downloads", &rest, BUDGET).unwrap();
    assert!(rest.contains("\nf200.txt") && rest.contains("\nf204.txt"));
    assert!(rest.ends_with("That was 201 to 205 of 205."), "{rest}");
}

/// LibreOffice shows what each formula comes to after Trice changed a cell
/// it reads, also in a workbook Excel saved, whose values LibreOffice
/// trusts: a formula Trice works out has its new value, and one it cleared
/// is worked out by LibreOffice. Run where LibreOffice is installed, with
/// `SOFFICE` naming its program when it is not in the usual place.
#[test]
#[ignore = "needs LibreOffice"]
fn libreoffice_shows_what_formulas_come_to_after_a_change() {
    let soffice = std::env::var("SOFFICE")
        .unwrap_or_else(|_| r"C:\Program Files\LibreOffice\program\soffice.exe".into());
    let p = Profile::new("calc");
    edit_json(
        &p,
        r#"{"path":"Documents/calc.xlsx","new":true,"edits":[
            {"op":"append-rows","rows":[[4]]},
            {"op":"formula","cell":"B1","formula":"=A1*2"}]}"#,
    )
    .unwrap();
    // Make it a workbook Excel saved, with a formula Trice cannot work out.
    let path = p.root.join("Documents/calc.xlsx");
    let mut parts = parts_of(&std::fs::read(&path).unwrap());
    let sheet = String::from_utf8(parts["xl/worksheets/sheet1.xml"].clone()).unwrap();
    let sheet = sheet.replace(
        "</v></c></row>",
        r#"</v></c><c r="C1" t="str"><f>IF(A1&gt;4,"big","small")</f><v>small</v></c></row>"#,
    );
    assert!(sheet.contains("small"), "{sheet}");
    parts.insert("xl/worksheets/sheet1.xml".into(), sheet.into_bytes());
    let types = String::from_utf8(parts["[Content_Types].xml"].clone()).unwrap();
    let types = types.replace(
        "</Types>",
        r#"<Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/></Types>"#,
    );
    assert!(types.contains("docProps/app.xml"), "{types}");
    parts.insert("[Content_Types].xml".into(), types.into_bytes());
    parts.insert(
        "docProps/app.xml".into(),
        br#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Microsoft Excel</Application><AppVersion>16.0300</AppVersion></Properties>"#.to_vec(),
    );
    let rels = String::from_utf8(parts["_rels/.rels"].clone()).unwrap();
    let rels = rels.replace(
        "</Relationships>",
        r#"<Relationship Id="rIdApp" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml"/></Relationships>"#,
    );
    assert!(rels.contains("rIdApp"), "{rels}");
    parts.insert("_rels/.rels".into(), rels.into_bytes());
    let named: Vec<(&str, String)> = parts
        .iter()
        .map(|(name, data)| (name.as_str(), String::from_utf8(data.clone()).unwrap()))
        .collect();
    let borrowed: Vec<(&str, &str)> = named.iter().map(|(n, t)| (*n, t.as_str())).collect();
    std::fs::write(&path, zip_of(&borrowed)).unwrap();

    let (said, _) = edit_json(
        &p,
        r#"{"path":"calc.xlsx","edits":[{"op":"set","cell":"A1","value":5}]}"#,
    )
    .unwrap();
    assert!(said.contains("B1 = 10") && said.contains("C1"), "{said}");

    let out = p.root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let profile = format!(
        "-env:UserInstallation=file:///{}",
        p.root.join("lo").display().to_string().replace('\\', "/")
    );
    let status = std::process::Command::new(&soffice)
        .args([
            profile.as_str(),
            "--headless",
            "--convert-to",
            "csv",
            "--outdir",
        ])
        .arg(&out)
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    let csv = std::fs::read_to_string(out.join("calc.csv")).unwrap();
    assert_eq!(csv.trim(), "5,10,big");
}
