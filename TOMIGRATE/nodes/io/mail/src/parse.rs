//! A received mail (RFC 5322, MIME) parsed into one shape, [`ParsedMail`], whatever carried it
//! (docs/digital-executive-v1-stage-4.md §3.2). The parser is mail-parser's; this module keeps what
//! a mail node needs: the people, the threading headers, the text, the attachments and the headers
//! that mark machines.

use std::borrow::Cow;

use mail_parser::{Address, DateTime, HeaderValue, Message, MessageParser, MimeHeaders, PartType};
use sha2::{Digest, Sha256};

use crate::html::html_to_text;

/// The domain of the Message-ID a mail with none is given ([`ParsedMail::id`]).
pub const MISSING_MESSAGE_ID_DOMAIN: &str = "message-id.invalid";

/// One address of a mail, lowercased, with the name it carries, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailAddress {
    pub address: String,
    pub name: Option<String>,
}

impl MailAddress {
    /// `address` trimmed and lowercased, its angle brackets dropped; `name` trimmed, its quotes
    /// dropped, and None when blank or the address itself.
    pub fn new(address: &str, name: Option<&str>) -> Self {
        let address = normalize_address(address);
        let name = name
            .map(|name| name.trim().trim_matches('"').trim().to_string())
            .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case(&address));
        Self { address, name }
    }

    /// `Name <address>`, or the address alone.
    pub fn display(&self) -> String {
        match self.name.as_deref() {
            Some(name) => format!("{name} <{}>", self.address),
            None => self.address.clone(),
        }
    }
}

/// An address as mail nodes compare and key it: trimmed, lowercased, its angle brackets dropped.
pub fn normalize_address(address: &str) -> String {
    address
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim()
        .to_ascii_lowercase()
}

/// An attachment of a mail: its name (the one it carries, or one made from its type), its MIME
/// type (`type/subtype`, lowercased), its bytes, whether it is shown inline, and its Content-ID
/// (without angle brackets).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailAttachment {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub inline: bool,
    pub content_id: Option<String>,
}

/// The headers that mark a mail no person wrote ([`crate::machine`]), as the mail has them
/// (trimmed and unfolded); None when absent. `return_path` is `Some("")` for an empty one (`<>`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MachineHeaders {
    pub auto_submitted: Option<String>,
    pub precedence: Option<String>,
    pub list_id: Option<String>,
    pub list_unsubscribe: Option<String>,
    pub return_path: Option<String>,
}

/// A mail that is a report (`multipart/report`): its `report-type`, and for a delivery status,
/// the recipients it names as failed with the action and status of the first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MailReport {
    /// `delivery-status` for a bounce; `disposition-notification` for a read receipt.
    pub report_type: String,
    pub failed_recipients: Vec<String>,
    pub action: Option<String>,
    pub status: Option<String>,
}

impl MailReport {
    /// A delivery status: a bounce, or a delay.
    pub fn is_delivery_status(&self) -> bool {
        self.report_type.eq_ignore_ascii_case("delivery-status")
            || self
                .report_type
                .eq_ignore_ascii_case("global-delivery-status")
    }
}

/// A received mail in one shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMail {
    pub from: Option<MailAddress>,
    pub to: Vec<MailAddress>,
    pub cc: Vec<MailAddress>,
    pub reply_to: Vec<MailAddress>,
    /// Decoded and on one line; empty when absent.
    pub subject: String,
    /// Without angle brackets; None when the mail carries none ([`ParsedMail::id`] gives one).
    pub message_id: Option<String>,
    /// Without angle brackets.
    pub in_reply_to: Vec<String>,
    /// Without angle brackets, in the mail's order.
    pub references: Vec<String>,
    /// Seconds since the epoch, when the mail's `Date` reads.
    pub date: Option<i64>,
    /// The `Date` as RFC 2822 writes it, in the sender's own offset.
    pub date_rfc2822: Option<String>,
    /// Its text parts, or its HTML turned into text when it has no text part; line ends `\n`.
    pub text: String,
    /// Its HTML bodies, joined: where its inline images are referenced (`cid:`).
    pub html: Option<String>,
    pub attachments: Vec<MailAttachment>,
    pub machine: MachineHeaders,
    pub report: Option<MailReport>,
    /// The SHA-256 of the raw mail, lowercase hex.
    pub raw_sha256: String,
}

