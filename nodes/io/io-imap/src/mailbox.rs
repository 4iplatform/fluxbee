//! The mailbox over IMAP (docs/io/io-imap.md §3): a session opened over TLS (implicit, or after
//! `STARTTLS`) and logged in with the vault's password; the inbox selected, its new mails found,
//! fetched with `BODY.PEEK[]` so reading marks nothing, and marked once the router took them;
//! IDLE; and, on a session of the sending side's own, the answered mail found by its Message-ID
//! and the reply's copy appended to Sent.

use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_imap::error::Error as ImapError;
use async_imap::extensions::idle::IdleResponse;
use async_imap::imap_proto::{Response, Status};
use async_imap::types::{Fetch, Flag, Name, NameAttribute};
use futures_util::TryStreamExt;
use tokio::net::TcpStream;
use tokio::sync::Notify;
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;

use crate::config::{Security, ServerSettings};
use crate::failure::MailError;
use crate::tls::{handshake, MailServerVerifier};
use crate::when::imap_day;

/// A logged-in IMAP session.
pub type ImapSession = async_imap::Session<TlsStream<TcpStream>>;

/// The keyword that marks a mail the node took.
pub const DONE_KEYWORD: &str = "$FluxbeeDone";
/// How long a connection may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long one command may take, a large mail's fetch included.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(180);
/// IDLE is re-issued before 29 minutes (RFC 2177).
pub const IDLE_RENEWAL: Duration = Duration::from_secs(28 * 60);
/// Without `io.take_since`, a mail's age past which it is never taken: a mailbox's history from
/// before the node is not the ED's to answer (docs/io/io-imap.md §3).
pub const TAKE_WINDOW_DAYS: u64 = 7;

/// What a session needs to log in.
pub struct Login<'a> {
    pub server: &'a ServerSettings,
    pub username: &'a str,
    pub password: &'a str,
    pub tls_fingerprint: Option<&'a str>,
}

/// The inbox as the session found it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inbox {
    /// The server takes the node's keyword (PERMANENTFLAGS has `\*` or the keyword itself);
    /// otherwise the node takes the unseen mails and marks them `\Seen`.
    pub keywords: bool,
    /// The server has IDLE.
    pub idle: bool,
}

fn imap_failure(error: ImapError) -> MailError {
    match error {
        ImapError::Io(error) => MailError::Unreachable(error.to_string()),
        ImapError::ConnectionLost => MailError::Unreachable("the connection was lost".to_string()),
        ImapError::No(message) => MailError::Protocol(format!("NO {message}")),
        ImapError::Bad(message) => MailError::Protocol(format!("BAD {message}")),
        other => MailError::Protocol(other.to_string()),
    }
}

async fn bounded<T, F>(what: &str, future: F) -> Result<T, MailError>
where
    F: std::future::Future<Output = Result<T, ImapError>>,
{
    timeout(COMMAND_TIMEOUT, future)
        .await
        .map_err(|_| MailError::Unreachable(format!("{what} timed out")))?
        .map_err(imap_failure)
}

/// A session to `login.server`, logged in: TCP, TLS (implicit, or after `STARTTLS` on the plain
/// greeting), the greeting read, `LOGIN`.
pub async fn open(login: &Login<'_>) -> Result<ImapSession, MailError> {
    let server = login.server;
    let verifier = MailServerVerifier::for_pin(login.tls_fingerprint)
        .map_err(|error| MailError::Protocol(format!("TLS: {error}")))?;
    let tcp = timeout(
        CONNECT_TIMEOUT,
        TcpStream::connect((server.host.as_str(), server.port)),
    )
    .await
    .map_err(|_| MailError::Unreachable(format!("{}:{} did not answer", server.host, server.port)))?
    .map_err(|error| MailError::Unreachable(format!("{}:{}: {error}", server.host, server.port)))?;

    let tls = match server.security {
        Security::Tls => handshake(tcp, &server.host, &verifier).await?,
        Security::StartTls => {
            let mut plain = async_imap::Client::new(tcp);
            greeting(&mut plain).await?;
            bounded("STARTTLS", plain.run_command_and_check_ok("STARTTLS", None)).await?;
            handshake(plain.into_inner(), &server.host, &verifier).await?
        }
    };
    let mut client = async_imap::Client::new(tls);
    if server.security == Security::Tls {
        greeting(&mut client).await?;
    }
    timeout(
        COMMAND_TIMEOUT,
        client.login(login.username, login.password),
    )
    .await
    .map_err(|_| MailError::Unreachable("LOGIN timed out".to_string()))?
    .map_err(|(error, _)| match error {
        ImapError::No(message) => MailError::AuthFailed(format!("NO {message}")),
        other => imap_failure(other),
    })
}

