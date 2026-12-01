//! A mail's thread (docs/digital-executive-v1-stage-4.md §3.2): its root is the first of its
//! `References`, else its `In-Reply-To`, else its own `Message-ID`; its thread id is computed from
//! the mailbox and that root, so nothing is kept and every mail of a conversation lands in one
//! thread of the ED's.

use fluxbee_sdk::{compute_thread_id, ThreadIdInput};

use crate::context::MAIL_CHANNEL;
use crate::parse::{normalize_address, ParsedMail};

/// The root of `mail`'s thread, without angle brackets.
pub fn thread_root(mail: &ParsedMail) -> String {
    root_of(&mail.references, &mail.in_reply_to, &mail.id())
}

/// The root of a thread from a mail's `References`, `In-Reply-To` and `Message-ID` (each without
/// angle brackets): the first reference, else the first `In-Reply-To`, else the mail's own id.
pub fn root_of(references: &[String], in_reply_to: &[String], message_id: &str) -> String {
    references
        .iter()
        .chain(in_reply_to.iter())
        .map(|id| id.trim())
        .find(|id| !id.is_empty())
        .unwrap_or_else(|| message_id.trim())
        .to_string()
}

/// The thread id of a mail of `mailbox` whose thread has `root`: a persistent channel of type
/// `email`, its entrypoint the mailbox (lowercased), its conversation the root.
pub fn thread_id(mailbox: &str, root: &str) -> String {
    let mailbox = normalize_address(mailbox);
    let root = root.trim().trim_start_matches('<').trim_end_matches('>');
    compute_thread_id(ThreadIdInput::PersistentChannel {
        channel_type: MAIL_CHANNEL,
        entrypoint_id: Some(&mailbox),
        conversation_id: if root.is_empty() { "-" } else { root },
    })
    .expect("a channel type and a conversation are always given")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_mail;
    use crate::parse::tests::mail;

    fn headers(extra: &[&str]) -> ParsedMail {
        let mut lines = vec!["From: juan@client.example", "To: laura@acme.example"];
        lines.extend_from_slice(extra);
        lines.extend_from_slice(&["Subject: x", "", "body"]);
        parse_mail(&mail(&lines)).unwrap()
    }

    #[test]
    fn the_root_is_the_first_reference_else_in_reply_to_else_its_own_id() {
        let with_references = headers(&[
            "Message-ID: <c@client.example>",
            "In-Reply-To: <b@acme.example>",
            "References: <a@client.example> <b@acme.example>",
        ]);
        assert_eq!(thread_root(&with_references), "a@client.example");

        let with_in_reply_to = headers(&[
            "Message-ID: <c@client.example>",
            "In-Reply-To: <b@acme.example>",
        ]);
        assert_eq!(thread_root(&with_in_reply_to), "b@acme.example");

        let first = headers(&["Message-ID: <a@client.example>"]);
        assert_eq!(thread_root(&first), "a@client.example");
    }

    #[test]
    fn a_conversation_keeps_one_thread_id_per_mailbox() {
        let first = headers(&["Message-ID: <a@client.example>"]);
        let reply = headers(&[
            "Message-ID: <b@acme.example>",
            "In-Reply-To: <a@client.example>",
            "References: <a@client.example>",
        ]);
        let later = headers(&[
            "Message-ID: <c@client.example>",
            "References: <a@client.example> <b@acme.example>",
        ]);
        let ids: Vec<String> = [&first, &reply, &later]
            .iter()
            .map(|mail| thread_id("Laura@Acme.example", &thread_root(mail)))
            .collect();
        assert!(ids.iter().all(|id| id == &ids[0]), "{ids:?}");
        assert!(ids[0].starts_with("thread:sha256:"));
        assert_ne!(
            thread_id("pedro@acme.example", "a@client.example"),
            ids[0],
            "another mailbox, another thread"
        );
        assert_ne!(thread_id("laura@acme.example", "z@client.example"), ids[0]);
        assert_eq!(
            thread_id("laura@acme.example", "<a@client.example>"),
            ids[0],
            "angle brackets do not count"
        );
    }
}
