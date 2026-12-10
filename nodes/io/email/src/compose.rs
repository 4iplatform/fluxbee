//! An answer and a new mail built (§9, §11): their people, their thread, their body and files.

use mail_builder::headers::address::Address;
use mail_builder::headers::content_type::ContentType;
use mail_builder::headers::date::Date;
use mail_builder::headers::raw::Raw;
use mail_builder::mime::MimePart;
use mail_builder::MessageBuilder;
use mail_parser::decoders::html::text_to_html;
use serde::{Deserialize, Serialize};

use crate::address::{is_ed, Addr};
use crate::body::{body, images};
use crate::ids::{bare, make_id, thread_ids};
use crate::read::{File, Mail};

/// The most people an answer writes to, in `To` and `Cc` together; past them, the writer alone
/// (§9).
const ANSWER_PEOPLE_MAX: usize = 50;

/// The longest subject a new mail's first line makes (§11).
const SUBJECT_FROM_LINE_MAX_CHARS: usize = 78;

/// Among how many of a new mail's first lines with text its `Subject:` line is looked for (§11,
/// FINDINGS A-476).
const SUBJECT_LINE_WITHIN: usize = 5;

/// How an answer replies to a mail: the params of the arrival's reply (§7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyParams {
    /// The Message-ID of the mail answered, without `<>`.
    pub message_id: String,
    /// The thread's ids before it, past 20 the first and the last 19.
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default)]
    pub to: Vec<Addr>,
    #[serde(default)]
    pub cc: Vec<Addr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
}

/// How a new mail goes into the conversation an open made (§11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewParams {
    /// The conversation's root: a Message-ID of the ED's that no mail carries.
    pub root: String,
}

impl NewParams {
    /// A new conversation of the ED's: its root is made, nothing is sent and nothing is kept.
    pub fn open(ed: &str) -> Self {
        Self { root: make_id(ed) }
    }
}

/// The ED a mail goes from: its address, and its name as identity has it (A-444).
#[derive(Debug, Clone, Copy)]
pub struct Ed<'a> {
    pub address: &'a str,
    pub name: Option<&'a str>,
}

/// A mail built, ready to go.
#[derive(Debug, Clone)]
pub struct Built {
    /// The mail (RFC 5322), as SMTP's `DATA` and IMAP's `APPEND` take it.
    pub raw: Vec<u8>,
    /// Its Message-ID, without `<>`.
    pub message_id: String,
    /// Who it goes to, its `To` and `Cc` each once: SMTP's `RCPT TO`.
    pub recipients: Vec<String>,
    /// What went otherwise than written, for the node's WARN.
    pub warnings: Vec<String>,
}

/// An answer to a mail (§9).
#[derive(Debug, Clone, Copy)]
pub struct Answer<'a> {
    pub ed: Ed<'a>,
    /// The reply's address: the mail's `Reply-To`, else its `From`.
    pub to: &'a str,
    pub params: &'a ReplyParams,
    pub text: &'a str,
    pub files: &'a [File],
    /// The mail answered, when the mailbox found it: it goes whole, as the quote.
    pub quote: Option<&'a Mail>,
    /// The skeleton's own notice rather than the ED's answer: to the writer alone, as an automatic
    /// answer goes (RFC 3834), with `Auto-Submitted: auto-replied` and no quote.
    pub notice: bool,
}

/// A new mail in a conversation an open made (§11).
#[derive(Debug, Clone, Copy)]
pub struct NewMail<'a> {
    pub ed: Ed<'a>,
    /// The person's address: the open's reply's.
    pub to: &'a str,
    pub params: &'a NewParams,
    pub text: &'a str,
    pub files: &'a [File],
}

/// The answer, as Gmail's and Outlook's reply-all make it (§9).
pub fn answer(answer: &Answer) -> Built {
    let mut warnings = Vec::new();
    let ed = answer.ed;
    let writer = writer(answer);
    let (to, cc) = if answer.notice {
        (alone(writer, ed.address), Vec::new())
    } else {
        reply_all(writer, answer.params, ed.address, &mut warnings)
    };
    let (_, text) = split_subject(answer.text);
    let subject = reply_subject(answer.params.subject.as_deref());
    let references = thread_ids(
        answer
            .params
            .references
            .iter()
            .map(String::as_str)
            .chain([answer.params.message_id.as_str()]),
    );
    let message_id = make_id(ed.address);
    let mut builder = headers(ed, &to, &cc, &subject, &message_id);
    let answered = bare(&answer.params.message_id);
    if !answered.is_empty() {
        builder = builder.in_reply_to(answered.to_string());
    }
    if !references.is_empty() {
        builder = builder.references(references);
    }
    if answer.notice {
        builder = builder.header("Auto-Submitted", Raw::new("auto-replied"));
    }
    let quote = answer.quote.filter(|_| !answer.notice);
    let recipients = recipients(&to, &cc);
    finish(
        builder,
        text,
        answer.files,
        quote,
        message_id,
        recipients,
        warnings,
    )
}

