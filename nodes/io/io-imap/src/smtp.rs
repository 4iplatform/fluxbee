//! SMTP submission (docs/io/io-imap.md §4), a small client of the node's own: lettre takes no
//! certificate verifier of its caller's, and a reply must go through the same verification path
//! as IMAP (docs/digital-executive-v1-stage-4.md §3.3). Implicit TLS (465) or `STARTTLS` (587),
//! `EHLO`, `AUTH PLAIN` or `AUTH LOGIN` with the vault's password, `MAIL FROM`, `RCPT TO`, `DATA`
//! dot-stuffed, `QUIT`. A plain session never carries a command beyond `EHLO` and `STARTTLS`.

use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::config::{Security, ServerSettings};
use crate::failure::MailError;
use crate::tls::{handshake, MailServerVerifier};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a reply may take (RFC 5321 §4.5.3.2 asks for minutes; most come in a moment).
const REPLY_TIMEOUT: Duration = Duration::from_secs(120);
/// The reply to the end of `DATA`, which may wait for the server's checks.
const DATA_END_TIMEOUT: Duration = Duration::from_secs(300);
/// A reply line's bytes, at most (RFC 5321's limit is 512).
const MAX_LINE: u64 = 8 * 1024;
/// A reply's lines, at most.
const MAX_LINES: usize = 128;

/// What a submission needs.
pub struct Submission<'a> {
    pub server: &'a ServerSettings,
    pub username: &'a str,
    pub password: &'a str,
    pub tls_fingerprint: Option<&'a str>,
    /// The name `EHLO` gives: the host the node runs on.
    pub ehlo_name: &'a str,
}

/// A server's reply: its code and its lines' text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub code: u16,
    pub lines: Vec<String>,
}

impl Reply {
    fn text(&self) -> String {
        format!("{} {}", self.code, self.lines.join(" "))
            .trim()
            .to_string()
    }

    fn is(&self, class: u16) -> bool {
        self.code / 100 == class
    }

    /// The failure a negative reply is: a 4xx may pass, a 5xx is a refusal.
    fn failure(&self, step: &str) -> MailError {
        if self.is(4) {
            MailError::Protocol(format!("{step}: {}", self.text()))
        } else {
            MailError::Rejected(format!("{step}: {}", self.text()))
        }
    }
}

/// A mail accepted by the server: the recipients it refused, each with its reply.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Delivered {
    pub refused: Vec<(String, String)>,
}

