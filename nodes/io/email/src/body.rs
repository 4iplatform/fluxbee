//! An outgoing mail's body (§9): its HTML and its text, and the files its images name.

use mail_parser::decoders::html::html_to_text;
use pulldown_cmark::{html, Event, Options, Parser};

use crate::read::File;

/// An outgoing text in its two forms.
pub(crate) struct Body {
    pub html: String,
    pub text: String,
}

/// A text that starts with a tag is HTML and goes as written, its text part that HTML as text;
/// otherwise it is markdown made HTML, and its text part is the text as written (§9).
pub(crate) fn body(text: &str) -> Body {
    if text.trim_start().starts_with('<') {
        return Body {
            html: text.to_string(),
            text: html_to_text(text).trim().to_string(),
        };
    }
    Body {
        html: markdown(text),
        text: text.to_string(),
    }
}

/// CommonMark with tables and strikethrough, any HTML in it untouched. A line break stays a line
/// break, as a person reads a mail: "Saludos,\nLaura" is two lines, not one.
fn markdown(text: &str) -> String {
    let events = Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH).map(
        |event| match event {
            Event::SoftBreak => Event::HardBreak,
            event => event,
        },
    );
    let mut out = String::new();
    html::push_html(&mut out, events);
    out
}

/// What [`images`] made of an HTML's `<img>`s.
pub(crate) struct Images {
    /// The HTML, each image that names one of the mail's files pointing at it by `cid:`.
    pub html: String,
    /// The files the images name, by their index, each with its Content-ID: they go inside the
    /// mail, not attached.
    pub inline: Vec<(usize, String)>,
    pub warnings: Vec<String>,
}

/// The images of `html` that name one of `files`, as `cid:logo.png` or the bare `logo.png` a web
/// page would use (RFC 2392). A link (`https://…`) or any other source stays; a `cid:` that names
/// no file stays, with a warning. Nothing else in the HTML is touched.
pub(crate) fn images(html: &str, files: &[File]) -> Images {
    // ASCII lowercase keeps every byte's place, so its indexes are the HTML's.
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut inline: Vec<(usize, String)> = Vec::new();
    let mut warnings = Vec::new();
    let mut copied = 0;
    let mut from = 0;
    while let Some(found) = lower[from..].find("<img") {
        let after = from + found + 4;
        from = after;
        if !lower[after..].starts_with(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>') {
            continue;
        }
        let Some(end) = tag_end(&lower, after) else {
            break;
        };
        from = end;
        let Some((start, stop)) = src_value(&lower, after, end) else {
            continue;
        };
        let src = html[start..stop].trim();
        let (name, written_as_cid) = match strip_prefix_ignoring_case(src, "cid:") {
            Some(name) => (name, true),
            None if has_scheme(src) => continue,
            None => (src, false),
        };
        let Some(index) = files.iter().position(|file| file.name == name) else {
            if written_as_cid {
                warnings.push(format!(
                    "the HTML's image {src} names no file of the mail: it stays as written"
                ));
            }
            continue;
        };
        let cid = match inline.iter().find(|(named, _)| *named == index) {
            Some((_, cid)) => cid.clone(),
            None => {
                let cid = if written_as_cid || is_plain_name(name) {
                    name.to_string()
                } else {
                    format!("image{}", index + 1)
                };
                inline.push((index, cid.clone()));
                cid
            }
        };
        let wanted = format!("cid:{cid}");
        if html[start..stop] != wanted {
            out.push_str(&html[copied..start]);
            out.push_str(&wanted);
            copied = stop;
        }
    }
    out.push_str(&html[copied..]);
    Images {
        html: out,
        inline,
        warnings,
    }
}

/// Where the tag that starts before `from` ends, past its `>`, quotes minded.
fn tag_end(lower: &str, from: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (offset, &byte) in lower.as_bytes()[from..].iter().enumerate() {
        match quote {
            Some(open) if byte == open => quote = None,
            Some(_) => {}
            None if byte == b'"' || byte == b'\'' => quote = Some(byte),
            None if byte == b'>' => return Some(from + offset + 1),
            None => {}
        }
    }
    None
}

