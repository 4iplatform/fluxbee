//! A reply built (docs/digital-executive-v1-stage-4.md §3.5): from the ED, to the recipients its
//! reply target names, in the thread (`In-Reply-To`, `References`), with a single `Re:`, a new
//! Message-ID on the ED's domain and the date; its body text and HTML from the ED's markdown, the
//! previous mail quoted below ("On <date>, <name> wrote:" and `> ` lines; a blockquote in the
//! HTML).

use mail_builder::headers::address::Address;
use mail_builder::MessageBuilder;
use pulldown_cmark::{html, CowStr, Event, Options, Parser, Tag, TagEnd};

use crate::context::{bare_id, MailReplyTarget};
use crate::parse::{normalize_address, MailAddress, ParsedMail};

/// The mail a reply quotes: when it was sent, who wrote it, and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyQuote {
    /// The mail's `Date` as RFC 2822 writes it.
    pub date: Option<String>,
    pub author: MailAddress,
    pub text: String,
}

impl ReplyQuote {
    /// The quote of `mail`: its sender, its date and its whole text.
    pub fn of(mail: &ParsedMail) -> Option<Self> {
        Some(Self {
            date: mail.date_rfc2822.clone(),
            author: mail.from.clone()?,
            text: mail.text.clone(),
        })
    }

    /// "On <date>, <name> <<address>> wrote:".
    pub fn attribution(&self) -> String {
        match self.date.as_deref() {
            Some(date) => format!("On {date}, {} wrote:", self.author.display()),
            None => format!("{} wrote:", self.author.display()),
        }
    }
}

/// What a reply is made of.
#[derive(Debug, Clone)]
pub struct ReplyDraft<'a> {
    /// The ED's name, as identity holds it.
    pub from_name: Option<&'a str>,
    /// The ED's address: the mailbox.
    pub from_address: &'a str,
    pub target: &'a MailReplyTarget,
    /// The ED's answer, in markdown.
    pub markdown: &'a str,
    pub quote: Option<&'a ReplyQuote>,
    /// Seconds since the epoch.
    pub date: i64,
    /// The reply's Message-ID, without angle brackets ([`new_message_id`]).
    pub message_id: &'a str,
}

/// A reply as it is sent: its bytes (CRLF line ends), its Message-ID (without angle brackets),
/// and its recipients (`To` and `Cc`), the SMTP envelope's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltReply {
    pub raw: Vec<u8>,
    pub message_id: String,
    pub recipients: Vec<String>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ReplyError {
    #[error("the reply has no recipient but the ED itself")]
    NoRecipients,
    #[error("the reply could not be written: {0}")]
    Write(String),
}

/// A new Message-ID on the domain of `address` (the ED's), without angle brackets.
pub fn new_message_id(address: &str) -> String {
    let address = normalize_address(address);
    let domain = address
        .rsplit_once('@')
        .map(|(_, domain)| domain)
        .filter(|domain| !domain.is_empty())
        .unwrap_or("localhost");
    format!("{}@{domain}", uuid::Uuid::new_v4().simple())
}

/// The reply `draft` describes, as bytes ready to send.
pub fn build_reply(draft: &ReplyDraft<'_>) -> Result<BuiltReply, ReplyError> {
    let own = normalize_address(draft.from_address);
    let mut seen: Vec<String> = vec![own.clone()];
    let mut keep = |addresses: &[String]| -> Vec<String> {
        let mut out = Vec::new();
        for address in addresses {
            let address = normalize_address(address);
            if !address.is_empty() && !seen.contains(&address) {
                seen.push(address.clone());
                out.push(address);
            }
        }
        out
    };
    let to = keep(&draft.target.to);
    let cc = keep(&draft.target.cc);
    if to.is_empty() && cc.is_empty() {
        return Err(ReplyError::NoRecipients);
    }

    let mut text = markdown_to_text(draft.markdown);
    let mut html_body = markdown_to_html(draft.markdown);
    if let Some(quote) = draft.quote {
        text.push_str("\n\n");
        text.push_str(&quote_text(quote));
        html_body.push_str(&quote_html(quote));
    }
    let html_page = format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"></head><body>\n{html_body}\
         </body></html>\n"
    );
    let text = text.replace('\n', "\r\n");

    let from = Address::new_address(
        draft
            .from_name
            .map(str::trim)
            .filter(|name| !name.is_empty()),
        own.clone(),
    );
    let addresses = |list: &[String]| -> Address<'static> {
        Address::new_list(
            list.iter()
                .map(|address| Address::new_address(None::<String>, address.clone()))
                .collect(),
        )
    };
    let references: Vec<String> = draft.target.reply_references();
    let mut builder = MessageBuilder::new()
        .from(from)
        .subject(draft.target.subject.clone())
        .message_id(bare_id(draft.message_id))
        .in_reply_to(bare_id(&draft.target.message_id))
        .references(references)
        .date(draft.date)
        .text_body(text)
        .html_body(html_page);
    if !to.is_empty() {
        builder = builder.to(addresses(&to));
    }
    if !cc.is_empty() {
        builder = builder.cc(addresses(&cc));
    }
    let raw = builder
        .write_to_vec()
        .map_err(|error| ReplyError::Write(error.to_string()))?;
    let mut recipients = to;
    recipients.extend(cc);
    Ok(BuiltReply {
        raw,
        message_id: bare_id(draft.message_id),
        recipients,
    })
}

