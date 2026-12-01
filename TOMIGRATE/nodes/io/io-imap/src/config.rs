//! io.imap's config contract (docs/io/io-imap.md §2), its own: the scheme keeps a node's adapter
//! config in the node (docs/io/io-node-scheme-v1.md §3, rule 5). The contract validates a
//! candidate, writes the defaults it applies into the effective config, and [`MailSettings`]
//! reads the effective config back as the node uses it.
//!
//! ```json
//! {
//!   "io": {"address": "laura@acme.example", "dst_node": "AI.laura@worker1",
//!          "person_ilk": "ilk:…", "take_since": "2026-11-28T14:02:11Z"},
//!   "imap": {"host": "mail.acme.example", "port": 993, "security": "tls",
//!            "username": "laura@acme.example",
//!            "auth": {"type": "vault_ref", "resource_type": "imap", "key": "imap-laura"}},
//!   "smtp": {"host": "mail.acme.example", "port": 465, "security": "tls"},
//!   "tls_fingerprint": "2e83…",
//!   "poll_seconds": 60,
//!   "loop_bound": {"answers": 5, "minutes": 10}
//! }
//! ```

use fluxbee_sdk::node_secret::NodeSecretDescriptor;
use io_common::io_adapter_config::{IoAdapterConfigContract, IoAdapterConfigError};
use io_common::person_assignment::PERSON_ILK_CONFIG_KEY;
use io_mail::loop_bound::{
    LoopBoundConfig, DEFAULT_LOOP_BOUND_ANSWERS, DEFAULT_LOOP_BOUND_MINUTES,
};
use serde_json::{json, Map, Value};
use tokio_rustls::rustls::pki_types::ServerName;

use crate::when::UtcInstant;

/// The vault resource type of the mailbox's credential; its value is `{password}`.
pub const IMAP_RESOURCE_TYPE: &str = "imap";
/// The node kind.
pub const IO_IMAP_NODE_KIND: &str = "IO.imap";

pub const DEFAULT_IMAP_TLS_PORT: u16 = 993;
pub const DEFAULT_IMAP_STARTTLS_PORT: u16 = 143;
pub const DEFAULT_SMTP_TLS_PORT: u16 = 465;
pub const DEFAULT_SMTP_STARTTLS_PORT: u16 = 587;
pub const DEFAULT_POLL_SECONDS: u64 = 60;
pub const MIN_POLL_SECONDS: u64 = 10;
pub const MAX_POLL_SECONDS: u64 = 3_600;

/// How a connection to a server is secured. A plain connection is never made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// TLS from the first byte (IMAPS on 993, SMTPS on 465).
    Tls,
    /// A plain greeting, then `STARTTLS` before anything else (IMAP on 143, submission on 587).
    StartTls,
}

impl Security {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tls => "tls",
            Self::StartTls => "starttls",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "tls" => Some(Self::Tls),
            "starttls" => Some(Self::StartTls),
            _ => None,
        }
    }
}

/// One server: its host, port and security.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSettings {
    pub host: String,
    pub port: u16,
    pub security: Security,
}

/// The effective config as the node uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailSettings {
    /// The mailbox's address, the ED's email; lowercased.
    pub address: String,
    pub imap: ServerSettings,
    pub smtp: ServerSettings,
    /// The login for IMAP and SMTP; the address unless the config names another.
    pub username: String,
    /// The vault key of the password (`imap.auth.key`).
    pub vault_key: String,
    /// The SHA-256 of the one leaf certificate the servers may present, 64 lowercase hex.
    pub tls_fingerprint: Option<String>,
    pub poll_seconds: u64,
    pub loop_bound: LoopBoundConfig,
    pub dst_node: Option<String>,
    /// The instant from which the node takes mail (`io.take_since`): a mail whose INTERNALDATE is
    /// before it is never taken. None: the mails of the last `TAKE_WINDOW_DAYS` days.
    pub take_since: Option<UtcInstant>,
}

