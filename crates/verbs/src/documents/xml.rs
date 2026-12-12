//! A small reader for the XML inside Office files.
//!
//! Spreadsheets and documents need three things of XML: walk the tags,
//! know where each one sits in the text so the rest can be copied byte for
//! byte, and read an attribute or the text of an element. This does that
//! and nothing more; it expands no entities beyond the five predefined
//! ones and numbers, so a crafted file has nothing to blow up.

use std::borrow::Cow;
use std::ops::Range;

/// One piece of an XML text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Token<'a> {
    /// `<name attrs>` or, when `empty`, `<name attrs/>`.
    Open {
        /// The name with its prefix, such as `w:p`.
        name: &'a str,
        /// What follows the name, up to the closing `>` or `/>`.
        attrs: &'a str,
        /// Whether the tag closes itself.
        empty: bool,
        /// Where the whole tag sits in the text.
        span: Range<usize>,
    },
    /// `</name>`.
    Close {
        /// The name with its prefix.
        name: &'a str,
        /// Where the whole tag sits in the text.
        span: Range<usize>,
    },
    /// Text between tags, as written, entities not yet resolved.
    Text {
        /// The text.
        raw: &'a str,
        /// Where it sits in the text.
        span: Range<usize>,
    },
    /// A comment, a declaration, a processing instruction or CDATA.
    Other {
        /// Where it sits in the text.
        span: Range<usize>,
    },
}

/// The tokens of `xml`, in order. An error says the text is cut off.
pub(crate) fn tokens(xml: &str) -> Tokens<'_> {
    Tokens { xml, at: 0 }
}

/// An iterator over the tokens of an XML text.
pub(crate) struct Tokens<'a> {
    xml: &'a str,
    at: usize,
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Result<Token<'a>, String>;

    fn next(&mut self) -> Option<Self::Item> {
        let rest = &self.xml[self.at..];
        if rest.is_empty() {
            return None;
        }
        let start = self.at;
        let cut_off = || Some(Err(format!("the XML is cut off at byte {start}")));
        if !rest.starts_with('<') {
            let end = rest.find('<').map_or(self.xml.len(), |n| start + n);
            self.at = end;
            return Some(Ok(Token::Text {
                raw: &self.xml[start..end],
                span: start..end,
            }));
        }
        // Comments, CDATA and instructions end on their own marks, and
        // may hold a `>`.
        for (open, close) in [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")] {
            if let Some(inner) = rest.strip_prefix(open) {
                let Some(n) = inner.find(close) else {
                    return cut_off();
                };
                let end = start + open.len() + n + close.len();
                self.at = end;
                return Some(Ok(Token::Other { span: start..end }));
            }
        }
        // A tag ends at the first `>` outside quotes.
        let mut quote = None;
        let mut end = None;
        for (n, c) in rest.char_indices().skip(1) {
            match (quote, c) {
                (None, '"' | '\'') => quote = Some(c),
                (Some(q), c) if c == q => quote = None,
                (None, '>') => {
                    end = Some(start + n + 1);
                    break;
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            return cut_off();
        };
        self.at = end;
        let inner = &self.xml[start + 1..end - 1];
        if rest.starts_with("<!") {
            return Some(Ok(Token::Other { span: start..end }));
        }
        if let Some(name) = inner.strip_prefix('/') {
            return Some(Ok(Token::Close {
                name: name.trim(),
                span: start..end,
            }));
        }
        let (body, empty) = match inner.strip_suffix('/') {
            Some(body) => (body, true),
            None => (inner, false),
        };
        let split = body
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(body.len());
        Some(Ok(Token::Open {
            name: &body[..split],
            attrs: &body[split..],
            empty,
            span: start..end,
        }))
    }
}

/// The name without its prefix: `w:p` is `p`.
pub(crate) fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

/// Where the attribute `key` sits in the text that follows a tag's name:
/// the whole of it with the space before it, and its value alone.
pub(crate) fn attr_span(attrs: &str, key: &str) -> Option<(Range<usize>, Range<usize>)> {
    attributes(attrs)
        .into_iter()
        .find(|(name, _, _)| name == key)
        .map(|(_, whole, value)| (whole, value))
}

/// The attributes in the text that follows a tag's name, each with its
/// name, the whole of it with the space before it, and its value alone.
pub(crate) fn attributes(attrs: &str) -> Vec<(String, Range<usize>, Range<usize>)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(eq) = attrs[at..].find('=') {
        let eq = at + eq;
        let name = attrs[at..eq].trim();
        let after = &attrs[eq + 1..];
        let open = eq + 1 + (after.len() - after.trim_start().len());
        let Some(quote) = attrs[open..]
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\''))
        else {
            break;
        };
        let Some(close) = attrs[open + 1..].find(quote) else {
            break;
        };
        let close = open + 1 + close;
        found.push((name.to_owned(), at..close + 1, open + 1..close));
        at = close + 1;
    }
    found
}

