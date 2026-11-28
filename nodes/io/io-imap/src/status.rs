//! What io.imap's status says (docs/io/io-imap.md §5): `NODE_STATUS_GET` answers the SDK's
//! managed status for the config (`build_node_status_response_payload`), with its extensions:
//!
//! - `connection`: io-common's `ConnectionStatus`: IMAP's, or SMTP's once IMAP is connected and
//!   SMTP is not (`connecting` until SMTP is checked), so `connected` means both answer;
//! - `person_ilk`: the person the node carries, as identity confirms it;
//! - `mailbox`: `{idle, keywords, last_check_at_ms}`;
//! - `own_address`: the mailbox's address registered on the person (`register_own_address`).

use std::sync::{Mutex, PoisonError};

use fluxbee_sdk::managed_control_plane::{
    build_node_status_response_payload, ControlPlaneErrorInfo, ManagedNodeLifecycleState,
};
use io_common::connection_status::{ConnectionState, ConnectionStatus};
use io_common::io_control_plane::{IoControlPlaneState, IoNodeLifecycleState};
use io_common::person_assignment::PersonAssignmentStatus;
use serde::Serialize;
use serde_json::{json, Value};

/// The inbox as the reading session found it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MailboxStatus {
    /// The server has IDLE, and the node idles on it; None until a session selects the inbox.
    pub idle: Option<bool>,
    /// The server takes the node's keyword; None until then.
    pub keywords: Option<bool>,
    /// When the node last looked for new mail, ms since the epoch.
    pub last_check_at_ms: Option<u64>,
}

/// Where the registration of the mailbox's address on the person stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnAddressState {
    /// Waiting for identity to confirm the person, or for the call's answer.
    Pending,
    /// Identity holds the address on the person, the node as its owner.
    Registered,
    /// Identity refused it (`ADDRESS_TAKEN`, `NOT_ITS_CHANNEL`); not tried again until the person
    /// or the address changes.
    Refused,
    /// The call failed (identity did not answer); tried again.
    Failed,
}

/// `extensions.own_address`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OwnAddressStatus {
    pub address: String,
    pub person_ilk: String,
    pub state: OwnAddressState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug)]
struct Inner {
    imap: ConnectionStatus,
    smtp: Option<ConnectionStatus>,
    mailbox: MailboxStatus,
    person: Option<PersonAssignmentStatus>,
    own_address: Option<OwnAddressStatus>,
}

/// The status, shared by the node's tasks; a status answer never waits for them.
#[derive(Debug)]
pub struct StatusView {
    inner: Mutex<Inner>,
}

impl Default for StatusView {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                imap: ConnectionStatus::new(ConnectionState::Connecting),
                smtp: None,
                mailbox: MailboxStatus::default(),
                person: None,
                own_address: None,
            }),
        }
    }
}