impl ParsedMail {
    /// The mail's Message-ID without angle brackets, or, for a mail with none, one made from its
    /// bytes (`<32 hex>@message-id.invalid`), so the same mail read again is named the same.
    pub fn id(&self) -> String {
        match self.message_id.as_deref() {
            Some(id) => id.to_string(),
            None => format!("{}@{MISSING_MESSAGE_ID_DOMAIN}", &self.raw_sha256[..32]),
        }
    }

    /// Its sender: the `From` address.
    pub fn sender(&self) -> Option<&MailAddress> {
        self.from.as_ref()
    }
}

/// Parses `raw`, a whole mail as the server keeps it. None when nothing in it reads as a mail.
pub fn parse_mail(raw: &[u8]) -> Option<ParsedMail> {
    let message = MessageParser::default().parse(raw)?;
    let raw_sha256 = hex(&Sha256::digest(raw));

    let date = message.date().filter(|date| date.is_valid());
    let html = html_of(&message);
    Some(ParsedMail {
        from: addresses(message.from()).into_iter().next(),
        to: addresses(message.to()),
        cc: addresses(message.cc()),
        reply_to: addresses(message.reply_to()),
        subject: message
            .subject()
            .map(one_line)
            .unwrap_or_default()
            .to_string(),
        message_id: message
            .message_id()
            .map(clean_id)
            .filter(|id| !id.is_empty()),
        in_reply_to: ids(message.in_reply_to()),
        references: ids(message.references()),
        date: date.map(DateTime::to_timestamp),
        date_rfc2822: date.map(DateTime::to_rfc822),
        text: text_of(&message),
        html,
        attachments: attachments_of(&message),
        machine: machine_headers(&message),
        report: report_of(&message),
        raw_sha256,
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A header's text on one line: its folding and runs of white space each one space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_id(id: &str) -> String {
    id.trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim()
        .to_string()
}

fn ids(value: &HeaderValue<'_>) -> Vec<String> {
    let ids: Vec<String> = match value {
        HeaderValue::Text(id) => vec![clean_id(id)],
        HeaderValue::TextList(list) => list.iter().map(|id| clean_id(id)).collect(),
        _ => Vec::new(),
    };
    ids.into_iter().filter(|id| !id.is_empty()).collect()
}

fn addresses(value: Option<&Address<'_>>) -> Vec<MailAddress> {
    let list: Vec<&mail_parser::Addr<'_>> = match value {
        Some(Address::List(list)) => list.iter().collect(),
        Some(Address::Group(groups)) => groups
            .iter()
            .flat_map(|group| group.addresses.iter())
            .collect(),
        None => Vec::new(),
    };
    list.into_iter()
        .filter_map(|addr| {
            let address = addr.address.as_deref()?;
            if !address.contains('@') {
                return None;
            }
            Some(MailAddress::new(address, addr.name.as_deref()))
        })
        .collect()
}

/// Line ends as `\n`.
fn unix_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn text_of(message: &Message<'_>) -> String {
    let mut texts: Vec<String> = Vec::new();
    for id in &message.text_body {
        let Some(part) = message.parts.get(*id as usize) else {
            continue;
        };
        let text = match &part.body {
            PartType::Text(text) => unix_lines(text),
            PartType::Html(html) => html_to_text(html),
            _ => continue,
        };
        if !text.trim().is_empty() {
            texts.push(text.trim_end().to_string());
        }
    }
    texts.join("\n\n")
}

fn html_of(message: &Message<'_>) -> Option<String> {
    let mut htmls: Vec<&str> = Vec::new();
    for id in &message.html_body {
        if let Some(PartType::Html(html)) = message.parts.get(*id as usize).map(|part| &part.body) {
            htmls.push(html);
        }
    }
    (!htmls.is_empty()).then(|| htmls.join("\n"))
}

fn mime_of(part: &mail_parser::MessagePart<'_>) -> String {
    match part.content_type() {
        Some(content_type) => match content_type.subtype() {
            Some(subtype) => format!("{}/{}", content_type.ctype(), subtype).to_ascii_lowercase(),
            None => content_type.ctype().to_ascii_lowercase(),
        },
        None => match &part.body {
            PartType::Text(_) => "text/plain".to_string(),
            PartType::Html(_) => "text/html".to_string(),
            PartType::Message(_) => "message/rfc822".to_string(),
            _ => "application/octet-stream".to_string(),
        },
    }
}

fn attachments_of(message: &Message<'_>) -> Vec<MailAttachment> {
    message
        .attachments()
        .enumerate()
        .map(|(index, part)| {
            let mut mime = mime_of(part);
            let carried_name = part
                .attachment_name()
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty());
            // A file sent as octet-stream is typed by its name: a PDF a client did not type is
            // still a PDF.
            if mime == "application/octet-stream" {
                if let Some(guessed) = carried_name
                    .as_deref()
                    .and_then(|name| mime_guess::from_path(name).first_raw())
                {
                    mime = guessed.to_string();
                }
            }
            let name = carried_name.unwrap_or_else(|| made_up_name(index, &mime, part));
            let content_id = part.content_id().map(clean_id).filter(|id| !id.is_empty());
            let disposition_inline = part
                .content_disposition()
                .map(|disposition| disposition.is_inline());
            let inline = match disposition_inline {
                Some(inline) => inline,
                None => matches!(part.body, PartType::InlineBinary(_)) || content_id.is_some(),
            };
            MailAttachment {
                name,
                mime,
                bytes: part.contents().to_vec(),
                inline,
                content_id,
            }
        })
        .collect()
}

