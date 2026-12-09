//! The notices (§8): a mail the ED keeps and does not answer, in the shapes ai.generic reads
//! (`notice_prompt_block`): `{"kind": …, "detail": {…}}`, serialized.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::address::is_ed;
use crate::ids::is_own;
use crate::read::{Mail, Report};

/// The answers to one address in one thread that bound a loop (§8).
pub const LOOP_ANSWERS: usize = 5;

/// Within this many minutes.
pub const LOOP_MINUTES: u64 = 10;

/// The bytes a bounce's recipients may take, so the notice fits the skeleton's 8 KiB of an IO's
/// own data with room to spare. The AI names 10 and counts the rest.
const BOUNCE_RECIPIENTS_MAX_BYTES: usize = 6 * 1024;

/// A mail the ED keeps and does not answer, one per mail, the first that applies of bounce,
/// machine, copy and loop_bound (§8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum Notice {
    Bounce(Bounce),
    Machine(Machine),
    Copy(Copied),
    LoopBound(LoopBound),
}

/// A mail that did not reach someone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Bounce {
    /// A delivery report (§8).
    Report {
        failed_recipients: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        action: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        status: Option<String>,
    },
    /// A recipient the mailbox's own server refused at the send (§10): `reply` is its answer.
    Refused {
        recipient: String,
        at: At,
        reply: String,
    },
}

/// Where a bounce happened: at the send, `"send"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum At {
    Send,
}

/// A machine's mail, with every mark it has (§8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Machine {
    pub marks: Vec<String>,
}

/// A mail the ED was only copied on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Copied {
    pub place: Place,
}

/// Where the ED is in a mail it was copied on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// It comes from the ED's own address.
    FromSelf,
    /// Wherever the ED is, another ED wrote it in answer to someone else.
    EdAnswer,
    /// In `Cc`.
    Cc,
    /// In neither `To` nor `Cc`: a Bcc, a forward, a list, an alias.
    BccOrList,
}

/// One more mail of an address the ED answered 5 times in the thread within 10 minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoopBound {
    pub address: String,
    pub answers: usize,
    pub minutes: u64,
}

impl Notice {
    /// A delivery report's bounce, its recipients cut so the notice fits.
    pub fn bounce(report: &Report) -> Self {
        let mut used = 0;
        let failed_recipients = report
            .failed_recipients
            .iter()
            .take_while(|recipient| {
                used += recipient.len() + 3;
                used <= BOUNCE_RECIPIENTS_MAX_BYTES
            })
            .cloned()
            .collect();
        Self::Bounce(Bounce::Report {
            failed_recipients,
            action: report.action.clone(),
            status: report.status.clone(),
        })
    }

    /// A recipient refused at the send, with the server's answer (§10).
    pub fn refused(recipient: &str, reply: &str) -> Self {
        Self::Bounce(Bounce::Refused {
            recipient: recipient.trim().to_lowercase(),
            at: At::Send,
            reply: reply.trim().to_string(),
        })
    }

    /// Whether the mail it marks may still be answered: a copy keeps its reply, so a task the ED
    /// sets from it can write in the thread later; a bounce, a machine's mail and a loop's do not
    /// (§8).
    pub fn answerable(&self) -> bool {
        matches!(self, Self::Copy(_))
    }
}

impl Mail {
    /// Its notice, the first that applies of bounce, machine and copy (§8); none for a mail the ED
    /// answers. `loop_bound`, the last, is [`Loops::bound`]'s, asked when this answers none.
    pub fn notice(&self, ed: &str) -> Option<Notice> {
        if let Some(report) = &self.report {
            return Some(Notice::bounce(report));
        }
        if !self.machine.is_empty() {
            return Some(Notice::Machine(Machine {
                marks: self.machine.clone(),
            }));
        }
        self.copy_place(ed)
            .map(|place| Notice::Copy(Copied { place }))
    }

    /// Where the ED is when it is not in `To`. Two mails are copies wherever the ED is: one from its
    /// own address, since answering it would answer the ED itself, and another ED's answer to
    /// someone else.
    fn copy_place(&self, ed: &str) -> Option<Place> {
        if is_ed(&self.writer.address, ed) {
            return Some(Place::FromSelf);
        }
        if self.is_eds_answer_to_another(ed) {
            return Some(Place::EdAnswer);
        }
        if self.to.iter().any(|person| is_ed(&person.address, ed)) {
            return None;
        }
        if self.cc.iter().any(|person| is_ed(&person.address, ed)) {
            return Some(Place::Cc);
        }
        Some(Place::BccOrList)
    }

