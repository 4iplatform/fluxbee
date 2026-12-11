//! IMAP (docs/io/io-email-imap-v1.md §5, §6, §9): the connection, the certificate's verdict before
//! the login, and what the node asks of the mailbox. Each step has its time; past it, the step
//! failed for the moment.

use std::future::Future;
use std::time::Duration;

use async_imap::error::Error as ImapError;
use async_imap::types::{Flag, Mailbox, NameAttribute};
use async_imap::Client;
use chrono::{DateTime, FixedOffset, TimeDelta, Utc};
use futures_util::TryStreamExt;
use io_skeleton::anyhow::{anyhow, Result};
use rustls::pki_types::ServerName;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::settings::{Security, Server};
use crate::tls::Trust;
use crate::trouble::Trouble;

/// The connection under a session: TLS, from the first byte or after STARTTLS.
pub(crate) type Stream = tokio_rustls::client::TlsStream<TcpStream>;
pub(crate) type Session = async_imap::Session<Stream>;

/// The time of one step: a connection, a handshake, a command.
pub(crate) const STEP: Duration = Duration::from_secs(15);
/// The time to read one mail whole, attachments and all.
const BODY_STEP: Duration = Duration::from_secs(300);
/// The time to read some hundreds of mails' headers.
const HEADERS_STEP: Duration = Duration::from_secs(60);
/// The headers the index of the mailbox's conversations reads (docs/io/io-email-threads-v1.md §2.4):
/// a mail's thread, its people and subject, and what tells a machine's.
const HEADERS: &str = "FROM REPLY-TO TO CC SUBJECT DATE MESSAGE-ID IN-REPLY-TO REFERENCES \
                       AUTO-SUBMITTED PRECEDENCE LIST-ID LIST-UNSUBSCRIBE RETURN-PATH X-AUTOREPLY \
                       X-AUTORESPOND CONTENT-TYPE";
/// The keyword that marks a mail the node took (§6).
pub(crate) const DONE: &str = "$FluxbeeDone";
/// The answers to a refused login that say "not now" rather than "not this password" (RFC 5530).
const NOT_NOW: [&str; 3] = ["[UNAVAILABLE]", "[INUSE]", "[LIMIT]"];

/// A step in its time.
pub(crate) async fn step<T, E: std::fmt::Display>(
    what: &str,
    future: impl Future<Output = Result<T, E>>,
) -> Result<T> {
    within(STEP, what, future).await
}

async fn within<T, E: std::fmt::Display>(
    time: Duration,
    what: &str,
    future: impl Future<Output = Result<T, E>>,
) -> Result<T> {
    match tokio::time::timeout(time, future).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(anyhow!("{what}: {error}")),
        Err(_) => Err(anyhow!("{what}: no answer within {} s", time.as_secs())),
    }
}

/// A session on `server`, logged in as `user`, its certificate taken first (§12).
pub(crate) async fn login(
    server: &Server,
    trust: &Trust,
    user: &str,
    password: &str,
) -> Result<Session, Trouble> {
    let label = server.label();
    let moment = |error: io_skeleton::anyhow::Error| Trouble::Moment(format!("{label}: {error:#}"));
    let name = ServerName::try_from(server.host.clone())
        .map_err(|_| Trouble::Lasting(format!("{label}: not a host name")))?;
    let tcp = step(
        "no connection",
        TcpStream::connect((server.host.as_str(), server.port)),
    )
    .await
    .map_err(moment)?;
    let connector = TlsConnector::from(trust.handshake());
    let client = match server.security {
        Security::Tls => {
            let tls = step("the TLS handshake", connector.connect(name, tcp))
                .await
                .map_err(moment)?;
            let mut client = Client::new(tls);
            greeting(&mut client).await.map_err(moment)?;
            client
        }
        Security::StartTls => {
            let mut plain = Client::new(tcp);
            greeting(&mut plain).await.map_err(moment)?;
            step("STARTTLS", plain.run_command_and_check_ok("STARTTLS", None))
                .await
                .map_err(moment)?;
            // Nothing the server sent in the clear after its answer is read: the stream starts
            // again under TLS, with no greeting.
            let tcp = plain.into_inner();
            let tls = step("the TLS handshake", connector.connect(name, tcp))
                .await
                .map_err(moment)?;
            Client::new(tls)
        }
    };
    let chain = client
        .get_ref()
        .get_ref()
        .1
        .peer_certificates()
        .map(<[_]>::to_vec)
        .unwrap_or_default();
    trust.check(server, &chain).map_err(Trouble::Untrusted)?;
    match tokio::time::timeout(STEP, client.login(user, password)).await {
        Ok(Ok(session)) => Ok(session),
        Ok(Err((error, _client))) => Err(refused(&label, error)),
        Err(_) => Err(Trouble::Moment(format!(
            "{label}: no answer to the login within {} s",
            STEP.as_secs()
        ))),
    }
}

