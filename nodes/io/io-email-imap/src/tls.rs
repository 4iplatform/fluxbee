//! The certificates (docs/io/io-email-imap-v1.md §12): checked before the password goes, on IMAP
//! and SMTP alike. The TLS handshake takes any chain, its signatures verified, and the node gives
//! its verdict on the chain the server presented before it sends anything: the pinned certificate
//! as it is, else a public authority from the system's roots and the host's name.

use std::sync::Arc;

use chrono::DateTime;
use io_skeleton::anyhow::{anyhow, Result};
use io_skeleton::Connection;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme,
};
use sha2::{Digest, Sha256};
use x509_parser::certificate::X509Certificate;
use x509_parser::extensions::GeneralName;
use x509_parser::prelude::FromDer;

use crate::settings::Server;

/// The crypto provider of the node's TLS: `ring`'s, as the root workspace's
/// (`fluxbee_sdk::mesh::crypto_provider`). rustls 0.23.48 deprecates it for its lack of
/// post-quantum algorithms; the system keeps it while rustls 0.23 lasts, so the deprecation is
/// allowed here, its one call (FINDINGS A-446).
#[allow(deprecated)]
fn crypto_provider() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// A certificate the node does not trust, as `untrusted_certificate` reports it (§12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Untrusted {
    /// The server and why: no public authority, expired, or the names it carries.
    pub detail: String,
    /// The SHA-256 of its DER in 64 lowercase hex, the blank's format.
    pub fingerprint: String,
    pub subject: String,
    pub issuer: String,
}

impl Untrusted {
    /// The state it is.
    pub(crate) fn connection(&self) -> Connection {
        Connection::UntrustedCertificate {
            detail: self.detail.clone(),
            fingerprint: self.fingerprint.clone(),
            subject: self.subject.clone(),
            issuer: self.issuer.clone(),
        }
    }
}

/// What the node trusts: the pinned certificate, and the system's public authorities.
pub(crate) struct Trust {
    /// The system's roots, with the host's name; none when the system has no roots.
    public: Option<Arc<WebPkiServerVerifier>>,
    pin: Option<String>,
    /// The handshake's config: any chain, its signatures verified.
    handshake: Arc<ClientConfig>,
}

impl Trust {
    /// The system's roots (`ca-certificates`, as SY.admin's ACME reads them) and `pin`.
    pub(crate) fn new(pin: Option<String>) -> Result<Self> {
        let loaded = rustls_native_certs::load_native_certs();
        let mut roots = RootCertStore::empty();
        let (added, _) = roots.add_parsable_certificates(loaded.certs);
        Self::with_roots(roots, pin, added)
    }

    fn with_roots(roots: RootCertStore, pin: Option<String>, added: usize) -> Result<Self> {
        let provider = Arc::new(crypto_provider());
        let public = if added == 0 {
            tracing::warn!(
                "the system has no root certificates (is ca-certificates installed?): only a \
                 pinned certificate is trusted"
            );
            None
        } else {
            Some(
                WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::clone(&provider))
                    .build()
                    .map_err(|error| anyhow!("the system's root certificates: {error}"))?,
            )
        };
        let handshake = ClientConfig::builder_with_provider(Arc::clone(&provider))
            .with_protocol_versions(rustls::ALL_VERSIONS)
            .map_err(|error| anyhow!("TLS: {error}"))?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyChain(provider)))
            .with_no_client_auth();
        Ok(Self {
            public,
            pin,
            handshake: Arc::new(handshake),
        })
    }

    /// The config of a handshake the node checks after (IMAP's).
    pub(crate) fn handshake(&self) -> Arc<ClientConfig> {
        Arc::clone(&self.handshake)
    }

    /// The verdict on the chain `server` presented, its leaf first: taken when it is the pinned
    /// certificate, or when a public authority signed it for the server's host.
    pub(crate) fn check(
        &self,
        server: &Server,
        chain: &[CertificateDer<'_>],
    ) -> Result<(), Untrusted> {
        let Some((leaf, intermediates)) = chain.split_first() else {
            return Err(Untrusted {
                detail: format!("{} presented no certificate", server.label()),
                fingerprint: String::new(),
                subject: String::new(),
                issuer: String::new(),
            });
        };
        let fingerprint = fingerprint(leaf);
        if self.pin.as_deref() == Some(fingerprint.as_str()) {
            return Ok(());
        }
        let refused = match (&self.public, ServerName::try_from(server.host.as_str())) {
            (Some(public), Ok(name)) => {
                match public.verify_server_cert(leaf, intermediates, &name, &[], UnixTime::now()) {
                    Ok(_) => return Ok(()),
                    Err(error) => Some(error),
                }
            }
            _ => None,
        };
        let described = Described::of(leaf);
        Err(Untrusted {
            detail: format!(
                "{}: {}",
                server.label(),
                described.why(refused, &server.host)
            ),
            fingerprint,
            subject: described.subject,
            issuer: described.issuer,
        })
    }
}

