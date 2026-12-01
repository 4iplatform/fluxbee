//! One verification path for IMAP and SMTP (docs/digital-executive-v1-stage-4.md §2.6, §3.3),
//! rustls on `ring` only:
//!
//! - **Without a pin:** the server's certificate must chain to a public authority (webpki-roots)
//!   and name the host.
//! - **With `tls_fingerprint`:** exactly the leaf certificate whose DER's SHA-256 it is, and no
//!   other; the handshake's signature is still checked with ring's algorithms against that
//!   certificate's key.
//!
//! A check is never turned off. A certificate refused is kept, its fingerprint, subject and issuer
//! named, so the status can say what the server presented (`untrusted_certificate`).

use std::sync::{Arc, Mutex, PoisonError};

use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use tokio_rustls::rustls::client::WebPkiServerVerifier;
use tokio_rustls::rustls::crypto::{
    ring, verify_tls12_signature, verify_tls13_signature, CryptoProvider, WebPkiSupportedAlgorithms,
};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error as TlsError, RootCertStore,
    SignatureScheme,
};
use tokio_rustls::TlsConnector;

/// A certificate as the status names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateFacts {
    /// The SHA-256 of its DER, 64 lowercase hex: what `tls_fingerprint` pins.
    pub fingerprint: String,
    pub subject: Option<String>,
    pub issuer: Option<String>,
}

/// A certificate the verifier refused, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedCertificate {
    pub facts: CertificateFacts,
    pub reason: String,
}

/// The fingerprint of a certificate's DER: SHA-256, 64 lowercase hex.
pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A certificate's fingerprint, subject and issuer (the last two when its DER parses).
pub fn certificate_facts(der: &[u8]) -> CertificateFacts {
    let (subject, issuer) = match x509_parser::parse_x509_certificate(der) {
        Ok((_, certificate)) => (
            Some(certificate.subject().to_string()),
            Some(certificate.issuer().to_string()),
        ),
        Err(_) => (None, None),
    };
    CertificateFacts {
        fingerprint: fingerprint(der),
        subject,
        issuer,
    }
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(ring::default_provider())
}

/// How a server's certificate is checked.
#[derive(Debug)]
enum Check {
    /// It chains to these roots and names the host.
    Roots(Arc<WebPkiServerVerifier>),
    /// It is this certificate: the SHA-256 of its DER.
    Pinned(String),
}

/// The verifier of one connection attempt, IMAP's or SMTP's: it keeps the certificate it refused.
#[derive(Debug)]
pub struct MailServerVerifier {
    check: Check,
    algorithms: WebPkiSupportedAlgorithms,
    refused: Mutex<Option<RefusedCertificate>>,
}

impl MailServerVerifier {
    /// The verifier a connection's settings ask for: the pinned certificate when
    /// `tls_fingerprint` names one, else the public authorities.
    pub fn for_pin(tls_fingerprint: Option<&str>) -> Result<Arc<Self>, TlsError> {
        match tls_fingerprint {
            Some(pin) => Ok(Arc::new(Self::pinned(pin))),
            None => Self::with_roots(public_roots()),
        }
    }

    /// A certificate that chains to `roots` and names the host.
    pub fn with_roots(roots: RootCertStore) -> Result<Arc<Self>, TlsError> {
        let provider = provider();
        let algorithms = provider.signature_verification_algorithms;
        let roots = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider)
            .build()
            .map_err(|error| TlsError::General(error.to_string()))?;
        Ok(Arc::new(Self {
            check: Check::Roots(roots),
            algorithms,
            refused: Mutex::new(None),
        }))
    }

    /// Exactly the certificate whose DER's SHA-256 is `pin` (64 lowercase hex).
    pub fn pinned(pin: &str) -> Self {
        Self {
            check: Check::Pinned(pin.trim().to_ascii_lowercase()),
            algorithms: provider().signature_verification_algorithms,
            refused: Mutex::new(None),
        }
    }

    /// The certificate this verifier refused, if it refused one.
    pub fn refused(&self) -> Option<RefusedCertificate> {
        self.refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn refuse(&self, end_entity: &CertificateDer<'_>, reason: String) {
        *self.refused.lock().unwrap_or_else(PoisonError::into_inner) = Some(RefusedCertificate {
            facts: certificate_facts(end_entity.as_ref()),
            reason,
        });
    }

    /// A client config that checks servers with this verifier.
    pub fn client_config(self: &Arc<Self>) -> Result<Arc<ClientConfig>, TlsError> {
        let config = ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()?
            .dangerous()
            .with_custom_certificate_verifier(self.clone())
            .with_no_client_auth();
        Ok(Arc::new(config))
    }
}