/// The value of the attribute `key`, such as `r` or `w:val`, in the text
/// that follows a tag's name, with entities resolved.
pub(crate) fn attr(attrs: &str, key: &str) -> Option<String> {
    let (_, value) = attr_span(attrs, key)?;
    Some(unescape(&attrs[value]).into_owned())
}

/// The tag `tag`, such as `<c r="A1">`, with the attribute `key` set to
/// `value`: changed where it is there, added where it is not.
pub(crate) fn with_attr(tag: &str, key: &str, value: &str) -> String {
    let name_end = tag
        .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
        .unwrap_or(tag.len());
    let attrs = &tag[name_end..];
    let value = escape(value);
    match attr_span(attrs, key) {
        Some((_, at)) => format!(
            "{}{}{}",
            &tag[..name_end + at.start],
            value,
            &tag[name_end + at.end..]
        ),
        None => {
            let end = tag.len() - if tag.ends_with("/>") { 2 } else { 1 };
            format!("{} {key}=\"{value}\"{}", tag[..end].trim_end(), &tag[end..])
        }
    }
}

/// The tag `tag` without the attribute `key`.
pub(crate) fn without_attr(tag: &str, key: &str) -> String {
    let name_end = tag
        .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
        .unwrap_or(tag.len());
    match attr_span(&tag[name_end..], key) {
        Some((whole, _)) => format!(
            "{}{}",
            &tag[..name_end + whole.start],
            &tag[name_end + whole.end..]
        ),
        None => tag.to_owned(),
    }
}

/// `text` with `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;` and character
/// numbers resolved; anything else stays as written.
pub(crate) fn unescape(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let resolved = rest.find(';').filter(|end| *end <= 10).and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, end + 1))
        });
        match resolved {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// `text` as it goes between tags or inside an attribute: markup escaped,
/// and the characters XML cannot hold left out.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_know_where_they_sit_and_keep_quoted_marks_whole() {
        let xml = r#"<?xml version="1.0"?><a x="1>2" y='z'><b/>t &amp; u<!-- <c> --></a>"#;
        let all: Vec<Token> = tokens(xml).map(Result::unwrap).collect();
        assert!(matches!(all[0], Token::Other { .. }));
        let Token::Open {
            name,
            attrs,
            empty,
            span,
        } = &all[1]
        else {
            panic!("{all:?}")
        };
        assert_eq!((*name, *empty), ("a", false));
        assert_eq!(&xml[span.clone()], r#"<a x="1>2" y='z'>"#);
        assert_eq!(attr(attrs, "x").as_deref(), Some("1>2"));
        assert_eq!(attr(attrs, "y").as_deref(), Some("z"));
        assert_eq!(attr(attrs, "q"), None);
        assert!(matches!(
            &all[2],
            Token::Open {
                name: "b",
                empty: true,
                ..
            }
        ));
        let Token::Text { raw, .. } = &all[3] else {
            panic!("{all:?}")
        };
        assert_eq!(unescape(raw), "t & u");
        assert!(matches!(all[4], Token::Other { .. }));
        assert!(matches!(&all[5], Token::Close { name: "a", .. }));
        assert_eq!(all.len(), 6);
        assert!(tokens("<a").any(|t| t.is_err()));
    }

    #[test]
    fn attributes_are_set_and_dropped_where_they_sit() {
        let tag = "<row r=\"3\" spans=\"1:4\" x='a>b'>";
        assert_eq!(without_attr(tag, "spans"), "<row r=\"3\" x='a>b'>");
        assert_eq!(with_attr("<c r=\"A1\"/>", "s", "4"), r#"<c r="A1" s="4"/>"#);
        assert_eq!(
            with_attr("<c r=\"A1\" s=\"2\">", "s", "4"),
            r#"<c r="A1" s="4">"#
        );
        assert_eq!(with_attr("<c>", "t", "b"), r#"<c t="b">"#);
    }

    #[test]
    fn entities_resolve_and_escaping_leaves_out_what_xml_cannot_hold() {
        assert_eq!(unescape("&lt;&#65;&#x42;&bogus; &"), "<AB&bogus; &");
        assert_eq!(escape("a<b & \"c\"\u{1}\n"), "a&lt;b &amp; &quot;c&quot;\n");
        assert_eq!(local("w:p"), "p");
        assert_eq!(local("p"), "p");
    }
}
