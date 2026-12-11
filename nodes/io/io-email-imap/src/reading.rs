//! Reading INBOX (docs/io/io-email-imap-v1.md §6): the mails not taken since `take_since`, oldest
//! first, each handed to the skeleton and marked once it answers; again while the server told of more
//! meanwhile; then IDLE until news, renewed every 10 minutes, or a round every 60 s on a server with
//! no IDLE.

use std::future::pending;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use async_imap::types::UnsolicitedResponse;
use chrono::Utc;
use io_skeleton::anyhow::{anyhow, Error, Result};
use io_skeleton::Listen;
use tokio::sync::watch;

use crate::arrival::{self, Place};
use crate::imap::{self, step, Inbox, Session};
use crate::index::{Entry, Found};
use crate::mailbox::{lock, Inner};

/// IDLE's renewal (RFC 2177 asks for one within 29 minutes).
const IDLE_RENEWAL: Duration = Duration::from_secs(10 * 60);
/// A round's period on a server with no IDLE.
const POLL: Duration = Duration::from_secs(60);

/// A send's word for the running `listen` to end, with the reason.
pub(crate) type Halt = watch::Receiver<Option<String>>;

/// How a round ended.
enum Round {
    /// Every mail found was taken, or left for good.
    Done,
    /// The skeleton could not take one for the moment: the round ends, and the next comes after the
    /// wait it asked for, from 5 s to a minute (FINDINGS A-454).
    Later(Duration),
}

/// What the server tells unasked, and how many mails INBOX holds by it.
///
/// It tells of a new mail once, with the answer of whatever command runs, and a search may not see yet
/// the mail its own answer tells of. IDLE then tells only of what comes after, so a mail told while a
/// round ran is looked for before the wait (FINDINGS A-462).
struct Told {
    words: Receiver<UnsolicitedResponse>,
    /// The mails in INBOX as last told; none once that may have changed unseen.
    count: Option<u32>,
}

impl Told {
    /// Whether the server told of a new mail since the last look. A count told again is none, so a
    /// server that repeats it with every answer does not keep the rounds going.
    fn news(&mut self) -> bool {
        // The library drops what does not fit, and a new mail may be in what it dropped.
        let dropped = self.words.is_full();
        let mut news = dropped;
        while let Ok(word) = self.words.try_recv() {
            match word {
                UnsolicitedResponse::Exists(count) => {
                    news |= self.count != Some(count);
                    self.count = Some(count);
                }
                UnsolicitedResponse::Expunge(_) => self.count = None,
                _ => {}
            }
        }
        if dropped {
            self.count = None;
        }
        news
    }
}

/// Reads INBOX until something fails or a send halts it.
pub(crate) async fn run(
    inner: &Inner,
    mut session: Session,
    io: &Listen,
    halt: &mut Halt,
) -> Result<()> {
    let mailbox = step("SELECT INBOX", session.select("INBOX")).await?;
    let inbox = Inbox::of(&mailbox);
    if !inbox.keywords {
        tracing::info!("INBOX takes no keywords: the node marks the mails it takes \\Seen");
    }
    let idle = step("CAPABILITY", session.capabilities())
        .await?
        .has_str("IDLE");
    if !idle {
        tracing::info!(
            period_s = POLL.as_secs(),
            "the server has no IDLE: INBOX is read every 60 s"
        );
    }
    let mut told = Told {
        words: session.unsolicited_responses.clone(),
        count: Some(mailbox.exists),
    };
    loop {
        inner.index.tend(Utc::now().timestamp_millis());
        // What was told before the search is in its view.
        told.news();
        let next = match round(inner, &mut session, &inbox, io, halt).await? {
            Round::Later(wait) => Wait::Sleep(wait),
            Round::Done if told.news() => continue,
            Round::Done if idle => Wait::Idle(IDLE_RENEWAL),
            Round::Done => Wait::Sleep(POLL),
        };
        session = wait(session, next, &mut told, halt).await?;
    }
}