/// The server's greeting: `OK` (or `PREAUTH`); a `BYE`, or nothing, is a server not there.
async fn greeting<T>(client: &mut async_imap::Client<T>) -> Result<(), MailError>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    let response = timeout(CONNECT_TIMEOUT, client.read_response())
        .await
        .map_err(|_| MailError::Unreachable("no greeting".to_string()))?
        .map_err(|error| MailError::Unreachable(error.to_string()))?
        .ok_or_else(|| MailError::Unreachable("the server closed before greeting".to_string()))?;
    match response.parsed() {
        Response::Data {
            status: Status::Ok | Status::PreAuth,
            ..
        } => Ok(()),
        Response::Data { status, outcome } => Err(MailError::Unreachable(format!(
            "the server greeted with {status:?}: {}",
            outcome.information.as_deref().unwrap_or_default()
        ))),
        other => Err(MailError::Protocol(format!(
            "the server's greeting is no greeting: {other:?}"
        ))),
    }
}

/// The inbox selected (read-write), with what the server allows.
pub async fn select_inbox(session: &mut ImapSession) -> Result<Inbox, MailError> {
    let mailbox = bounded("SELECT INBOX", session.select("INBOX")).await?;
    let keywords = mailbox.permanent_flags.iter().any(|flag| match flag {
        Flag::MayCreate => true,
        Flag::Custom(keyword) => keyword.eq_ignore_ascii_case(DONE_KEYWORD),
        _ => false,
    });
    let capabilities = bounded("CAPABILITY", session.capabilities()).await?;
    Ok(Inbox {
        keywords,
        idle: capabilities.has_str("IDLE"),
    })
}

/// The inbox selected read-only (`EXAMINE`), for the sending side's session.
pub async fn examine_inbox(session: &mut ImapSession) -> Result<(), MailError> {
    bounded("EXAMINE INBOX", session.examine("INBOX"))
        .await
        .map(|_| ())
}

/// The day `days` days before `now`, as IMAP's `SINCE` writes it (`21-Nov-2026`).
pub fn imap_date(now: SystemTime, days: u64) -> String {
    let seconds = now
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default();
    let day_start = (seconds / 86_400).saturating_sub(days) * 86_400;
    imap_day(i64::try_from(day_start).unwrap_or_default())
}

/// The query of the mails the node has not taken: without its keyword, or unseen where the
/// server takes no keywords; none older than `since` (an IMAP date).
pub fn new_mail_query(keywords: bool, since: &str) -> String {
    if keywords {
        format!("UNKEYWORD {DONE_KEYWORD} SINCE {since}")
    } else {
        format!("UNSEEN SINCE {since}")
    }
}

/// The UIDs of the mails the node has not taken, oldest first.
pub async fn new_mail(
    session: &mut ImapSession,
    keywords: bool,
    since: &str,
) -> Result<Vec<u32>, MailError> {
    let query = new_mail_query(keywords, since);
    let mut uids: Vec<u32> = bounded("UID SEARCH", session.uid_search(&query))
        .await?
        .into_iter()
        .collect();
    uids.sort_unstable();
    Ok(uids)
}

async fn fetch_one(
    session: &mut ImapSession,
    uid: u32,
    query: &str,
) -> Result<Option<Fetch>, MailError> {
    let fetches: Vec<Fetch> = timeout(COMMAND_TIMEOUT, async {
        session
            .uid_fetch(uid.to_string(), query)
            .await?
            .try_collect::<Vec<Fetch>>()
            .await
    })
    .await
    .map_err(|_| MailError::Unreachable("UID FETCH timed out".to_string()))?
    .map_err(imap_failure)?;
    Ok(fetches.into_iter().find(|fetch| fetch.uid == Some(uid)))
}

/// What the server says of a mail before its body is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MailFacts {
    /// Its size, in bytes (`RFC822.SIZE`).
    pub size: Option<u32>,
    /// When it arrived (`INTERNALDATE`), seconds since the epoch.
    pub internal_secs: Option<i64>,
}

/// UIDs fetched at once by [`mail_facts`].
const FACTS_PER_FETCH: usize = 200;

/// The size and INTERNALDATE of each of `uids`, by UID; a mail gone since the search is absent.
pub async fn mail_facts(
    session: &mut ImapSession,
    uids: &[u32],
) -> Result<HashMap<u32, MailFacts>, MailError> {
    let mut facts = HashMap::with_capacity(uids.len());
    for chunk in uids.chunks(FACTS_PER_FETCH) {
        let set = chunk
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let fetches: Vec<Fetch> = timeout(COMMAND_TIMEOUT, async {
            session
                .uid_fetch(set, "(UID RFC822.SIZE INTERNALDATE)")
                .await?
                .try_collect::<Vec<Fetch>>()
                .await
        })
        .await
        .map_err(|_| MailError::Unreachable("UID FETCH timed out".to_string()))?
        .map_err(imap_failure)?;
        for fetch in fetches {
            if let Some(uid) = fetch.uid {
                facts.insert(
                    uid,
                    MailFacts {
                        size: fetch.size,
                        internal_secs: fetch.internal_date().map(|date| date.timestamp()),
                    },
                );
            }
        }
    }
    Ok(facts)
}