/// The public authorities: Mozilla's roots, as webpki-roots carries them.
pub fn public_roots() -> RootCertStore {
    RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    }
}

impl ServerCertVerifier for MailServerVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        match &self.check {
            Check::Pinned(pin) => {
                if fingerprint(end_entity.as_ref()) == *pin {
                    Ok(ServerCertVerified::assertion())
                } else {
                    self.refuse(
                        end_entity,
                        "the server's certificate is not the one the connection pins".to_string(),
                    );
                    Err(TlsError::InvalidCertificate(
                        CertificateError::ApplicationVerificationFailure,
                    ))
                }
            }
            Check::Roots(roots) => roots
                .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
                .inspect_err(|error| {
                    self.refuse(
                        end_entity,
                        format!("the server's certificate was refused: {error}"),
                    );
                }),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// Why a TLS handshake failed: the certificate refused, or anything else.
#[derive(Debug)]
pub enum HandshakeError {
    Untrusted(RefusedCertificate),
    Other(String),
}

/// `stream` wrapped in TLS to `host`, its certificate checked by `verifier`.
pub async fn handshake(
    stream: TcpStream,
    host: &str,
    verifier: &Arc<MailServerVerifier>,
) -> Result<TlsStream<TcpStream>, HandshakeError> {
    let config = verifier
        .client_config()
        .map_err(|error| HandshakeError::Other(error.to_string()))?;
    let name = ServerName::try_from(host.to_string())
        .map_err(|error| HandshakeError::Other(format!("{host:?} is no server name: {error}")))?;
    TlsConnector::from(config)
        .connect(name, stream)
        .await
        .map_err(|error| match verifier.refused() {
            Some(refused) => HandshakeError::Untrusted(refused),
            None => HandshakeError::Other(error.to_string()),
        })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
    use std::time::Duration;
    use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    use tokio_rustls::rustls::ServerConfig;
    use tokio_rustls::TlsAcceptor;

    /// A certificate signed for a test: its DER and its key.
    pub(crate) struct TestCert {
        pub der: CertificateDer<'static>,
        pub key: Vec<u8>,
    }

    /// A lab authority, and a leaf for `host` signed by it.
    pub(crate) fn lab_chain(host: &str) -> (TestCert, TestCert) {
        let ca_key = KeyPair::generate().unwrap();
        let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca_params
            .distinguished_name
            .push(DnType::CommonName, "Lab CA");
        let ca = ca_params.self_signed(&ca_key).unwrap();
        let issuer = Issuer::new(ca_params, &ca_key);

        let leaf_key = KeyPair::generate().unwrap();
        let mut leaf_params = CertificateParams::new(vec![host.to_string()]).unwrap();
        leaf_params
            .distinguished_name
            .push(DnType::CommonName, host);
        let leaf = leaf_params.signed_by(&leaf_key, &issuer).unwrap();
        (
            TestCert {
                der: ca.der().clone(),
                key: ca_key.serialize_der(),
            },
            TestCert {
                der: leaf.der().clone(),
                key: leaf_key.serialize_der(),
            },
        )
    }

    /// A self-signed certificate for `host`.
    pub(crate) fn self_signed(host: &str) -> TestCert {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(vec![host.to_string()]).unwrap();
        params.distinguished_name.push(DnType::CommonName, host);
        let cert = params.self_signed(&key).unwrap();
        TestCert {
            der: cert.der().clone(),
            key: key.serialize_der(),
        }
    }

    fn roots_of(ca: &TestCert) -> RootCertStore {
        let mut roots = RootCertStore::empty();
        roots.add(ca.der.clone()).unwrap();
        roots
    }

    /// A TLS server on a local port presenting `chain`, answering one handshake; then the
    /// client's handshake through `verifier`.
    async fn handshake_against(
        chain: Vec<CertificateDer<'static>>,
        key: &[u8],
        host: &str,
        verifier: &Arc<MailServerVerifier>,
    ) -> Result<(), HandshakeError> {
        let server = ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                chain,
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.to_vec())),
            )
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(server));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepting = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = acceptor.accept(stream).await;
        });
        let stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let outcome =
            tokio::time::timeout(Duration::from_secs(10), handshake(stream, host, verifier))
                .await
                .expect("the handshake ends");
        accepting.abort();
        outcome.map(|_| ())
    }

    #[tokio::test]
    async fn a_pinned_certificate_is_taken_and_any_other_refused() {
        let pinned = self_signed("mail.lab.test");
        let pin = fingerprint(pinned.der.as_ref());
        assert_eq!(pin.len(), 64);
        let verifier = Arc::new(MailServerVerifier::pinned(&pin));
        handshake_against(
            vec![pinned.der.clone()],
            &pinned.key,
            "mail.lab.test",
            &verifier,
        )
        .await
        .expect("the pinned certificate");
        // The pin stands for the certificate, not the name: another host name still connects.
        let verifier = Arc::new(MailServerVerifier::pinned(&pin));
        handshake_against(
            vec![pinned.der.clone()],
            &pinned.key,
            "10.10.10.70",
            &verifier,
        )
        .await
        .expect("the pinned certificate, by its address");

        let other = self_signed("mail.lab.test");
        let verifier = Arc::new(MailServerVerifier::pinned(&pin));
        let Err(HandshakeError::Untrusted(refused)) = handshake_against(
            vec![other.der.clone()],
            &other.key,
            "mail.lab.test",
            &verifier,
        )
        .await
        else {
            panic!("another certificate must be refused");
        };
        assert_eq!(refused.facts.fingerprint, fingerprint(other.der.as_ref()));
        assert_eq!(refused.facts.subject.as_deref(), Some("CN=mail.lab.test"));
        assert!(refused.reason.contains("not the one the connection pins"));
    }

    #[tokio::test]
    async fn without_a_pin_the_certificate_must_chain_to_a_root_and_name_the_host() {
        let (ca, leaf) = lab_chain("mail.lab.test");
        let verifier = MailServerVerifier::with_roots(roots_of(&ca)).unwrap();
        handshake_against(
            vec![leaf.der.clone()],
            &leaf.key,
            "mail.lab.test",
            &verifier,
        )
        .await
        .expect("a leaf of a trusted root, for its name");

        let verifier = MailServerVerifier::with_roots(roots_of(&ca)).unwrap();
        let Err(HandshakeError::Untrusted(refused)) = handshake_against(
            vec![leaf.der.clone()],
            &leaf.key,
            "other.lab.test",
            &verifier,
        )
        .await
        else {
            panic!("another name must be refused");
        };
        assert!(refused.reason.contains("refused"), "{}", refused.reason);

        // The public roots know no lab authority: the leaf is refused, and named for the status.
        let verifier = MailServerVerifier::for_pin(None).unwrap();
        let Err(HandshakeError::Untrusted(refused)) = handshake_against(
            vec![leaf.der.clone()],
            &leaf.key,
            "mail.lab.test",
            &verifier,
        )
        .await
        else {
            panic!("a lab certificate is not a public one");
        };
        assert_eq!(refused.facts.fingerprint, fingerprint(leaf.der.as_ref()));
        assert_eq!(refused.facts.subject.as_deref(), Some("CN=mail.lab.test"));
        assert_eq!(refused.facts.issuer.as_deref(), Some("CN=Lab CA"));
    }

    #[test]
    fn a_fingerprint_is_the_sha256_of_the_der_in_lowercase_hex() {
        assert_eq!(
            fingerprint(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let facts = certificate_facts(b"not a certificate");
        assert_eq!(facts.subject, None);
        assert_eq!(facts.fingerprint.len(), 64);
    }
}
