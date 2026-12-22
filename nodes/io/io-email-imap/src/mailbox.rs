//! The channel (docs/io/io-email-imap-v1.md): an ED's mailbox, read by IMAP and written by SMTP with
//! one login and the mailbox's password.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::Utc;
use io_email::{Addr, Answer, Built, Ed, Forwarded, Loops, Mail, NewMail, NewParams, ReplyParams};
use io_skeleton::anyhow::{anyhow, bail, Error, Result};
use io_skeleton::serde_json;
use io_skeleton::{
    async_trait, Channel, ChannelStatus, Config, Connection, Contract, Conversation, Forward, Kind,
    Listen, Opening, Outbound, Reply, Sent,
};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::arrival::{self, MAIL_NEW, MAIL_REPLY};
use crate::catch_up;
use crate::imap::{self, SentPlace, Session};
use crate::index::{Entry, Index, Last, Thread};
use crate::reading;
use crate::settings::{self, Settings};
use crate::smtp::{self, Login, Refused, Undelivered};
use crate::tls::Trust;
use crate::trouble::Trouble;

/// A send's time, within the skeleton's 60 s: past it, the skeleton fails the send with no retry.
const SEND_TIME: Duration = Duration::from_secs(50);
/// The quote's lookup (§9): not there, or slower, and the answer goes with no quote. A forwarded
/// mail's lookup too: then the forward takes the text the ED got.
const QUOTE_TIME: Duration = Duration::from_secs(10);
/// The channel whose messages are mails.
const EMAIL: &str = "email";
/// The copy in Sent, in a task of its own after the send (§9).
const COPY_TIME: Duration = Duration::from_secs(60);
/// How many times the notice of a refused recipient is given while it is not taken for the moment
/// (§10): some 15 minutes.
const REFUSED_TRIES: u32 = 18;

/// io.email.imap's channel.
pub struct Mailbox {
    inner: Arc<Inner>,
}

/// What the instance keeps, for `listen`, each send and their tasks.
pub(crate) struct Inner {
    pub settings: Settings,
    password: String,
    trust: Trust,
    /// The `Listen` of the running `listen`, for what a send reports: a state, a notice.
    listen: Mutex<Option<Listen>>,
    /// Which conversation each mail is in (docs/io/io-email-threads-v1.md).
    pub index: Index,
    /// The answers sent, for `loop_bound` (§8).
    pub loops: Mutex<Loops>,
    /// The server refused the login, on IMAP or SMTP: nothing logs in again in this instance,
    /// which waits for a new credential (A-441).
    refused: Mutex<Option<String>>,
    /// A send's word for the running `listen` to end: the login refused, a certificate not trusted.
    halt: watch::Sender<Option<String>>,
    /// Whether SMTP took the certificate and the login in this instance (§5).
    smtp_checked: AtomicBool,
    /// Where the mails sent are kept, once looked up (§9).
    sent_place: Mutex<Option<SentPlace>>,
}

#[async_trait]
impl Channel for Mailbox {
    fn contract() -> Contract {
        Contract::new("email", "email")
            .field("address", Kind::Text)
            .field("imap_host", Kind::Text)
            .optional("imap_port", Kind::Number)
            .optional("imap_security", Kind::Text)
            .field("smtp_host", Kind::Text)
            .optional("smtp_port", Kind::Number)
            .optional("smtp_security", Kind::Text)
            .optional("username", Kind::Text)
            .optional("tls_fingerprint", Kind::Text)
            .field("take_since", Kind::Text)
            .secret("password", "imap")
            .dials_out()
            .whole_messages()
    }

    fn check(config: &Config) -> Result<()> {
        Settings::read(config).map(|_| ())
    }

