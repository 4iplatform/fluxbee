//! The connection's config as the node reads it (docs/io/io-email-imap-v1.md §3, §5, §12): the
//! mailbox's address, its two servers, the login, the pinned certificate and since when its mail is
//! taken. The password is the credential's, read at the start.

use chrono::{DateTime, Utc};
use io_skeleton::anyhow::{anyhow, bail, Result};
use io_skeleton::Config;
use rustls::pki_types::ServerName;

/// The longest address SMTP carries (RFC 5321 §4.5.3.1.3).
const ADDRESS_MAX_BYTES: usize = 254;

/// How a server is secured; a plain connection is never made (§5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Security {
    /// TLS from the first byte.
    Tls,
    /// STARTTLS on the plain greeting.
    StartTls,
}

/// One of the mailbox's two servers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Server {
    /// `IMAP` or `SMTP`, for what the node reports.
    pub protocol: &'static str,
    pub host: String,
    pub port: u16,
    pub security: Security,
}

impl Server {
    /// The server as a report names it: `IMAP mail.example.com:993`.
    pub(crate) fn label(&self) -> String {
        format!("{} {}:{}", self.protocol, self.host, self.port)
    }
}

/// The config's fields, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Settings {
    /// The ED's mailbox, in lowercase.
    pub address: String,
    pub imap: Server,
    pub smtp: Server,
    /// The login for IMAP and SMTP: `username`, else the address.
    pub username: String,
    /// The certificate the user accepted: the SHA-256 of its DER, in lowercase hex (§12).
    pub pin: Option<String>,
    /// Since when a mail is taken: the connection's creation (§6).
    pub take_since: DateTime<Utc>,
}

impl Settings {
    /// The fields of `config`, or what is wrong with them.
    pub(crate) fn read(config: &Config) -> Result<Self> {
        let address = config.text("address")?.trim().to_lowercase();
        if !is_address(&address) {
            bail!("'address' is not a mail address: '{address}'");
        }
        let imap = server(config, "imap", Defaults::IMAP)?;
        let smtp = server(config, "smtp", Defaults::SMTP)?;
        let username = match optional_text(config, "username")? {
            Some(name) => name,
            None => address.clone(),
        };
        let pin = optional_text(config, "tls_fingerprint")?
            .map(|pin| pin.to_lowercase())
            .map(|pin| {
                if pin.len() == 64 && pin.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    Ok(pin)
                } else {
                    Err(anyhow!(
                        "'tls_fingerprint' is the SHA-256 of a certificate in 64 hex characters"
                    ))
                }
            })
            .transpose()?;
        let take_since = config.text("take_since")?.trim();
        let take_since = DateTime::parse_from_rfc3339(take_since)
            .map_err(|_| anyhow!("'take_since' is not an RFC 3339 time: '{take_since}'"))?
            .with_timezone(&Utc);
        Ok(Self {
            address,
            imap,
            smtp,
            username,
            pin,
            take_since,
        })
    }
}

/// A server's defaults: its default security without one, and its ports.
struct Defaults {
    protocol: &'static str,
    /// The port that means STARTTLS without a security given (IMAP's 143); for SMTP, every port
    /// but the TLS one.
    starttls_port: Option<u16>,
    tls_port: u16,
    plain_port: u16,
}

impl Defaults {
    const IMAP: Self = Self {
        protocol: "IMAP",
        starttls_port: Some(143),
        tls_port: 993,
        plain_port: 143,
    };
    const SMTP: Self = Self {
        protocol: "SMTP",
        starttls_port: None,
        tls_port: 465,
        plain_port: 587,
    };

    /// The security a port means without one given: IMAP's 143 is STARTTLS and any other port,
    /// or none, TLS; SMTP's 465, or none, is TLS and any other port STARTTLS.
    fn security(&self, port: Option<u16>) -> Security {
        match (port, self.starttls_port) {
            (None, _) => Security::Tls,
            (Some(port), Some(starttls)) if port == starttls => Security::StartTls,
            (Some(_), Some(_)) => Security::Tls,
            (Some(port), None) if port == self.tls_port => Security::Tls,
            (Some(_), None) => Security::StartTls,
        }
    }
}