impl MailSettings {
    /// The settings of an effective config (one the contract materialized).
    pub fn from_effective(effective: &Value) -> Result<Self, String> {
        let text = |path: &[&str]| -> Option<String> {
            let mut value = effective;
            for key in path {
                value = value.get(key)?;
            }
            value
                .as_str()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        };
        let number = |path: &[&str]| -> Option<u64> {
            let mut value = effective;
            for key in path {
                value = value.get(key)?;
            }
            value.as_u64()
        };
        let server = |name: &str| -> Result<ServerSettings, String> {
            let host = text(&[name, "host"]).ok_or_else(|| format!("{name}.host is missing"))?;
            let port = number(&[name, "port"])
                .and_then(|port| u16::try_from(port).ok())
                .ok_or_else(|| format!("{name}.port is missing"))?;
            let security = text(&[name, "security"])
                .and_then(|security| Security::parse(&security))
                .ok_or_else(|| format!("{name}.security is missing"))?;
            Ok(ServerSettings {
                host,
                port,
                security,
            })
        };
        let address = text(&["io", "address"]).ok_or("io.address is missing")?;
        Ok(Self {
            username: text(&["imap", "username"]).unwrap_or_else(|| address.clone()),
            vault_key: text(&["imap", "auth", "key"]).ok_or("imap.auth.key is missing")?,
            imap: server("imap")?,
            smtp: server("smtp")?,
            tls_fingerprint: text(&["tls_fingerprint"]),
            poll_seconds: number(&["poll_seconds"]).unwrap_or(DEFAULT_POLL_SECONDS),
            loop_bound: LoopBoundConfig {
                answers: number(&["loop_bound", "answers"])
                    .and_then(|value| u32::try_from(value).ok())
                    .unwrap_or(DEFAULT_LOOP_BOUND_ANSWERS),
                minutes: number(&["loop_bound", "minutes"])
                    .and_then(|value| u32::try_from(value).ok())
                    .unwrap_or(DEFAULT_LOOP_BOUND_MINUTES),
            },
            dst_node: text(&["io", "dst_node"]),
            take_since: match text(&["io", "take_since"]) {
                Some(since) => Some(
                    UtcInstant::parse_rfc3339(&since)
                        .map_err(|why| format!("io.take_since {since:?}: {why}"))?,
                ),
                None => None,
            },
            address,
        })
    }
}

/// io.imap's adapter config contract.
pub struct IoImapAdapterConfigContract;

