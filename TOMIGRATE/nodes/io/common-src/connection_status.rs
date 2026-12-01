#![forbid(unsafe_code)]

//! The connection an IO keeps to its external system, as its status says it
//! (docs/digital-executive-v1-stage-4.md §2.3, §2.6, §3.1): `extensions.connection`, next to
//! `extensions.person_ilk`, in the node's status answer. SY.deploy reads it to know whether a
//! connection it deploys answers (`connected`) or why not, before it lets an ED be born.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The key of a status answer's `extensions` that holds the connection's state.
pub const CONNECTION_STATUS_KEY: &str = "connection";

/// Where the IO's connection stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    /// Not connected yet, or connecting again after a drop.
    Connecting,
    /// Connected and signed in: the IO takes and sends.
    Connected,
    /// The external system refused the credential.
    AuthFailed,
    /// The server's certificate is signed by no public authority and is not the one the
    /// connection pins (`tls_fingerprint`): the status names its fingerprint, subject and issuer,
    /// for the user to accept or refuse. A check is never turned off.
    UntrustedCertificate,
    /// The server cannot be reached: its name does not resolve, it refuses, or it does not answer.
    Unreachable,
}

/// What an IO's status says of its connection (`extensions.connection`): its state, and the
/// detail of a failure. `fingerprint`, `subject` and `issuer` name the certificate the IO did not
/// trust (`ConnectionState::UntrustedCertificate`). Absent fields are left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionStatus {
    pub state: ConnectionState,
    /// What the external system or the network said, for the operator and the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The certificate's fingerprint, as a connection's `tls_fingerprint` pins it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    /// The certificate's subject.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// The certificate's issuer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
}

impl ConnectionStatus {
    /// A status in `state`, with nothing more said.
    pub fn new(state: ConnectionState) -> Self {
        Self {
            state,
            detail: None,
            fingerprint: None,
            subject: None,
            issuer: None,
        }
    }

    /// Puts the status in `payload`, a status answer (the managed `NODE_STATUS_GET` answer, or the
    /// `CONFIG_GET` and `STATUS` answers an IO builds), as `extensions.connection`, beside any
    /// other extension. Its health stays as it is.
    pub fn add_to_status(&self, payload: &mut Value) {
        let Some(fields) = payload.as_object_mut() else {
            return;
        };
        let extensions = fields
            .entry("extensions".to_string())
            .or_insert_with(|| json!({}));
        if !extensions.is_object() {
            *extensions = json!({});
        }
        extensions[CONNECTION_STATUS_KEY] = serde_json::to_value(self).unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::person_assignment::PersonAssignmentStatus;

    #[test]
    fn each_state_is_written_in_snake_case() {
        for (state, written) in [
            (ConnectionState::Connecting, "connecting"),
            (ConnectionState::Connected, "connected"),
            (ConnectionState::AuthFailed, "auth_failed"),
            (
                ConnectionState::UntrustedCertificate,
                "untrusted_certificate",
            ),
            (ConnectionState::Unreachable, "unreachable"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), json!(written));
            assert_eq!(
                serde_json::from_value::<ConnectionState>(json!(written)).unwrap(),
                state
            );
        }
        assert!(serde_json::from_value::<ConnectionState>(json!("AuthFailed")).is_err());
    }

    /// The connection's state goes next to the person the IO carries, and leaves out what it
    /// does not say.
    #[test]
    fn the_connection_goes_in_the_extensions_beside_the_person() {
        let mut payload = json!({"status": "ok", "health_state": "HEALTHY"});
        PersonAssignmentStatus {
            ilk: "ilk:9c4e2a10-0000-4b1c-8d2e-0000000000ed".to_string(),
            confirmed: true,
            reason: None,
        }
        .add_to_status(&mut payload);
        ConnectionStatus::new(ConnectionState::Connected).add_to_status(&mut payload);
        assert_eq!(payload["health_state"], json!("HEALTHY"));
        assert_eq!(
            payload["extensions"]["connection"],
            json!({"state": "connected"})
        );
        assert_eq!(
            payload["extensions"]["person_ilk"]["confirmed"],
            json!(true)
        );

        // A later state takes its place.
        ConnectionStatus {
            detail: Some("535 5.7.8 authentication failed".to_string()),
            ..ConnectionStatus::new(ConnectionState::AuthFailed)
        }
        .add_to_status(&mut payload);
        assert_eq!(
            payload["extensions"]["connection"],
            json!({"state": "auth_failed", "detail": "535 5.7.8 authentication failed"})
        );
    }

    /// A certificate no public authority signed is named for the user: fingerprint, subject and
    /// issuer.
    #[test]
    fn an_untrusted_certificate_names_its_fingerprint_subject_and_issuer() {
        let status = ConnectionStatus {
            detail: Some("the certificate is signed by no public authority".to_string()),
            fingerprint: Some("sha256:4f:9a:0c".to_string()),
            subject: Some("CN=mail.lab.test".to_string()),
            issuer: Some("CN=Lab CA".to_string()),
            ..ConnectionStatus::new(ConnectionState::UntrustedCertificate)
        };
        let mut payload = json!({"status": "ok"});
        status.add_to_status(&mut payload);
        let written = &payload["extensions"]["connection"];
        assert_eq!(
            written,
            &json!({
                "state": "untrusted_certificate",
                "detail": "the certificate is signed by no public authority",
                "fingerprint": "sha256:4f:9a:0c",
                "subject": "CN=mail.lab.test",
                "issuer": "CN=Lab CA"
            })
        );
        assert_eq!(
            serde_json::from_value::<ConnectionStatus>(written.clone()).unwrap(),
            status
        );
    }

    /// Extensions that are no object are replaced, and a payload that is no object is left alone.
    #[test]
    fn a_status_of_another_shape_takes_the_connection_or_is_left_alone() {
        let mut payload = json!({"status": "ok", "extensions": "none"});
        ConnectionStatus::new(ConnectionState::Connecting).add_to_status(&mut payload);
        assert_eq!(
            payload["extensions"],
            json!({"connection": {"state": "connecting"}})
        );

        let mut not_an_object = json!(["status"]);
        ConnectionStatus::new(ConnectionState::Unreachable).add_to_status(&mut not_an_object);
        assert_eq!(not_an_object, json!(["status"]));
    }
}