    async fn start(config: &Config, dir: &Path) -> Result<Self> {
        let settings = Settings::read(config)?;
        let password = config.secret("password")?.text("password")?.to_string();
        let trust = Trust::new(settings.pin.clone())?;
        let (halt, _) = watch::channel(None);
        Ok(Self {
            inner: Arc::new(Inner {
                settings,
                password,
                trust,
                listen: Mutex::new(None),
                index: Index::open(dir),
                loops: Mutex::new(Loops::new()),
                refused: Mutex::new(None),
                halt,
                smtp_checked: AtomicBool::new(false),
                sent_place: Mutex::new(None),
            }),
        })
    }

    fn address(&self) -> Option<String> {
        Some(self.inner.settings.address.clone())
    }

    async fn listen(&self, io: Listen) -> Result<()> {
        let inner = &self.inner;
        *lock(&inner.listen) = Some(io.clone());
        let mut halt = inner.halt.subscribe();
        if let Some(reason) = lock(&inner.refused).clone() {
            io.connection(Connection::AuthFailed(reason.clone()));
            bail!("{reason}");
        }
        let mut session = match inner.imap_login().await {
            Ok(session) => session,
            Err(trouble) => return Err(inner.stop(&io, trouble)),
        };
        if !inner.smtp_checked.load(Ordering::SeqCst) {
            if let Err(trouble) =
                smtp::check(&inner.settings.smtp, &inner.trust, &inner.login()).await
            {
                let _ = tokio::time::timeout(imap::STEP, session.logout()).await;
                return Err(inner.stop(&io, trouble));
            }
            inner.smtp_checked.store(true, Ordering::SeqCst);
        }
        io.connection(Connection::Connected);
        if inner.index.wants_catch_up() {
            if let Err(error) = catch_up::run(inner, &mut session, &mut halt).await {
                inner.index.catch_up_failed(&format!("{error:#}"));
                // With a new session: an answer may still be on its way in this one.
                return Err(error.context("reading the mailbox for the index of its conversations"));
            }
        }
        reading::run(inner, session, &io, &mut halt).await
    }

    fn status(&self) -> ChannelStatus {
        self.inner.index.status()
    }

    async fn send(&self, out: Outbound) -> Sent {
        self.inner.send(out).await
    }

    /// A mail forwards with Gmail's block over the message, its body whole, its files attached
    /// (docs/digital-executive-v1-forwards.md §4).
    fn forwards() -> bool {
        true
    }

    async fn open(&self, address: &str) -> Result<Opening, String> {
        let address = address.trim().to_lowercase();
        if !settings::is_address(&address) {
            return Err(format!("'{address}' is not a mail address"));
        }
        let params = NewParams::open(&self.inner.settings.address);
        let value = serde_json::to_value(&params).map_err(|error| error.to_string())?;
        self.inner
            .index
            .opened(&params.root, Utc::now().timestamp_millis());
        Ok(Opening {
            conversation: Conversation::channel(&params.root),
            reply: Reply {
                kind: MAIL_NEW.to_string(),
                address,
                params: value,
            },
        })
    }
}

