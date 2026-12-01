//! The ED's place in a mail (docs/digital-executive-v1-stage-4.md §3.2): addressed, when its
//! address is in `To`; otherwise only a copy, which it keeps and does not answer.

use crate::parse::{normalize_address, ParsedMail};

/// Where the mailbox's address stands in a mail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// In `To`: the mail is for the ED to answer.
    Addressed,
    /// Only in `Cc`.
    Cc,
    /// In neither: a `Bcc`, or a list's copy.
    BccOrList,
    /// The mail comes from the mailbox's own address: never the ED's to answer, whoever sent it.
    FromSelf,
}

impl Place {
    /// How a copy's notice names the place (`notice.detail.place`); None for an addressed mail.
    pub fn copy_detail(self) -> Option<&'static str> {
        match self {
            Self::Addressed => None,
            Self::Cc => Some("cc"),
            Self::BccOrList => Some("bcc_or_list"),
            Self::FromSelf => Some("from_self"),
        }
    }
}

/// The place of `mailbox` (the ED's address) in `mail`.
pub fn place_of(mail: &ParsedMail, mailbox: &str) -> Place {
    let mailbox = normalize_address(mailbox);
    if mail
        .from
        .as_ref()
        .is_some_and(|from| from.address == mailbox)
    {
        return Place::FromSelf;
    }
    if mail.to.iter().any(|to| to.address == mailbox) {
        Place::Addressed
    } else if mail.cc.iter().any(|cc| cc.address == mailbox) {
        Place::Cc
    } else {
        Place::BccOrList
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_mail;
    use crate::parse::tests::mail;

    fn addressed(to: &str, cc: Option<&str>, from: &str) -> ParsedMail {
        let from = format!("From: {from}");
        let to = format!("To: {to}");
        let mut lines = vec![from.as_str(), to.as_str()];
        let cc = cc.map(|cc| format!("Cc: {cc}"));
        if let Some(cc) = cc.as_deref() {
            lines.push(cc);
        }
        lines.extend_from_slice(&["Subject: x", "", "body"]);
        parse_mail(&mail(&lines)).unwrap()
    }

    #[test]
    fn the_eds_place_is_to_cc_or_neither() {
        let mailbox = "Laura@Acme.example";
        assert_eq!(
            place_of(
                &addressed("Laura <laura@acme.example>", None, "juan@client.example"),
                mailbox
            ),
            Place::Addressed
        );
        assert_eq!(
            place_of(
                &addressed(
                    "ana@client.example",
                    Some("laura@acme.example"),
                    "juan@client.example"
                ),
                mailbox
            ),
            Place::Cc
        );
        let bcc = addressed("team@lists.client.example", None, "juan@client.example");
        assert_eq!(place_of(&bcc, mailbox), Place::BccOrList);
        assert_eq!(Place::BccOrList.copy_detail(), Some("bcc_or_list"));
        assert_eq!(
            place_of(
                &addressed("laura@acme.example", None, "laura@acme.example"),
                mailbox
            ),
            Place::FromSelf
        );
        assert_eq!(Place::Addressed.copy_detail(), None);
    }
}
