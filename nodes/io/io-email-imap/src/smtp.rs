//! SMTP (docs/io/io-email-imap-v1.md §5, §10, §12): one connection per send, its certificate taken
//! before the login. The node runs `MAIL`, `RCPT` and `DATA` itself, so it knows which recipient
//! the server refused (lettre's `send` goes on past one without saying which).

use std::future::Future;
use std::time::Duration;

use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{AsyncSmtpConnection, TlsParameters};
use lettre::transport::smtp::commands::{Data, Mail, Rcpt};
use lettre::transport::smtp::extension::ClientId;
use lettre::transport::smtp::Error as SmtpError;
use lettre::Address;
use rustls::pki_types::CertificateDer;
use tokio::time::Instant;

use crate::settings::{Security, Server};
use crate::tls::Trust;
use crate::trouble::Trouble;

/// The time of one step: the connection, a handshake, a command.
const STEP: Duration = Duration::from_secs(15);
/// The time a closing `QUIT` gets.
const QUIT_STEP: Duration = Duration::from_secs(5);

/// The login, for IMAP and SMTP alike.
pub(crate) struct Login<'a> {
    pub user: &'a str,
    pub password: &'a str,
}

/// A recipient the server refused at `RCPT` (§10), with its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refused {
    pub recipient: String,
    pub reply: String,
}

/// Why a mail did not go.
#[derive(Debug)]
pub(crate) enum Undelivered {
    Trouble(Trouble),
    /// The server refused every recipient: nothing went.
    Refused(Vec<Refused>),
    /// The server had the whole mail and gave no answer: it may have gone.
    Unconfirmed(String),
}

/// A connection to `server`, its certificate taken and logged in, by `until`.
async fn connect(
    server: &Server,
    trust: &Trust,
    login: &Login<'_>,
    until: Instant,
) -> Result<AsyncSmtpConnection, Trouble> {
    let label = server.label();
    let parameters = TlsParameters::builder(server.host.clone())
        .dangerous_accept_invalid_certs(true)
        .dangerous_accept_invalid_hostnames(true)
        .build_rustls()
        .map_err(|error| Trouble::Lasting(format!("{label}: TLS: {error}")))?;
    let hello = ClientId::default();
    let address = (server.host.as_str(), server.port);
    let mut connection = match server.security {
        Security::Tls => in_time(
            &label,
            "the connection",
            until,
            AsyncSmtpConnection::connect_tokio1(
                address,
                Some(STEP),
                &hello,
                Some(parameters),
                None,
            ),
        )
        .await
        .map_err(Trouble::Moment)?
        .map_err(|error| trouble(&label, "the connection", error))?,
        Security::StartTls => {
            let mut connection = in_time(
                &label,
                "the connection",
                until,
                AsyncSmtpConnection::connect_tokio1(address, Some(STEP), &hello, None, None),
            )
            .await
            .map_err(Trouble::Moment)?
            .map_err(|error| trouble(&label, "the connection", error))?;
            if !connection.can_starttls() {
                return Err(Trouble::Lasting(format!(
                    "{label} offers no STARTTLS, and a plain connection is never made"
                )));
            }
            in_time(
                &label,
                "STARTTLS",
                until,
                connection.starttls(parameters, &hello),
            )
            .await
            .map_err(Trouble::Moment)?
            .map_err(|error| trouble(&label, "STARTTLS", error))?;
            connection
        }
    };
    let chain: Vec<CertificateDer<'static>> = connection
        .certificate_chain()
        .map_err(|error| Trouble::Moment(format!("{label}: the certificate: {error}")))?
        .into_iter()
        .map(CertificateDer::from)
        .collect();
    // Nothing goes to a server that is not trusted, not even a QUIT.
    trust.check(server, &chain).map_err(Trouble::Untrusted)?;
    let credentials = Credentials::new(login.user.to_string(), login.password.to_string());
    match in_time(
        &label,
        "the login",
        until,
        connection.auth(&[Mechanism::Plain, Mechanism::Login], &credentials),
    )
    .await
    .map_err(Trouble::Moment)?
    {
        Ok(_) => Ok(connection),
        // A 5xx, or no mechanism the node speaks.
        Err(error) if error.is_permanent() || error.is_client() => Err(Trouble::Login(format!(
            "{label} refused the login: {error}"
        ))),
        Err(error) => Err(trouble(&label, "the login", error)),
    }
}