/// The name of an attachment that carries none: a forwarded mail by its subject, anything else
/// `attachment-<n>` with its type's extension.
fn made_up_name(index: usize, mime: &str, part: &mail_parser::MessagePart<'_>) -> String {
    if let Some(nested) = part.message() {
        let subject = nested
            .subject()
            .map(one_line)
            .filter(|subject| !subject.is_empty());
        if let Some(subject) = subject {
            return format!("{subject}.eml");
        }
        return format!("attachment-{}.eml", index + 1);
    }
    match mime_guess::get_mime_extensions_str(mime).and_then(|extensions| extensions.first()) {
        Some(extension) => format!("attachment-{}.{extension}", index + 1),
        None => format!("attachment-{}", index + 1),
    }
}

/// A header's raw value, trimmed and unfolded; None when absent.
fn raw_header(message: &Message<'_>, name: &str) -> Option<String> {
    message
        .header_raw(name)
        .map(|value| one_line(&unix_lines(value)))
}

fn machine_headers(message: &Message<'_>) -> MachineHeaders {
    MachineHeaders {
        auto_submitted: raw_header(message, "Auto-Submitted"),
        precedence: raw_header(message, "Precedence"),
        list_id: raw_header(message, "List-Id"),
        list_unsubscribe: raw_header(message, "List-Unsubscribe"),
        return_path: raw_header(message, "Return-Path").map(|path| {
            let inner = path.trim().trim_start_matches('<').trim_end_matches('>');
            inner.trim().to_string()
        }),
    }
}

fn report_of(message: &Message<'_>) -> Option<MailReport> {
    let content_type = message.content_type()?;
    if !content_type.ctype().eq_ignore_ascii_case("multipart")
        || !content_type
            .subtype()
            .is_some_and(|subtype| subtype.eq_ignore_ascii_case("report"))
    {
        return None;
    }
    let report_type = content_type
        .attribute("report-type")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let mut report = MailReport {
        report_type,
        ..MailReport::default()
    };
    if report.is_delivery_status() {
        for part in &message.parts {
            let mime = mime_of(part);
            if mime == "message/delivery-status" || mime == "message/global-delivery-status" {
                let text: Cow<'_, str> = String::from_utf8_lossy(part.contents());
                read_delivery_status(&unix_lines(&text), &mut report);
            }
        }
    }
    Some(report)
}

