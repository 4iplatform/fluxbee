//! A mail read (§7): its people, its thread, its body and its files, and what marks it (§8).

use std::fmt;

use chrono::{DateTime, FixedOffset, NaiveDate, SecondsFormat, Utc};
use mail_parser::{
    HeaderName, HeaderValue, Message, MessageParser, MessagePart, MimeHeaders, PartType,
};

use crate::address::{is_ed, local_part, Addr, ADDRESS_MAX_BYTES};
use crate::compose::ReplyParams;
use crate::ids::{bare, is_own, nearest_first, thread_ids};

/// The largest inline image left out of a mail's files: a logo, a signature's icons (§7). A larger
/// one, a pasted screenshot, is taken.
pub const INLINE_IMAGE_SKIPPED_MAX_BYTES: usize = 32 * 1024;

/// The most people a reply's params keep in `to` and `cc` together: one past the 50 an answer
/// writes to (§9), so the answer still tells that the mail had more.
const REPLY_PEOPLE_MAX: usize = 51;

/// The local parts of a machine's senders, whose mail often carries no other mark (§8).
const MACHINE_SENDERS: [&str; 6] = [
    "noreply",
    "no-reply",
    "donotreply",
    "do-not-reply",
    "mailer-daemon",
    "postmaster",
];

/// The `Precedence` values of a machine's mail (§8).
const MACHINE_PRECEDENCE: [&str; 4] = ["bulk", "junk", "list", "auto_reply"];

/// The longest value a delivery report's field keeps.
const REPORT_VALUE_MAX_CHARS: usize = 64;

/// A file a mail carries, or one an answer takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub name: String,
    /// Its media type, as `type/subtype`, when known.
    pub mime: Option<String>,
    pub bytes: Vec<u8>,
}

/// What a delivery report says of the mail it returns (§8's bounce).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The recipients it did not reach (`Action` failed or delayed), in the report's order.
    pub failed_recipients: Vec<String>,
    /// The first of those recipients' `Action`.
    pub action: Option<String>,
    /// And its `Status`.
    pub status: Option<String>,
    /// The mail it returns, whole or by its headers, when it returns one.
    pub returned: Option<Returned>,
}

/// The ids of the mail a delivery report returns: what says which conversation it was in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Returned {
    pub message_id: Option<String>,
    pub in_reply_to: Vec<String>,
    pub references: Vec<String>,
}

impl Returned {
    fn root(&self) -> Option<&str> {
        root(
            &self.references,
            &self.in_reply_to,
            self.message_id.as_deref(),
        )
    }
}

/// A mail read: what the ED reads of it and what answers it.
#[derive(Debug, Clone, PartialEq)]
pub struct Mail {
    /// `From`'s address, with its name as the mail gives it (§7).
    pub writer: Addr,
    pub reply_to: Option<Addr>,
    pub to: Vec<Addr>,
    pub cc: Vec<Addr>,
    pub subject: Option<String>,
    /// Its `Message-ID`, without `<>`.
    pub message_id: Option<String>,
    pub in_reply_to: Vec<String>,
    pub references: Vec<String>,
    /// `Date`, in the mail's own zone.
    pub date: Option<DateTime<FixedOffset>>,
    /// The text part, else the HTML as text (mail-parser's `html_to_text`), with `\n` lines.
    pub body: String,
    /// The HTML part, when the mail has one: an answer quotes it.
    pub html: Option<String>,
    /// Its attachments, inline images past 32 KiB, and an attached mail as an `.eml` (§7).
    pub files: Vec<File>,
    /// A machine's marks (§8), each a lowercase `header: value`, or a header's name alone.
    pub machine: Vec<String>,
    /// A delivery report that did not reach some recipient (§8's bounce).
    pub report: Option<Report>,
}

/// Why a mail is not read into an arrival.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotRead {
    /// No address in `From`, or one past 255 bytes (§7).
    NoSender,
    /// Nothing a mail parser reads.
    Unreadable,
}

impl fmt::Display for NotRead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSender => write!(
                f,
                "the mail has no sender: no address in From, or one past {ADDRESS_MAX_BYTES} bytes"
            ),
            Self::Unreadable => write!(f, "the mail cannot be read"),
        }
    }
}

impl std::error::Error for NotRead {}