impl IoAdapterConfigContract for IoImapAdapterConfigContract {
    fn node_kind(&self) -> &'static str {
        IO_IMAP_NODE_KIND
    }

    fn required_fields(&self) -> &'static [&'static str] {
        &[
            "config.io.address",
            "config.imap.host",
            "config.imap.auth.type",
            "config.imap.auth.resource_type",
            "config.imap.auth.key",
            "config.smtp.host",
        ]
    }

    fn optional_fields(&self) -> &'static [&'static str] {
        &[
            "config.io.dst_node",
            "config.io.person_ilk",
            "config.io.take_since",
            "config.imap.port",
            "config.imap.security",
            "config.imap.username",
            "config.smtp.port",
            "config.smtp.security",
            "config.tls_fingerprint",
            "config.poll_seconds",
            "config.loop_bound.answers",
            "config.loop_bound.minutes",
        ]
    }

    fn notes(&self) -> &'static [&'static str] {
        &[
            "One node per mailbox credential. io.address is the mailbox's address, the ED's email. \
             The password is never in the config: imap.auth is a vault reference \
             {type:\"vault_ref\", resource_type:\"imap\", key}, whose value is {password}, used for \
             IMAP and SMTP; it is read again on VAULT_SECRET_CHANGED and every 60 s.",
            "imap.security and smtp.security are tls or starttls; a plain connection is never \
             made. Without them, port 143 (IMAP) and any SMTP port but 465 mean starttls; without \
             a port, 993 and 465 for tls, 143 and 587 for starttls. imap.username defaults to \
             io.address.",
            "tls_fingerprint (64 lowercase hex, the SHA-256 of the server leaf certificate's DER) \
             pins the one certificate IMAP and SMTP may present; without it, the certificate must \
             chain to a public authority and name the host. A refused certificate's fingerprint, \
             subject and issuer are in NODE_STATUS_GET's extensions.connection.",
            "The node reads the inbox only and takes nothing until identity confirms io.person_ilk \
             (the ED): IDLE where the server has it, else a poll every poll_seconds (10 to 3600, \
             default 60). A mail is marked ($FluxbeeDone, or \\Seen where the server takes no \
             keywords) once the router took its message.",
            "io.take_since (an RFC 3339 instant in UTC, as 2026-11-28T14:02:11Z; written back as \
             the node reads it) is where the mailbox's history ends for the ED: the node takes only \
             the mails whose INTERNALDATE is at or after it. SY.deploy writes it when it creates \
             the connection. Without it, the node takes the mails of the last 7 days.",
            "loop_bound {answers (1 to 100, default 5), minutes (1 to 1440, default 10)}: after \
             that many answers to one address in one thread within that window, the address's next \
             mails in the thread reach the ED as a loop_bound notice.",
            "io.dst_node is where inbound messages go (the ED's conscious); io.person_ilk, the \
             person the node carries, written by SY.deploy. MVP apply mode is replace only.",
        ]
    }

    fn validate_and_materialize(&self, candidate: &Value) -> Result<Value, IoAdapterConfigError> {
        let mut cfg = candidate
            .as_object()
            .cloned()
            .ok_or_else(|| invalid("config must be an object"))?;
        for field in ["io", "imap", "smtp"] {
            if !cfg.get(field).is_some_and(Value::is_object) {
                return Err(invalid(&format!("{field} must be an object")));
            }
        }

        // io: the address, and the IO family's keys.
        let io = object_mut(&mut cfg, "io")?;
        let address = required_text(io, "address", "io.address")?;
        if !is_address(&address) {
            return Err(invalid(&format!(
                "io.address {address:?} is not an email address (local@domain)"
            )));
        }
        io.insert("address".to_string(), json!(address.to_ascii_lowercase()));
        optional_text(io, "dst_node", "io.dst_node")?;
        // Where the mailbox's history ends for the ED: written back in its canonical form, the
        // instant the node uses.
        match io.get("take_since") {
            None | Some(Value::Null) => {
                io.remove("take_since");
            }
            Some(Value::String(since)) => {
                let instant = UtcInstant::parse_rfc3339(since.trim()).map_err(|why| {
                    invalid(&format!(
                        "io.take_since {since:?} is not an RFC 3339 instant in UTC (as \
                         2026-11-28T14:02:11Z): {why}"
                    ))
                })?;
                io.insert("take_since".to_string(), json!(instant.to_rfc3339()));
            }
            Some(_) => {
                return Err(invalid(
                    "io.take_since must be a string (an RFC 3339 instant in UTC, as \
                     2026-11-28T14:02:11Z) when present",
                ))
            }
        }
        if io
            .get(PERSON_ILK_CONFIG_KEY)
            .is_some_and(|value| !value.is_string())
        {
            return Err(invalid(
                "io.person_ilk must be a string (an ilk:<uuid>) when present",
            ));
        }

        // imap: the server, its login and the vault reference.
        let imap = object_mut(&mut cfg, "imap")?;
        materialize_server(
            imap,
            "imap",
            DEFAULT_IMAP_TLS_PORT,
            DEFAULT_IMAP_STARTTLS_PORT,
        )?;
        optional_text(imap, "username", "imap.username")?;
        let auth = imap.get("auth").and_then(Value::as_object).ok_or_else(|| {
            invalid(
                "imap.auth is required (a vault reference: {type:\"vault_ref\", \
                     resource_type:\"imap\", key:\"<vault key>\"})",
            )
        })?;
        if auth.get("type").and_then(Value::as_str).map(str::trim) != Some("vault_ref") {
            return Err(invalid("imap.auth.type must be \"vault_ref\""));
        }
        if auth
            .get("resource_type")
            .and_then(Value::as_str)
            .map(str::trim)
            != Some(IMAP_RESOURCE_TYPE)
        {
            return Err(invalid("imap.auth.resource_type must be \"imap\""));
        }
        required_text(auth, "key", "imap.auth.key")?;

        let smtp = object_mut(&mut cfg, "smtp")?;
        materialize_server(
            smtp,
            "smtp",
            DEFAULT_SMTP_TLS_PORT,
            DEFAULT_SMTP_STARTTLS_PORT,
        )?;

        // The pinned certificate.
        match cfg.get("tls_fingerprint") {
            None | Some(Value::Null) => {
                cfg.remove("tls_fingerprint");
            }
            Some(Value::String(fingerprint)) if is_fingerprint(fingerprint) => {}
            Some(_) => {
                return Err(invalid(
                    "tls_fingerprint must be 64 lowercase hex characters: the SHA-256 of the \
                     server leaf certificate's DER",
                ))
            }
        }

        let poll_seconds = bounded_number(
            cfg.get("poll_seconds"),
            "poll_seconds",
            MIN_POLL_SECONDS,
            MAX_POLL_SECONDS,
            DEFAULT_POLL_SECONDS,
        )?;
        cfg.insert("poll_seconds".to_string(), json!(poll_seconds));

        let loop_bound = match cfg.get("loop_bound") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(bound)) => bound.clone(),
            Some(_) => return Err(invalid("loop_bound must be an object {answers, minutes}")),
        };
        let answers = bounded_number(
            loop_bound.get("answers"),
            "loop_bound.answers",
            1,
            100,
            u64::from(DEFAULT_LOOP_BOUND_ANSWERS),
        )?;
        let minutes = bounded_number(
            loop_bound.get("minutes"),
            "loop_bound.minutes",
            1,
            1_440,
            u64::from(DEFAULT_LOOP_BOUND_MINUTES),
        )?;
        cfg.insert(
            "loop_bound".to_string(),
            json!({"answers": answers, "minutes": minutes}),
        );

        Ok(Value::Object(cfg))
    }

    fn secret_descriptors(&self, effective: Option<&Value>) -> Vec<NodeSecretDescriptor> {
        let configured = effective
            .and_then(|config| config.pointer("/imap/auth/key"))
            .and_then(Value::as_str)
            .is_some_and(|key| !key.trim().is_empty());
        let mut descriptor = NodeSecretDescriptor::new("config.imap.auth.key", "imap_password");
        descriptor.required = true;
        descriptor.configured = configured;
        // The field is a vault key, not the password.
        descriptor.value_redacted = false;
        descriptor.persistence = "vault".to_string();
        vec![descriptor]
    }
}