/// The quote in the text: the attribution, then the mail's lines after `> `.
fn quote_text(quote: &ReplyQuote) -> String {
    let mut out = quote.attribution();
    for line in quote.text.trim_end().lines() {
        out.push('\n');
        if line.is_empty() {
            out.push('>');
        } else {
            out.push_str("> ");
            out.push_str(line);
        }
    }
    out
}

/// The quote in the HTML: the attribution, then the mail's text in a blockquote.
fn quote_html(quote: &ReplyQuote) -> String {
    let lines: Vec<String> = quote.text.trim_end().lines().map(escape_html).collect();
    format!(
        "<div class=\"fluxbee_quote\"><p>{}</p>\n<blockquote type=\"cite\" style=\"margin:0 0 0 \
         .8ex;border-left:1px solid #ccc;padding-left:1ex\">{}</blockquote></div>\n",
        escape_html(&quote.attribution()),
        lines.join("<br>\n")
    )
}

/// `text` safe in HTML.
pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn markdown_options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// Whether a link may go in a mail as it is: the web, mail and phone ones, and relative ones.
fn safe_link(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    match lower.split_once(':') {
        Some((scheme, _)) if !scheme.contains('/') => {
            matches!(scheme, "http" | "https" | "mailto" | "tel")
        }
        _ => true,
    }
}

/// The ED's markdown as HTML. Raw HTML in it is shown as text, an image becomes a link to it (a
/// reply loads nothing remote), and a link of another scheme than the web's, mail's or phone's
/// leads nowhere.
pub fn markdown_to_html(markdown: &str) -> String {
    let events = Parser::new_ext(markdown, markdown_options()).map(|event| match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) => Event::Start(Tag::Link {
            link_type,
            dest_url: if safe_link(&dest_url) {
                dest_url
            } else {
                CowStr::Borrowed("#")
            },
            title,
            id,
        }),
        Event::End(TagEnd::Image) => Event::End(TagEnd::Link),
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) if !safe_link(&dest_url) => Event::Start(Tag::Link {
            link_type,
            dest_url: CowStr::Borrowed("#"),
            title,
            id,
        }),
        other => other,
    });
    let mut out = String::new();
    html::push_html(&mut out, events);
    out
}

/// The ED's markdown flattened to text: its words and lines as written, headings and paragraphs
/// apart, list items with their markers, quotes after `> `, a link's address after its text.
pub fn markdown_to_text(markdown: &str) -> String {
    let mut flat = Flattener::default();
    for event in Parser::new_ext(markdown, markdown_options()) {
        flat.event(event);
    }
    flat.finish()
}

#[derive(Default)]
struct Flattener {
    out: String,
    at_line_start: bool,
    started: bool,
    quote_depth: usize,
    lists: Vec<Option<u64>>,
    links: Vec<(String, usize)>,
    in_code_block: bool,
    row_cells: usize,
}

impl Flattener {
    fn write(&mut self, text: &str) {
        for (index, piece) in text.split('\n').enumerate() {
            if index > 0 {
                self.newline();
            }
            if piece.is_empty() {
                continue;
            }
            if self.at_line_start || self.out.is_empty() {
                let prefix = "> ".repeat(self.quote_depth);
                self.out.push_str(&prefix);
                self.at_line_start = false;
            }
            self.out.push_str(piece);
            self.started = true;
        }
    }