/// The SHA-256 of a certificate's DER, in lowercase hex.
pub(crate) fn fingerprint(certificate: &CertificateDer<'_>) -> String {
    Sha256::digest(certificate.as_ref())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What a report says of a certificate.
struct Described {
    subject: String,
    issuer: String,
    /// The DNS names and addresses it carries.
    names: Vec<String>,
    not_before: Option<i64>,
    not_after: Option<i64>,
}

impl Described {
    fn of(certificate: &CertificateDer<'_>) -> Self {
        let Ok((_, parsed)) = X509Certificate::from_der(certificate.as_ref()) else {
            return Self {
                subject: String::new(),
                issuer: String::new(),
                names: Vec::new(),
                not_before: None,
                not_after: None,
            };
        };
        let names = parsed
            .subject_alternative_name()
            .ok()
            .flatten()
            .map(|names| {
                names
                    .value
                    .general_names
                    .iter()
                    .filter_map(|name| match name {
                        GeneralName::DNSName(name) => Some(name.to_string()),
                        GeneralName::IPAddress(bytes) => ip(bytes),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            subject: parsed.subject().to_string(),
            issuer: parsed.issuer().to_string(),
            names,
            not_before: Some(parsed.validity().not_before.timestamp()),
            not_after: Some(parsed.validity().not_after.timestamp()),
        }
    }

    /// Why it is not trusted, from what the public authorities' check said (none without roots).
    /// For a name that does not match, the host to set rather than a pin, which would break at
    /// each renewal (§12).
    fn why(&self, refused: Option<rustls::Error>, host: &str) -> String {
        let reason = match &refused {
            Some(rustls::Error::InvalidCertificate(reason)) => Some(reason),
            _ => None,
        };
        match reason {
            None if refused.is_none() => "no public authority signed its certificate".to_string(),
            Some(CertificateError::UnknownIssuer) => {
                "no public authority signed its certificate".to_string()
            }
            Some(CertificateError::Expired | CertificateError::ExpiredContext { .. }) => {
                format!("its certificate expired on {}", day(self.not_after))
            }
            Some(CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. }) => {
                format!(
                    "its certificate is not valid before {}",
                    day(self.not_before)
                )
            }
            Some(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            ) => self.other_names(host),
            _ => format!(
                "its certificate did not verify ({})",
                refused.map_or_else(String::new, |error| error.to_string())
            ),
        }
    }

    fn other_names(&self, host: &str) -> String {
        if self.names.is_empty() {
            return format!("its certificate names no host, not {host}");
        }
        let names = self.names.join(", ");
        match self.names.iter().find(|name| !name.starts_with('*')) {
            Some(name) => {
                format!("its certificate is for {names}, not {host}: set the host to {name}")
            }
            None => {
                format!("its certificate is for {names}, not {host}: set a host under that name")
            }
        }
    }
}

/// A day of a timestamp, `2026-12-05`.
fn day(timestamp: Option<i64>) -> String {
    timestamp
        .and_then(|timestamp| DateTime::from_timestamp(timestamp, 0))
        .map_or_else(
            || "an unknown day".to_string(),
            |at| at.format("%Y-%m-%d").to_string(),
        )
}

/// An IP address a certificate carries.
fn ip(bytes: &[u8]) -> Option<String> {
    match bytes.len() {
        4 => Some(std::net::Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]).to_string()),
        16 => <[u8; 16]>::try_from(bytes)
            .ok()
            .map(|octets| std::net::Ipv6Addr::from(octets).to_string()),
        _ => None,
    }
}

/// The handshake's verifier: any chain, so the node gives its own verdict on it before it sends
/// anything, with the handshake's signatures verified, so the chain is the one whose key the server
/// holds.
#[derive(Debug)]
struct AnyChain(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyChain {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Security;
    use rcgen::{CertificateParams, DnType, IsCa, KeyPair};

    fn server(host: &str) -> Server {
        Server {
            protocol: "IMAP",
            host: host.to_string(),
            port: 993,
            security: Security::Tls,
        }
    }

    /// A lab authority of its own, and a leaf it signed for `names`, valid from `from` to `to`
    /// (years).
    fn lab(
        names: &[&str],
        from: i32,
        to: i32,
    ) -> (CertificateDer<'static>, CertificateDer<'static>) {
        let ca_key = KeyPair::generate().unwrap();
        let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
        ca.is_ca = IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca.distinguished_name
            .push(DnType::CommonName, format!("Lab CA {}", names[0]));
        let ca_cert = ca.self_signed(&ca_key).unwrap();
        let leaf_key = KeyPair::generate().unwrap();
        let mut leaf = CertificateParams::new(
            names
                .iter()
                .map(|name| name.to_string())
                .collect::<Vec<_>>(),
        )
        .unwrap();
        leaf.distinguished_name.push(DnType::CommonName, names[0]);
        leaf.not_before = rcgen::date_time_ymd(from, 1, 1);
        leaf.not_after = rcgen::date_time_ymd(to, 1, 1);
        let issuer = rcgen::Issuer::new(ca, ca_key);
        let leaf_cert = leaf.signed_by(&leaf_key, &issuer).unwrap();
        (ca_cert.der().clone(), leaf_cert.der().clone())
    }

    fn trusting(root: &CertificateDer<'static>, pin: Option<String>) -> Trust {
        let mut roots = RootCertStore::empty();
        roots.add(root.clone()).unwrap();
        Trust::with_roots(roots, pin, 1).unwrap()
    }

    #[test]
    fn a_public_certificate_is_taken_for_its_host_alone() {
        let (root, leaf) = lab(&["mail.lab.test"], 2025, 2035);
        let trust = trusting(&root, None);
        assert_eq!(
            trust.check(&server("mail.lab.test"), std::slice::from_ref(&leaf)),
            Ok(())
        );
        let other = trust
            .check(&server("imap.lab.test"), std::slice::from_ref(&leaf))
            .unwrap_err();
        assert_eq!(
            other.detail,
            "IMAP imap.lab.test:993: its certificate is for mail.lab.test, not imap.lab.test: \
             set the host to mail.lab.test"
        );
        assert_eq!(other.fingerprint, fingerprint(&leaf));
        assert_eq!(other.fingerprint.len(), 64);
        assert_eq!(other.issuer, "CN=Lab CA mail.lab.test");
        assert_eq!(other.subject, "CN=mail.lab.test");
    }

    #[test]
    fn a_certificate_no_authority_signed_is_taken_by_its_pin_alone() {
        let (_, leaf) = lab(&["mail.lab.test"], 2025, 2035);
        let (elsewhere, _) = lab(&["other.test"], 2025, 2035);
        let unpinned = trusting(&elsewhere, None);
        let refused = unpinned
            .check(&server("mail.lab.test"), std::slice::from_ref(&leaf))
            .unwrap_err();
        assert_eq!(
            refused.detail,
            "IMAP mail.lab.test:993: no public authority signed its certificate"
        );
        // Pinned another, it is checked as any.
        let wrong = trusting(&elsewhere, Some("0".repeat(64)));
        assert!(wrong.check(&server("mail.lab.test"), &[leaf]).is_err());
        // A pin takes it as it is: another host, past its date.
        let (_, old) = lab(&["mail.lab.test"], 2020, 2021);
        let pinned = trusting(&elsewhere, Some(fingerprint(&old)));
        assert_eq!(pinned.check(&server("10.0.0.5"), &[old]), Ok(()));
    }

    #[test]
    fn an_expired_certificate_names_its_day() {
        let (root, leaf) = lab(&["mail.lab.test"], 2020, 2021);
        let refused = trusting(&root, None)
            .check(&server("mail.lab.test"), &[leaf])
            .unwrap_err();
        assert_eq!(
            refused.detail,
            "IMAP mail.lab.test:993: its certificate expired on 2021-01-01"
        );
        let none = trusting(&root, None)
            .check(&server("mail.lab.test"), &[])
            .unwrap_err();
        assert_eq!(
            none.detail,
            "IMAP mail.lab.test:993 presented no certificate"
        );
    }
}