/// An SMTP session over `S`.
pub struct SmtpConn<S> {
    reader: BufReader<S>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> SmtpConn<S> {
    pub fn new(stream: S) -> Self {
        Self {
            reader: BufReader::new(stream),
        }
    }

    fn into_inner(self) -> S {
        self.reader.into_inner()
    }

    async fn read_reply(&mut self, wait: Duration) -> Result<Reply, MailError> {
        timeout(wait, self.read_reply_now())
            .await
            .map_err(|_| MailError::Unreachable("the SMTP server did not answer".to_string()))?
    }

    async fn read_reply_now(&mut self) -> Result<Reply, MailError> {
        let mut code: Option<u16> = None;
        let mut lines = Vec::new();
        loop {
            let mut raw = Vec::new();
            let read = (&mut self.reader)
                .take(MAX_LINE)
                .read_until(b'\n', &mut raw)
                .await
                .map_err(|error| MailError::Unreachable(error.to_string()))?;
            if read == 0 {
                return Err(MailError::Unreachable(
                    "the SMTP server closed the connection".to_string(),
                ));
            }
            let line = String::from_utf8_lossy(&raw);
            let line = line.trim_end_matches(['\r', '\n']);
            let line_code = line
                .get(..3)
                .filter(|digits| digits.chars().all(|ch| ch.is_ascii_digit()))
                .and_then(|digits| digits.parse::<u16>().ok())
                .ok_or_else(|| {
                    MailError::Protocol(format!("the SMTP server's reply is no reply: {line:?}"))
                })?;
            if code.is_some_and(|code| code != line_code) {
                return Err(MailError::Protocol(format!(
                    "the SMTP server's reply changed its code: {line:?}"
                )));
            }
            code = Some(line_code);
            lines.push(line.get(4..).unwrap_or_default().to_string());
            let more = line.as_bytes().get(3) == Some(&b'-');
            if !more {
                break;
            }
            if lines.len() >= MAX_LINES {
                return Err(MailError::Protocol(
                    "the SMTP server's reply has too many lines".to_string(),
                ));
            }
        }
        Ok(Reply {
            code: code.unwrap_or_default(),
            lines,
        })
    }

    async fn write(&mut self, bytes: &[u8]) -> Result<(), MailError> {
        let stream = self.reader.get_mut();
        stream
            .write_all(bytes)
            .await
            .map_err(|error| MailError::Unreachable(error.to_string()))?;
        stream
            .flush()
            .await
            .map_err(|error| MailError::Unreachable(error.to_string()))
    }

    async fn command(&mut self, line: &str) -> Result<Reply, MailError> {
        self.write(format!("{line}\r\n").as_bytes()).await?;
        self.read_reply(REPLY_TIMEOUT).await
    }

    /// The server's greeting: a 220.
    pub async fn greeting(&mut self) -> Result<(), MailError> {
        let reply = self.read_reply(CONNECT_TIMEOUT).await?;
        if reply.is(2) {
            Ok(())
        } else {
            Err(MailError::Unreachable(format!(
                "the SMTP server greeted with {}",
                reply.text()
            )))
        }
    }

    /// `EHLO`: the extensions the server offers, each line uppercased.
    pub async fn ehlo(&mut self, name: &str) -> Result<Vec<String>, MailError> {
        let reply = self.command(&format!("EHLO {name}")).await?;
        if !reply.is(2) {
            return Err(MailError::Protocol(format!("EHLO: {}", reply.text())));
        }
        Ok(reply
            .lines
            .iter()
            .skip(1)
            .map(|line| line.trim().to_ascii_uppercase())
            .collect())
    }

    /// `AUTH` with the mechanism the server offers: PLAIN, else LOGIN.
    pub async fn authenticate(
        &mut self,
        extensions: &[String],
        username: &str,
        password: &str,
    ) -> Result<(), MailError> {
        let mechanisms: Vec<&str> = extensions
            .iter()
            .filter_map(|line| {
                line.strip_prefix("AUTH ")
                    .or_else(|| line.strip_prefix("AUTH="))
            })
            .flat_map(str::split_whitespace)
            .collect();
        let refused = |reply: &Reply| MailError::AuthFailed(format!("AUTH: {}", reply.text()));
        if mechanisms.contains(&"PLAIN") {
            let token = BASE64.encode(format!("\0{username}\0{password}"));
            let mut reply = self.command(&format!("AUTH PLAIN {token}")).await?;
            if reply.code == 334 {
                reply = self.command(&token).await?;
            }
            return if reply.code == 235 {
                Ok(())
            } else {
                Err(refused(&reply))
            };
        }
        if mechanisms.contains(&"LOGIN") {
            let reply = self.command("AUTH LOGIN").await?;
            if reply.code != 334 {
                return Err(refused(&reply));
            }
            let reply = self.command(&BASE64.encode(username)).await?;
            if reply.code != 334 {
                return Err(refused(&reply));
            }
            let reply = self.command(&BASE64.encode(password)).await?;
            return if reply.code == 235 {
                Ok(())
            } else {
                Err(refused(&reply))
            };
        }
        Err(MailError::Protocol(format!(
            "the SMTP server offers neither AUTH PLAIN nor AUTH LOGIN (it offers: {})",
            if mechanisms.is_empty() {
                "no AUTH".to_string()
            } else {
                mechanisms.join(" ")
            }
        )))
    }

    /// `MAIL FROM`, a `RCPT TO` per recipient, `DATA`: the recipients the server refused named,
    /// the mail refused when it refuses them all (`MailError::RecipientsRefused`, each named).
    pub async fn deliver(
        &mut self,
        from: &str,
        recipients: &[String],
        raw: &[u8],
    ) -> Result<Delivered, MailError> {
        let reply = self.command(&format!("MAIL FROM:<{from}>")).await?;
        if !reply.is(2) {
            return Err(reply.failure("MAIL FROM"));
        }
        let mut delivered = Delivered::default();
        let mut accepted = 0;
        for recipient in recipients {
            let reply = self.command(&format!("RCPT TO:<{recipient}>")).await?;
            if reply.is(2) {
                accepted += 1;
            } else {
                delivered.refused.push((recipient.clone(), reply.text()));
            }
        }
        if accepted == 0 {
            let _ = self.command("RSET").await;
            return Err(MailError::RecipientsRefused(delivered.refused));
        }
        let reply = self.command("DATA").await?;
        if reply.code != 354 {
            return Err(reply.failure("DATA"));
        }
        self.write(&dot_stuffed(raw)).await?;
        let reply = self.read_reply(DATA_END_TIMEOUT).await?;
        if !reply.is(2) {
            return Err(reply.failure("the end of DATA"));
        }
        Ok(delivered)
    }

    /// `QUIT`; its answer changes nothing.
    pub async fn quit(&mut self) {
        let _ = timeout(Duration::from_secs(10), self.command("QUIT")).await;
    }
}

/// `raw` as `DATA` carries it: CRLF line ends, a line that starts with `.` doubled, and the
/// closing `.` line.
pub fn dot_stuffed(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + raw.len() / 64 + 8);
    let mut at_line_start = true;
    let mut previous = 0u8;
    for &byte in raw {
        if byte == b'\n' && previous != b'\r' {
            out.push(b'\r');
        }
        if at_line_start && byte == b'.' {
            out.push(b'.');
        }
        out.push(byte);
        at_line_start = byte == b'\n';
        previous = byte;
    }
    if !out.ends_with(b"\r\n") {
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b".\r\n");
    out
}

