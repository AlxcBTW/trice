//! The text of a PDF, page by page.

use super::Part;

/// The pages of the PDF `bytes`, each as a part of lines in reading
/// order, as `pdf-extract` finds them.
pub(crate) fn pages(bytes: &[u8]) -> Result<Vec<Part>, String> {
    let texts = pdf_extract::extract_text_from_mem_by_pages(bytes).map_err(|e| {
        let why = e.to_string();
        match why.to_lowercase().contains("encrypt") || why.to_lowercase().contains("password") {
            true => "it is encrypted, so Trice cannot read it".to_owned(),
            false => format!("it is not a PDF Trice can read: {why}"),
        }
    })?;
    Ok(texts
        .iter()
        .enumerate()
        .map(|(at, text)| {
            let number = at + 1;
            let lines = tidy(text);
            Part {
                label: format!("page {number}"),
                name: number.to_string(),
                number,
                extent: format!("{} lines", lines.len()),
                lines,
                hidden: false,
            }
        })
        .collect())
}

/// The lines of one page's text: no trailing spaces, no blank lines at
/// the ends and no more than one in a row.
fn tidy(text: &str) -> Vec<(u32, String)> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() && lines.last().is_none_or(String::is_empty) {
            continue;
        }
        lines.push(line.to_owned());
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    (1..).zip(lines).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_keeps_its_lines_and_loses_the_empty_ones_around_them() {
        let lines = tidy("\n\nInvoice 7  \n\n\n\nTotal 12.50\n\n");
        assert_eq!(
            lines,
            [
                (1, "Invoice 7".to_owned()),
                (2, String::new()),
                (3, "Total 12.50".to_owned())
            ]
        );
        assert!(tidy("  \n\n").is_empty());
    }

    #[test]
    fn what_is_not_a_pdf_is_said_so() {
        let said = pages(b"not a pdf at all").unwrap_err();
        assert!(said.starts_with("it is not a PDF Trice can read"), "{said}");
    }
}