/// A new mail: its subject from its line `Subject: …`, which leaves its text with whatever came
/// before it (§11).
pub fn new_mail(mail: &NewMail) -> Built {
    let mut warnings = Vec::new();
    let (subject, text, before) = new_mail_subject(mail.text);
    if before > 0 {
        warnings.push(format!(
            "the new mail's text had {before} line(s) before its 'Subject:' line: left out of \
             the mail"
        ));
    }
    let (subject, text) = match subject {
        Some(subject) if !subject.is_empty() => (subject, text),
        _ => {
            let first = text
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or_default();
            warnings.push(
                "the new mail's text gives no subject on a 'Subject:' line: its first line is \
                 the subject"
                    .to_string(),
            );
            let subject: String = first.chars().take(SUBJECT_FROM_LINE_MAX_CHARS).collect();
            (subject.trim().to_string(), text)
        }
    };
    let to = alone(Addr::new(mail.to, None), mail.ed.address);
    let message_id = make_id(mail.ed.address);
    let mut builder = headers(mail.ed, &to, &[], &subject, &message_id);
    let root = bare(&mail.params.root);
    if !root.is_empty() {
        builder = builder.references(root.to_string());
    }
    let recipients = recipients(&to, &[]);
    finish(
        builder, text, mail.files, None, message_id, recipients, warnings,
    )
}

/// The reply's address, with its name as the mail answered gives it, when the mailbox found it.
fn writer(answer: &Answer) -> Addr {
    let address = answer.to.trim().to_lowercase();
    let name = answer
        .quote
        .map(Mail::reply_address)
        .filter(|person| person.address == address)
        .and_then(|person| person.name.as_deref());
    Addr::new(&address, name)
}

/// `person` alone, unless it is the ED.
fn alone(person: Addr, ed: &str) -> Vec<Addr> {
    if is_ed(&person.address, ed) {
        Vec::new()
    } else {
        vec![person]
    }
}

/// `To`: the writer and the mail's `To`; `Cc`: its `Cc`. Never the ED nor its `+` forms, each
/// person once, never a `Bcc`; past 50, the writer alone.
fn reply_all(
    writer: Addr,
    params: &ReplyParams,
    ed: &str,
    warnings: &mut Vec<String>,
) -> (Vec<Addr>, Vec<Addr>) {
    let mut seen: Vec<String> = Vec::new();
    let mut keep = |person: &Addr| {
        if is_ed(&person.address, ed) || seen.contains(&person.address) {
            return false;
        }
        seen.push(person.address.clone());
        true
    };
    let to: Vec<Addr> = std::iter::once(&writer)
        .chain(&params.to)
        .filter(|person| keep(person))
        .cloned()
        .collect();
    let cc: Vec<Addr> = params
        .cc
        .iter()
        .filter(|person| keep(person))
        .cloned()
        .collect();
    if to.len() + cc.len() > ANSWER_PEOPLE_MAX {
        warnings.push(format!(
            "the mail answered has more than {ANSWER_PEOPLE_MAX} people: the answer goes to its \
             writer alone"
        ));
        return (alone(writer, ed), Vec::new());
    }
    (to, cc)
}

fn recipients(to: &[Addr], cc: &[Addr]) -> Vec<String> {
    let mut recipients: Vec<String> = Vec::new();
    for person in to.iter().chain(cc) {
        if !recipients.contains(&person.address) {
            recipients.push(person.address.clone());
        }
    }
    recipients
}

/// `Re: ` and the subject without the `Re:` it carried, or its forms in the languages the quoted
/// history knows (`AW:`, `RES:`, `RIF:`, `Re[2]:`).
fn reply_subject(subject: Option<&str>) -> String {
    let mut rest = subject.unwrap_or_default().trim();
    while let Some(stripped) = strip_reply_mark(rest) {
        rest = stripped;
    }
    if rest.is_empty() {
        "Re:".to_string()
    } else {
        format!("Re: {rest}")
    }
}

fn strip_reply_mark(subject: &str) -> Option<&str> {
    for mark in ["re", "aw", "res", "rif"] {
        let Some(head) = subject.get(..mark.len()) else {
            continue;
        };
        if !head.eq_ignore_ascii_case(mark) {
            continue;
        }
        let mut rest = &subject[mark.len()..];
        // A count, `Re[2]:` or `Re(2):`.
        if let Some(open @ ('[' | '(')) = rest.chars().next() {
            let close = if open == '[' { ']' } else { ')' };
            let count_end = rest.find(close)?;
            if !rest[1..count_end].chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            rest = &rest[count_end + 1..];
        }
        if let Some(rest) = rest.strip_prefix(':') {
            return Some(rest.trim_start());
        }
    }
    None
}