impl StatusView {
    fn with<T>(&self, change: impl FnOnce(&mut Inner) -> T) -> T {
        change(&mut self.inner.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn set_imap(&self, status: ConnectionStatus) {
        self.with(|inner| inner.imap = status);
    }

    pub fn set_smtp(&self, status: Option<ConnectionStatus>) {
        self.with(|inner| inner.smtp = status);
    }

    pub fn smtp(&self) -> Option<ConnectionStatus> {
        self.with(|inner| inner.smtp.clone())
    }

    pub fn set_inbox(&self, idle: bool, keywords: bool) {
        self.with(|inner| {
            inner.mailbox.idle = Some(idle);
            inner.mailbox.keywords = Some(keywords);
        });
    }

    pub fn checked(&self, at_ms: u64) {
        self.with(|inner| inner.mailbox.last_check_at_ms = Some(at_ms));
    }

    pub fn set_person(&self, person: Option<PersonAssignmentStatus>) {
        self.with(|inner| inner.person = person);
    }

    pub fn person(&self) -> Option<PersonAssignmentStatus> {
        self.with(|inner| inner.person.clone())
    }

    /// The person identity confirms, if it does.
    pub fn confirmed_person(&self) -> Option<String> {
        self.person()
            .filter(|person| person.confirmed)
            .map(|person| person.ilk)
    }

    pub fn set_own_address(&self, own: Option<OwnAddressStatus>) {
        self.with(|inner| inner.own_address = own);
    }

    pub fn own_address(&self) -> Option<OwnAddressStatus> {
        self.with(|inner| inner.own_address.clone())
    }

    /// The connection as the status says it: IMAP's, unless IMAP is connected and SMTP is not.
    pub fn connection(&self) -> ConnectionStatus {
        self.with(|inner| combined(&inner.imap, inner.smtp.as_ref()))
    }

    /// The extensions in a status answer.
    pub fn add_to_status(&self, payload: &mut Value) {
        self.connection().add_to_status(payload);
        let (person, mailbox, own_address) = self.with(|inner| {
            (
                inner.person.clone(),
                inner.mailbox.clone(),
                inner.own_address.clone(),
            )
        });
        if let Some(person) = person {
            person.add_to_status(payload);
        }
        if let Some(extensions) = payload.get_mut("extensions").and_then(Value::as_object_mut) {
            extensions.insert("mailbox".to_string(), json!(mailbox));
            if let Some(own_address) = own_address {
                extensions.insert("own_address".to_string(), json!(own_address));
            }
        }
    }
}

/// IMAP's state, or SMTP's when IMAP is connected: `connecting` until SMTP is checked, SMTP's
/// failure while it fails.
pub fn combined(imap: &ConnectionStatus, smtp: Option<&ConnectionStatus>) -> ConnectionStatus {
    if imap.state != ConnectionState::Connected {
        return imap.clone();
    }
    match smtp {
        None => ConnectionStatus {
            detail: Some("IMAP connected; checking the SMTP server".to_string()),
            ..ConnectionStatus::new(ConnectionState::Connecting)
        },
        Some(smtp) => smtp.clone(),
    }
}

/// `NODE_STATUS_GET`'s answer: the SDK's managed status for the config, and the extensions.
pub fn node_status_payload(control: &IoControlPlaneState, view: &StatusView) -> Value {
    let lifecycle = match control.current_state {
        IoNodeLifecycleState::Unconfigured => ManagedNodeLifecycleState::Unconfigured,
        IoNodeLifecycleState::Configured => ManagedNodeLifecycleState::Configured,
        IoNodeLifecycleState::FailedConfig => ManagedNodeLifecycleState::FailedConfig,
    };
    let last_error = control
        .last_error
        .as_ref()
        .map(|error| ControlPlaneErrorInfo {
            code: error.code.clone(),
            message: error.message.clone(),
        });
    let mut payload = build_node_status_response_payload(lifecycle, last_error.as_ref());
    view.add_to_status(&mut payload);
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configured() -> IoControlPlaneState {
        IoControlPlaneState {
            current_state: IoNodeLifecycleState::Configured,
            ..IoControlPlaneState::default()
        }
    }

    #[test]
    fn the_status_names_the_connection_person_mailbox_and_own_address() {
        let view = StatusView::default();
        let payload = node_status_payload(&configured(), &view);
        assert_eq!(payload["health_state"], "HEALTHY");
        assert_eq!(payload["lifecycle_state"], "CONFIGURED");
        assert_eq!(
            payload["extensions"]["connection"],
            json!({"state": "connecting"})
        );
        assert_eq!(
            payload["extensions"]["mailbox"],
            json!({"idle": null, "keywords": null, "last_check_at_ms": null})
        );
        assert!(payload["extensions"].get("person_ilk").is_none());
        assert!(payload["extensions"].get("own_address").is_none());

        view.set_imap(ConnectionStatus::new(ConnectionState::Connected));
        view.set_inbox(true, true);
        view.checked(1_795_874_531_000);
        view.set_person(Some(PersonAssignmentStatus {
            ilk: "ilk:ed".to_string(),
            confirmed: true,
            reason: None,
        }));
        view.set_own_address(Some(OwnAddressStatus {
            address: "laura@lab.test".to_string(),
            person_ilk: "ilk:ed".to_string(),
            state: OwnAddressState::Registered,
            detail: None,
        }));
        let payload = node_status_payload(&configured(), &view);
        // IMAP connected, SMTP not checked yet: still connecting.
        assert_eq!(payload["extensions"]["connection"]["state"], "connecting");
        view.set_smtp(Some(ConnectionStatus::new(ConnectionState::Connected)));
        let payload = node_status_payload(&configured(), &view);
        assert_eq!(
            payload["extensions"]["connection"],
            json!({"state": "connected"})
        );
        assert_eq!(
            payload["extensions"]["mailbox"],
            json!({"idle": true, "keywords": true, "last_check_at_ms": 1_795_874_531_000u64})
        );
        assert_eq!(payload["extensions"]["person_ilk"]["confirmed"], true);
        assert_eq!(
            payload["extensions"]["own_address"],
            json!({"address": "laura@lab.test", "person_ilk": "ilk:ed", "state": "registered"})
        );
        assert_eq!(view.confirmed_person().as_deref(), Some("ilk:ed"));
    }

    #[test]
    fn a_failing_smtp_server_is_the_connections_state_once_imap_is_connected() {
        let smtp_refused = ConnectionStatus {
            detail: Some("SMTP: AUTH: 535 5.7.8 authentication failed".to_string()),
            ..ConnectionStatus::new(ConnectionState::AuthFailed)
        };
        let imap_down = ConnectionStatus {
            detail: Some("IMAP: connection refused".to_string()),
            ..ConnectionStatus::new(ConnectionState::Unreachable)
        };
        assert_eq!(combined(&imap_down, Some(&smtp_refused)), imap_down);
        assert_eq!(
            combined(
                &ConnectionStatus::new(ConnectionState::Connected),
                Some(&smtp_refused)
            ),
            smtp_refused
        );

        // An unconfigured node is DEGRADED, its connection still said.
        let view = StatusView::default();
        view.set_imap(imap_down.clone());
        let payload = node_status_payload(&IoControlPlaneState::default(), &view);
        assert_eq!(payload["health_state"], "DEGRADED");
        assert_eq!(payload["extensions"]["connection"]["state"], "unreachable");
    }
}