/// A mail's raw bytes, or only its header, read without marking it (`BODY.PEEK`); None when it
/// is gone.
pub async fn fetch_mail(
    session: &mut ImapSession,
    uid: u32,
    header_only: bool,
) -> Result<Option<Vec<u8>>, MailError> {
    let query = if header_only {
        "(UID BODY.PEEK[HEADER])"
    } else {
        "(UID BODY.PEEK[])"
    };
    let Some(fetch) = fetch_one(session, uid, query).await? else {
        return Ok(None);
    };
    let bytes = if header_only {
        fetch.header()
    } else {
        fetch.body()
    };
    Ok(bytes.map(<[u8]>::to_vec))
}

/// A mail marked as taken: the node's keyword, or `\Seen` where the server takes no keywords.
pub async fn mark_taken(
    session: &mut ImapSession,
    uid: u32,
    keywords: bool,
) -> Result<(), MailError> {
    let flag = if keywords { DONE_KEYWORD } else { "\\Seen" };
    timeout(COMMAND_TIMEOUT, async {
        session
            .uid_store(uid.to_string(), format!("+FLAGS.SILENT ({flag})"))
            .await?
            .try_collect::<Vec<Fetch>>()
            .await
    })
    .await
    .map_err(|_| MailError::Unreachable("UID STORE timed out".to_string()))?
    .map_err(imap_failure)?;
    Ok(())
}

/// Why an IDLE ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Woken {
    /// The server said something: a new mail, most likely.
    Server,
    /// Its time ran out, and it is renewed.
    Renewal,
    /// The node woke it: a new config, a new password, the person confirmed.
    Node,
}

/// IDLE until the server says something, `max` passes, or `wake` is notified; the session back.
pub async fn idle(
    session: ImapSession,
    wake: &Notify,
    max: Duration,
) -> Result<(ImapSession, Woken), MailError> {
    let mut handle = session.idle();
    bounded("IDLE", handle.init()).await?;
    let woken = {
        let (waiting, stop) = handle.wait_with_timeout(max);
        let mut stop = Some(stop);
        tokio::pin!(waiting);
        let mut woken_by_node = false;
        let response = loop {
            tokio::select! {
                response = &mut waiting => break response,
                _ = wake.notified(), if stop.is_some() => {
                    // Dropping the stop source ends the wait at once.
                    stop = None;
                    woken_by_node = true;
                }
            }
        };
        drop(stop);
        match response.map_err(imap_failure)? {
            IdleResponse::NewData(_) => Woken::Server,
            IdleResponse::Timeout => Woken::Renewal,
            IdleResponse::ManualInterrupt if woken_by_node => Woken::Node,
            IdleResponse::ManualInterrupt => Woken::Server,
        }
    };
    let session = bounded("DONE", handle.done()).await?;
    Ok((session, woken))
}

/// A `NOOP`, which keeps a session alive and lets the server report new mail.
pub async fn noop(session: &mut ImapSession) -> Result<(), MailError> {
    bounded("NOOP", session.noop()).await
}

/// A Message-ID as an IMAP search may quote it: None when it holds a character the quote cannot.
fn searchable_id(message_id: &str) -> Option<String> {
    let id = message_id
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim();
    let printable = id
        .chars()
        .all(|ch| ch.is_ascii_graphic() && ch != '"' && ch != '\\');
    (!id.is_empty() && printable).then(|| id.to_string())
}

/// The mail of the inbox whose `Message-ID` is `message_id` (the latest, if more than one); None
/// when there is none.
pub async fn find_by_message_id(
    session: &mut ImapSession,
    message_id: &str,
) -> Result<Option<Vec<u8>>, MailError> {
    let Some(id) = searchable_id(message_id) else {
        return Ok(None);
    };
    let uids = bounded(
        "UID SEARCH HEADER",
        session.uid_search(format!("HEADER Message-ID \"{id}\"")),
    )
    .await?;
    match uids.into_iter().max() {
        Some(uid) => fetch_mail(session, uid, false).await,
        None => Ok(None),
    }
}