/// The byte range of the `src` attribute's value in the tag between `from` and `to`.
fn src_value(lower: &str, from: usize, to: usize) -> Option<(usize, usize)> {
    let bytes = lower.as_bytes();
    let mut at = from;
    while at < to {
        while at < to && (bytes[at].is_ascii_whitespace() || bytes[at] == b'/') {
            at += 1;
        }
        if at >= to || bytes[at] == b'>' {
            return None;
        }
        let name_start = at;
        while at < to
            && !bytes[at].is_ascii_whitespace()
            && !matches!(bytes[at], b'=' | b'>' | b'/')
        {
            at += 1;
        }
        let name = &lower[name_start..at];
        while at < to && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if at >= to || bytes[at] != b'=' {
            continue;
        }
        at += 1;
        while at < to && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let (start, stop) = if at < to && (bytes[at] == b'"' || bytes[at] == b'\'') {
            let quote = bytes[at];
            let start = at + 1;
            let mut stop = start;
            while stop < to && bytes[stop] != quote {
                stop += 1;
            }
            at = stop + 1;
            (start, stop)
        } else {
            let start = at;
            while at < to && !bytes[at].is_ascii_whitespace() && bytes[at] != b'>' {
                at += 1;
            }
            (start, at)
        };
        if name == "src" {
            return Some((start, stop));
        }
    }
    None
}

fn strip_prefix_ignoring_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// Whether `src` starts with a URL's scheme (`https:`, `data:`), before any `/`, `?` or `#`.
fn has_scheme(src: &str) -> bool {
    let Some(colon) = src.find(':') else {
        return false;
    };
    let scheme = &src[..colon];
    scheme
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// A file name that a Content-ID can be as it is.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> File {
        File {
            name: name.to_string(),
            mime: Some("image/png".to_string()),
            bytes: vec![1, 2, 3],
        }
    }

    #[test]
    fn markdown_is_made_html_with_tables_strikethrough_and_its_line_breaks() {
        let html =
            body("**Hola** Juan,\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n~~no~~\n\nSaludos,\nLaura")
                .html;
        assert!(html.contains("<strong>Hola</strong>"), "{html}");
        assert!(html.contains("<table>"), "{html}");
        assert!(html.contains("<del>no</del>"), "{html}");
        assert!(html.contains("Saludos,<br />\nLaura"), "{html}");
        // Its text part is the text as written.
        assert!(body("**Hola**").text == "**Hola**");
    }

    #[test]
    fn a_text_that_starts_with_a_tag_goes_as_written() {
        let written = "<table><tr><td>Total</td><td>10</td></tr></table>";
        let made = body(written);
        assert_eq!(made.html, written);
        assert!(made.text.contains("Total"), "{}", made.text);
    }

    #[test]
    fn an_image_that_names_a_file_goes_inside_the_mail() {
        let files = [file("logo.png"), file("chart 1.png"), file("report.pdf")];
        let html = "<p><img src=\"cid:logo.png\"><IMG alt='x' SRC='chart 1.png'/>\
                    <img src=\"https://x.example/a.png\"><img src=\"cid:gone.png\"><img data-src=\"logo.png\"></p>";
        let made = images(html, &files);
        assert_eq!(
            made.inline,
            vec![(0, "logo.png".to_string()), (1, "image2".to_string())]
        );
        assert!(
            made.html.contains("<img src=\"cid:logo.png\">"),
            "{}",
            made.html
        );
        assert!(made.html.contains("SRC='cid:image2'"), "{}", made.html);
        assert!(
            made.html.contains("https://x.example/a.png"),
            "{}",
            made.html
        );
        assert!(made.html.contains("cid:gone.png"), "{}", made.html);
        assert!(made.html.contains("data-src=\"logo.png\""), "{}", made.html);
        assert_eq!(made.warnings.len(), 1, "{:?}", made.warnings);
    }
}