/// Reads a mail as the server keeps it (RFC 5322).
pub fn read(raw: &[u8]) -> Result<Mail, NotRead> {
    let message = MessageParser::default()
        .parse(raw)
        .ok_or(NotRead::Unreadable)?;
    let writer = message
        .from()
        .and_then(|from| from.first())
        .and_then(person)
        .ok_or(NotRead::NoSender)?;
    let report_type = report_type(&message);
    let report = match report_type.as_deref() {
        Some("delivery-status") => delivery_report(&message),
        _ => None,
    };
    let machine = machine_marks(&message, &writer, report_type.as_deref());
    Ok(Mail {
        reply_to: message
            .reply_to()
            .and_then(|reply_to| reply_to.first())
            .and_then(person),
        to: people(message.to()),
        cc: people(message.cc()),
        subject: message
            .subject()
            .map(str::trim)
            .filter(|subject| !subject.is_empty())
            .map(str::to_string),
        message_id: message
            .message_id()
            .map(bare)
            .filter(|id| !id.is_empty())
            .map(str::to_string),
        in_reply_to: id_list(message.in_reply_to()),
        references: id_list(message.references()),
        date: message.date().and_then(datetime),
        body: body(&message),
        html: html(&message),
        files: files(&message, report_type.is_some()),
        machine,
        report,
        writer,
    })
}

impl Mail {
    /// The root of its thread (§7): the first of `References`, else `In-Reply-To`, else its own
    /// `Message-ID`; for a delivery report, the root of the mail it returns (§8). None when the
    /// mail carries no id at all: the node makes one.
    pub fn root(&self) -> Option<&str> {
        self.report
            .as_ref()
            .and_then(|report| report.returned.as_ref())
            .and_then(Returned::root)
            .or_else(|| {
                root(
                    &self.references,
                    &self.in_reply_to,
                    self.message_id.as_deref(),
                )
            })
    }

    /// The ids it names, each once, the nearest first: those of the mail it answers, then its
    /// thread's from the last to the first; before them, for a delivery report, the mail it returns
    /// and those that one names. What finds its conversation among the mails known
    /// (docs/io/io-email-threads-v1.md §3.1).
    pub fn named(&self) -> Vec<String> {
        let mut named: Vec<String> = Vec::new();
        let returned = self.report.as_ref().and_then(|r| r.returned.as_ref());
        let of_returned = returned.into_iter().flat_map(|returned| {
            returned
                .message_id
                .iter()
                .cloned()
                .chain(nearest_first(&returned.in_reply_to, &returned.references))
        });
        for id in of_returned.chain(nearest_first(&self.in_reply_to, &self.references)) {
            if !named.contains(&id) {
                named.push(id);
            }
        }
        named
    }

    /// Whether it forwards a mail, by its subject or by the line over the mail it forwards.
    pub fn forwards(&self) -> bool {
        crate::text::is_forward(self.subject.as_deref(), &self.body)
    }

    /// Its time in UTC, as RFC 3339 (§7). None when `Date` is missing or cannot be read: the
    /// server's INTERNALDATE stands for it.
    pub fn at(&self) -> Option<String> {
        self.date.map(|date| {
            date.with_timezone(&Utc)
                .to_rfc3339_opts(SecondsFormat::Secs, true)
        })
    }

    /// Who an answer goes to: `Reply-To`'s address, else `From`'s (§7).
    pub fn reply_address(&self) -> &Addr {
        self.reply_to.as_ref().unwrap_or(&self.writer)
    }

    /// Whether its thread carries one of the ED's own mails, one of its Message-IDs in
    /// `References` or `In-Reply-To` (§7): the turns the ED's memory holds, as far as the mail
    /// alone can say.
    pub fn carries_own(&self, ed: &str) -> bool {
        self.references
            .iter()
            .chain(&self.in_reply_to)
            .any(|id| is_own(id, ed))
    }

    /// What the ED reads of it (§7): its subject and people, then its body, the quoted history cut
    /// when the ED's memory holds it (`remembered`). A forward is never cut: what it forwards is new
    /// to the ED.
    pub fn text(&self, remembered: bool) -> String {
        crate::text::arrival_text(self, remembered && !self.forwards())
    }

    /// The params of the reply that answers it (§7): `message_id` is its `Message-ID`, or the one
    /// the node made for it. `references` carries the thread's ids before it (`In-Reply-To`'s
    /// when it has no `References`, RFC 5322 §3.6.4), past 20 the first and the last 19; `to` and
    /// `cc` carry its people but the ED, each once, at most 51; `copied` says whether the ED, by its
    /// address or a `+` form, is in its `Cc` and not in its `To`.
    pub fn reply_params(&self, message_id: &str, ed: &str) -> ReplyParams {
        self.params(&[], message_id, ed)
    }