/// A session to the server, secured and logged in: TCP, TLS (implicit, or `STARTTLS` after the
/// plain `EHLO`), `EHLO` over TLS, `AUTH`.
async fn open(
    submission: &Submission<'_>,
) -> Result<SmtpConn<tokio_rustls::client::TlsStream<TcpStream>>, MailError> {
    let server = submission.server;
    let verifier = MailServerVerifier::for_pin(submission.tls_fingerprint)
        .map_err(|error| MailError::Protocol(format!("TLS: {error}")))?;
    let tcp = timeout(
        CONNECT_TIMEOUT,
        TcpStream::connect((server.host.as_str(), server.port)),
    )
    .await
    .map_err(|_| MailError::Unreachable(format!("{}:{} did not answer", server.host, server.port)))?
    .map_err(|error| MailError::Unreachable(format!("{}:{}: {error}", server.host, server.port)))?;
    let mut conn = match server.security {
        Security::Tls => {
            let mut conn = SmtpConn::new(handshake(tcp, &server.host, &verifier).await?);
            conn.greeting().await?;
            conn
        }
        Security::StartTls => {
            let mut plain = SmtpConn::new(tcp);
            plain.greeting().await?;
            let extensions = plain.ehlo(submission.ehlo_name).await?;
            if !extensions.iter().any(|line| line == "STARTTLS") {
                return Err(MailError::Protocol(
                    "the SMTP server does not offer STARTTLS".to_string(),
                ));
            }
            let reply = plain.command("STARTTLS").await?;
            if !reply.is(2) {
                return Err(MailError::Protocol(format!("STARTTLS: {}", reply.text())));
            }
            SmtpConn::new(handshake(plain.into_inner(), &server.host, &verifier).await?)
        }
    };
    let extensions = conn.ehlo(submission.ehlo_name).await?;
    conn.authenticate(&extensions, submission.username, submission.password)
        .await?;
    Ok(conn)
}

/// The server checked: connected, secured and logged in, then `QUIT`.
pub async fn probe(submission: &Submission<'_>) -> Result<(), MailError> {
    let mut conn = open(submission).await?;
    conn.quit().await;
    Ok(())
}