/// The server's greeting, which must be there.
async fn greeting<T>(client: &mut Client<T>) -> Result<()>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    match step("the greeting", client.read_response()).await? {
        Some(_) => Ok(()),
        None => Err(anyhow!(
            "the server closed the connection before its greeting"
        )),
    }
}

/// What a login's failure is: a refusal (`NO` or `BAD`), unless the server says "not now"; any
/// other failure is the connection's.
fn refused(label: &str, error: ImapError) -> Trouble {
    match error {
        ImapError::No(answer) | ImapError::Bad(answer) => {
            let answer = server_words(&answer);
            if NOT_NOW.iter().any(|code| answer.contains(code)) {
                Trouble::Moment(format!("{label}: the login cannot be taken now: {answer}"))
            } else {
                Trouble::Login(format!("{label} refused the login: {answer}"))
            }
        }
        other => Trouble::Moment(format!("{label}: the login: {other}")),
    }
}

/// The server's own words in async-imap's `code: …, info: Some("…")`, since the detail of a refused
/// login is read by people (FINDINGS A-449). Any other form is kept whole.
fn server_words(answer: &str) -> String {
    answer
        .split_once("info: Some(\"")
        .and_then(|(_, rest)| rest.strip_suffix("\")"))
        .map(|words| words.replace("\\\"", "\"").replace("\\\\", "\\"))
        .unwrap_or_else(|| answer.to_string())
}

/// INBOX, selected, and how its mails are marked.
pub(crate) struct Inbox {
    /// Whether the mailbox takes the node's keyword; without it, `\Seen` marks (§6).
    pub keywords: bool,
    pub uid_validity: u32,
}

impl Inbox {
    pub(crate) fn of(mailbox: &Mailbox) -> Self {
        let keywords = mailbox.permanent_flags.iter().any(|flag| match flag {
            Flag::MayCreate => true,
            Flag::Custom(name) => name.as_ref() == DONE,
            _ => false,
        });
        Self {
            keywords,
            uid_validity: mailbox.uid_validity.unwrap_or(0),
        }
    }

    /// The search for the mails not taken, since a day before `since`.
    pub(crate) fn search(&self, since: DateTime<Utc>) -> String {
        let since = since_day(since);
        if self.keywords {
            format!("UNKEYWORD {DONE} {since}")
        } else {
            format!("UNSEEN {since}")
        }
    }

    /// Whether `flags` carry the mark of a mail taken.
    fn is_marked<'a>(&self, mut flags: impl Iterator<Item = Flag<'a>>) -> bool {
        flags.any(|flag| match flag {
            Flag::Custom(name) => self.keywords && name.eq_ignore_ascii_case(DONE),
            Flag::Seen => !self.keywords,
            _ => false,
        })
    }

    /// The store that marks a mail taken.
    pub(crate) fn mark(&self) -> String {
        if self.keywords {
            format!("+FLAGS.SILENT ({DONE})")
        } else {
            "+FLAGS.SILENT (\\Seen)".to_string()
        }
    }
}

/// `SINCE` a day before `since`: it reads days, in the server's zone.
pub(crate) fn since_day(since: DateTime<Utc>) -> String {
    format!("SINCE {}", (since - TimeDelta::days(1)).format("%-d-%b-%Y"))
}

/// Opens a folder to read it, with nothing in it marked.
pub(crate) async fn examine(session: &mut Session, folder: &str) -> Result<Mailbox> {
    step("EXAMINE", session.examine(folder)).await
}

/// The UIDs a search found, in order: the oldest first.
pub(crate) async fn search(session: &mut Session, query: &str) -> Result<Vec<u32>> {
    let mut uids: Vec<u32> = step("the search", session.uid_search(query))
        .await?
        .into_iter()
        .collect();
    uids.sort_unstable();
    Ok(uids)
}

