//! What the index of the mailbox's conversations misses, read in the mailbox before INBOX is
//! (docs/io/io-email-threads-v1.md §2.4): the whole of what it keeps when it is new, and what came
//! or went since the last time it had it all. Headers alone are read, and no mail is marked.

use std::time::Instant;

use chrono::{DateTime, Utc};
use io_skeleton::anyhow::Result;

use crate::arrival::{self, Place};
use crate::imap::{self, Inbox, Session};
use crate::index::Entry;
use crate::mailbox::Inner;
use crate::reading::{halted, Halt};

/// The mails whose dates are asked at once.
const DATES_AT_ONCE: usize = 1_000;
/// The mails read and placed at once: a reading cut short goes on after the last of them.
const MAILS_AT_ONCE: usize = 500;

/// Reads INBOX and the folder of the mails sent since when the index asks, the oldest first.
pub(crate) async fn run(inner: &Inner, session: &mut Session, halt: &mut Halt) -> Result<()> {
    let clock = Instant::now();
    let started_ms = Utc::now().timestamp_millis();
    let Some(since) = inner
        .index
        .since(&inner.settings.address, started_ms)
        .and_then(DateTime::from_timestamp_millis)
    else {
        return Ok(());
    };
    let mut folders = vec!["INBOX".to_string()];
    folders.extend(inner.sent_place(session).await?.folder);

    // Both folders' mails in one order, since a mail's place depends on those before it.
    let mut due: Vec<(i64, usize, u32)> = Vec::new();
    for (folder, name) in folders.iter().enumerate() {
        imap::examine(session, name).await?;
        let found = imap::search(session, &imap::since_day(since)).await?;
        for uids in found.chunks(DATES_AT_ONCE) {
            for (uid, at) in imap::dates(session, uids).await? {
                if uids.binary_search(&uid).is_ok() {
                    due.push((at.unwrap_or(since.into()).timestamp_millis(), folder, uid));
                }
            }
        }
    }
    due.sort_unstable();
    due.dedup();

    for mails in due.chunks(MAILS_AT_ONCE) {
        if let Some(reason) = halted(halt) {
            return Err(reason);
        }
        let mut entries: Vec<Entry> = Vec::with_capacity(mails.len());
        for (folder, name) in folders.iter().enumerate() {
            let uids: Vec<u32> = mails
                .iter()
                .filter(|(_, of, _)| *of == folder)
                .map(|(_, _, uid)| *uid)
                .collect();
            if uids.is_empty() {
                continue;
            }
            let opened = Inbox::of(&imap::examine(session, name).await?);
            for headers in imap::headers(session, &opened, &uids).await? {
                entries.extend(entry(inner, &opened, folder == 0, headers));
            }
        }
        entries.sort_by_key(|entry| entry.at_ms);
        let read_to = mails.last().map_or(started_ms, |(at, _, _)| *at);
        inner.index.place_all(&entries, read_to);
    }
    let (mails, conversations) = inner.index.caught_up(started_ms);
    tracing::info!(
        since = %since.format("%Y-%m-%d"),
        read = due.len(),
        mails,
        conversations,
        ms = clock.elapsed().as_millis() as u64,
        "the index of the mailbox's conversations has the mailbox"
    );
    Ok(())
}

/// A mail's entry, from its headers; none for one with no sender, which is no arrival either.
fn entry(inner: &Inner, opened: &Inbox, inbox: bool, headers: imap::Headers) -> Option<Entry> {
    let ed = &inner.settings.address;
    let mail = io_email::read(&headers.raw).ok()?;
    let place = Place {
        uid_validity: opened.uid_validity,
        uid: headers.uid,
        internal: headers.internal,
    };
    let id = arrival::mail_id(&mail, ed, &place);
    // A turn of the ED's: since its connection, one the node took, or one the ED wrote.
    let since_connected = headers
        .internal
        .is_some_and(|at| at >= inner.settings.take_since);
    let eds = if inbox {
        headers.marked
    } else {
        io_email::is_own(&id, ed)
    };
    let at_ms = place.at_ms();
    let turn = since_connected && eds;
    Some(Entry::of(&mail, ed, &id, at_ms, turn, !inbox))
}
