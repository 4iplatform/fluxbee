//! An HTML body turned into text (docs/digital-executive-v1-stage-4.md §3.2: "else the HTML turned
//! into text"), for a mail with no text part. Blocks and line breaks become lines, a quoted block
//! (`<blockquote>`) becomes `> ` lines, so [`crate::quote`] cuts it as it cuts a plain text's; the
//! head, styles and scripts are dropped; entities are decoded; a link keeps its address.

use mail_parser::decoders::html::add_html_token;

/// Elements that start and end a line.
const BLOCKS: &[&str] = &[
    "address", "article", "aside", "center", "dd", "div", "dl", "dt", "fieldset", "figure",
    "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "main", "nav", "p", "section",
    "table", "tr",
];

/// Elements whose content is never text.
const DROPPED: &[&str] = &["head", "script", "style", "title", "template", "noscript"];

/// `html` as text: one line per block, `\n` line ends, at most one blank line in a row.
pub fn html_to_text(html: &str) -> String {
    let mut out = TextOut::default();
    let mut rest = html;
    let mut dropped: Option<String> = None;
    let mut pre = 0usize;
    let mut lists: Vec<Option<usize>> = Vec::new();

    while !rest.is_empty() {
        let Some(open) = rest.find('<') else {
            if dropped.is_none() {
                out.text(&decode_entities(rest), pre > 0);
            }
            break;
        };
        if open > 0 {
            if dropped.is_none() {
                out.text(&decode_entities(&rest[..open]), pre > 0);
            }
            rest = &rest[open..];
            continue;
        }
        // A comment, a declaration or a processing instruction: skipped whole.
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment
                .find("-->")
                .map_or("", |end| &comment[end + "-->".len()..]);
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            rest = rest.find('>').map_or("", |end| &rest[end + 1..]);
            continue;
        }
        let end = tag_end(rest);
        let tag = &rest[1..end];
        let Some((name, closing, attributes)) = parse_tag(tag) else {
            // A '<' that starts no tag is text.
            if dropped.is_none() {
                out.text("<", pre > 0);
            }
            rest = &rest[1..];
            continue;
        };
        rest = if end < rest.len() {
            &rest[end + 1..]
        } else {
            ""
        };

        if let Some(inside) = dropped.as_deref() {
            // A head left open ends where the body starts, as a browser reads it.
            if (closing && name == inside) || (inside == "head" && name == "body" && !closing) {
                dropped = None;
            }
            continue;
        }
        if DROPPED.contains(&name.as_str()) {
            if !closing && !tag.trim_end().ends_with('/') {
                dropped = Some(name);
            }
            continue;
        }

        match (name.as_str(), closing) {
            ("br", _) => out.line_break(),
            ("hr", false) => {
                out.block();
                out.push("---");
                out.block();
            }
            ("pre", false) => {
                out.block();
                pre += 1;
            }
            ("pre", true) => {
                out.block();
                pre = pre.saturating_sub(1);
            }
            ("blockquote", false) => {
                out.block();
                out.depth += 1;
            }
            ("blockquote", true) => {
                out.block();
                out.depth = out.depth.saturating_sub(1);
            }
            ("ul", false) => {
                out.block();
                lists.push(None);
            }
            ("ol", false) => {
                out.block();
                lists.push(Some(0));
            }
            ("ul" | "ol", true) => {
                out.block();
                lists.pop();
            }
            ("li", false) => {
                out.block();
                let marker = match lists.last_mut() {
                    Some(Some(count)) => {
                        *count += 1;
                        format!("{count}. ")
                    }
                    _ => "- ".to_string(),
                };
                out.push(&marker);
            }
            ("li", true) => out.block(),
            ("td" | "th", false) => out.cell(),
            ("a", false) => {
                let href = attribute(&attributes, "href").map(|href| decode_entities(&href));
                out.links.push((href, String::new()));
            }
            ("a", true) => {
                if let Some((Some(href), text)) = out.links.pop() {
                    out.link_address(&href, &text);
                }
            }
            (block, _) if BLOCKS.contains(&block) => out.block(),
            _ => {}
        }
    }
    out.finish()
}