/// One round: each mail not taken since `take_since`, oldest first.
async fn round(
    inner: &Inner,
    session: &mut Session,
    inbox: &Inbox,
    io: &Listen,
    halt: &mut Halt,
) -> Result<Round> {
    let settings = &inner.settings;
    let found = imap::search(session, &inbox.search(settings.take_since)).await?;
    if found.is_empty() {
        return Ok(Round::Done);
    }
    // Only what the search found: a FETCH the server sends unasked (another client's flags) is
    // no mail to take.
    let mut due: Vec<u32> = imap::dates(session, &found)
        .await?
        .into_iter()
        .filter(|(uid, at)| {
            found.binary_search(uid).is_ok() && at.is_none_or(|at| at >= settings.take_since)
        })
        .map(|(uid, _)| uid)
        .collect();
    due.sort_unstable();
    due.dedup();
    let mark = inbox.mark();
    for uid in due {
        if let Some(reason) = halted(halt) {
            return Err(reason);
        }
        let Some((raw, internal)) = imap::body(session, uid).await? else {
            continue;
        };
        match io_email::read(&raw) {
            Err(why) => {
                tracing::warn!(uid, reason = %why,
                    "a mail with no sender, or unreadable: no arrival; marked, it stays in INBOX for a person");
            }
            Ok(mail) => {
                let place = Place {
                    uid_validity: inbox.uid_validity,
                    uid,
                    internal,
                };
                let ed = &settings.address;
                let id = arrival::mail_id(&mail, ed, &place);
                let entry = Entry::of(&mail, ed, &id, place.at_ms(), false, false);
                let found = inner.index.place(&entry).unwrap_or_else(|| Found {
                    key: entry.root,
                    remembered: mail.carries_own(ed),
                });
                let arrival = {
                    let mut loops = lock(&inner.loops);
                    arrival::arrival(mail, ed, &id, &place, &found, &mut loops, Instant::now())
                };
                match io.arrived(arrival).await {
                    Ok(()) => inner.index.taken(&id),
                    Err(refusal) if refusal.lasting => {
                        tracing::warn!(uid, reason = %refusal.reason,
                            "a mail refused for good: marked, it stays in INBOX for a person");
                    }
                    Err(refusal) => {
                        tracing::info!(uid, reason = %refusal.reason, wait_s = refusal.wait.as_secs(),
                            "a mail not taken for the moment: the round ends, and it is tried again");
                        return Ok(Round::Later(refusal.wait));
                    }
                }
            }
        }
        imap::mark(session, uid, &mark).await?;
    }
    Ok(Round::Done)
}

enum Wait {
    Idle(Duration),
    Sleep(Duration),
}

/// Waits for news, or the time: IDLE, or a plain wait. A halt ends it.
async fn wait(session: Session, wait: Wait, told: &mut Told, halt: &mut Halt) -> Result<Session> {
    match wait {
        Wait::Sleep(time) => {
            tokio::select! {
                _ = tokio::time::sleep(time) => Ok(session),
                reason = halt_word(halt) => Err(reason),
            }
        }
        Wait::Idle(time) => {
            let mut handle = session.idle();
            step("IDLE", handle.init()).await?;
            // A mail told before the server took IDLE is not told again.
            if !told.news() {
                let (news, _stop) = handle.wait_with_timeout(time);
                tokio::select! {
                    // News, the time, or the server's own end of IDLE: a round follows. A
                    // keepalive restarts IDLE's own timeout, so the renewal keeps its own.
                    answer = tokio::time::timeout(time, news) => {
                        if let Ok(Err(error)) = answer {
                            return Err(anyhow!("IDLE: {error}"));
                        }
                    }
                    reason = halt_word(halt) => return Err(reason),
                }
                // The word that ended the wait did not pass by `told`.
                told.count = None;
            }
            step("DONE", handle.done()).await
        }
    }
}

/// A halt that came, if one did.
pub(crate) fn halted(halt: &mut Halt) -> Option<Error> {
    if halt.has_changed().unwrap_or(false) {
        if let Some(reason) = halt.borrow_and_update().clone() {
            return Some(anyhow!("{reason}"));
        }
    }
    None
}

/// The next halt.
async fn halt_word(halt: &mut Halt) -> Error {
    loop {
        if halt.changed().await.is_err() {
            return pending().await;
        }
        if let Some(reason) = halt.borrow_and_update().clone() {
            return anyhow!("{reason}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mail_told_while_a_round_ran_is_news_once() {
        let (tell, words) = async_channel::bounded(4);
        let mut told = Told {
            words,
            count: Some(7),
        };
        assert!(!told.news());
        tell.try_send(UnsolicitedResponse::Exists(7)).unwrap();
        assert!(!told.news(), "the same count, told again");
        tell.try_send(UnsolicitedResponse::Exists(9)).unwrap();
        tell.try_send(UnsolicitedResponse::Recent(2)).unwrap();
        assert!(told.news());
        assert!(!told.news());
        // One deleted and one that came: the count is the one before.
        tell.try_send(UnsolicitedResponse::Expunge(3)).unwrap();
        assert!(!told.news());
        tell.try_send(UnsolicitedResponse::Exists(9)).unwrap();
        assert!(told.news());
        // Full: what did not fit was dropped.
        for _ in 0..4 {
            tell.try_send(UnsolicitedResponse::Recent(0)).unwrap();
        }
        assert!(told.news());
        assert!(!told.news());
    }
}