/// Each UID's INTERNALDATE, the time the server took the mail.
pub(crate) async fn dates(
    session: &mut Session,
    uids: &[u32],
) -> Result<Vec<(u32, Option<DateTime<FixedOffset>>)>> {
    let fetched = step("the dates", async {
        session
            .uid_fetch(uid_set(uids), "(UID INTERNALDATE)")
            .await?
            .try_collect::<Vec<_>>()
            .await
    })
    .await?;
    Ok(fetched
        .iter()
        .filter_map(|fetch| fetch.uid.map(|uid| (uid, fetch.internal_date())))
        .collect())
}

/// A mail whole, unmarked (`BODY.PEEK`), with its INTERNALDATE; none when it is gone.
pub(crate) async fn body(
    session: &mut Session,
    uid: u32,
) -> Result<Option<(Vec<u8>, Option<DateTime<FixedOffset>>)>> {
    let fetched = within(BODY_STEP, "the mail", async {
        session
            .uid_fetch(uid.to_string(), "(UID INTERNALDATE BODY.PEEK[])")
            .await?
            .try_collect::<Vec<_>>()
            .await
    })
    .await?;
    Ok(fetched
        .iter()
        .find(|fetch| fetch.uid == Some(uid))
        .and_then(|fetch| {
            fetch
                .body()
                .map(|body| (body.to_vec(), fetch.internal_date()))
        }))
}

/// A mail's headers that say which conversation it is in, and how a later mail answers it.
pub(crate) struct Headers {
    pub uid: u32,
    /// They alone, as a mail with no body.
    pub raw: Vec<u8>,
    /// Its INTERNALDATE.
    pub internal: Option<DateTime<FixedOffset>>,
    /// Whether the node marked it taken.
    pub marked: bool,
}

/// The headers of the mails `uids` of the folder `opened`, unmarked (`BODY.PEEK`), with no body read.
pub(crate) async fn headers(
    session: &mut Session,
    opened: &Inbox,
    uids: &[u32],
) -> Result<Vec<Headers>> {
    let fetched = within(HEADERS_STEP, "the headers", async {
        session
            .uid_fetch(
                uid_set(uids),
                format!("(UID FLAGS INTERNALDATE BODY.PEEK[HEADER.FIELDS ({HEADERS})])"),
            )
            .await?
            .try_collect::<Vec<_>>()
            .await
    })
    .await?;
    Ok(fetched
        .iter()
        .filter_map(|fetch| {
            Some(Headers {
                uid: fetch.uid?,
                raw: fetch.header()?.to_vec(),
                internal: fetch.internal_date(),
                marked: opened.is_marked(fetch.flags()),
            })
        })
        .collect())
}

/// Marks a mail taken.
pub(crate) async fn mark(session: &mut Session, uid: u32, store: &str) -> Result<()> {
    step("the mark", async {
        session
            .uid_store(uid.to_string(), store)
            .await?
            .try_collect::<Vec<_>>()
            .await
    })
    .await?;
    Ok(())
}

/// The mail with `message_id` in `folder`, whole, for the quote (§9); none when it is not there.
pub(crate) async fn find(
    session: &mut Session,
    folder: &str,
    message_id: &str,
) -> Result<Option<Vec<u8>>> {
    let id = message_id
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>');
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Ok(None);
    }
    examine(session, folder).await?;
    let quoted = id.replace('\\', "\\\\").replace('"', "\\\"");
    let found = search(session, &format!("HEADER Message-ID \"{quoted}\"")).await?;
    let Some(uid) = found.last() else {
        return Ok(None);
    };
    Ok(body(session, *uid).await?.map(|(raw, _)| raw))
}

/// Where a mail the ED sent is kept (§9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SentPlace {
    /// The mailbox's folder of the mails sent; none when the node finds none.
    pub folder: Option<String>,
    /// Whether the server files each mail sent in it: Gmail's SMTP does (`X-GM-EXT-1`).
    pub by_server: bool,
}

/// Where this mailbox keeps the mails it sends.
pub(crate) async fn sent_place(session: &mut Session) -> Result<SentPlace> {
    let capabilities = step("CAPABILITY", session.capabilities()).await?;
    Ok(SentPlace {
        folder: sent_folder(session).await?,
        by_server: capabilities.has_str("X-GM-EXT-1"),
    })
}