/// Where the tag that starts `rest` (at its '<') ends: its '>' outside quoted attribute values;
/// for a tag whose quotes never close, its first '>'; else the end of `rest`.
fn tag_end(rest: &str) -> usize {
    let mut quote: Option<char> = None;
    for (at, ch) in rest.char_indices().skip(1) {
        match (quote, ch) {
            (Some(open), _) if ch == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(ch),
            (None, '>') => return at,
            _ => {}
        }
    }
    rest.find('>').unwrap_or(rest.len())
}

/// A tag's name (lowercased), whether it closes, and its attributes' source. None when it is
/// no tag (`< 3`).
fn parse_tag(tag: &str) -> Option<(String, bool, String)> {
    let (closing, body) = match tag.strip_prefix('/') {
        Some(body) => (true, body),
        None => (false, tag),
    };
    if !body.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
        return None;
    }
    let name_len = body
        .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-' || ch == ':'))
        .unwrap_or(body.len());
    Some((
        body[..name_len].to_ascii_lowercase(),
        closing,
        body[name_len..].to_string(),
    ))
}

/// An attribute's value from a tag's attributes' source.
fn attribute(attributes: &str, name: &str) -> Option<String> {
    let lower = attributes.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let starts_a_word = lower[..at]
            .chars()
            .last()
            .is_none_or(|ch| ch.is_whitespace());
        let after = lower[from..].trim_start();
        if !starts_a_word || !after.starts_with('=') {
            continue;
        }
        let value_start = attributes.len() - after.len() + 1;
        let value = attributes[value_start..].trim_start();
        return Some(match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..]
                .split(quote)
                .next()
                .unwrap_or_default()
                .to_string(),
            _ => value
                .split(|ch: char| ch.is_whitespace() || ch == '>')
                .next()
                .unwrap_or_default()
                .to_string(),
        });
    }
    None
}