/// The fields of a `message/delivery-status` part (RFC 3464): a block of the message's fields,
/// then one block per recipient. A recipient whose action is `failed`, or that names no action,
/// is named as failed; the first one's action and status are kept.
fn read_delivery_status(text: &str, report: &mut MailReport) {
    let mut fields: Vec<(String, String)> = Vec::new();
    let flush = |fields: &mut Vec<(String, String)>, report: &mut MailReport| {
        let field = |name: &str| {
            fields
                .iter()
                .find(|(field, _)| field.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.clone())
        };
        let recipient = field("Final-Recipient").or_else(|| field("Original-Recipient"));
        if let Some(recipient) = recipient {
            let action = field("Action").map(|action| action.to_ascii_lowercase());
            let address = recipient
                .split_once(';')
                .map(|(_, address)| address)
                .unwrap_or(&recipient);
            let address = normalize_address(address);
            if action.as_deref().is_none_or(|action| action == "failed") && !address.is_empty() {
                report.failed_recipients.push(address);
            }
            if report.action.is_none() {
                report.action = action;
                report.status = field("Status");
            }
        }
        fields.clear();
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            flush(&mut fields, report);
            continue;
        }
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = fields.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            fields.push((name.trim().to_string(), value.trim().to_string()));
        }
    }
    flush(&mut fields, report);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A mail as a test writes it, its lines joined with CRLF.
    pub(crate) fn mail(lines: &[&str]) -> Vec<u8> {
        lines.join("\r\n").into_bytes()
    }

    pub(crate) fn plain_mail() -> Vec<u8> {
        mail(&[
            "From: =?UTF-8?Q?Juan_P=C3=A9rez?= <Juan@Client.example>",
            "To: Laura <laura@acme.example>, ana@client.example",
            "Cc: \"Pedro\" <pedro@acme.example>",
            "Subject: March delivery",
            "Message-ID: <abc@client.example>",
            "In-Reply-To: <prev@acme.example>",
            "References: <root@client.example> <prev@acme.example>",
            "Date: Sat, 28 Nov 2026 11:02:11 -0300",
            "MIME-Version: 1.0",
            "Content-Type: text/plain; charset=utf-8",
            "",
            "Hello Laura,",
            "",
            "the delivery is ready.",
            "",
        ])
    }

    #[test]
    fn a_plain_mail_reads_its_people_threading_and_text() {
        let parsed = parse_mail(&plain_mail()).expect("a mail");
        assert_eq!(
            parsed.from,
            Some(MailAddress {
                address: "juan@client.example".to_string(),
                name: Some("Juan Pérez".to_string()),
            })
        );
        assert_eq!(
            parsed.to,
            vec![
                MailAddress::new("laura@acme.example", Some("Laura")),
                MailAddress::new("ana@client.example", None),
            ]
        );
        assert_eq!(
            parsed.cc,
            vec![MailAddress::new("pedro@acme.example", Some("Pedro"))]
        );
        assert_eq!(parsed.subject, "March delivery");
        assert_eq!(parsed.message_id.as_deref(), Some("abc@client.example"));
        assert_eq!(parsed.id(), "abc@client.example");
        assert_eq!(parsed.in_reply_to, vec!["prev@acme.example"]);
        assert_eq!(
            parsed.references,
            vec!["root@client.example", "prev@acme.example"]
        );
        // 11:02:11 at -03:00 is 14:02:11 UTC.
        assert_eq!(parsed.date, Some(1_795_874_531));
        assert_eq!(
            parsed.date_rfc2822.as_deref(),
            Some("Sat, 28 Nov 2026 11:02:11 -0300")
        );
        assert_eq!(parsed.text, "Hello Laura,\n\nthe delivery is ready.");
        assert!(parsed.html.is_none());
        assert!(parsed.attachments.is_empty());
        assert_eq!(parsed.machine, MachineHeaders::default());
        assert!(parsed.report.is_none());
    }

    #[test]
    fn an_html_only_mail_is_read_as_text() {
        let raw = mail(&[
            "From: juan@client.example",
            "To: laura@acme.example",
            "Subject: Prices",
            "Message-ID: <html1@client.example>",
            "Content-Type: text/html; charset=utf-8",
            "",
            "<html><head><style>p {color: red}</style></head><body>",
            "<div>Hello&nbsp;Laura,</div><div><br></div>",
            "<p>The <b>prices</b> are in the <a href=\"https://shop.example/list\">list</a>.</p>",
            "</body></html>",
        ]);
        let parsed = parse_mail(&raw).expect("a mail");
        assert_eq!(
            parsed.text,
            "Hello Laura,\n\nThe prices are in the list (https://shop.example/list)."
        );
        assert!(parsed.html.as_deref().unwrap().contains("<b>prices</b>"));
    }

    #[test]
    fn an_alternative_mail_reads_its_text_part() {
        let raw = mail(&[
            "From: juan@client.example",
            "To: laura@acme.example",
            "Subject: Both",
            "Message-ID: <alt1@client.example>",
            "MIME-Version: 1.0",
            "Content-Type: multipart/alternative; boundary=\"b1\"",
            "",
            "--b1",
            "Content-Type: text/plain; charset=utf-8",
            "",
            "The plain one.",
            "--b1",
            "Content-Type: text/html; charset=utf-8",
            "",
            "<p>The <i>HTML</i> one.</p>",
            "--b1--",
            "",
        ]);
        let parsed = parse_mail(&raw).expect("a mail");
        assert_eq!(parsed.text, "The plain one.");
        assert_eq!(parsed.html.as_deref(), Some("<p>The <i>HTML</i> one.</p>"));
        assert!(parsed.attachments.is_empty());
    }

    pub(crate) fn mail_with_attachments() -> Vec<u8> {
        mail(&[
            "From: juan@client.example",
            "To: laura@acme.example",
            "Subject: The contract",
            "Message-ID: <att1@client.example>",
            "MIME-Version: 1.0",
            "Content-Type: multipart/mixed; boundary=\"mix\"",
            "",
            "--mix",
            "Content-Type: multipart/related; boundary=\"rel\"",
            "",
            "--rel",
            "Content-Type: text/html; charset=utf-8",
            "",
            "<p>See attached.</p><img src=\"cid:logo123@client.example\">",
            "--rel",
            "Content-Type: image/png; name=\"logo.png\"",
            "Content-Transfer-Encoding: base64",
            "Content-ID: <logo123@client.example>",
            "Content-Disposition: inline; filename=\"logo.png\"",
            "",
            "iVBORw0KGgo=",
            "--rel--",
            "--mix",
            "Content-Type: application/pdf; name=\"invoice.pdf\"",
            "Content-Transfer-Encoding: base64",
            "Content-Disposition: attachment; filename=\"invoice.pdf\"",
            "",
            "JVBERi0xLjQK",
            "--mix",
            "Content-Type: application/vnd.openxmlformats-officedocument.wordprocessingml.document; name=\"contract.docx\"",
            "Content-Transfer-Encoding: base64",
            "Content-Disposition: attachment; filename=\"contract.docx\"",
            "",
            "UEsDBBQ=",
            "--mix",
            "Content-Type: application/octet-stream; name=\"scan.pdf\"",
            "Content-Transfer-Encoding: base64",
            "Content-Disposition: attachment; filename=\"scan.pdf\"",
            "",
            "JVBERi0xLjcK",
            "--mix--",
            "",
        ])
    }

    #[test]
    fn attachments_carry_their_name_type_bytes_and_inline_mark() {
        let parsed = parse_mail(&mail_with_attachments()).expect("a mail");
        assert_eq!(parsed.text, "See attached.");
        let summary: Vec<(&str, &str, bool, Option<&str>)> = parsed
            .attachments
            .iter()
            .map(|a| {
                (
                    a.name.as_str(),
                    a.mime.as_str(),
                    a.inline,
                    a.content_id.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    "logo.png",
                    "image/png",
                    true,
                    Some("logo123@client.example")
                ),
                ("invoice.pdf", "application/pdf", false, None),
                (
                    "contract.docx",
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                    false,
                    None
                ),
                // Sent as octet-stream, typed by its name.
                ("scan.pdf", "application/pdf", false, None),
            ]
        );
        assert_eq!(parsed.attachments[1].bytes, b"%PDF-1.4\n");
        assert!(parsed
            .html
            .as_deref()
            .unwrap()
            .contains("cid:logo123@client.example"));
    }

    #[test]
    fn the_machine_headers_are_read_as_the_mail_has_them() {
        let raw = mail(&[
            "Return-Path: <>",
            "From: robot@lab.test",
            "To: laura@lab.test",
            "Subject: Away",
            "Auto-Submitted: auto-replied (vacation)",
            "Precedence: bulk",
            "List-Id: News <news.lab.test>",
            "List-Unsubscribe: <mailto:leave@lab.test>",
            "",
            "I am away.",
        ]);
        let parsed = parse_mail(&raw).expect("a mail");
        assert_eq!(
            parsed.machine,
            MachineHeaders {
                auto_submitted: Some("auto-replied (vacation)".to_string()),
                precedence: Some("bulk".to_string()),
                list_id: Some("News <news.lab.test>".to_string()),
                list_unsubscribe: Some("<mailto:leave@lab.test>".to_string()),
                return_path: Some(String::new()),
            }
        );
        assert_eq!(parsed.message_id, None);
        let id = parsed.id();
        assert!(id.ends_with("@message-id.invalid"), "{id}");
        assert_eq!(
            parse_mail(&raw).unwrap().id(),
            id,
            "the same mail, the same id"
        );
    }

    pub(crate) fn bounce_mail() -> Vec<u8> {
        mail(&[
            "Return-Path: <>",
            "From: Mail Delivery System <MAILER-DAEMON@mail.lab.test>",
            "To: laura@lab.test",
            "Subject: Undelivered Mail Returned to Sender",
            "Message-ID: <dsn1@mail.lab.test>",
            "Auto-Submitted: auto-replied",
            "MIME-Version: 1.0",
            "Content-Type: multipart/report; report-type=delivery-status; boundary=\"dsn\"",
            "",
            "--dsn",
            "Content-Type: text/plain; charset=us-ascii",
            "",
            "I'm sorry to have to inform you that your message could not be delivered.",
            "--dsn",
            "Content-Type: message/delivery-status",
            "",
            "Reporting-MTA: dns; mail.lab.test",
            "",
            "Final-Recipient: rfc822; nobody@far.example",
            "Original-Recipient: rfc822;nobody@far.example",
            "Action: failed",
            "Status: 5.1.1",
            "Diagnostic-Code: smtp; 550 5.1.1 user unknown",
            "",
            "--dsn",
            "Content-Type: text/rfc822-headers",
            "",
            "From: laura@lab.test",
            "To: nobody@far.example",
            "Subject: Hello",
            "--dsn--",
            "",
        ])
    }

    #[test]
    fn a_delivery_report_names_its_failed_recipient() {
        let parsed = parse_mail(&bounce_mail()).expect("a mail");
        let report = parsed.report.expect("a report");
        assert!(report.is_delivery_status());
        assert_eq!(report.failed_recipients, vec!["nobody@far.example"]);
        assert_eq!(report.action.as_deref(), Some("failed"));
        assert_eq!(report.status.as_deref(), Some("5.1.1"));
        assert!(parsed.text.starts_with("I'm sorry to have to inform you"));
    }
}
