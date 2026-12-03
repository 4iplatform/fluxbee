//! The frontdesk's handoff, as SY.cloud hands a `register_human` to SY.frontdesk.gov: its
//! payload, held to gov-common's copy, the one the frontdesk parses with (FINDINGS A-293), the
//! frontdesk's name, and the reply contract that asks for its STRUCTURED verdict.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const FRONTDESK_HANDOFF_PAYLOAD_TYPE: &str = "frontdesk_handoff";
/// The `meta.msg` its producer stamps on a handoff message: the frontdesk takes a handoff only
/// with it (docs/control-path-hardening-v1.md §7).
pub const FRONTDESK_HANDOFF_MSG: &str = "frontdesk_handoff";
pub const FRONTDESK_SCHEMA_VERSION_V1: u32 = 1;
/// The handoff's operation: complete a person's registration.
pub const FRONTDESK_OPERATION_REGISTER: &str = "complete_registration";

/// The registrar: the frontdesk the router names in `government.identity_frontdesk`.
pub const DEFAULT_FRONTDESK_TARGET: &str = "SY.frontdesk.gov@motherbee";

/// The reply contract SY.cloud puts in its handoff's `response_envelope`, so the frontdesk emits
/// its STRUCTURED verdict (`{success, human_message, error_code?}`) instead of plain text.
pub fn frontdesk_response_contract() -> Value {
    serde_json::json!({
        "kind": "json_object_v1",
        "required": ["success", "human_message"],
        "properties": {
            "success": {"type": "boolean"},
            "human_message": {"type": "string"},
            "error_code": {"type": "string"},
            "ilk_id": {"type": "string"},
            "merged": {"type": "boolean"}
        }
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontdeskHandoffPayload {
    #[serde(rename = "type")]
    pub payload_type: String,
    pub schema_version: u32,
    pub operation: String,
    #[serde(default)]
    pub subject: FrontdeskHandoffSubject,
    #[serde(default)]
    pub tenant_id: Option<String>,
    #[serde(default)]
    pub context: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FrontdeskHandoffSubject {
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub company_name: Option<String>,
    #[serde(default)]
    pub attributes: Option<Map<String, Value>>,
}

pub fn parse_frontdesk_handoff_payload(payload: &Value) -> Option<FrontdeskHandoffPayload> {
    let payload_type = payload.get("type")?.as_str()?;
    if payload_type != FRONTDESK_HANDOFF_PAYLOAD_TYPE {
        return None;
    }
    serde_json::from_value(payload.clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_frontdesk_handoff_payload() {
        let payload = json!({
            "type": "frontdesk_handoff",
            "schema_version": 1,
            "operation": "complete_registration",
            "subject": {
                "display_name": "Juan Perez",
                "email": "juan@example.com",
                "company_name": "ACME",
                "attributes": {
                    "crm_customer_id": "crm-123"
                }
            },
            "tenant_id": "tnt:acme",
            "context": {
                "source_node": "SY.cloud@motherbee"
            }
        });

        let parsed = parse_frontdesk_handoff_payload(&payload).expect("parsed");
        assert_eq!(parsed.payload_type, FRONTDESK_HANDOFF_PAYLOAD_TYPE);
        assert_eq!(parsed.operation, "complete_registration");
        assert_eq!(parsed.subject.display_name.as_deref(), Some("Juan Perez"));
        assert_eq!(parsed.subject.email.as_deref(), Some("juan@example.com"));
        assert_eq!(parsed.subject.company_name.as_deref(), Some("ACME"));
        assert_eq!(parsed.tenant_id.as_deref(), Some("tnt:acme"));
    }
}
