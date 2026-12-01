//! The marks of a mail no person wrote (docs/digital-executive-v1-stage-4.md §3.2): such a mail
//! reaches the ED as a notice, kept and never answered, so two machines never answer each other.
//!
//! - `Auto-Submitted` other than `no` (RFC 3834: an auto-reply, a vacation notice, a robot);
//! - `Precedence` of `bulk`, `junk`, `list` or `auto_reply`;
//! - `List-Id` or `List-Unsubscribe` (a list's mail);
//! - an empty `Return-Path` (`<>`: a delivery report or another automatic notice);
//! - a report (`multipart/report`) other than a delivery status, such as a read receipt. A delivery
//!   status is a bounce, a notice of its own.

use crate::parse::ParsedMail;

/// The precedences that mark a machine's mail.
const MACHINE_PRECEDENCES: &[&str] = &["bulk", "junk", "list", "auto_reply"];

/// The marks that say `mail` is a machine's, each as `name: value` or a name; empty for a mail
/// that carries none.
pub fn machine_marks(mail: &ParsedMail) -> Vec<String> {
    let headers = &mail.machine;
    let mut marks = Vec::new();
    if let Some(value) = headers.auto_submitted.as_deref() {
        let keyword = first_word(value);
        if !keyword.is_empty() && keyword != "no" {
            marks.push(format!("auto-submitted: {keyword}"));
        }
    }
    if let Some(value) = headers.precedence.as_deref() {
        let keyword = first_word(value);
        if MACHINE_PRECEDENCES.contains(&keyword.as_str()) {
            marks.push(format!("precedence: {keyword}"));
        }
    }
    if headers.list_id.is_some() {
        marks.push("list-id".to_string());
    }
    if headers.list_unsubscribe.is_some() {
        marks.push("list-unsubscribe".to_string());
    }
    if headers.return_path.as_deref().is_some_and(str::is_empty) {
        marks.push("return-path: empty".to_string());
    }
    if let Some(report) = mail.report.as_ref() {
        if !report.is_delivery_status() {
            let report_type = if report.report_type.is_empty() {
                "unknown"
            } else {
                report.report_type.as_str()
            };
            marks.push(format!("report: {report_type}"));
        }
    }
    marks
}

/// Whether `mail` is a delivery status (`multipart/report; report-type=delivery-status`): a
/// bounce, or a delay.
pub fn is_bounce(mail: &ParsedMail) -> bool {
    mail.report
        .as_ref()
        .is_some_and(|report| report.is_delivery_status())
}

/// A header value's keyword: its first word, lowercased, without its comments or parameters.
fn first_word(value: &str) -> String {
    value
        .split(|ch: char| ch == ';' || ch == '(' || ch.is_whitespace())
        .find(|word| !word.is_empty())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_mail;
    use crate::parse::tests::{bounce_mail, mail, plain_mail};

    fn with(header: &str) -> ParsedMail {
        parse_mail(&mail(&[
            "From: robot@lab.test",
            "To: laura@lab.test",
            "Subject: x",
            header,
            "",
            "body",
        ]))
        .unwrap()
    }

    #[test]
    fn a_persons_mail_carries_no_mark() {
        assert!(machine_marks(&parse_mail(&plain_mail()).unwrap()).is_empty());
        assert!(machine_marks(&with("Auto-Submitted: no")).is_empty());
        assert!(machine_marks(&with("Precedence: first-class")).is_empty());
        assert!(machine_marks(&with("Return-Path: <juan@client.example>")).is_empty());
    }

    #[test]
    fn each_machine_header_is_a_mark() {
        assert_eq!(
            machine_marks(&with("Auto-Submitted: auto-replied (vacation)")),
            vec!["auto-submitted: auto-replied"]
        );
        assert_eq!(
            machine_marks(&with(
                "Auto-Submitted: auto-generated; owner-email=x@lab.test"
            )),
            vec!["auto-submitted: auto-generated"]
        );
        for precedence in ["bulk", "Junk", "list", "auto_reply"] {
            assert_eq!(
                machine_marks(&with(&format!("Precedence: {precedence}"))),
                vec![format!("precedence: {}", precedence.to_ascii_lowercase())]
            );
        }
        assert_eq!(
            machine_marks(&with("List-Id: Team <team.lab.test>")),
            vec!["list-id"]
        );
        assert_eq!(
            machine_marks(&with("List-Unsubscribe: <https://lab.test/leave>")),
            vec!["list-unsubscribe"]
        );
        assert_eq!(
            machine_marks(&with("Return-Path: <>")),
            vec!["return-path: empty"]
        );
    }

    #[test]
    fn a_delivery_status_is_a_bounce_and_a_read_receipt_a_machines_mail() {
        let bounce = parse_mail(&bounce_mail()).unwrap();
        assert!(is_bounce(&bounce));
        assert!(!is_bounce(&parse_mail(&plain_mail()).unwrap()));

        let receipt = parse_mail(&mail(&[
            "From: juan@client.example",
            "To: laura@acme.example",
            "Subject: Read: March delivery",
            "Content-Type: multipart/report; report-type=disposition-notification; boundary=\"r\"",
            "",
            "--r",
            "Content-Type: text/plain",
            "",
            "Your message was read.",
            "--r--",
            "",
        ]))
        .unwrap();
        assert!(!is_bounce(&receipt));
        assert_eq!(
            machine_marks(&receipt),
            vec!["report: disposition-notification"]
        );
    }
}