    /// The params of a later mail of its conversation that answers it
    /// (docs/io/io-email-threads-v1.md §4.3): `reply_params`, with whom an answer to it goes to
    /// among its people, since that mail may go to someone else first.
    pub fn follow_params(&self, message_id: &str, ed: &str) -> ReplyParams {
        self.params(std::slice::from_ref(self.reply_address()), message_id, ed)
    }

    fn params(&self, first: &[Addr], message_id: &str, ed: &str) -> ReplyParams {
        let references = if !self.references.is_empty() {
            thread_ids(self.references.iter().map(String::as_str))
        } else if self.in_reply_to.len() == 1 {
            thread_ids(self.in_reply_to.iter().map(String::as_str))
        } else {
            Vec::new()
        };
        let mut seen: Vec<String> = Vec::new();
        let mut kept = |people: &[Addr]| -> Vec<Addr> {
            let mut list = Vec::new();
            for person in people {
                if seen.len() >= REPLY_PEOPLE_MAX {
                    break;
                }
                if is_ed(&person.address, ed) || seen.contains(&person.address) {
                    continue;
                }
                seen.push(person.address.clone());
                list.push(person.clone());
            }
            list
        };
        let mut to = kept(first);
        to.extend(kept(&self.to));
        let cc = kept(&self.cc);
        let names_ed = |people: &[Addr]| people.iter().any(|person| is_ed(&person.address, ed));
        ReplyParams {
            message_id: bare(message_id).to_string(),
            references,
            to,
            cc,
            subject: self.subject.clone(),
            copied: names_ed(&self.cc) && !names_ed(&self.to),
        }
    }
}

/// A thread's root: the first of `references`, else of `in_reply_to`, else `own`.
fn root<'a>(
    references: &'a [String],
    in_reply_to: &'a [String],
    own: Option<&'a str>,
) -> Option<&'a str> {
    references
        .first()
        .or_else(|| in_reply_to.first())
        .map(String::as_str)
        .or(own)
}

/// A person a header names: an address with an `@`, at most 255 bytes.
fn person(parsed: &mail_parser::Addr) -> Option<Addr> {
    let address = parsed.address()?.trim();
    if !address.contains('@') || address.len() > ADDRESS_MAX_BYTES {
        return None;
    }
    Some(Addr::new(address, parsed.name()))
}

fn people(header: Option<&mail_parser::Address>) -> Vec<Addr> {
    header
        .map(|header| header.iter().filter_map(person).collect())
        .unwrap_or_default()
}

fn id_list(value: &HeaderValue) -> Vec<String> {
    let ids: Vec<&str> = match value {
        HeaderValue::Text(id) => vec![id.as_ref()],
        HeaderValue::TextList(ids) => ids.iter().map(|id| id.as_ref()).collect(),
        _ => Vec::new(),
    };
    ids.into_iter()
        .map(bare)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect()
}

fn datetime(date: &mail_parser::DateTime) -> Option<DateTime<FixedOffset>> {
    if date.year < 1970 {
        return None;
    }
    let sign = if date.tz_before_gmt { -1 } else { 1 };
    let offset = sign * (i32::from(date.tz_hour) * 3600 + i32::from(date.tz_minute) * 60);
    let offset = FixedOffset::east_opt(offset)?;
    NaiveDate::from_ymd_opt(
        i32::from(date.year),
        u32::from(date.month),
        u32::from(date.day),
    )?
    .and_hms_opt(
        u32::from(date.hour),
        u32::from(date.minute),
        u32::from(date.second),
    )?
    .and_local_timezone(offset)
    .single()
}

/// Its text parts, each in its order (a mail may break its text around an image), else its HTML
/// as text.
fn body(message: &Message) -> String {
    let texts: Vec<String> = (0..message.text_body_count())
        .filter_map(|index| message.body_text(index))
        .map(|text| text.replace("\r\n", "\n"))
        .collect();
    texts.join("\n").trim_end().to_string()
}

fn html(message: &Message) -> Option<String> {
    message
        .html_bodies()
        .find(|part| part.is_text_html())
        .and_then(MessagePart::text_contents)
        .map(|html| html.replace("\r\n", "\n"))
}

/// `type/subtype` in lowercase.
fn mime(part: &MessagePart) -> Option<String> {
    let content_type = part.content_type()?;
    let mime = match content_type.subtype() {
        Some(subtype) => format!("{}/{subtype}", content_type.ctype()),
        None => content_type.ctype().to_string(),
    };
    Some(mime.to_lowercase())
}