/// A `Subject:` line at the text's start: its subject, and the text without it.
fn split_subject(text: &str) -> (Option<String>, &str) {
    let start = text.trim_start_matches(['\r', '\n']);
    let (first, rest) = start.split_once('\n').unwrap_or((start, ""));
    match subject_of(first.trim()) {
        Some(subject) => (Some(subject), rest.trim_start_matches(['\r', '\n'])),
        None => (None, text),
    }
}

/// A new mail's `Subject:` line, on one of its first `SUBJECT_LINE_WITHIN` lines with text (§11):
/// its subject, the text after it, and how many lines with text came before it. Those are the
/// model's own note, never the mail's, and leave with the line (FINDINGS A-476). Without such a
/// line: no subject, the text whole.
fn new_mail_subject(text: &str) -> (Option<String>, &str, usize) {
    let mut before = 0;
    let mut rest = text;
    while before < SUBJECT_LINE_WITHIN && !rest.is_empty() {
        let (line, after) = rest.split_once('\n').unwrap_or((rest, ""));
        let line = line.trim();
        if !line.is_empty() {
            if let Some(subject) = subject_of(line) {
                return (
                    Some(subject),
                    after.trim_start_matches(['\r', '\n']),
                    before,
                );
            }
            before += 1;
        }
        rest = after;
    }
    (None, text, 0)
}

/// What a trimmed `line` says as a `Subject:` line, when it is one.
fn subject_of(line: &str) -> Option<String> {
    match line.get(..8) {
        Some(label) if label.eq_ignore_ascii_case("subject:") => Some(line[8..].trim().to_string()),
        _ => None,
    }
}

fn headers<'x>(
    ed: Ed<'x>,
    to: &'x [Addr],
    cc: &'x [Addr],
    subject: &str,
    message_id: &str,
) -> MessageBuilder<'x> {
    let name = ed.name.map(str::trim).filter(|name| !name.is_empty());
    let mut builder = MessageBuilder::new()
        .from(Address::new_address(name, ed.address.trim()))
        .subject(subject.to_string())
        .message_id(message_id.to_string())
        .date(Date::now());
    if !to.is_empty() {
        builder = builder.to(list(to));
    }
    if !cc.is_empty() {
        builder = builder.cc(list(cc));
    }
    builder
}

fn list(people: &[Addr]) -> Address<'_> {
    Address::new_list(
        people
            .iter()
            .map(|person| Address::new_address(person.name.as_deref(), person.address.as_str()))
            .collect(),
    )
}

/// The body, its images and files, and the quote; then the mail.
fn finish(
    builder: MessageBuilder,
    text: &str,
    files: &[File],
    quote: Option<&Mail>,
    message_id: String,
    recipients: Vec<String>,
    mut warnings: Vec<String>,
) -> Built {
    let made = body(text);
    let pictured = images(&made.html, files);
    warnings.extend(pictured.warnings);
    let mut html = pictured.html;
    let mut plain = made.text;
    if let Some(quote) = quote {
        plain = format!("{}\n\n{}", plain.trim_end(), quote_text(quote));
        html = with_quote(&html, &quote_html(quote));
    }
    let html_part = MimePart::new("text/html", crlf(&html));
    let html_side = if pictured.inline.is_empty() {
        html_part
    } else {
        let mut related = vec![html_part];
        for (index, cid) in &pictured.inline {
            let file = &files[*index];
            related.push(
                MimePart::new(content_type(file), file.bytes.as_slice())
                    .inline()
                    .cid(cid.clone()),
            );
        }
        MimePart::new("multipart/related", related)
    };
    let alternative = MimePart::new(
        "multipart/alternative",
        vec![MimePart::new("text/plain", crlf(&plain)), html_side],
    );
    let attachments: Vec<MimePart> = files
        .iter()
        .enumerate()
        .filter(|(index, _)| !pictured.inline.iter().any(|(named, _)| named == index))
        .map(|(_, file)| {
            MimePart::new(content_type(file), file.bytes.as_slice()).attachment(file.name.clone())
        })
        .collect();
    let root = if attachments.is_empty() {
        alternative
    } else {
        let mut parts = vec![alternative];
        parts.extend(attachments);
        MimePart::new("multipart/mixed", parts)
    };
    // Writing to memory does not fail.
    let raw = builder.body(root).write_to_vec().unwrap_or_default();
    Built {
        raw,
        message_id,
        recipients,
        warnings,
    }
}