/// The check at each instance's start (§5): the certificate and the login, then `QUIT`.
pub(crate) async fn check(
    server: &Server,
    trust: &Trust,
    login: &Login<'_>,
) -> Result<(), Trouble> {
    let mut connection = connect(server, trust, login, Instant::now() + STEP * 4).await?;
    let _ = tokio::time::timeout(QUIT_STEP, connection.quit()).await;
    Ok(())
}

/// Sends `raw` from `from` to `recipients` by `until` (§10): the recipients the server refused, when
/// it took the mail for the others.
pub(crate) async fn send(
    server: &Server,
    trust: &Trust,
    login: &Login<'_>,
    from: &str,
    recipients: &[String],
    raw: &[u8],
    until: Instant,
) -> Result<Vec<Refused>, Undelivered> {
    let label = server.label();
    let mut connection = connect(server, trust, login, until)
        .await
        .map_err(Undelivered::Trouble)?;
    let sender = from.parse::<Address>().map_err(|error| {
        Undelivered::Trouble(Trouble::Lasting(format!(
            "the mailbox's address '{from}': {error}"
        )))
    })?;
    command(
        &mut connection,
        &label,
        "MAIL FROM",
        until,
        Mail::new(Some(sender), vec![]),
    )
    .await
    .map_err(Undelivered::Trouble)?;
    let mut refused = Vec::new();
    let mut accepted = 0;
    for recipient in recipients {
        let Ok(address) = recipient.parse::<Address>() else {
            refused.push(Refused {
                recipient: recipient.clone(),
                reply: "not an address SMTP carries".to_string(),
            });
            continue;
        };
        match in_time(
            &label,
            "RCPT TO",
            until,
            connection.command(Rcpt::new(address, vec![])),
        )
        .await
        {
            Ok(Ok(_)) => accepted += 1,
            Ok(Err(error)) if error.is_permanent() => refused.push(Refused {
                recipient: recipient.clone(),
                reply: error.to_string(),
            }),
            // A recipient's 4xx tries the whole mail again: nothing went before DATA.
            Ok(Err(error)) => {
                connection.abort().await;
                return Err(Undelivered::Trouble(trouble(&label, "RCPT TO", error)));
            }
            Err(reason) => return Err(Undelivered::Trouble(Trouble::Moment(reason))),
        }
    }
    if accepted == 0 {
        connection.abort().await;
        return Err(Undelivered::Refused(refused));
    }
    command(&mut connection, &label, "DATA", until, Data)
        .await
        .map_err(Undelivered::Trouble)?;
    // Past here the server may have taken the mail: an answer that does not come is no retry,
    // which could send it twice.
    let time = until.saturating_duration_since(Instant::now()).max(STEP);
    match tokio::time::timeout(time, connection.message(raw)).await {
        Ok(Ok(_)) => {}
        Ok(Err(error)) if error.is_permanent() || error.is_transient() => {
            connection.abort().await;
            return Err(Undelivered::Trouble(trouble(&label, "the mail", error)));
        }
        Ok(Err(error)) => {
            return Err(Undelivered::Unconfirmed(format!(
                "{label} did not confirm the mail, which may have gone: {error}"
            )))
        }
        Err(_) => {
            return Err(Undelivered::Unconfirmed(format!(
                "{label} did not confirm the mail within {} s; it may have gone",
                time.as_secs()
            )))
        }
    }
    let _ = tokio::time::timeout(QUIT_STEP, connection.quit()).await;
    Ok(refused)
}

/// A command whose failure is the whole send's: a 5xx for good, anything else for the moment.
async fn command<C: std::fmt::Display>(
    connection: &mut AsyncSmtpConnection,
    label: &str,
    what: &str,
    until: Instant,
    command: C,
) -> Result<(), Trouble> {
    match in_time(label, what, until, connection.command(command)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => {
            connection.abort().await;
            Err(trouble(label, what, error))
        }
        Err(reason) => Err(Trouble::Moment(reason)),
    }
}

/// A step in its time, and before `until`.
async fn in_time<T>(
    label: &str,
    what: &str,
    until: Instant,
    future: impl Future<Output = T>,
) -> Result<T, String> {
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(format!("{label}: no time left for {what}"));
    }
    tokio::time::timeout(left.min(STEP), future)
        .await
        .map_err(|_| format!("{label}: no answer to {what} in time"))
}

/// A failure of `what`: a 5xx for good, anything else for the moment (§10).
fn trouble(label: &str, what: &str, error: SmtpError) -> Trouble {
    let reason = format!("{label}: {what}: {error}");
    if error.is_permanent() {
        Trouble::Lasting(reason)
    } else {
        Trouble::Moment(reason)
    }
}