    fn newline(&mut self) {
        if self.quote_depth > 0 && self.at_line_start {
            self.out.push_str(&">".repeat(self.quote_depth));
        }
        self.out.push('\n');
        self.at_line_start = true;
    }

    fn end_line(&mut self) {
        if !self.out.is_empty() && !self.at_line_start {
            self.newline();
        }
    }

    /// A new block: on its own line, a blank line after the one before (none inside a list).
    fn block(&mut self) {
        if !self.started {
            return;
        }
        self.end_line();
        if self.lists.is_empty() && !self.out.ends_with("\n\n") {
            self.newline();
        }
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(end) => self.end(end),
            Event::Text(text) => self.write(&text),
            Event::Code(code) => self.write(&code),
            Event::Html(raw) | Event::InlineHtml(raw) => self.write(&raw),
            Event::InlineMath(math) | Event::DisplayMath(math) => self.write(&math),
            Event::FootnoteReference(label) => self.write(&format!("[{label}]")),
            Event::SoftBreak | Event::HardBreak => self.newline(),
            Event::Rule => {
                self.block();
                self.write("----");
                self.end_line();
            }
            Event::TaskListMarker(done) => self.write(if done { "[x] " } else { "[ ] " }),
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph | Tag::Heading { .. } | Tag::HtmlBlock => self.block(),
            Tag::BlockQuote(_) => {
                self.block();
                self.quote_depth += 1;
            }
            Tag::CodeBlock(_) => {
                self.block();
                self.in_code_block = true;
            }
            Tag::List(first) => {
                if self.lists.is_empty() {
                    self.block();
                } else {
                    self.end_line();
                }
                self.lists.push(first);
            }
            Tag::Item => {
                self.end_line();
                let indent = "  ".repeat(self.lists.len().saturating_sub(1));
                let marker = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let marker = format!("{indent}{number}. ");
                        *number += 1;
                        marker
                    }
                    _ => format!("{indent}- "),
                };
                self.write(&marker);
            }
            Tag::Table(_) => self.block(),
            Tag::TableHead | Tag::TableRow => {
                self.end_line();
                self.row_cells = 0;
            }
            Tag::TableCell => {
                if self.row_cells > 0 {
                    self.write(" | ");
                }
                self.row_cells += 1;
            }
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                self.links.push((dest_url.to_string(), self.out.len()));
            }
            _ => {}
        }
    }

    fn end(&mut self, end: TagEnd) {
        match end {
            TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::HtmlBlock => self.end_line(),
            TagEnd::BlockQuote(_) => {
                self.end_line();
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                self.in_code_block = false;
                self.end_line();
            }
            TagEnd::List(_) => {
                self.lists.pop();
                self.end_line();
            }
            TagEnd::Item | TagEnd::TableHead | TagEnd::TableRow => self.end_line(),
            TagEnd::Link | TagEnd::Image => {
                if let Some((url, from)) = self.links.pop() {
                    let shown = self.out.get(from..).unwrap_or_default().to_string();
                    let bare = url.strip_prefix("mailto:").unwrap_or(&url);
                    if !url.is_empty() && !shown.contains(bare) {
                        self.write(&format!(" ({url})"));
                    }
                }
            }
            _ => {}
        }
    }

    fn finish(self) -> String {
        let lines: Vec<&str> = self.out.lines().map(str::trim_end).collect();
        let mut out: Vec<&str> = Vec::new();
        for line in lines {
            if line.is_empty() && out.last().is_none_or(|last| last.is_empty()) {
                continue;
            }
            out.push(line);
        }
        while out.last().is_some_and(|last| last.is_empty()) {
            out.pop();
        }
        out.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::reply_target_of;
    use crate::parse::parse_mail;
    use crate::parse::tests::plain_mail;

    #[test]
    fn markdown_is_flattened_to_text() {
        let markdown = "# Delivery\n\nHello **Juan**,\nthe *list*:\n\n- one\n- two\n  1. a\n\n\
                        1. first\n2. second\n\n> a quote\n\nSee [the site](https://shop.example) \
                        or <https://shop.example/b>.\n\n```\ncode  line\n```\n";
        assert_eq!(
            markdown_to_text(markdown),
            "Delivery\n\nHello Juan,\nthe list:\n\n- one\n- two\n  1. a\n\n1. first\n2. second\n\n\
             > a quote\n\nSee the site (https://shop.example) or https://shop.example/b.\n\n\
             code  line"
        );
    }

    #[test]
    fn markdown_is_rendered_to_html_without_raw_html_or_remote_images() {
        let html = markdown_to_html(
            "Hello **Juan** <script>x()</script>\n\n![logo](https://track.example/p.png) \
             [bad](javascript:alert(1))",
        );
        assert!(html.contains("<strong>Juan</strong>"), "{html}");
        assert!(html.contains("&lt;script&gt;"), "{html}");
        assert!(!html.contains("<img"), "{html}");
        assert!(
            html.contains("<a href=\"https://track.example/p.png\">logo</a>"),
            "{html}"
        );
        assert!(html.contains("<a href=\"#\">bad</a>"), "{html}");
    }

    fn header<'a>(raw: &'a str, name: &str) -> Option<&'a str> {
        let mut found = None;
        for line in raw.split("\r\n") {
            if line.is_empty() {
                break;
            }
            if let Some((field, value)) = line.split_once(':') {
                if field.eq_ignore_ascii_case(name) {
                    found = Some(value.trim());
                }
            }
        }
        found
    }

    #[test]
    fn a_reply_threads_answers_all_and_quotes_the_mail() {
        let parsed = parse_mail(&plain_mail()).unwrap();
        let target = reply_target_of(&parsed, "laura@acme.example");
        let quote = ReplyQuote::of(&parsed).unwrap();
        let message_id = new_message_id("Laura@acme.example");
        assert!(message_id.ends_with("@acme.example"), "{message_id}");
        let built = build_reply(&ReplyDraft {
            from_name: Some("Laura"),
            from_address: "laura@acme.example",
            target: &target,
            markdown: "Thanks **Juan**, received.",
            quote: Some(&quote),
            date: 1_795_874_600,
            message_id: &message_id,
        })
        .unwrap();
        assert_eq!(
            built.recipients,
            vec![
                "juan@client.example",
                "ana@client.example",
                "pedro@acme.example"
            ]
        );
        assert_eq!(built.message_id, message_id);

        // Read back as any client reads it.
        let reply = parse_mail(&built.raw).unwrap();
        assert_eq!(
            reply.from,
            Some(MailAddress::new("laura@acme.example", Some("Laura")))
        );
        let to: Vec<&str> = reply.to.iter().map(|a| a.address.as_str()).collect();
        assert_eq!(to, vec!["juan@client.example", "ana@client.example"]);
        let cc: Vec<&str> = reply.cc.iter().map(|a| a.address.as_str()).collect();
        assert_eq!(cc, vec!["pedro@acme.example"]);
        assert_eq!(reply.subject, "Re: March delivery");
        assert_eq!(reply.message_id.as_deref(), Some(message_id.as_str()));
        assert_eq!(reply.in_reply_to, vec!["abc@client.example"]);
        assert_eq!(
            reply.references,
            vec![
                "root@client.example",
                "prev@acme.example",
                "abc@client.example"
            ]
        );
        assert_eq!(reply.date, Some(1_795_874_600));
        assert_eq!(
            reply.text,
            "Thanks Juan, received.\n\nOn Sat, 28 Nov 2026 11:02:11 -0300, Juan Pérez \
             <juan@client.example> wrote:\n> Hello Laura,\n>\n> the delivery is ready."
        );
        let html = reply.html.expect("an HTML body");
        assert!(html.contains("<strong>Juan</strong>"), "{html}");
        assert!(html.contains("<blockquote type=\"cite\""), "{html}");
        assert!(
            html.contains("Juan Pérez &lt;juan@client.example&gt; wrote:"),
            "{html}"
        );
        let raw = String::from_utf8_lossy(&built.raw).to_string();
        assert!(
            header(&raw, "Content-Type")
                .unwrap()
                .starts_with("multipart/alternative"),
            "{raw}"
        );
    }

    #[test]
    fn a_reply_with_only_the_ed_to_answer_is_refused() {
        let target = MailReplyTarget {
            message_id: "<a@x>".to_string(),
            references: Vec::new(),
            to: vec!["LAURA@acme.example".to_string()],
            cc: Vec::new(),
            subject: "Re: x".to_string(),
        };
        let result = build_reply(&ReplyDraft {
            from_name: None,
            from_address: "laura@acme.example",
            target: &target,
            markdown: "x",
            quote: None,
            date: 0,
            message_id: "m@acme.example",
        });
        assert_eq!(result, Err(ReplyError::NoRecipients));
    }
}