/// The server under `<prefix>_host`, `<prefix>_port` and `<prefix>_security`.
fn server(config: &Config, prefix: &str, defaults: Defaults) -> Result<Server> {
    let host = config.text(&format!("{prefix}_host"))?.trim().to_string();
    if ServerName::try_from(host.as_str()).is_err() || host.contains(char::is_whitespace) {
        bail!("'{prefix}_host' is not a host name or an IP address: '{host}'");
    }
    let port = match config.value(&format!("{prefix}_port")) {
        None => None,
        Some(port) => Some(
            port.as_u64()
                .and_then(|port| u16::try_from(port).ok())
                .filter(|port| *port > 0)
                .ok_or_else(|| anyhow!("'{prefix}_port' is a port, 1 to 65535: {port}"))?,
        ),
    };
    let security = match optional_text(config, &format!("{prefix}_security"))? {
        None => defaults.security(port),
        Some(security) => match security.to_lowercase().as_str() {
            "tls" => Security::Tls,
            "starttls" => Security::StartTls,
            other => bail!("'{prefix}_security' is tls or starttls, not '{other}'"),
        },
    };
    let port = port.unwrap_or(match security {
        Security::Tls => defaults.tls_port,
        Security::StartTls => defaults.plain_port,
    });
    Ok(Server {
        protocol: defaults.protocol,
        host,
        port,
        security,
    })
}

/// An optional text field, trimmed: none when missing or empty.
fn optional_text(config: &Config, name: &str) -> Result<Option<String>> {
    match config.value(name) {
        None => Ok(None),
        Some(value) => {
            let text = value
                .as_str()
                .ok_or_else(|| anyhow!("'{name}' is text"))?
                .trim();
            Ok(Some(text.to_string()).filter(|text| !text.is_empty()))
        }
    }
}

/// Whether `address` is one mailbox's address, as SMTP carries it: one `@` between a local part
/// and a domain, no spaces, at most 254 bytes.
pub(crate) fn is_address(address: &str) -> bool {
    match address.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && !domain.is_empty()
                && !domain.contains('@')
                && address.len() <= ADDRESS_MAX_BYTES
                && !address.chars().any(|c| c.is_whitespace() || c.is_control())
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use io_skeleton::serde_json::{json, Value};
    use std::collections::BTreeMap;

    fn config(value: Value) -> Config {
        Config::new(value.as_object().cloned().unwrap(), BTreeMap::new())
    }

    fn base() -> Value {
        json!({
            "address": "Laura@Lab.test",
            "imap_host": "mail.lab.test",
            "smtp_host": "mail.lab.test",
            "take_since": "2026-12-05T10:00:00-03:00",
        })
    }

    fn with(changes: Value) -> Result<Settings> {
        let mut value = base();
        for (name, field) in changes.as_object().unwrap() {
            value[name] = field.clone();
        }
        Settings::read(&config(value))
    }

    #[test]
    fn the_defaults_follow_the_blanks() {
        let settings = with(json!({})).unwrap();
        assert_eq!(settings.address, "laura@lab.test");
        assert_eq!(settings.username, "laura@lab.test");
        assert_eq!(
            (settings.imap.port, settings.imap.security),
            (993, Security::Tls)
        );
        assert_eq!(
            (settings.smtp.port, settings.smtp.security),
            (465, Security::Tls)
        );
        assert_eq!(
            settings.take_since.to_rfc3339(),
            "2026-12-05T13:00:00+00:00"
        );

        let ports = with(json!({"imap_port": 143, "smtp_port": 587})).unwrap();
        assert_eq!(ports.imap.security, Security::StartTls);
        assert_eq!(ports.smtp.security, Security::StartTls);
        let secured =
            with(json!({"imap_security": "starttls", "smtp_security": "STARTTLS"})).unwrap();
        assert_eq!((secured.imap.port, secured.smtp.port), (143, 587));
        let other = with(json!({"imap_port": 1993, "smtp_port": 2525})).unwrap();
        assert_eq!(other.imap.security, Security::Tls);
        assert_eq!(other.smtp.security, Security::StartTls);
    }

    #[test]
    fn a_wrong_field_is_named() {
        let wrong = [
            json!({"address": "laura"}),
            json!({"address": "laura@lab@test"}),
            json!({"imap_host": "mail lab"}),
            json!({"imap_port": 0}),
            json!({"smtp_port": 70000}),
            json!({"smtp_security": "ssl"}),
            json!({"tls_fingerprint": "abc"}),
            json!({"take_since": "yesterday"}),
        ];
        for changes in wrong {
            assert!(with(changes.clone()).is_err(), "{changes} was taken");
        }
        let pinned =
            with(json!({"tls_fingerprint": "AB".repeat(32), "username": " laura "})).unwrap();
        assert_eq!(pinned.pin.as_deref(), Some("ab".repeat(32).as_str()));
        assert_eq!(pinned.username, "laura");
    }
}
