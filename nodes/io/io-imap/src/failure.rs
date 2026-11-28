//! What went wrong with a server, as the status says it (io-common's `ConnectionStatus`,
//! docs/io/io-common.md §3.7): the server cannot be reached, it presented a certificate the node
//! does not trust, it refused the credential, or it answered something else.

use io_common::connection_status::{ConnectionState, ConnectionStatus};

use crate::tls::{HandshakeError, RefusedCertificate};

/// A server's failure, IMAP's or SMTP's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailError {
    /// Its name does not resolve, it refuses, it does not answer, or it drops the connection.
    Unreachable(String),
    /// Its certificate is signed by no public authority, or is not the pinned one.
    Untrusted(RefusedCertificate),
    /// It refused the credential.
    AuthFailed(String),
    /// It answered something the node cannot go on with.
    Protocol(String),
    /// It works, and refused this mail for good (SMTP's 5xx after the login).
    Rejected(String),
    /// It works, and refused every recipient of this mail at `RCPT TO`: each address with the
    /// server's reply, so each can be told (FINDINGS A-380).
    RecipientsRefused(Vec<(String, String)>),
}

impl MailError {
    /// The status that says it; `server` (IMAP or SMTP) leads its detail.
    pub fn status(&self, server: &str) -> ConnectionStatus {
        match self {
            Self::Unreachable(detail) => ConnectionStatus {
                detail: Some(format!("{server}: {detail}")),
                ..ConnectionStatus::new(ConnectionState::Unreachable)
            },
            Self::Untrusted(refused) => ConnectionStatus {
                detail: Some(format!("{server}: {}", refused.reason)),
                fingerprint: Some(refused.facts.fingerprint.clone()),
                subject: refused.facts.subject.clone(),
                issuer: refused.facts.issuer.clone(),
                ..ConnectionStatus::new(ConnectionState::UntrustedCertificate)
            },
            Self::AuthFailed(detail) => ConnectionStatus {
                detail: Some(format!("{server}: {detail}")),
                ..ConnectionStatus::new(ConnectionState::AuthFailed)
            },
            // The node cannot work with what the server says: as far as it can tell, the
            // server is not there for it.
            Self::Protocol(detail) => ConnectionStatus {
                detail: Some(format!("{server}: {detail}")),
                ..ConnectionStatus::new(ConnectionState::Unreachable)
            },
            // The connection works; one mail was refused.
            Self::Rejected(detail) => ConnectionStatus {
                detail: Some(format!("{server}: the server refused a mail: {detail}")),
                ..ConnectionStatus::new(ConnectionState::Connected)
            },
            Self::RecipientsRefused(refused) => ConnectionStatus {
                detail: Some(format!(
                    "{server}: the server refused a mail: every recipient was refused: {}",
                    refused
                        .iter()
                        .map(|(recipient, reply)| format!("{recipient} ({reply})"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
                ..ConnectionStatus::new(ConnectionState::Connected)
            },
        }
    }

    /// Whether trying again soon may work: not for a refused credential, certificate or mail.
    pub fn is_transient(&self) -> bool {
        matches!(self, Self::Unreachable(_) | Self::Protocol(_))
    }

    /// Whether it says the connection itself fails, rather than one mail.
    pub fn is_connection_failure(&self) -> bool {
        !matches!(self, Self::Rejected(_) | Self::RecipientsRefused(_))
    }
}

impl From<HandshakeError> for MailError {
    fn from(error: HandshakeError) -> Self {
        match error {
            HandshakeError::Untrusted(refused) => Self::Untrusted(refused),
            HandshakeError::Other(detail) => Self::Unreachable(format!("TLS: {detail}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tls::CertificateFacts;
    use serde_json::json;

    #[test]
    fn each_failure_is_a_connection_state_with_its_detail() {
        let mut payload = json!({"status": "ok"});
        MailError::AuthFailed("NO [AUTHENTICATIONFAILED] Authentication failed.".to_string())
            .status("IMAP")
            .add_to_status(&mut payload);
        assert_eq!(
            payload["extensions"]["connection"],
            json!({
                "state": "auth_failed",
                "detail": "IMAP: NO [AUTHENTICATIONFAILED] Authentication failed."
            })
        );

        let refused = RefusedCertificate {
            facts: CertificateFacts {
                fingerprint: "2e83".repeat(16),
                subject: Some("CN=mail.lab.test".to_string()),
                issuer: Some("CN=Lab CA".to_string()),
            },
            reason: "the server's certificate was refused: invalid peer certificate: UnknownIssuer"
                .to_string(),
        };
        let status = MailError::Untrusted(refused).status("SMTP");
        assert_eq!(status.state, ConnectionState::UntrustedCertificate);
        assert_eq!(
            status.fingerprint.as_deref(),
            Some("2e83".repeat(16).as_str())
        );
        assert_eq!(status.subject.as_deref(), Some("CN=mail.lab.test"));
        assert_eq!(status.issuer.as_deref(), Some("CN=Lab CA"));
        assert!(status.detail.unwrap().starts_with("SMTP: "));

        assert_eq!(
            MailError::Unreachable("connection refused".to_string())
                .status("IMAP")
                .state,
            ConnectionState::Unreachable
        );
        assert!(MailError::Protocol("x".to_string()).is_transient());
        assert!(!MailError::AuthFailed("x".to_string()).is_transient());
    }
}