fn invalid(message: &str) -> IoAdapterConfigError {
    IoAdapterConfigError::InvalidConfig(message.to_string())
}

fn object_mut<'a>(
    cfg: &'a mut Map<String, Value>,
    field: &str,
) -> Result<&'a mut Map<String, Value>, IoAdapterConfigError> {
    cfg.get_mut(field)
        .and_then(Value::as_object_mut)
        .ok_or_else(|| invalid(&format!("{field} must be an object")))
}

fn required_text(
    map: &Map<String, Value>,
    key: &str,
    label: &str,
) -> Result<String, IoAdapterConfigError> {
    map.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| invalid(&format!("{label} is required")))
}

fn optional_text(
    map: &Map<String, Value>,
    key: &str,
    label: &str,
) -> Result<(), IoAdapterConfigError> {
    match map.get(key) {
        None | Some(Value::Null) | Some(Value::String(_)) => Ok(()),
        Some(_) => Err(invalid(&format!("{label} must be a string when present"))),
    }
}

/// A server's host checked (a DNS name or an IP address), its security and port written: a
/// missing security follows the port (`starttls_port` for IMAP's 143; for SMTP, any port but
/// `tls_port`), a missing port follows the security.
fn materialize_server(
    server: &mut Map<String, Value>,
    name: &str,
    tls_port: u16,
    starttls_port: u16,
) -> Result<(), IoAdapterConfigError> {
    let host = required_text(server, "host", &format!("{name}.host"))?;
    if ServerName::try_from(host.clone()).is_err() || host.contains(['/', ' ']) {
        return Err(invalid(&format!(
            "{name}.host {host:?} is not a host name or an IP address"
        )));
    }
    server.insert("host".to_string(), json!(host));
    let port = match server.get("port") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_u64()
                .and_then(|port| u16::try_from(port).ok())
                .filter(|port| *port > 0)
                .ok_or_else(|| invalid(&format!("{name}.port must be a port (1 to 65535)")))?,
        ),
    };
    let security =
        match server.get("security") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_str().and_then(Security::parse).ok_or_else(|| {
                invalid(&format!("{name}.security must be \"tls\" or \"starttls\""))
            })?),
        };
    let (port, security) = match (port, security) {
        (Some(port), Some(security)) => (port, security),
        (None, Some(Security::Tls)) | (None, None) => (tls_port, Security::Tls),
        (None, Some(Security::StartTls)) => (starttls_port, Security::StartTls),
        (Some(port), None) => {
            let starttls = if name == "smtp" {
                port != tls_port
            } else {
                port == starttls_port
            };
            let security = if starttls {
                Security::StartTls
            } else {
                Security::Tls
            };
            (port, security)
        }
    };
    server.insert("port".to_string(), json!(port));
    server.insert("security".to_string(), json!(security.as_str()));
    Ok(())
}