impl Inner {
    fn login(&self) -> Login<'_> {
        Login {
            user: &self.settings.username,
            password: &self.password,
        }
    }

    async fn imap_login(&self) -> Result<Session, Trouble> {
        imap::login(
            &self.settings.imap,
            &self.trust,
            &self.settings.username,
            &self.password,
        )
        .await
    }

    /// Reports `trouble` as the connection's state, and what `listen` returns with it: a refused
    /// login is kept, so nothing tries it again in this instance.
    fn stop(&self, io: &Listen, trouble: Trouble) -> Error {
        if let Trouble::Login(reason) = &trouble {
            *lock(&self.refused) = Some(reason.clone());
        }
        io.connection(trouble.connection());
        anyhow!("{trouble}")
    }

    /// Reports a state a send found, through the running `listen`'s `Listen`, and ends that
    /// `listen`: the skeleton waits for a new credential, or starts it again, which checks again.
    fn halt(&self, state: Connection, reason: &str) {
        if let Some(listen) = lock(&self.listen).as_ref() {
            listen.connection(state);
        }
        self.halt.send_replace(Some(reason.to_string()));
    }

    async fn send(self: &Arc<Self>, out: Outbound) -> Sent {
        let until = Instant::now() + SEND_TIME;
        // Until a new instance logs in (a new credential, or the node's config given again): the
        // agent keeps the answer and sends it then (A-459).
        if let Some(reason) = lock(&self.refused).clone() {
            return Sent::Later(format!("{reason}; the IO waits for a new credential"));
        }
        let (built, side) = match self.build(&out).await {
            Ok(built) => built,
            Err(reason) => return Sent::Failed(reason),
        };
        for warning in &built.warnings {
            tracing::warn!(warning = %warning, "the mail was built with a warning");
        }
        let settings = &self.settings;
        let recorded = self.index.record(&Entry::sent(
            &built.follow,
            Utc::now().timestamp_millis(),
            out.notice.is_some(),
        ));
        let key = recorded.key.clone();
        let sent = smtp::send(
            &settings.smtp,
            &self.trust,
            &self.login(),
            &settings.address,
            &built.recipients,
            &built.raw,
            until,
        )
        .await;
        if let Err(Undelivered::Trouble(_) | Undelivered::Refused(_)) = &sent {
            self.index.forget(&built.message_id, recorded);
        }
        match sent {
            Ok(refused) => {
                lock(&self.loops).answered(&key, &out.reply.address, std::time::Instant::now());
                self.tell_refused(&key, &built, refused);
                self.keep_copy(side, built.raw);
                Sent::Done(Some(built.message_id))
            }
            Err(Undelivered::Refused(refused)) => {
                let recipients: Vec<&str> = refused
                    .iter()
                    .map(|refused| refused.recipient.as_str())
                    .collect();
                let reason = format!(
                    "the server refused every recipient: {}",
                    recipients.join(", ")
                );
                self.tell_refused(&key, &built, refused);
                Sent::Failed(reason)
            }
            Err(Undelivered::Unconfirmed(reason)) => Sent::Failed(reason),
            Err(Undelivered::Trouble(trouble)) => match trouble {
                Trouble::Moment(reason) => {
                    tracing::warn!(reason = %reason, "the mail did not go for the moment");
                    Sent::Retry(None)
                }
                Trouble::Lasting(reason) => Sent::Failed(reason),
                // Both come before MAIL FROM, so nothing went: the agent keeps the answer and sends
                // it again once a person fixes it (A-459).
                Trouble::Login(reason) => {
                    *lock(&self.refused) = Some(reason.clone());
                    self.halt(Connection::AuthFailed(reason.clone()), &reason);
                    Sent::Later(reason)
                }
                Trouble::Untrusted(untrusted) => {
                    self.smtp_checked.store(false, Ordering::SeqCst);
                    self.halt(untrusted.connection(), &untrusted.detail);
                    Sent::Later(untrusted.detail)
                }
            },
        }
    }

    /// The mail `out` is, and the quote's session (docs/ich-and-identifiers-v1.md §6.2;
    /// docs/io/io-email-threads-v1.md §4.2, §4.3). The answer to a mail answers that mail, by the
    /// reply its arrival gave, which the skeleton kept and hands back. Any other message goes on from
    /// its conversation's last mail, which the mailbox's index knows whoever sent it: a task that is
    /// due, a result that comes later, a mail the ED writes first. A conversation the ED opened with
    /// no mail yet gets its first. No way to answer comes in a message.
    async fn build(&self, out: &Outbound) -> Result<(Built, Option<Session>), String> {
        let ed = Ed {
            address: &self.settings.address,
            name: out
                .person_name
                .as_deref()
                .filter(|name| !name.trim().is_empty()),
        };
        let files: Vec<io_email::File> = out
            .files
            .iter()
            .map(|file| io_email::File {
                name: file.name.clone(),
                mime: file.mime.clone(),
                bytes: file.bytes.clone(),
            })
            .collect();
        // The people the ED asks to copy (docs/digital-executive-v1-layer-3.md, step 3).
        let cc: Vec<Addr> = out
            .cc
            .iter()
            .map(|address| Addr::new(address, None))
            .collect();
        let params = out.reply.params.clone();
        // The message it forwards, and the session that looked for it in the mailbox.
        let (forward_side, forwarded) = match &out.forward {
            Some(forward) => {
                let (side, forwarded) = self.forwarded(forward).await;
                (side, Some(forwarded))
            }
            None => (None, None),
        };
        let answered = match out.reply.kind.as_str() {
            MAIL_REPLY => {
                let came: ReplyParams = serde_json::from_value(params)
                    .map_err(|error| format!("the reply's params are not a mail's: {error}"))?;
                self.answered(out.answers.is_some(), came)
            }
            MAIL_NEW => {
                let params: NewParams = serde_json::from_value(params)
                    .map_err(|error| format!("the new mail's params are not a mail's: {error}"))?;
                match self.index.thread(&params.root) {
                    Thread::Last(last) => last,
                    thread => {
                        let built = io_email::new_mail(&NewMail {
                            ed,
                            to: &out.reply.address,
                            params: &params,
                            text: &out.text,
                            files: &files,
                            first: thread == Thread::New,
                            forwarded: forwarded.as_ref(),
                            cc: &cc,
                        });
                        return Ok((built, forward_side));
                    }
                }
            }
            other => return Err(format!("'{other}' is not a reply this channel makes")),
        };
        // The skeleton's notice goes with no quote (§9), and a forward with the message it forwards
        // in the quote's place.
        let (side, quote) = if forwarded.is_some() {
            (forward_side, None)
        } else if out.notice.is_none() {
            self.quote(&answered).await
        } else {
            (None, None)
        };
        let built = io_email::answer(&Answer {
            ed,
            to: &out.reply.address,
            params: &answered.params,
            text: &out.text,
            files: &files,
            quote: quote.as_ref(),
            notice: out.notice.is_some(),
            forwarded: forwarded.as_ref(),
            cc: &cc,
        });
        Ok((built, side))
    }

    /// The mail a message answers, `came` being the mail of the reply the skeleton handed. An
    /// answer to a message (`answers`) answers that mail. Any other goes on from its conversation's
    /// last mail, which may be a later one than the last that came as a message: one the ED sent,
    /// or one the skeleton did not take. When the index cannot say which, the last that came.
    fn answered(&self, answers: bool, came: ReplyParams) -> Last {
        if !answers {
            if let Thread::Last(last) = self.index.thread(&came.message_id) {
                return last;
            }
        }
        Last {
            params: came,
            sent: false,
        }
    }

    /// The mail answered, looked up by its Message-ID for 10 s at most (§9), in INBOX or in the folder
    /// of the mails sent, and the session that looked for it, kept for the copy in Sent.
    async fn quote(&self, answered: &Last) -> (Option<Session>, Option<Mail>) {
        self.look_up(answered.sent, &answered.params.message_id)
            .await
    }

    /// The message `forward` names, as the mail forwards it (docs/digital-executive-v1-forwards.md
    /// §4): a mail of this mailbox read from INBOX whole, its files too, by its Message-ID for 10 s
    /// at most; else, or when it was not found, as the ED got it, a mail's text giving its subject and
    /// people. A message of another channel names it in `From`. With the session that looked.
    async fn forwarded(&self, forward: &Forward) -> (Option<Session>, Forwarded) {
        let date = forward.at.as_deref().map(|at| {
            chrono::DateTime::parse_from_rfc3339(at)
                .map_or_else(|_| at.to_string(), |at| at.to_rfc2822())
        });
        let mail = forward.channel == EMAIL;
        let from = if mail {
            forward.writer_line()
        } else {
            format!("{} ({})", forward.writer_line(), forward.channel)
        };
        let as_got = || {
            let files = forward
                .files
                .iter()
                .map(|file| io_email::File {
                    name: file.name.clone(),
                    mime: file.mime.clone(),
                    bytes: file.bytes.clone(),
                })
                .collect();
            Forwarded::of_text(from.clone(), date.clone(), &forward.text, mail, files)
        };
        if !forward.own {
            return (None, as_got());
        }
        match self.look_up(false, &forward.id).await {
            (side, Some(found)) => (side, Forwarded::of_mail(found)),
            (side, None) => {
                tracing::warn!(id = %forward.id,
                    "the forwarded mail was not read from the mailbox in time: the forward takes the text the ED got");
                (side, as_got())
            }
        }
    }

    /// The mail whose Message-ID is `message_id`, looked up for 10 s at most (§9), in INBOX or, when
    /// `sent`, in the folder of the mails sent; and the session that looked, kept for the copy in
    /// Sent.
    async fn look_up(&self, sent: bool, message_id: &str) -> (Option<Session>, Option<Mail>) {
        let lookup = async {
            let mut session = self.imap_login().await.ok()?;
            let folder = if sent {
                self.sent_place(&mut session).await.ok()?.folder
            } else {
                Some("INBOX".to_string())
            };
            let Some(folder) = folder else {
                return Some((session, None));
            };
            match imap::find(&mut session, &folder, message_id).await {
                Ok(raw) => Some((session, raw.and_then(|raw| io_email::read(&raw).ok()))),
                Err(_) => None,
            }
        };
        match tokio::time::timeout(QUOTE_TIME, lookup).await {
            Ok(Some((session, mail))) => (Some(session), mail),
            _ => (None, None),
        }
    }

    /// The notices of the recipients the server refused (§10), through the running `listen`'s
    /// `Listen`, in a task of its own.
    fn tell_refused(&self, key: &str, built: &Built, refused: Vec<Refused>) {
        if refused.is_empty() {
            return;
        }
        let notices: Vec<_> = refused
            .iter()
            .map(|refused| {
                arrival::refused(
                    &self.settings.address,
                    key,
                    &built.message_id,
                    built.follow.subject.as_deref(),
                    refused,
                )
            })
            .collect();
        let Some(listen) = lock(&self.listen).clone() else {
            tracing::warn!(refused = notices.len(),
                "no listen has run in this instance: the notices of the refused recipients are not given");
            return;
        };
        tokio::spawn(async move {
            for notice in notices {
                let mut tries = 1;
                while let Err(refusal) = listen.arrived(notice.clone()).await {
                    if refusal.lasting || tries == REFUSED_TRIES {
                        tracing::warn!(id = %notice.id, reason = %refusal.reason,
                            "the notice of a refused recipient was not taken");
                        break;
                    }
                    tries += 1;
                    tokio::time::sleep(refusal.wait).await;
                }
            }
        });
    }

    /// The copy in Sent (§9), in a task of its own, so a slow copy never makes a mail that went
    /// look failed: by the quote's session when there is one.
    fn keep_copy(self: &Arc<Self>, side: Option<Session>, raw: Vec<u8>) {
        let inner = Arc::clone(self);
        tokio::spawn(async move {
            let known = lock(&inner.sent_place).clone();
            if known.is_some_and(|place| place.by_server || place.folder.is_none()) {
                if let Some(mut session) = side {
                    let _ = tokio::time::timeout(imap::STEP, session.logout()).await;
                }
                return;
            }
            let mut session = match side {
                Some(session) => session,
                None => match inner.imap_login().await {
                    Ok(session) => session,
                    Err(trouble) => {
                        tracing::warn!(reason = %trouble, "the copy in Sent was not kept");
                        return;
                    }
                },
            };
            match inner.sent_place(&mut session).await {
                Ok(SentPlace {
                    folder: Some(folder),
                    by_server: false,
                }) => {
                    let appended = tokio::time::timeout(
                        COPY_TIME,
                        session.append(&folder, Some("(\\Seen)"), None, &raw),
                    )
                    .await;
                    match appended {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => {
                            tracing::warn!(folder = %folder, error = %error, "the copy in Sent was not kept")
                        }
                        Err(_) => tracing::warn!(folder = %folder,
                            "the copy in Sent was not kept: no answer in time"),
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(error = %format!("{error:#}"), "the copy in Sent was not kept")
                }
            }
            let _ = tokio::time::timeout(imap::STEP, session.logout()).await;
        });
    }

    /// Where the mails sent are kept, looked up once per instance; without a place, a WARN once.
    pub(crate) async fn sent_place(&self, session: &mut Session) -> Result<SentPlace> {
        if let Some(place) = lock(&self.sent_place).clone() {
            return Ok(place);
        }
        let place = imap::sent_place(session).await?;
        match &place.folder {
            None => tracing::warn!(
                "the mailbox has no folder marked \\Sent, nor Sent nor INBOX.Sent: the mails the \
                 ED sends are not kept in it"
            ),
            Some(folder) => tracing::info!(folder = %folder, by_server = place.by_server,
                "the mails sent are kept in this folder"),
        }
        *lock(&self.sent_place) = Some(place.clone());
        Ok(place)
    }
}