/// `text` with its HTML entities decoded (`&amp;`, `&eacute;`, `&#233;`, `&#xE9;`); an `&` that
/// starts none stays.
pub fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let candidate = &rest[at..];
        let entity_len = candidate
            .char_indices()
            .skip(1)
            .take(32)
            .find(|(_, ch)| !(ch.is_ascii_alphanumeric() || *ch == '#'))
            .filter(|(_, ch)| *ch == ';')
            .map(|(end, _)| end + 1);
        match entity_len {
            Some(len) if len > 2 => {
                add_html_token(&mut out, &candidate.as_bytes()[..len], false);
                rest = &candidate[len..];
            }
            _ => {
                out.push('&');
                rest = &candidate[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The text being written: lines, each with the quote depth it began at.
#[derive(Default)]
struct TextOut {
    lines: Vec<(usize, String)>,
    line: String,
    line_depth: usize,
    depth: usize,
    /// The last text ended in white space that is not written yet.
    pending_space: bool,
    /// The links open, each with its address and the text written inside it so far.
    links: Vec<(Option<String>, String)>,
}

impl TextOut {
    /// Text; collapsed to single spaces unless preformatted.
    fn text(&mut self, text: &str, preformatted: bool) {
        if preformatted {
            for (index, piece) in text.split('\n').enumerate() {
                if index > 0 {
                    self.line_break();
                }
                self.push(piece.trim_end_matches('\r'));
            }
            return;
        }
        let starts_with_space = text.starts_with(char::is_whitespace);
        let ends_with_space = text.ends_with(char::is_whitespace);
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.is_empty() {
            if !text.is_empty() {
                self.pending_space = !self.line.is_empty();
            }
            return;
        }
        if (starts_with_space || self.pending_space) && !self.line.is_empty() {
            self.push(" ");
        }
        self.push(&words.join(" "));
        self.pending_space = ends_with_space;
    }

    fn push(&mut self, text: &str) {
        if self.line.is_empty() {
            self.line_depth = self.depth;
        }
        self.line.push_str(text);
        for (_, link_text) in &mut self.links {
            link_text.push_str(text);
        }
    }

    /// Ends the line, even an empty one.
    fn line_break(&mut self) {
        let line = std::mem::take(&mut self.line);
        let depth = if line.is_empty() {
            self.depth
        } else {
            self.line_depth
        };
        self.lines.push((depth, line));
        self.pending_space = false;
    }

    /// Ends the line unless it is empty.
    fn block(&mut self) {
        if !self.line.is_empty() {
            self.line_break();
        }
        self.pending_space = false;
    }

    fn cell(&mut self) {
        if !self.line.is_empty() {
            self.push("  ");
        }
        self.pending_space = false;
    }

    /// After a link's text: its web address, unless the text already says it.
    fn link_address(&mut self, href: &str, text: &str) {
        let href = href.trim();
        if !(href.starts_with("http://") || href.starts_with("https://")) {
            return;
        }
        let bare = href
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/');
        if text.contains(bare) {
            return;
        }
        self.push(&format!(" ({href})"));
    }

    fn finish(mut self) -> String {
        self.block();
        let mut out: Vec<String> = Vec::new();
        for (depth, line) in self.lines {
            let line = line.trim_end();
            let text = if depth > 0 {
                let prefix = "> ".repeat(depth);
                if line.is_empty() {
                    prefix.trim_end().to_string()
                } else {
                    format!("{prefix}{line}")
                }
            } else {
                line.to_string()
            };
            let blank = text.trim().is_empty();
            if blank && out.last().is_none_or(|last| last.trim().is_empty()) {
                continue;
            }
            out.push(text);
        }
        while out.last().is_some_and(|last| last.trim().is_empty()) {
            out.pop();
        }
        out.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_and_breaks_become_lines() {
        let text = html_to_text(
            "<div>Hello Laura,</div><div><br></div><div>the list:</div>\
             <ul><li>one</li><li>two</li></ul><ol><li>first</li></ol><p>Bye</p>",
        );
        assert_eq!(
            text,
            "Hello Laura,\n\nthe list:\n- one\n- two\n1. first\nBye"
        );
    }

    #[test]
    fn the_head_styles_scripts_and_comments_are_dropped() {
        let text = html_to_text(
            "<!DOCTYPE html><html><head><title>T</title><style>p{}</style></head>\
             <body><!-- a note --><script>alert(1)</script><p>Only this</p></body></html>",
        );
        assert_eq!(text, "Only this");
        // A head never closed ends at the body.
        assert_eq!(
            html_to_text("<html><head><meta charset=utf-8><body><p>Still read</p></body>"),
            "Still read"
        );
    }

    #[test]
    fn entities_are_decoded_and_white_space_collapses() {
        assert_eq!(
            html_to_text("<p>Caf&eacute;   &amp;\n r&#233;sum&#xE9;&nbsp;done &copy; &bogus</p>"),
            "Café & résumé done © &bogus"
        );
        assert_eq!(decode_entities("a & b &lt;c&gt;"), "a & b <c>");
    }

    #[test]
    fn a_quoted_block_becomes_quoted_lines() {
        let text = html_to_text(
            "<div>Yes, attached.</div><div class=\"gmail_quote\"><div>On Sat, 28 Nov 2026, \
             Juan wrote:<br></div><blockquote class=\"gmail_quote\"><div>Can you send it?</div>\
             <blockquote><div>older</div></blockquote></blockquote></div>",
        );
        assert_eq!(
            text,
            "Yes, attached.\nOn Sat, 28 Nov 2026, Juan wrote:\n> Can you send it?\n> > older"
        );
    }

    #[test]
    fn a_link_keeps_its_address_unless_its_text_says_it() {
        assert_eq!(
            html_to_text("<p><a href=\"https://shop.example/a?b=1&amp;c=2\">the list</a></p>"),
            "the list (https://shop.example/a?b=1&c=2)"
        );
        assert_eq!(
            html_to_text("<p><a href='https://shop.example/'>shop.example</a></p>"),
            "shop.example"
        );
        assert_eq!(
            html_to_text("<p><a href=\"mailto:ana@client.example\">Ana</a></p>"),
            "Ana"
        );
    }

    #[test]
    fn preformatted_text_keeps_its_lines_and_cells_are_spaced() {
        assert_eq!(
            html_to_text("<pre>a  b\nc</pre><table><tr><td>x</td><td>y</td></tr></table>"),
            "a  b\nc\nx  y"
        );
    }

    #[test]
    fn a_stray_angle_bracket_is_text() {
        assert_eq!(html_to_text("<p>3 < 4 and 5 > 2</p>"), "3 < 4 and 5 > 2");
    }
}