fn bounded_number(
    value: Option<&Value>,
    label: &str,
    min: u64,
    max: u64,
    default: u64,
) -> Result<u64, IoAdapterConfigError> {
    match value {
        None | Some(Value::Null) => Ok(default),
        Some(value) => value
            .as_u64()
            .filter(|number| (min..=max).contains(number))
            .ok_or_else(|| {
                invalid(&format!(
                    "{label} must be a whole number from {min} to {max}"
                ))
            }),
    }
}

/// A plain email address: one `@`, a local part and a domain, no white space or brackets.
fn is_address(address: &str) -> bool {
    let Some((local, domain)) = address.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !address
            .chars()
            .any(|ch| ch.is_whitespace() || matches!(ch, '<' | '>' | ',' | ';' | '"' | '(' | ')'))
}

/// 64 lowercase hex characters.
pub fn is_fingerprint(value: &str) -> bool {
    value.len() == 64
        && value
            .chars()
            .all(|ch| ch.is_ascii_digit() || ('a'..='f').contains(&ch))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal() -> Value {
        json!({
            "io": {"address": "Laura@Acme.example"},
            "imap": {
                "host": "mail.acme.example",
                "auth": {"type": "vault_ref", "resource_type": "imap", "key": "imap-laura"}
            },
            "smtp": {"host": "mail.acme.example"}
        })
    }

    fn validate(candidate: &Value) -> Result<Value, String> {
        IoImapAdapterConfigContract
            .validate_and_materialize(candidate)
            .map_err(|error| error.to_string())
    }

    #[test]
    fn the_required_fields_alone_take_the_defaults() {
        let effective = validate(&minimal()).unwrap();
        assert_eq!(effective["io"]["address"], "laura@acme.example");
        assert_eq!(effective["imap"]["port"], 993);
        assert_eq!(effective["imap"]["security"], "tls");
        assert_eq!(effective["smtp"]["port"], 465);
        assert_eq!(effective["smtp"]["security"], "tls");
        assert_eq!(effective["poll_seconds"], 60);
        assert_eq!(
            effective["loop_bound"],
            json!({"answers": 5, "minutes": 10})
        );
        assert!(effective.get("tls_fingerprint").is_none());

        let settings = MailSettings::from_effective(&effective).unwrap();
        assert_eq!(
            settings,
            MailSettings {
                address: "laura@acme.example".to_string(),
                imap: ServerSettings {
                    host: "mail.acme.example".to_string(),
                    port: 993,
                    security: Security::Tls
                },
                smtp: ServerSettings {
                    host: "mail.acme.example".to_string(),
                    port: 465,
                    security: Security::Tls
                },
                username: "laura@acme.example".to_string(),
                vault_key: "imap-laura".to_string(),
                tls_fingerprint: None,
                poll_seconds: 60,
                loop_bound: LoopBoundConfig::default(),
                dst_node: None,
                take_since: None,
            }
        );
        assert!(effective["io"].get("take_since").is_none());
    }

    #[test]
    fn take_since_is_an_rfc3339_instant_in_utc_written_back_as_the_node_reads_it() {
        for (given, written) in [
            ("2026-11-28T14:02:11Z", "2026-11-28T14:02:11Z"),
            ("2026-11-28t14:02:11+00:00", "2026-11-28T14:02:11Z"),
            (" 2026-11-28T14:02:11.250Z ", "2026-11-28T14:02:11.25Z"),
        ] {
            let mut candidate = minimal();
            candidate["io"]["take_since"] = json!(given);
            let effective = validate(&candidate).unwrap();
            assert_eq!(effective["io"]["take_since"], written, "{given}");
            let settings = MailSettings::from_effective(&effective).unwrap();
            assert_eq!(
                settings
                    .take_since
                    .map(|since| since.to_rfc3339())
                    .as_deref(),
                Some(written)
            );
            // What CONFIG_GET shows reads back to the same instant.
            assert_eq!(validate(&effective).unwrap(), effective);
        }

        let mut candidate = minimal();
        candidate["io"]["take_since"] = Value::Null;
        let effective = validate(&candidate).unwrap();
        assert!(effective["io"].get("take_since").is_none());
        assert_eq!(
            MailSettings::from_effective(&effective).unwrap().take_since,
            None
        );

        for bad in [
            json!("2026-11-28T11:02:11-03:00"),
            json!("2026-11-28T14:02:11"),
            json!("2026-11-28"),
            json!("2026-02-30T00:00:00Z"),
            json!("yesterday"),
            json!(1_795_874_531),
            json!({"since": "2026-11-28T14:02:11Z"}),
        ] {
            let mut candidate = minimal();
            candidate["io"]["take_since"] = bad.clone();
            let error = validate(&candidate).unwrap_err();
            assert!(error.contains("io.take_since"), "{bad}: {error}");
        }
    }

    #[test]
    fn each_required_field_is_required() {
        for (pointer, why) in [
            ("/io/address", "io.address is required"),
            ("/imap/host", "imap.host is required"),
            ("/smtp/host", "smtp.host is required"),
            ("/imap/auth", "imap.auth is required"),
            ("/imap/auth/key", "imap.auth.key is required"),
        ] {
            let mut candidate = minimal();
            let (parent, key) = pointer.rsplit_once('/').unwrap();
            candidate
                .pointer_mut(parent)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove(key);
            let error = validate(&candidate).unwrap_err();
            assert!(error.contains(why), "{pointer}: {error}");
        }
        assert!(validate(&json!({"io": {}, "imap": {}})).is_err());
        assert!(validate(&json!("x")).is_err());
    }

    #[test]
    fn the_credential_is_a_vault_reference_of_type_imap() {
        for (auth, why) in [
            (
                json!({"type": "inline", "resource_type": "imap", "key": "k"}),
                "imap.auth.type must be \"vault_ref\"",
            ),
            (
                json!({"type": "vault_ref", "resource_type": "smtp", "key": "k"}),
                "imap.auth.resource_type must be \"imap\"",
            ),
            (
                json!({"type": "vault_ref", "resource_type": "imap", "key": " "}),
                "imap.auth.key is required",
            ),
            (json!("imap-laura"), "imap.auth is required"),
        ] {
            let mut candidate = minimal();
            candidate["imap"]["auth"] = auth;
            let error = validate(&candidate).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
        let descriptors =
            IoImapAdapterConfigContract.secret_descriptors(Some(&validate(&minimal()).unwrap()));
        assert_eq!(descriptors.len(), 1);
        assert!(descriptors[0].configured && descriptors[0].required);
        assert_eq!(descriptors[0].persistence, "vault");
    }

    #[test]
    fn the_security_follows_the_port_and_the_port_the_security() {
        let materialized = |imap: Value, smtp: Value| {
            let mut candidate = minimal();
            for (key, value) in imap.as_object().unwrap() {
                candidate["imap"][key] = value.clone();
            }
            for (key, value) in smtp.as_object().unwrap() {
                candidate["smtp"][key] = value.clone();
            }
            let effective = validate(&candidate).unwrap();
            (
                (
                    effective["imap"]["port"].clone(),
                    effective["imap"]["security"].clone(),
                ),
                (
                    effective["smtp"]["port"].clone(),
                    effective["smtp"]["security"].clone(),
                ),
            )
        };
        assert_eq!(
            materialized(json!({"port": 143}), json!({"port": 587})),
            (
                (json!(143), json!("starttls")),
                (json!(587), json!("starttls"))
            )
        );
        assert_eq!(
            materialized(
                json!({"security": "starttls"}),
                json!({"security": "STARTTLS"})
            ),
            (
                (json!(143), json!("starttls")),
                (json!(587), json!("starttls"))
            )
        );
        assert_eq!(
            materialized(json!({"port": 1993}), json!({"port": 465})),
            ((json!(1993), json!("tls")), (json!(465), json!("tls")))
        );
        assert_eq!(
            materialized(
                json!({"port": 993, "security": "tls"}),
                json!({"port": 2525})
            ),
            ((json!(993), json!("tls")), (json!(2525), json!("starttls")))
        );
        for (server, value, why) in [
            ("imap", json!({"security": "none"}), "imap.security must be"),
            ("smtp", json!({"security": "ssl"}), "smtp.security must be"),
            ("imap", json!({"port": 0}), "imap.port must be a port"),
            ("smtp", json!({"port": 70000}), "smtp.port must be a port"),
            ("imap", json!({"port": "993"}), "imap.port must be a port"),
            (
                "smtp",
                json!({"host": "smtp://mail.acme.example"}),
                "smtp.host",
            ),
        ] {
            let mut candidate = minimal();
            for (key, value) in value.as_object().unwrap() {
                candidate[server][key] = value.clone();
            }
            let error = validate(&candidate).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
    }

    #[test]
    fn the_fingerprint_is_64_lowercase_hex() {
        let good = "2e83aa0ce66dc5107f1c26fdb0bfda4413b238ea42a252d8c797c2f60efe4af0";
        let mut candidate = minimal();
        candidate["tls_fingerprint"] = json!(good);
        let effective = validate(&candidate).unwrap();
        assert_eq!(effective["tls_fingerprint"], good);
        assert_eq!(
            MailSettings::from_effective(&effective)
                .unwrap()
                .tls_fingerprint
                .as_deref(),
            Some(good)
        );
        for bad in [
            json!(good.to_ascii_uppercase()),
            json!(&good[..63]),
            json!(format!("{good}0")),
            json!("2e:83:aa"),
            json!(format!("sha256:{}", &good[..57])),
            json!(42),
        ] {
            let mut candidate = minimal();
            candidate["tls_fingerprint"] = bad.clone();
            let error = validate(&candidate).unwrap_err();
            assert!(
                error.contains("tls_fingerprint must be 64 lowercase hex"),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_optional_fields_are_checked_and_kept() {
        let mut candidate = minimal();
        candidate["io"]["dst_node"] = json!("AI.laura@worker1");
        candidate["io"]["person_ilk"] = json!("ilk:9c4e2a10-0000-4b1c-8d2e-0000000000ed");
        candidate["imap"]["username"] = json!("laura");
        candidate["poll_seconds"] = json!(30);
        candidate["loop_bound"] = json!({"answers": 3});
        candidate["tenant_id"] = json!("tnt:9c4e2a10-0000-4b1c-8d2e-0000000000aa");
        let effective = validate(&candidate).unwrap();
        assert_eq!(
            effective["loop_bound"],
            json!({"answers": 3, "minutes": 10})
        );
        assert_eq!(effective["tenant_id"], candidate["tenant_id"]);
        let settings = MailSettings::from_effective(&effective).unwrap();
        assert_eq!(settings.username, "laura");
        assert_eq!(settings.poll_seconds, 30);
        assert_eq!(settings.dst_node.as_deref(), Some("AI.laura@worker1"));
        assert_eq!(settings.loop_bound.answers, 3);

        for (key, value, why) in [
            (
                "poll_seconds",
                json!(5),
                "poll_seconds must be a whole number from 10 to 3600",
            ),
            ("poll_seconds", json!("60"), "poll_seconds must be"),
            (
                "loop_bound",
                json!({"answers": 0}),
                "loop_bound.answers must be",
            ),
            (
                "loop_bound",
                json!({"minutes": 2000}),
                "loop_bound.minutes must be",
            ),
            ("loop_bound", json!([5, 10]), "loop_bound must be an object"),
        ] {
            let mut candidate = minimal();
            candidate[key] = value;
            let error = validate(&candidate).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
        for (key, value, why) in [
            ("person_ilk", json!(7), "io.person_ilk must be a string"),
            ("dst_node", json!(["AI.x"]), "io.dst_node must be a string"),
            ("address", json!("laura"), "is not an email address"),
            (
                "address",
                json!("Laura <laura@acme.example>"),
                "is not an email address",
            ),
        ] {
            let mut candidate = minimal();
            candidate["io"][key] = value;
            let error = validate(&candidate).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
    }
}
