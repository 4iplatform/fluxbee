//! Reading INBOX (docs/io/io-email-imap-v1.md §6): the mails not taken since `take_since`, oldest
//! first, each handed to the skeleton and marked once it answers; then IDLE until news, renewed every
//! 10 minutes, or a round every 60 s on a server with no IDLE.

use std::future::pending;
use std::time::{Duration, Instant};

use io_skeleton::anyhow::{anyhow, Error, Result};
use io_skeleton::Listen;
use tokio::sync::watch;

use crate::arrival::{self, Place};
use crate::imap::{self, step, Inbox, Session};
use crate::mailbox::{lock, Inner};

/// IDLE's renewal (RFC 2177 asks for one within 29 minutes).
const IDLE_RENEWAL: Duration = Duration::from_secs(10 * 60);
/// A round's period on a server with no IDLE.
const POLL: Duration = Duration::from_secs(60);
/// The wait after a mail the skeleton could not take for the moment.
const LATER: Duration = Duration::from_secs(60);

/// A send's word for the running `listen` to end, with the reason.
pub(crate) type Halt = watch::Receiver<Option<String>>;

/// How a round ended.
enum Round {
    /// Every mail found was taken, or left for good.
    Done,
    /// The skeleton could not take one for the moment: the round ends, and the next is in 60 s.
    Later,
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
    loop {
        let next = match round(inner, &mut session, &inbox, io, halt).await? {
            Round::Done if idle => Wait::Idle(IDLE_RENEWAL),
            Round::Done => Wait::Sleep(POLL),
            Round::Later => Wait::Sleep(LATER),
        };
        session = wait(session, next, halt).await?;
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
    while session.unsolicited_responses.try_recv().is_ok() {}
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
                let arrival = {
                    let mut loops = lock(&inner.loops);
                    arrival::arrival(mail, &settings.address, &place, &mut loops, Instant::now())
                };
                match io.arrived(arrival).await {
                    Ok(()) => {}
                    Err(refusal) if refusal.lasting => {
                        tracing::warn!(uid, reason = %refusal.reason,
                            "a mail refused for good: marked, it stays in INBOX for a person");
                    }
                    Err(refusal) => {
                        tracing::info!(uid, reason = %refusal.reason, wait_s = LATER.as_secs(),
                            "a mail not taken for the moment: the round ends, and it is tried again");
                        return Ok(Round::Later);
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
async fn wait(session: Session, wait: Wait, halt: &mut Halt) -> Result<Session> {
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
            {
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
            }
            step("DONE", handle.done()).await
        }
    }
}

/// A halt that came, if one did.
fn halted(halt: &mut Halt) -> Option<Error> {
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