/// `raw` sent from `from` to `recipients`.
pub async fn send(
    submission: &Submission<'_>,
    from: &str,
    recipients: &[String],
    raw: &[u8],
) -> Result<Delivered, MailError> {
    let mut conn = open(submission).await?;
    let delivered = conn.deliver(from, recipients, raw).await;
    conn.quit().await;
    delivered
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{duplex, DuplexStream};
    use tokio::task::JoinHandle;

    /// A scripted server on the other end: for each line the client sends, the reply its script
    /// gives; after `DATA`'s 354, it reads to the closing dot. It returns every line it got and
    /// the data.
    fn server(
        stream: DuplexStream,
        greeting: &'static str,
        script: fn(&str) -> String,
    ) -> JoinHandle<(Vec<String>, Vec<u8>)> {
        tokio::spawn(async move {
            let mut reader = BufReader::new(stream);
            reader
                .get_mut()
                .write_all(format!("{greeting}\r\n").as_bytes())
                .await
                .unwrap();
            let mut got = Vec::new();
            let mut data = Vec::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                    break;
                }
                let line = line.trim_end().to_string();
                got.push(line.clone());
                let reply = script(&line);
                reader
                    .get_mut()
                    .write_all(format!("{reply}\r\n").as_bytes())
                    .await
                    .unwrap();
                if reply.starts_with("354") {
                    loop {
                        let mut chunk = Vec::new();
                        reader.read_until(b'\n', &mut chunk).await.unwrap();
                        let end = chunk == b".\r\n";
                        data.extend_from_slice(&chunk);
                        if end {
                            break;
                        }
                    }
                    reader
                        .get_mut()
                        .write_all(b"250 2.0.0 queued\r\n")
                        .await
                        .unwrap();
                }
                if line == "QUIT" {
                    break;
                }
            }
            (got, data)
        })
    }

    fn postfix(line: &str) -> String {
        match line {
            l if l.starts_with("EHLO") => {
                "250-mail.lab.test\r\n250-SIZE 10240000\r\n250-AUTH PLAIN LOGIN\r\n250 8BITMIME"
                    .to_string()
            }
            l if l.starts_with("AUTH PLAIN") => "235 2.7.0 Authentication successful".to_string(),
            l if l.starts_with("MAIL FROM") => "250 2.1.0 Ok".to_string(),
            "RCPT TO:<nobody@far.example>" => "550 5.1.1 unknown user".to_string(),
            l if l.starts_with("RCPT TO") => "250 2.1.5 Ok".to_string(),
            "DATA" => "354 End data with <CR><LF>.<CR><LF>".to_string(),
            "QUIT" => "221 2.0.0 Bye".to_string(),
            _ => "502 5.5.2 Error: command not recognized".to_string(),
        }
    }

    #[tokio::test]
    async fn a_mail_is_submitted_with_auth_plain_and_dot_stuffed() {
        let (client, other_end) = duplex(64 * 1024);
        let script = server(other_end, "220 mail.lab.test ESMTP", postfix);
        let mut conn = SmtpConn::new(client);
        conn.greeting().await.unwrap();
        let extensions = conn.ehlo("worker1.lab.test").await.unwrap();
        assert!(extensions.contains(&"AUTH PLAIN LOGIN".to_string()));
        conn.authenticate(&extensions, "laura@lab.test", "s3cret")
            .await
            .unwrap();
        let delivered = conn
            .deliver(
                "laura@lab.test",
                &[
                    "juan@lab.test".to_string(),
                    "nobody@far.example".to_string(),
                ],
                b"Subject: x\r\n\r\nline one\r\n.hidden dot\r\n",
            )
            .await
            .unwrap();
        assert_eq!(
            delivered.refused,
            vec![(
                "nobody@far.example".to_string(),
                "550 5.1.1 unknown user".to_string()
            )]
        );
        conn.quit().await;
        let (got, data) = script.await.unwrap();
        let token = BASE64.encode("\0laura@lab.test\0s3cret");
        assert_eq!(
            got,
            vec![
                "EHLO worker1.lab.test".to_string(),
                format!("AUTH PLAIN {token}"),
                "MAIL FROM:<laura@lab.test>".to_string(),
                "RCPT TO:<juan@lab.test>".to_string(),
                "RCPT TO:<nobody@far.example>".to_string(),
                "DATA".to_string(),
                "QUIT".to_string(),
            ]
        );
        assert_eq!(data, b"Subject: x\r\n\r\nline one\r\n..hidden dot\r\n.\r\n");
    }

    #[tokio::test]
    async fn every_recipient_refused_names_each_with_its_reply_and_sends_no_data() {
        fn refusing_recipients(line: &str) -> String {
            match line {
                l if l.starts_with("MAIL FROM") => "250 2.1.0 Ok".to_string(),
                "RCPT TO:<nobody@far.example>" => "550 5.1.1 unknown user".to_string(),
                l if l.starts_with("RCPT TO") => "554 5.7.1 Relay access denied".to_string(),
                "RSET" => "250 2.0.0 Ok".to_string(),
                "QUIT" => "221 2.0.0 Bye".to_string(),
                _ => "502 5.5.2 Error: command not recognized".to_string(),
            }
        }
        let (client, other_end) = duplex(64 * 1024);
        let script = server(other_end, "220 mail.lab.test ESMTP", refusing_recipients);
        let mut conn = SmtpConn::new(client);
        conn.greeting().await.unwrap();
        let error = conn
            .deliver(
                "laura@lab.test",
                &[
                    "nobody@far.example".to_string(),
                    "juan@outside.example".to_string(),
                ],
                b"Subject: x\r\n\r\nbody\r\n",
            )
            .await
            .unwrap_err();
        assert_eq!(
            error,
            MailError::RecipientsRefused(vec![
                (
                    "nobody@far.example".to_string(),
                    "550 5.1.1 unknown user".to_string()
                ),
                (
                    "juan@outside.example".to_string(),
                    "554 5.7.1 Relay access denied".to_string()
                ),
            ])
        );
        // A refusal, not a connection that fails: not tried again, and the status stays.
        assert!(!error.is_transient() && !error.is_connection_failure());
        conn.quit().await;
        let (got, data) = script.await.unwrap();
        assert_eq!(
            got,
            [
                "MAIL FROM:<laura@lab.test>",
                "RCPT TO:<nobody@far.example>",
                "RCPT TO:<juan@outside.example>",
                "RSET",
                "QUIT"
            ]
        );
        assert!(data.is_empty());
    }

    #[tokio::test]
    async fn auth_login_is_used_when_plain_is_not_offered() {
        fn login_only(line: &str) -> String {
            match line {
                l if l.starts_with("EHLO") => "250-mail.lab.test\r\n250 AUTH LOGIN".to_string(),
                "AUTH LOGIN" => "334 VXNlcm5hbWU6".to_string(),
                "bGF1cmFAbGFiLnRlc3Q=" => "334 UGFzc3dvcmQ6".to_string(),
                "czNjcmV0" => "235 2.7.0 Authentication successful".to_string(),
                _ => "535 5.7.8 authentication failed".to_string(),
            }
        }
        let (client, other_end) = duplex(64 * 1024);
        let script = server(other_end, "220 mail.lab.test ESMTP", login_only);
        let mut conn = SmtpConn::new(client);
        conn.greeting().await.unwrap();
        let extensions = conn.ehlo("worker1").await.unwrap();
        conn.authenticate(&extensions, "laura@lab.test", "s3cret")
            .await
            .unwrap();
        drop(conn);
        let (got, _) = script.await.unwrap();
        assert_eq!(got[1..], ["AUTH LOGIN", "bGF1cmFAbGFiLnRlc3Q=", "czNjcmV0"]);
    }

    #[tokio::test]
    async fn a_wrong_password_is_auth_failed_and_a_refused_sender_a_rejection() {
        fn refusing(line: &str) -> String {
            match line {
                l if l.starts_with("EHLO") => "250-mail.lab.test\r\n250 AUTH=PLAIN".to_string(),
                l if l.starts_with("AUTH PLAIN") => {
                    "535 5.7.8 Error: authentication failed".to_string()
                }
                _ => "553 5.7.1 Sender address rejected: not owned by user".to_string(),
            }
        }
        let (client, other_end) = duplex(64 * 1024);
        let _script = server(other_end, "220 mail.lab.test ESMTP", refusing);
        let mut conn = SmtpConn::new(client);
        conn.greeting().await.unwrap();
        let extensions = conn.ehlo("worker1").await.unwrap();
        let error = conn
            .authenticate(&extensions, "laura@lab.test", "wrong")
            .await
            .unwrap_err();
        assert_eq!(
            error,
            MailError::AuthFailed("AUTH: 535 5.7.8 Error: authentication failed".to_string())
        );
        let error = conn
            .deliver("laura@lab.test", &["juan@lab.test".to_string()], b"x")
            .await
            .unwrap_err();
        assert!(matches!(error, MailError::Rejected(_)), "{error:?}");
        assert!(!error.is_transient() && !error.is_connection_failure());
    }

    #[tokio::test]
    async fn a_greeting_that_refuses_is_a_server_not_there() {
        let (client, other_end) = duplex(1024);
        let _script = server(other_end, "554 5.3.2 no service", postfix);
        let mut conn = SmtpConn::new(client);
        let error = conn.greeting().await.unwrap_err();
        assert!(matches!(error, MailError::Unreachable(_)), "{error:?}");
    }

    #[test]
    fn data_is_dot_stuffed_with_crlf_ends() {
        assert_eq!(dot_stuffed(b".a\n.b\r\nc"), b"..a\r\n..b\r\nc\r\n.\r\n");
        assert_eq!(dot_stuffed(b"done\r\n"), b"done\r\n.\r\n");
    }
}
