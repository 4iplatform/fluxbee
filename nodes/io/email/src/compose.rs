//! An answer and a new mail built (§9, §11): their people, their thread, their body and files.

use mail_builder::headers::address::Address;
use mail_builder::headers::content_type::ContentType;
use mail_builder::headers::date::Date;
use mail_builder::headers::raw::Raw;
use mail_builder::mime::MimePart;
use mail_builder::MessageBuilder;
use mail_parser::decoders::html::text_to_html;
use serde::{Deserialize, Serialize};

use crate::address::{is_address, is_ed, Addr};
use crate::body::{body, images};
use crate::ids::{bare, make_id, thread_ids};
use crate::read::{File, Mail};

/// The most people an answer writes to, in `To` and `Cc` together; past them, the writer alone
/// (§9).
const ANSWER_PEOPLE_MAX: usize = 50;

/// The longest subject a new mail's first line makes (§11).
const SUBJECT_FROM_LINE_MAX_CHARS: usize = 78;

/// The labels of a subject line at the text's start, in the quoted history's languages (FINDINGS
/// A-482).
const SUBJECT_LABELS: [&str; 6] = [
    "subject", "asunto", "assunto", "objet", "betreff", "oggetto",
];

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
    /// Whether the ED is in the mail's `Cc` and not in its `To`, only copied on it: its answer goes
    /// to its writer alone, with the rest in `Cc` (`reply_all`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub copied: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// How a new mail goes into the conversation an open made (§11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewParams {
    /// The conversation's root: a Message-ID of the ED's, its first mail's own.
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
    /// How a later mail of its conversation answers it (docs/io/io-email-threads-v1.md §4.3): its
    /// id, its thread's, its people and its subject.
    pub follow: ReplyParams,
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
    /// The message it forwards, below the ED's text, in the quote's place.
    pub forwarded: Option<&'a Forwarded>,
    /// The people the ED asks to copy (docs/digital-executive-v1-layer-3.md, step 3): in `Cc` after
    /// the reply-all's, each once, never the ED nor someone in `To`. One that is not a mail address
    /// is left out, with a warning. None on the skeleton's notice.
    pub cc: &'a [Addr],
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
    /// Whether it is the conversation's first mail, which takes the conversation's root as its id and
    /// names no other. Where that is not known, it takes an id of its own and names the root.
    pub first: bool,
    /// The message it forwards, below the ED's text: its subject, `Fwd: ` and the forwarded one's,
    /// unless the text gives one.
    pub forwarded: Option<&'a Forwarded>,
    /// The people the ED asks to copy (docs/digital-executive-v1-layer-3.md, step 3): in `Cc`, each
    /// once, never the ED nor the person it goes to. One that is not a mail address is left out,
    /// with a warning.
    pub cc: &'a [Addr],
}

/// A message forwarded below the ED's text (docs/digital-executive-v1-forwards.md §4): the block
/// Gmail writes over a forward, `---------- Forwarded message ---------` with its `From`, `Date`,
/// `Subject`, `To` and `Cc`, then its body whole, never cut; its files go beside the ED's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Forwarded {
    /// Its writer, as `From` shows them: `Juan Perez <juan@acme.example>`.
    pub from: String,
    pub date: Option<String>,
    pub subject: Option<String>,
    pub to: Option<String>,
    pub cc: Option<String>,
    /// Its body as text.
    pub body: String,
    /// Its HTML, when it has one.
    pub html: Option<String>,
    pub files: Vec<File>,
}