/// The files of a mail (§7). In a report, its machine parts (the status, the mail or the headers it
/// returns) are not the ED's files.
fn files(message: &Message, report: bool) -> Vec<File> {
    let mut files: Vec<File> = Vec::new();
    for part in message.attachments() {
        let mime = mime(part);
        if report && mime.as_deref().is_some_and(is_report_part) {
            continue;
        }
        let bytes = part.contents();
        let name = match &part.body {
            PartType::Multipart(_) => continue,
            PartType::Message(nested) => given_name(part).unwrap_or_else(|| eml_name(nested)),
            _ => {
                if is_inline_image(part) && bytes.len() <= INLINE_IMAGE_SKIPPED_MAX_BYTES {
                    continue;
                }
                given_name(part).unwrap_or_else(|| {
                    format!("file-{}{}", files.len() + 1, extension(mime.as_deref()))
                })
            }
        };
        let mime = match &part.body {
            PartType::Message(_) => Some("message/rfc822".to_string()),
            _ => mime,
        };
        files.push(File {
            name,
            mime,
            bytes: bytes.to_vec(),
        });
    }
    files
}

fn is_report_part(mime: &str) -> bool {
    mime.starts_with("message/") || mime == "text/rfc822-headers"
}

/// An image the mail shows in its body, not one it attaches: `inline`, or with no disposition and a
/// `Content-ID`.
fn is_inline_image(part: &MessagePart) -> bool {
    let image = part
        .content_type()
        .is_some_and(|content_type| content_type.ctype().eq_ignore_ascii_case("image"));
    if !image {
        return false;
    }
    match part.content_disposition() {
        Some(disposition) if disposition.ctype().eq_ignore_ascii_case("attachment") => false,
        Some(disposition) if disposition.ctype().eq_ignore_ascii_case("inline") => true,
        _ => part.content_id().is_some() || matches!(part.body, PartType::InlineBinary(_)),
    }
}