/// The mailbox a sent mail's copy goes to: the one with the `\Sent` special use, else one whose
/// last name is `Sent`, else `Sent`.
pub async fn sent_mailbox(session: &mut ImapSession) -> Result<String, MailError> {
    let names: Vec<Name> = timeout(COMMAND_TIMEOUT, async {
        session
            .list(Some(""), Some("*"))
            .await?
            .try_collect::<Vec<Name>>()
            .await
    })
    .await
    .map_err(|_| MailError::Unreachable("LIST timed out".to_string()))?
    .map_err(imap_failure)?;
    let listed: Vec<(String, bool, Option<String>)> = names
        .iter()
        .map(|name| {
            (
                name.name().to_string(),
                name.attributes()
                    .iter()
                    .any(|attribute| matches!(attribute, NameAttribute::Sent)),
                name.delimiter().map(str::to_string),
            )
        })
        .collect();
    Ok(choose_sent_mailbox(&listed))
}

/// The choice of [`sent_mailbox`] over the listed mailboxes: (name, has `\Sent`, delimiter).
pub fn choose_sent_mailbox(listed: &[(String, bool, Option<String>)]) -> String {
    if let Some((name, _, _)) = listed.iter().find(|(_, sent, _)| *sent) {
        return name.clone();
    }
    let leaf = |name: &str, delimiter: Option<&str>| -> String {
        match delimiter.filter(|delimiter| !delimiter.is_empty()) {
            Some(delimiter) => name.rsplit(delimiter).next().unwrap_or(name).to_string(),
            None => name.to_string(),
        }
    };
    listed
        .iter()
        .find(|(name, _, delimiter)| leaf(name, delimiter.as_deref()).eq_ignore_ascii_case("Sent"))
        .map(|(name, _, _)| name.clone())
        .unwrap_or_else(|| "Sent".to_string())
}

/// The reply's copy appended to `mailbox`, marked `\Seen`; the mailbox made first when the
/// server says it does not exist (`TRYCREATE`).
pub async fn append_seen(
    session: &mut ImapSession,
    mailbox: &str,
    raw: &[u8],
) -> Result<(), MailError> {
    let first = timeout(
        COMMAND_TIMEOUT,
        session.append(mailbox, Some("(\\Seen)"), None, raw),
    )
    .await
    .map_err(|_| MailError::Unreachable("APPEND timed out".to_string()))?;
    match first {
        Ok(()) => Ok(()),
        Err(ImapError::No(message)) if message.to_ascii_uppercase().contains("TRYCREATE") => {
            bounded("CREATE", session.create(mailbox)).await?;
            bounded(
                "APPEND",
                session.append(mailbox, Some("(\\Seen)"), None, raw),
            )
            .await
        }
        Err(error) => Err(imap_failure(error)),
    }
}

/// The session closed politely; a failure here changes nothing.
pub async fn logout(mut session: ImapSession) {
    let _ = timeout(Duration::from_secs(10), session.logout()).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_new_mail_query_takes_the_unmarked_or_the_unseen_of_the_last_days() {
        // 2026-11-28 14:02:11 UTC.
        let now = UNIX_EPOCH + Duration::from_secs(1_795_874_531);
        assert_eq!(imap_date(now, 0), "28-Nov-2026");
        assert_eq!(imap_date(now, 7), "21-Nov-2026");
        assert_eq!(imap_date(now, 28 + 31 + 30), "31-Aug-2026");
        assert_eq!(
            imap_date(UNIX_EPOCH + Duration::from_secs(951_782_400), 0),
            "29-Feb-2000"
        );
        assert_eq!(
            new_mail_query(true, "21-Nov-2026"),
            "UNKEYWORD $FluxbeeDone SINCE 21-Nov-2026"
        );
        assert_eq!(
            new_mail_query(false, "21-Nov-2026"),
            "UNSEEN SINCE 21-Nov-2026"
        );
    }

    #[test]
    fn the_sent_copy_goes_to_the_special_use_else_a_sent_by_name() {
        let listed = |entries: &[(&str, bool)]| -> Vec<(String, bool, Option<String>)> {
            entries
                .iter()
                .map(|(name, sent)| (name.to_string(), *sent, Some(".".to_string())))
                .collect()
        };
        assert_eq!(
            choose_sent_mailbox(&listed(&[
                ("INBOX", false),
                ("Sent Items", true),
                ("Sent", false)
            ])),
            "Sent Items"
        );
        assert_eq!(
            choose_sent_mailbox(&listed(&[("INBOX", false), ("INBOX.Sent", false)])),
            "INBOX.Sent"
        );
        assert_eq!(choose_sent_mailbox(&listed(&[("INBOX", false)])), "Sent");
    }

    #[test]
    fn a_message_id_is_searched_only_when_a_quote_can_hold_it() {
        assert_eq!(
            searchable_id("<abc@client.example>").as_deref(),
            Some("abc@client.example")
        );
        assert_eq!(searchable_id("<a\"b@x>"), None);
        assert_eq!(searchable_id("<a b@x>"), None);
        assert_eq!(searchable_id("<>"), None);
    }
}
