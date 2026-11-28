//! The text the agent reads of a mail: its subject and people as lines of their own, since the
//! model reads the message's text and not its context, then what the sender wrote now (the quoted
//! history and the signature cut, [`crate::quote`]), then the attachments that were skipped, each
//! named on a line ([`crate::attachments`]). A reply's recipient refused at the send reads as a
//! note of its own ([`refusal_content`]).
//!
//! ```text
//! Subject: March delivery
//! From: Juan Pérez <juan@client.example>
//! To: Laura <laura@acme.example>
//! Cc: Pedro <pedro@acme.example>
//!
//! The delivery is ready.
//!
//! [attachment skipped: contract.docx (application/vnd…)]
//! ```

use crate::attachments::SkippedAttachment;
use crate::parse::{MailAddress, ParsedMail};
use crate::quote::cut_history;

/// The agent's text of `mail`: its header lines, its text with the history cut, and the skipped
/// attachments' lines.
pub fn agent_content(mail: &ParsedMail, skipped: &[SkippedAttachment]) -> String {
    let mut head: Vec<String> = Vec::new();
    if !mail.subject.is_empty() {
        head.push(format!("Subject: {}", mail.subject));
    }
    if let Some(from) = mail.from.as_ref() {
        head.push(format!("From: {}", from.display()));
    }
    if !mail.to.is_empty() {
        head.push(format!("To: {}", people(&mail.to)));
    }
    if !mail.cc.is_empty() {
        head.push(format!("Cc: {}", people(&mail.cc)));
    }
    let mut blocks: Vec<String> = Vec::new();
    if !head.is_empty() {
        blocks.push(head.join("\n"));
    }
    let body = cut_history(&mail.text, &mail.subject);
    if !body.trim().is_empty() {
        blocks.push(body);
    }
    if !skipped.is_empty() {
        blocks.push(
            skipped
                .iter()
                .map(SkippedAttachment::line)
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    if blocks.is_empty() {
        return "[an empty mail]".to_string();
    }
    blocks.join("\n\n")
}

/// The agent's text of a refusal's bounce ([`crate::context::refusal_notice`]): the reply's
/// recipient that the mailbox's own server refused at the send, and the server's reply, as a
/// bracketed note as the others are.
pub fn refusal_content(recipient: &str, reply: &str) -> String {
    format!(
        "[the reply was not delivered to {recipient}: the mail server refused that recipient \
         ({reply})]"
    )
}

fn people(addresses: &[MailAddress]) -> String {
    addresses
        .iter()
        .map(MailAddress::display)
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attachments::{plan_attachments, SkipReason};
    use crate::parse::parse_mail;
    use crate::parse::tests::{mail, mail_with_attachments, plain_mail};
    use io_common::text_v1_blob::IoTextBlobConfig;

    #[test]
    fn the_agent_reads_the_subject_the_people_and_the_text() {
        let parsed = parse_mail(&plain_mail()).unwrap();
        assert_eq!(
            agent_content(&parsed, &[]),
            "Subject: March delivery\nFrom: Juan Pérez <juan@client.example>\n\
             To: Laura <laura@acme.example>, ana@client.example\nCc: Pedro <pedro@acme.example>\n\
             \nHello Laura,\n\nthe delivery is ready."
        );
    }

    #[test]
    fn the_history_is_cut_and_the_skipped_attachments_named() {
        let parsed = parse_mail(&mail(&[
            "From: juan@client.example",
            "To: laura@acme.example",
            "Subject: Re: The report",
            "",
            "Here it is.",
            "",
            "-- ",
            "Juan",
            "",
            "On Fri, 27 Nov 2026, Laura <laura@acme.example> wrote:",
            "> Can you send the report?",
        ]))
        .unwrap();
        assert_eq!(
            agent_content(&parsed, &[]),
            "Subject: Re: The report\nFrom: juan@client.example\nTo: laura@acme.example\n\n\
             Here it is."
        );

        let parsed = parse_mail(&mail_with_attachments()).unwrap();
        let plan = plan_attachments(&parsed, &IoTextBlobConfig::default());
        assert_eq!(plan.skipped[0].reason, SkipReason::Type);
        let content = agent_content(&parsed, &plan.skipped);
        assert!(
            content.ends_with(
                "See attached.\n\n[attachment skipped: contract.docx \
                 (application/vnd.openxmlformats-officedocument.wordprocessingml.document)]"
            ),
            "{content}"
        );
    }

    #[test]
    fn a_refused_recipient_reads_as_a_note_naming_it_and_the_servers_reply() {
        assert_eq!(
            refusal_content("nobody@far.example", "550 5.1.1 unknown user"),
            "[the reply was not delivered to nobody@far.example: the mail server refused that \
             recipient (550 5.1.1 unknown user)]"
        );
    }
}