fn given_name(part: &MessagePart) -> Option<String> {
    part.attachment_name()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

/// An attached mail's name: its subject, made fit for a file's name, as an `.eml`.
fn eml_name(nested: &Message) -> String {
    let subject: String = nested
        .subject()
        .unwrap_or_default()
        .chars()
        .map(|c| match c {
            '/' | '\\' => '_',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(100)
        .collect();
    let subject = subject.trim();
    if subject.is_empty() {
        "message.eml".to_string()
    } else {
        format!("{subject}.eml")
    }
}

fn extension(mime: Option<&str>) -> String {
    let Some(mime) = mime else {
        return String::new();
    };
    match mime {
        "text/plain" => ".txt".to_string(),
        "text/html" => ".html".to_string(),
        "image/jpeg" => ".jpg".to_string(),
        "application/pdf" => ".pdf".to_string(),
        _ => match mime.split_once('/') {
            Some(("image", subtype))
                if subtype.len() <= 5 && subtype.chars().all(|c| c.is_ascii_alphanumeric()) =>
            {
                format!(".{subtype}")
            }
            _ => String::new(),
        },
    }
}

/// `report-type` of a `multipart/report`, in lowercase; None for any other mail.
fn report_type(message: &Message) -> Option<String> {
    let content_type = message.content_type()?;
    let report = content_type.ctype().eq_ignore_ascii_case("multipart")
        && content_type
            .subtype()
            .is_some_and(|subtype| subtype.eq_ignore_ascii_case("report"));
    report.then(|| {
        content_type
            .attribute("report-type")
            .unwrap_or_default()
            .trim()
            .to_lowercase()
    })
}

/// A machine's marks (§8), in the order the doc lists them.
fn machine_marks(message: &Message, writer: &Addr, report_type: Option<&str>) -> Vec<String> {
    let mut marks = Vec::new();
    if let Some(value) = header_text(message, "Auto-Submitted") {
        let kind = value.split(';').next().unwrap_or_default().trim();
        if !kind.is_empty() && kind != "no" {
            marks.push(format!("auto-submitted: {kind}"));
        }
    }
    if let Some(value) = header_text(message, "Precedence") {
        if MACHINE_PRECEDENCE.contains(&value.as_str()) {
            marks.push(format!("precedence: {value}"));
        }
    }
    for name in ["List-Id", "List-Unsubscribe"] {
        if message.header(name).is_some() {
            marks.push(name.to_lowercase());
        }
    }
    if return_path_empty(message) {
        marks.push("return-path: empty".to_string());
    }
    for name in ["X-Autoreply", "X-Autorespond"] {
        if message.header(name).is_some() {
            marks.push(name.to_lowercase());
        }
    }
    match report_type {
        Some("delivery-status") | None => {}
        Some("") => marks.push("report-type".to_string()),
        Some(kind) => marks.push(format!("report-type: {kind}")),
    }
    let local = local_part(&writer.address);
    if MACHINE_SENDERS.contains(&local.as_str()) {
        marks.push(format!("from: {local}"));
    }
    marks
}

/// A header's value as it is written, trimmed and in lowercase.
fn header_text(message: &Message, name: &str) -> Option<String> {
    let value = message.header_raw(name)?.trim().to_lowercase();
    (!value.is_empty()).then_some(value)
}

/// Whether the first `Return-Path`, the one the receiving server wrote, is `<>`: a mail sent with
/// no address to return it to, as a bounce and most automatic answers are.
fn return_path_empty(message: &Message) -> bool {
    let Some(header) = message
        .headers()
        .iter()
        .find(|header| header.name == HeaderName::ReturnPath)
    else {
        return false;
    };
    let raw = message
        .raw_message()
        .get(header.offset_start as usize..header.offset_end as usize)
        .unwrap_or_default();
    let value: String = String::from_utf8_lossy(raw)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    value == "<>"
}

/// A delivery report's recipients it did not reach (RFC 3464); None when it reached them all.
fn delivery_report(message: &Message) -> Option<Report> {
    let status_part = message.parts.iter().find(|part| {
        mime(part).is_some_and(|mime| {
            mime == "message/delivery-status" || mime == "message/global-delivery-status"
        })
    })?;
    let text = String::from_utf8_lossy(status_part.contents()).replace("\r\n", "\n");
    let mut failed_recipients = Vec::new();
    let mut action = None;
    let mut status = None;
    for group in field_groups(&text) {
        let Some(recipient) = field(&group, "final-recipient")
            .or_else(|| field(&group, "original-recipient"))
            .map(recipient_address)
            .filter(|recipient| !recipient.is_empty())
        else {
            continue;
        };
        let this_action = field(&group, "action").map(|value| short(value).to_lowercase());
        if !matches!(this_action.as_deref(), Some("failed" | "delayed")) {
            continue;
        }
        if action.is_none() {
            action = this_action;
            status = field(&group, "status").map(short);
        }
        failed_recipients.push(recipient);
    }
    if failed_recipients.is_empty() {
        return None;
    }
    Some(Report {
        failed_recipients,
        action,
        status,
        returned: returned(message),
    })
}

/// The groups of `name: value` fields of a delivery status, each with its folded lines joined.
fn field_groups(text: &str) -> Vec<Vec<(String, String)>> {
    let mut groups = Vec::new();
    let mut group: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            if !group.is_empty() {
                groups.push(std::mem::take(&mut group));
            }
        } else if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = group.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
        } else if let Some((name, value)) = line.split_once(':') {
            group.push((name.trim().to_lowercase(), value.trim().to_string()));
        }
    }
    if !group.is_empty() {
        groups.push(group);
    }
    groups
}

fn field<'a>(group: &'a [(String, String)], name: &str) -> Option<&'a str> {
    group
        .iter()
        .find(|(field, _)| field == name)
        .map(|(_, value)| value.as_str())
}

/// `rfc822; juan@client.example` as `juan@client.example`.
fn recipient_address(value: &str) -> String {
    let address = value.split_once(';').map_or(value, |(_, address)| address);
    bare(address).to_lowercase()
}

/// A field's first word, at most 64 characters.
fn short(value: &str) -> String {
    value
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .chars()
        .take(REPORT_VALUE_MAX_CHARS)
        .collect()
}

/// The ids of the mail a report returns, whole or by its headers.
fn returned(message: &Message) -> Option<Returned> {
    message.parts.iter().find_map(|part| {
        if let Some(returned) = part.message() {
            return returned_ids(returned);
        }
        let mime = mime(part)?;
        let headers = matches!(
            mime.as_str(),
            "text/rfc822-headers"
                | "message/rfc822-headers"
                | "message/global-headers"
                | "message/rfc822"
                | "message/global"
        );
        if !headers {
            return None;
        }
        let returned = MessageParser::default().parse_headers(part.contents())?;
        returned_ids(&returned)
    })
}

/// None for one with no id at all.
fn returned_ids(message: &Message) -> Option<Returned> {
    let returned = Returned {
        message_id: message
            .message_id()
            .map(bare)
            .filter(|id| !id.is_empty())
            .map(str::to_string),
        in_reply_to: id_list(message.in_reply_to()),
        references: id_list(message.references()),
    };
    returned.root().is_some().then_some(returned)
}