/// A lock, taken even when a holder panicked: what it guards stays usable.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use io_skeleton::serde_json::{json, Map, Value};
    use io_skeleton::Secret;
    use std::collections::BTreeMap;

    fn config(fields: Value) -> Config {
        let mut secrets = BTreeMap::new();
        let mut password = Map::new();
        password.insert("password".to_string(), json!("not-a-real-one"));
        secrets.insert("password".to_string(), Secret::new(password));
        Config::new(fields.as_object().cloned().unwrap(), secrets)
    }

    fn fields() -> Value {
        json!({
            "address": "laura@lab.test",
            "imap_host": "mail.lab.test",
            "smtp_host": "mail.lab.test",
            "take_since": "2026-12-05T10:00:00Z",
        })
    }

    async fn mailbox(label: &str) -> Mailbox {
        let dir = crate::index::tests::dir(&format!("mailbox-{label}"));
        Mailbox::start(&config(fields()), &dir).await.unwrap()
    }

    #[test]
    fn the_contract_is_the_package_s() {
        let contract = Mailbox::contract();
        assert_eq!(contract.channel(), "email");
        assert_eq!(contract.key(), "email");
        assert!(contract.problems().is_empty(), "{:?}", contract.problems());
        assert!(contract.reports_connection());
        let credentials: Vec<_> = contract
            .credentials()
            .iter()
            .map(|credential| (credential.name.as_str(), credential.resource_type.as_str()))
            .collect();
        assert_eq!(credentials, [("password", "imap")]);
    }

    /// A forward of a mail that came by another mailbox, to someone new: `Fwd: ` and its subject,
    /// its people from the text the ED got, and its file (docs/digital-executive-v1-forwards.md §4).
    #[tokio::test]
    async fn a_forward_of_another_mailboxs_mail_takes_the_text_the_ed_got() {
        let mailbox = mailbox("forward").await;
        let opening = mailbox.open("carlos@acme.example").await.unwrap();
        let out = Outbound {
            text: "Carlos, te reenvío lo de Juan.".to_string(),
            files: Vec::new(),
            reply: opening.reply,
            answers: None,
            thread_id: None,
            notice: None,
            person_name: None,
            forward: Some(Forward {
                writer_name: Some("Juan".to_string()),
                at: Some("2026-12-11T13:30:00Z".to_string()),
                channel: "email".to_string(),
                id: "CAF-juan-9@mail.gmail.com".to_string(),
                own: false,
                text: "Subject: Pedido 1BFDF\nFrom: Juan <juan@client.example>\n\
                       To: ventas@lab.test\n\nEl pedido sale el viernes."
                    .to_string(),
                files: vec![io_skeleton::File {
                    name: "pedido.pdf".to_string(),
                    mime: Some("application/pdf".to_string()),
                    bytes: b"%PDF-1.4 pedido".to_vec(),
                }],
            }),
            cc: Vec::new(),
        };
        let (built, side) = mailbox.inner.build(&out).await.unwrap();
        assert!(side.is_none(), "nothing was looked up");
        let mail = io_email::read(&built.raw).expect("the forward");
        assert_eq!(mail.subject.as_deref(), Some("Fwd: Pedido 1BFDF"));
        assert!(
            mail.body.contains(
                "From: Juan <juan@client.example>\nDate: Fri, 11 Dec 2026 13:30:00 +0000\n\
                 Subject: Pedido 1BFDF\nTo: ventas@lab.test\n\nEl pedido sale el viernes."
            ),
            "{}",
            mail.body
        );
        assert_eq!(mail.files.len(), 1);
    }

    #[test]
    fn check_names_a_wrong_field() {
        assert!(Mailbox::check(&config(fields())).is_ok());
        let mut wrong = fields();
        wrong["take_since"] = json!("today");
        assert!(Mailbox::check(&config(wrong)).is_err());
    }

    #[tokio::test]
    async fn open_makes_a_thread_and_sends_nothing() {
        let mailbox = mailbox("open").await;
        assert_eq!(mailbox.address().as_deref(), Some("laura@lab.test"));
        let opening = mailbox.open(" Juan@Example.com ").await.unwrap();
        assert_eq!(opening.reply.kind, MAIL_NEW);
        assert_eq!(opening.reply.address, "juan@example.com");
        let root = opening.reply.params["root"].as_str().unwrap().to_string();
        assert!(root.ends_with("@lab.test"), "{root}");
        assert!(io_email::is_own(&root, "laura@lab.test"));
        assert_eq!(opening.conversation, Conversation::channel(&root));
        // The first mail takes the conversation's key as its id, and the same one when it did not go.
        let first = Outbound {
            text: "Subject: Recordatorio\n\nHola Juan".to_string(),
            files: Vec::new(),
            reply: opening.reply,
            answers: None,
            thread_id: None,
            notice: None,
            person_name: None,
            forward: None,
            cc: Vec::new(),
        };
        let inner = &mailbox.inner;
        for _ in 0..2 {
            let (built, _) = inner.build(&first).await.unwrap();
            assert_eq!(built.message_id, root);
            let recorded = inner.index.record(&Entry::sent(&built.follow, 1, false));
            assert_eq!(recorded.key, root);
            let Thread::Last(last) = inner.index.thread(&root) else {
                panic!("the first mail is the conversation's last");
            };
            assert_eq!((last.params, last.sent), (built.follow, true));
            inner.index.forget(&root, recorded);
        }
        assert!(mailbox.open("juan").await.is_err());
    }

    /// The people the ED asks to copy reach the mail's `Cc` (docs/digital-executive-v1-layer-3.md,
    /// step 3: a pass's introduction).
    #[tokio::test]
    async fn the_copies_the_ed_asks_for_go_in_cc() {
        let mailbox = mailbox("cc").await;
        let opening = mailbox.open("juan@example.com").await.unwrap();
        let out = Outbound {
            text: "Subject: Su pedido\n\nJuan, te presento a Laura Sur.".to_string(),
            files: Vec::new(),
            reply: opening.reply,
            answers: None,
            thread_id: None,
            notice: None,
            person_name: None,
            forward: None,
            cc: vec!["Sur@Lab.test".to_string()],
        };
        let (built, _) = mailbox.inner.build(&out).await.unwrap();
        assert_eq!(built.recipients, ["juan@example.com", "sur@lab.test"]);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    }

    /// docs/ich-and-identifiers-v1.md §6.2's example: Ana writes on Monday, and on Wednesday Juan
    /// answers all and adds Marta. The answer to Monday's mail answers Monday's mail; Friday's
    /// reminder, which answers no message, goes on from Wednesday's, with Marta.
    #[tokio::test]
    async fn a_message_that_answers_none_goes_on_from_the_conversations_last_mail() {
        const ED: &str = "laura@lab.test";
        let mailbox = mailbox("goes-on").await;
        let inner = &mailbox.inner;
        let monday = io_email::read(
            b"From: Ana <ana@acme.example>\r\nTo: laura@lab.test\r\nCc: juan@acme.example\r\n\
              Subject: Pedido\r\nMessage-ID: <mon@acme.example>\r\n\r\nHola Laura.\r\n",
        )
        .expect("Monday's mail");
        let wednesday = io_email::read(
            b"From: Juan <juan@acme.example>\r\nTo: laura@lab.test, ana@acme.example\r\n\
              Cc: marta@acme.example\r\nSubject: Re: Pedido\r\n\
              Message-ID: <wed@acme.example>\r\nIn-Reply-To: <mon@acme.example>\r\n\
              References: <mon@acme.example>\r\n\r\nSumo a Marta.\r\n",
        )
        .expect("Wednesday's mail");
        for (mail, id, at_ms) in [
            (&monday, "mon@acme.example", 1),
            (&wednesday, "wed@acme.example", 2),
        ] {
            inner
                .index
                .place(&Entry::of(mail, ED, id, at_ms, true, false))
                .expect("placed");
        }
        let came = monday.reply_params("mon@acme.example", ED);
        // The answer to Monday's mail.
        let answer = inner.answered(true, came.clone());
        assert_eq!(answer.params.message_id, "mon@acme.example");
        // The reminder.
        let reminder = inner.answered(false, came.clone());
        assert_eq!(reminder.params.message_id, "wed@acme.example");
        assert!(!reminder.sent);
        let people: Vec<&str> = reminder
            .params
            .to
            .iter()
            .chain(&reminder.params.cc)
            .map(|person| person.address.as_str())
            .collect();
        assert!(people.contains(&"marta@acme.example"), "{people:?}");
        assert!(people.contains(&"juan@acme.example"), "{people:?}");
        // A mail the index does not know is answered itself.
        let mut unknown = came;
        unknown.message_id = "other@acme.example".to_string();
        let alone = inner.answered(false, unknown);
        assert_eq!(alone.params.message_id, "other@acme.example");
    }

    #[tokio::test]
    async fn a_reply_of_another_kind_fails() {
        let mailbox = mailbox("kind").await;
        let sent = mailbox
            .send(Outbound {
                text: "hola".to_string(),
                files: Vec::new(),
                reply: Reply {
                    kind: "chat".to_string(),
                    address: "juan@example.com".to_string(),
                    params: json!({}),
                },
                answers: None,
                thread_id: None,
                notice: None,
                person_name: None,
                forward: None,
                cc: Vec::new(),
            })
            .await;
        assert_eq!(
            sent,
            Sent::Failed("'chat' is not a reply this channel makes".to_string())
        );
    }

    /// After a refused login an answer is given back to go later, not lost: its agent sends it again
    /// once a new instance logs in (A-459).
    #[tokio::test]
    async fn a_send_after_a_refused_login_may_go_later() {
        let mailbox = mailbox("refused").await;
        *lock(&mailbox.inner.refused) = Some("the server refused the login".to_string());
        let sent = mailbox
            .send(Outbound {
                text: "hola".to_string(),
                files: Vec::new(),
                reply: Reply {
                    kind: MAIL_NEW.to_string(),
                    address: "juan@example.com".to_string(),
                    params: json!({}),
                },
                answers: None,
                thread_id: None,
                notice: None,
                person_name: None,
                forward: None,
                cc: Vec::new(),
            })
            .await;
        assert_eq!(
            sent,
            Sent::Later(
                "the server refused the login; the IO waits for a new credential".to_string()
            )
        );
    }
}