fn content_type(file: &File) -> ContentType<'static> {
    let mime = file
        .mime
        .clone()
        .unwrap_or_else(|| "application/octet-stream".to_string());
    ContentType::new(mime).attribute("name", file.name.clone())
}

/// Lines ended by CRLF, as a mail's are.
fn crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// The quote's heading, with no words, so no English "wrote:" goes in a Spanish mail; its time in
/// the original mail's own zone (§9).
fn heading(mail: &Mail) -> String {
    let who = mail.writer.display();
    match mail.date {
        Some(date) => format!("{who} · {}", date.format("%Y-%m-%d %H:%M %z")),
        None => who,
    }
}

fn quote_text(mail: &Mail) -> String {
    let quoted: Vec<String> = mail
        .body
        .lines()
        .map(|line| {
            if line.is_empty() {
                ">".to_string()
            } else {
                format!("> {line}")
            }
        })
        .collect();
    format!("{}\n{}", heading(mail), quoted.join("\n"))
}

fn quote_html(mail: &Mail) -> String {
    let inner = match &mail.html {
        Some(html) => inner_body(html).to_string(),
        None => inner_body(&text_to_html(&mail.body)).to_string(),
    };
    format!(
        "<div>{}</div>\n<blockquote type=\"cite\" style=\"margin:0 0 0 .8ex;\
         border-left:1px solid #ccc;padding-left:1ex\">\n{inner}\n</blockquote>",
        escape(&heading(mail))
    )
}

/// The quote after the ED's HTML, inside its `<body>` when it has one.
fn with_quote(html: &str, quote: &str) -> String {
    match html.to_ascii_lowercase().rfind("</body>") {
        Some(at) => format!("{}<br>\n{quote}\n{}", &html[..at], &html[at..]),
        None => format!("{html}\n<br>\n{quote}"),
    }
}

/// What a document's `<body>` holds, or the HTML whole when it has none.
fn inner_body(html: &str) -> &str {
    let lower = html.to_ascii_lowercase();
    let start = lower
        .find("<body")
        .and_then(|at| lower[at..].find('>').map(|end| at + end + 1))
        .unwrap_or(0);
    let end = lower
        .rfind("</body>")
        .filter(|&end| end >= start)
        .unwrap_or(html.len());
    &html[start..end]
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_subject_drops_the_re_it_carried() {
        assert_eq!(reply_subject(Some("Informe")), "Re: Informe");
        assert_eq!(reply_subject(Some("RE: Re: Informe")), "Re: Informe");
        assert_eq!(reply_subject(Some("AW: Re[2]: Informe")), "Re: Informe");
        assert_eq!(reply_subject(Some("Resumen: marzo")), "Re: Resumen: marzo");
        assert_eq!(reply_subject(None), "Re:");
    }

    #[test]
    fn a_subject_line_at_the_texts_start_is_taken_out() {
        let (subject, text) = split_subject("Subject: Recordatorio\n\nHola Juan,\nte recuerdo…");
        assert_eq!(subject.as_deref(), Some("Recordatorio"));
        assert_eq!(text, "Hola Juan,\nte recuerdo…");
        let (subject, text) = split_subject("Hola Juan");
        assert_eq!((subject, text), (None, "Hola Juan"));
    }

    /// FINDINGS A-476: the model's own note above a new mail's `Subject:` line leaves with it.
    #[test]
    fn a_new_mails_subject_line_may_follow_a_note_which_leaves_with_it() {
        let text =
            "Escribo el mail; la línea de EVENTS sigue abierta.\n\nSubject: Factura BB4EF\n\n\
                    Hola Ana,\nte escribo por la factura.";
        assert_eq!(
            new_mail_subject(text),
            (
                Some("Factura BB4EF".to_string()),
                "Hola Ana,\nte escribo por la factura.",
                1
            )
        );
        assert_eq!(
            new_mail_subject("\r\nSubject: Recordatorio\r\n\r\nHola"),
            (Some("Recordatorio".to_string()), "Hola", 0)
        );
        // On the fifth line with text, still; past it, the text has none.
        assert_eq!(
            new_mail_subject("1\n2\n\n3\n4\nSubject: X\nHola"),
            (Some("X".to_string()), "Hola", 4)
        );
        let late = "1\n2\n3\n4\n5\nSubject: X\nHola";
        assert_eq!(new_mail_subject(late), (None, late, 0));
        assert_eq!(new_mail_subject("Hola Juan"), (None, "Hola Juan", 0));
        assert_eq!(new_mail_subject(""), (None, "", 0));
    }
}