impl Forwarded {
    /// A mail read from the mailbox: whole, its HTML and files too.
    pub fn of_mail(mail: Mail) -> Self {
        let people = |people: &[Addr]| {
            (!people.is_empty()).then(|| {
                people
                    .iter()
                    .map(Addr::display)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
        };
        Self {
            from: mail.writer.display(),
            date: mail.date.map(|date| date.to_rfc2822()),
            subject: mail.subject.clone(),
            to: people(&mail.to),
            cc: people(&mail.cc),
            body: mail.body,
            html: mail.html,
            files: mail.files,
        }
    }

    /// A message as the ED got it, `text`, written by `from` at `date`. A mail's text, as the IO
    /// writes it for the ED (`Subject`, `From`, `To` and `Cc` lines, a blank line, then its body),
    /// gives its subject and people from those lines, its writer too: a message names its writer
    /// by name alone (docs/ich-and-identifiers-v1.md §6.1), and the mail's own header is what
    /// holds their address.
    pub fn of_text(
        from: String,
        date: Option<String>,
        text: &str,
        mail: bool,
        files: Vec<File>,
    ) -> Self {
        let mut forwarded = Self {
            from,
            date,
            body: text.trim().to_string(),
            files,
            ..Self::default()
        };
        if !mail {
            return forwarded;
        }
        let Some((head, body)) = text.trim_start().split_once("\n\n") else {
            return forwarded;
        };
        let mut fields: Vec<(&str, &str)> = Vec::new();
        for line in head.lines() {
            match line.split_once(": ") {
                Some((label @ ("Subject" | "From" | "To" | "Cc"), value)) => {
                    fields.push((label, value.trim()))
                }
                _ => return forwarded,
            }
        }
        if !fields.iter().any(|(label, _)| *label == "From") {
            return forwarded;
        }
        for (label, value) in fields {
            let value = Some(value.to_string()).filter(|value| !value.is_empty());
            match label {
                "Subject" => forwarded.subject = value,
                "From" => {
                    if let Some(from) = value {
                        forwarded.from = from;
                    }
                }
                "To" => forwarded.to = value,
                "Cc" => forwarded.cc = value,
                _ => {}
            }
        }
        forwarded.body = body.trim().to_string();
        forwarded
    }

    /// The block over it, its labels in English as Gmail writes them in every language.
    fn head(&self) -> Vec<(&'static str, &str)> {
        let mut head = vec![("From", self.from.as_str())];
        for (label, value) in [
            ("Date", &self.date),
            ("Subject", &self.subject),
            ("To", &self.to),
            ("Cc", &self.cc),
        ] {
            if let Some(value) = value.as_deref() {
                head.push((label, value));
            }
        }
        head
    }

    fn text(&self) -> String {
        let head: Vec<String> = self
            .head()
            .iter()
            .map(|(label, value)| format!("{label}: {value}"))
            .collect();
        format!(
            "{FORWARDED_LINE}\n{}\n\n{}",
            head.join("\n"),
            self.body.trim_end()
        )
    }

    fn html(&self) -> String {
        let head: Vec<String> = self
            .head()
            .iter()
            .map(|(label, value)| format!("{label}: {}<br>", escape(value)))
            .collect();
        let inner = match &self.html {
            Some(html) => inner_body(html).to_string(),
            None => inner_body(&text_to_html(&self.body)).to_string(),
        };
        format!(
            "<div class=\"gmail_quote\"><div class=\"gmail_attr\">{FORWARDED_LINE}<br>\n{}</div>\
             <br>\n{inner}\n</div>",
            head.join("\n")
        )
    }
}

/// The line over a forwarded message, as Gmail writes it.
const FORWARDED_LINE: &str = "---------- Forwarded message ---------";

/// The answer, as Gmail's and Outlook's reply-all make it (§9), with the people the ED asks to copy
/// in `Cc`.
pub fn answer(answer: &Answer) -> Built {
    let mut warnings = Vec::new();
    let ed = answer.ed;
    let writer = writer(answer);
    let (to, cc) = if answer.notice {
        (alone(writer, ed.address), Vec::new())
    } else {
        let (to, mut cc) = reply_all(writer, answer.params, ed.address, &mut warnings);
        copy_in(&mut cc, &to, answer.cc, ed.address, &mut warnings);
        (to, cc)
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
        builder = builder.references(references.clone());
    }
    if answer.notice {
        builder = builder.header("Auto-Submitted", Raw::new("auto-replied"));
    }
    let quote = answer
        .quote
        .filter(|_| !answer.notice && answer.forwarded.is_none());
    let follow = ReplyParams {
        message_id,
        references,
        to: to.clone(),
        cc: cc.clone(),
        subject: Some(subject),
        copied: false,
    };
    let below = match answer.forwarded {
        Some(forwarded) => Below::Forwarded(forwarded),
        None => quote.map_or(Below::Nothing, Below::Quote),
    };
    finish(builder, text, answer.files, below, follow, warnings)
}

/// A new mail: its subject from its first line, `Subject: …`, as an answer's (§11, B5.3), which
/// leaves its text; without one, its first line with text is the subject, and the text is whole.
/// A forward's subject is always `Fwd: ` and the forwarded message's subject, and a `Subject:`
/// line of the ED's is left out; only a message with no subject of its own (one of another
/// channel) takes the ED's line, or its first line, after the `Fwd: ` (A-488). The people the ED
/// asks to copy go in its `Cc`.
pub fn new_mail(mail: &NewMail) -> Built {
    let mut warnings = Vec::new();
    let (own, text) = split_subject(mail.text);
    let own = own.filter(|subject| !subject.is_empty());
    let forwarded_subject = mail
        .forwarded
        .and_then(|forwarded| forwarded.subject.as_deref())
        .map(str::trim)
        .filter(|subject| !subject.is_empty());
    let subject = match (mail.forwarded, forwarded_subject, own) {
        (Some(_), Some(forwarded), own) => {
            if own.is_some() {
                warnings.push(
                    "a forward's subject is 'Fwd: ' and the forwarded message's: the text's \
                     'Subject:' line is left out"
                        .to_string(),
                );
            }
            forward_subject(forwarded)
        }
        (Some(_), None, Some(own)) => forward_subject(&own),
        (Some(_), None, None) => forward_subject(&first_line(text)),
        (None, _, Some(own)) => own,
        (None, _, None) => {
            warnings.push(
                "the new mail's text gives no subject on a 'Subject:' line: its first line is \
                 the subject"
                    .to_string(),
            );
            first_line(text)
        }
    };
    let to = alone(Addr::new(mail.to, None), mail.ed.address);
    let mut cc = Vec::new();
    copy_in(&mut cc, &to, mail.cc, mail.ed.address, &mut warnings);
    let root = bare(&mail.params.root);
    let (message_id, references) = match root {
        "" => (make_id(mail.ed.address), Vec::new()),
        root if mail.first => (root.to_string(), Vec::new()),
        root => (make_id(mail.ed.address), vec![root.to_string()]),
    };
    let mut builder = headers(mail.ed, &to, &cc, &subject, &message_id);
    if !references.is_empty() {
        builder = builder.references(references.clone());
    }
    let follow = ReplyParams {
        message_id,
        references,
        to: to.clone(),
        cc: cc.clone(),
        subject: Some(subject),
        copied: false,
    };
    let below = mail.forwarded.map_or(Below::Nothing, Below::Forwarded);
    finish(builder, text, mail.files, below, follow, warnings)
}

/// A text's first line with text, cut at `SUBJECT_FROM_LINE_MAX_CHARS`, as a subject.
fn first_line(text: &str) -> String {
    let first = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let subject: String = first.chars().take(SUBJECT_FROM_LINE_MAX_CHARS).collect();
    subject.trim().to_string()
}

/// `Fwd: ` and `subject` without the `Fwd:` or `Fw:` it carried.
fn forward_subject(subject: &str) -> String {
    let mut rest = subject.trim();
    while let Some((mark, after)) = rest.split_once(':') {
        if !["fwd", "fw"].contains(&mark.trim().to_ascii_lowercase().as_str()) {
            break;
        }
        rest = after.trim_start();
    }
    if rest.is_empty() {
        "Fwd:".to_string()
    } else {
        format!("Fwd: {rest}")
    }
}

/// The reply's address, with its name as the mail answered gives it, when the mailbox found it, else
/// as its people have it.
fn writer(answer: &Answer) -> Addr {
    let address = answer.to.trim().to_lowercase();
    let name = answer
        .quote
        .map(Mail::reply_address)
        .into_iter()
        .chain(&answer.params.to)
        .chain(&answer.params.cc)
        .filter(|person| person.address == address)
        .find_map(|person| person.name.as_deref());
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

/// `To`: the writer and the mail's `To`; `Cc`: its `Cc`. A mail the ED was only copied on, the ED's
/// address or one of its `+` forms in its `Cc` and not in its `To` (`params.copied`), is answered to
/// its writer alone, with the mail's `To` and `Cc` in `Cc` (docs/digital-executive-v1-layer-3.md,
/// step 3): a copy's answer goes only when it comes from the person of a case passed to this ED, and
/// the ED that passed it, written to in `To`, then gets the answer in copy and stays silent. Never
/// the ED nor its `+` forms, each person once, never a `Bcc`; past 50, the writer alone.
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
    let (to_rest, cc_rest): (Vec<&Addr>, Vec<&Addr>) = if params.copied {
        (Vec::new(), params.to.iter().chain(&params.cc).collect())
    } else {
        (params.to.iter().collect(), params.cc.iter().collect())
    };
    let to: Vec<Addr> = std::iter::once(&writer)
        .chain(to_rest)
        .filter(|person| keep(person))
        .cloned()
        .collect();
    let cc: Vec<Addr> = cc_rest
        .into_iter()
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

/// The people the ED asks to copy (`asked`), added to `cc`: each a mail address, once, never the ED
/// nor its `+` forms, nor someone already in `to` or `cc`. One that is not a mail address is left
/// out, with a warning.
fn copy_in(cc: &mut Vec<Addr>, to: &[Addr], asked: &[Addr], ed: &str, warnings: &mut Vec<String>) {
    for person in asked {
        let person = Addr::new(&person.address, person.name.as_deref());
        if !is_address(&person.address) {
            warnings.push(format!(
                "'{:.80}' is not a mail address: it is left out of Cc",
                person.address
            ));
            continue;
        }
        let known = to
            .iter()
            .chain(cc.iter())
            .any(|kept| kept.address == person.address);
        if !known && !is_ed(&person.address, ed) {
            cc.push(person);
        }
    }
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

/// A subject line at the text's start: its subject, and the text without it.
fn split_subject(text: &str) -> (Option<String>, &str) {
    let start = text.trim_start_matches(['\r', '\n']);
    let (first, rest) = start.split_once('\n').unwrap_or((start, ""));
    match subject_of(first.trim()) {
        Some(subject) => (Some(subject), rest.trim_start_matches(['\r', '\n'])),
        None => (None, text),
    }
}

/// What a trimmed `line` says as a subject line, `Subject: …` or its form in the ED's language, when
/// it is one. Its label may be in bold, as the text is markdown.
fn subject_of(line: &str) -> Option<String> {
    let (label, subject) = line.split_once(':')?;
    let bold = label.starts_with('*');
    let label = label.trim_matches(['*', ' ', '\u{a0}']).to_lowercase();
    if !SUBJECT_LABELS.contains(&label.as_str()) {
        return None;
    }
    let subject = if bold {
        subject.trim_matches(['*', ' '])
    } else {
        subject
    };
    Some(subject.trim().to_string())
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

/// What goes below the ED's text: the mail it answers, quoted, or a message it forwards.
#[derive(Clone, Copy)]
enum Below<'a> {
    Nothing,
    Quote(&'a Mail),
    Forwarded(&'a Forwarded),
}

/// The body, its images and files, and what goes below it; then the mail. A forwarded message's
/// files go after the ED's.
fn finish(
    builder: MessageBuilder,
    text: &str,
    files: &[File],
    below: Below,
    follow: ReplyParams,
    mut warnings: Vec<String>,
) -> Built {
    let forwarded_files: &[File] = match below {
        Below::Forwarded(forwarded) => &forwarded.files,
        _ => &[],
    };
    let all: Vec<File>;
    let files: &[File] = if forwarded_files.is_empty() {
        files
    } else {
        all = files.iter().chain(forwarded_files).cloned().collect();
        &all
    };
    let made = body(text);
    let pictured = images(&made.html, files);
    warnings.extend(pictured.warnings);
    let mut html = pictured.html;
    let mut plain = made.text;
    match below {
        Below::Nothing => {}
        Below::Quote(quote) => {
            plain = format!("{}\n\n{}", plain.trim_end(), quote_text(quote));
            html = with_quote(&html, &quote_html(quote));
        }
        Below::Forwarded(forwarded) => {
            plain = format!("{}\n\n{}", plain.trim_end(), forwarded.text());
            html = with_quote(&html, &forwarded.html());
        }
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
        message_id: follow.message_id.clone(),
        recipients: recipients(&follow.to, &follow.cc),
        warnings,
        follow,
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
        let (subject, text) = split_subject("\r\nSubject: Recordatorio\r\n\r\nHola");
        assert_eq!((subject.as_deref(), text), (Some("Recordatorio"), "Hola"));
        for (text, expected) in [
            ("Asunto: Llamada 14561\n\nHola Juan", "Llamada 14561"),
            ("**Asunto:** Llamada 14561\n\nHola Juan", "Llamada 14561"),
            ("OBJET : Appel\nHola Juan", "Appel"),
        ] {
            let (subject, text) = split_subject(text);
            assert_eq!((subject.as_deref(), text), (Some(expected), "Hola Juan"));
        }
        let own = "El asunto: lo vemos mañana.";
        assert_eq!(split_subject(own), (None, own));
        // A `Subject:` line further down is the text's, as in an answer.
        let below = "Hola Ana,\nSubject: Factura BB4EF\n\nte escribo por la factura.";
        assert_eq!(split_subject(below), (None, below));
    }
}