/// The folder of the mails sent: the one the server marks `\Sent` (SPECIAL-USE), Gmail's too; else
/// `Sent`, else `INBOX.Sent` (cPanel's).
async fn sent_folder(session: &mut Session) -> Result<Option<String>> {
    let folders = step("LIST", async {
        session
            .list(Some(""), Some("*"))
            .await?
            .try_collect::<Vec<_>>()
            .await
    })
    .await?;
    if let Some(folder) = folders.iter().find(|folder| {
        folder
            .attributes()
            .iter()
            .any(|attribute| matches!(attribute, NameAttribute::Sent))
    }) {
        return Ok(Some(folder.name().to_string()));
    }
    for name in ["Sent", "INBOX.Sent"] {
        if folders.iter().any(|folder| folder.name() == name) {
            return Ok(Some(name.to_string()));
        }
    }
    Ok(None)
}

/// A set of UIDs, its runs as ranges: `3:5,9`.
pub(crate) fn uid_set(uids: &[u32]) -> String {
    let mut sorted = uids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for uid in sorted {
        match runs.last_mut() {
            Some((_, end)) if uid == *end + 1 => *end = uid,
            _ => runs.push((uid, uid)),
        }
    }
    runs.iter()
        .map(|(start, end)| {
            if start == end {
                start.to_string()
            } else {
                format!("{start}:{end}")
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    #[test]
    fn a_uid_set_keeps_its_runs() {
        assert_eq!(uid_set(&[9, 3, 4, 5, 5, 12, 11]), "3:5,9,11:12");
        assert_eq!(uid_set(&[7]), "7");
    }

    #[test]
    fn the_inbox_marks_by_keyword_when_it_takes_one() {
        let mut mailbox = Mailbox::default();
        let since = DateTime::parse_from_rfc3339("2026-12-05T01:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let plain = Inbox::of(&mailbox);
        assert!(!plain.keywords);
        assert_eq!(plain.search(since), "UNSEEN SINCE 4-Dec-2026");
        assert_eq!(plain.mark(), "+FLAGS.SILENT (\\Seen)");
        mailbox.permanent_flags = vec![Flag::Seen, Flag::MayCreate];
        mailbox.uid_validity = Some(42);
        let keywords = Inbox::of(&mailbox);
        assert_eq!(keywords.uid_validity, 42);
        assert_eq!(
            keywords.search(since),
            "UNKEYWORD $FluxbeeDone SINCE 4-Dec-2026"
        );
        assert_eq!(keywords.mark(), "+FLAGS.SILENT ($FluxbeeDone)");
        let done = || Flag::Custom(Cow::Borrowed("$fluxbeedone"));
        assert!(keywords.is_marked([Flag::Seen, done()].into_iter()));
        assert!(!keywords.is_marked([Flag::Seen].into_iter()));
        assert!(plain.is_marked([Flag::Seen].into_iter()));
        assert!(!plain.is_marked([done()].into_iter()));
        mailbox.permanent_flags = vec![Flag::Custom(Cow::Borrowed(DONE))];
        assert!(Inbox::of(&mailbox).keywords);
    }

    #[test]
    fn a_login_refused_is_told_from_one_not_now() {
        let label = "IMAP mail.lab.test:993";
        let refusal = refused(
            label,
            ImapError::No(
                "code: None, info: Some(\"[AUTHENTICATIONFAILED] Authentication failed.\")".into(),
            ),
        );
        assert!(matches!(refusal, Trouble::Login(detail)
            if detail == "IMAP mail.lab.test:993 refused the login: \
                          [AUTHENTICATIONFAILED] Authentication failed."));
        assert_eq!(
            server_words(r#"code: Some(Alert), info: Some("Use an \"app password\"")"#),
            r#"Use an "app password""#
        );
        assert_eq!(
            server_words("code: None, info: None"),
            "code: None, info: None"
        );
        let busy = refused(
            label,
            ImapError::No("code: None, info: Some(\"[UNAVAILABLE] Temporary failure\")".into()),
        );
        assert!(matches!(busy, Trouble::Moment(_)));
        assert!(matches!(
            refused(label, ImapError::ConnectionLost),
            Trouble::Moment(_)
        ));
    }
}