    /// Whether another ED wrote it in answer to someone else: its Message-ID carries the mark of its
    /// writer's address (§9), and what it answers is no mail of this ED's. Two EDs in one mail each
    /// answer everyone, so each gets the other's answer in `To`, and answered it (FINDINGS A-456).
    /// A new mail an ED writes first answers nothing: its `References` name its conversation's root
    /// alone, an id of its writer's that no mail carries (§11), so the ED it goes to answers it
    /// (FINDINGS A-474).
    fn is_eds_answer_to_another(&self, ed: &str) -> bool {
        let by_an_ed = self
            .message_id
            .as_deref()
            .is_some_and(|id| is_own(id, &self.writer.address));
        let answered = match self.references.last() {
            Some(last) if self.in_reply_to.is_empty() && is_own(last, &self.writer.address) => {
                &[][..]
            }
            Some(last) if self.in_reply_to.is_empty() => std::slice::from_ref(last),
            _ => self.in_reply_to.as_slice(),
        };
        by_an_ed && !answered.is_empty() && !answered.iter().any(|id| is_own(id, ed))
    }
}

/// The ED's answers of the last 10 minutes, by thread and the address answered, in memory (§8):
/// 5 in 10 minutes is abnormal in mail and normal in a chat, so the bound is the mail's.
#[derive(Debug, Default)]
pub struct Loops {
    answers: HashMap<(String, String), Vec<Instant>>,
}

impl Loops {
    pub fn new() -> Self {
        Self::default()
    }

    /// An answer sent (the skeleton's `Sent::Done`) in `thread` to `address`, the reply's.
    pub fn answered(&mut self, thread: &str, address: &str, now: Instant) {
        self.forget(now);
        self.answers
            .entry((thread.to_string(), address.trim().to_lowercase()))
            .or_default()
            .push(now);
    }

    /// `loop_bound` for a mail in `thread` whose answer goes to `address` (its reply address), when
    /// the ED answered that address there 5 times within the last 10 minutes.
    pub fn bound(&mut self, thread: &str, address: &str, now: Instant) -> Option<Notice> {
        self.forget(now);
        let address = address.trim().to_lowercase();
        let answers = self
            .answers
            .get(&(thread.to_string(), address.clone()))
            .map_or(0, Vec::len);
        (answers >= LOOP_ANSWERS).then_some(Notice::LoopBound(LoopBound {
            address,
            answers,
            minutes: LOOP_MINUTES,
        }))
    }

    fn forget(&mut self, now: Instant) {
        let window = Duration::from_secs(LOOP_MINUTES * 60);
        self.answers.retain(|_, times| {
            times.retain(|time| now.saturating_duration_since(*time) < window);
            !times.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loop_bound_comes_at_the_sixth_mail_within_ten_minutes() {
        let mut loops = Loops::new();
        let start = Instant::now();
        for n in 0..4 {
            loops.answered("t1", "Bot@X.example", start + Duration::from_secs(n * 60));
        }
        let at = start + Duration::from_secs(300);
        assert_eq!(loops.bound("t1", "bot@x.example", at), None);
        loops.answered("t1", "bot@x.example", at);
        assert_eq!(
            loops.bound("t1", "bot@x.example", at),
            Some(Notice::LoopBound(LoopBound {
                address: "bot@x.example".to_string(),
                answers: 5,
                minutes: 10,
            }))
        );
        // Another thread or another address is its own count.
        assert_eq!(loops.bound("t2", "bot@x.example", at), None);
        assert_eq!(loops.bound("t1", "ana@x.example", at), None);
        // Ten minutes after the first answer, it has 4 again.
        assert_eq!(
            loops.bound("t1", "bot@x.example", start + Duration::from_secs(600)),
            None
        );
    }

    #[test]
    fn a_bounces_recipients_are_cut_to_fit() {
        let report = Report {
            failed_recipients: (0..1000)
                .map(|n| format!("person{n}@client.example"))
                .collect(),
            action: Some("failed".to_string()),
            status: Some("5.1.1".to_string()),
            returned_root: None,
        };
        let Notice::Bounce(Bounce::Report {
            failed_recipients, ..
        }) = Notice::bounce(&report)
        else {
            panic!("a bounce");
        };
        let bytes: usize = failed_recipients.iter().map(|r| r.len() + 3).sum();
        assert!(bytes <= BOUNCE_RECIPIENTS_MAX_BYTES);
        assert!(failed_recipients.len() > 100);
    }
}
