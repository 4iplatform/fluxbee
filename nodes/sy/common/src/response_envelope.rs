//! The reply contract a message asks for, in its `meta.context` (`response_envelope`), and the
//! reading of a structured reply against it: SY.cloud asks the frontdesk for its STRUCTURED verdict
//! on a `register_human` this way (`frontdesk_contract::frontdesk_response_contract`), and reads it
//! back with `parse_structured_response_payload`.

use fluxbee_sdk::payload::TextV1Payload;
use serde_json::{Map, Value};
use thiserror::Error;

pub const RESPONSE_ENVELOPE_FIELD: &str = "response_envelope";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ResponseContractError {
    #[error("invalid meta.context: {0}")]
    InvalidMetaContext(String),
    #[error("invalid response contract: {0}")]
    InvalidResponseContract(String),
    #[error("invalid structured response: {0}")]
    InvalidStructuredResponse(String),
}

/// `meta_context` with `envelope`, a valid response contract, as its `response_envelope`.
pub fn set_response_envelope(
    meta_context: Option<Value>,
    envelope: Value,
) -> Result<Value, ResponseContractError> {
    validate_response_contract(&envelope)?;
    let mut context = match meta_context {
        None => Map::new(),
        Some(Value::Object(map)) => map,
        Some(_) => {
            return Err(ResponseContractError::InvalidMetaContext(
                "meta.context must be a JSON object".to_string(),
            ))
        }
    };
    context.insert(RESPONSE_ENVELOPE_FIELD.to_string(), envelope);
    Ok(Value::Object(context))
}

/// A response contract, `json_object_v1`: its `required` fields among its `properties`, each of a
/// scalar type, an `enum` only on a string.
pub fn validate_response_contract(contract: &Value) -> Result<(), ResponseContractError> {
    let obj = contract.as_object().ok_or_else(|| {
        ResponseContractError::InvalidResponseContract(
            "response contract must be a JSON object".to_string(),
        )
    })?;

    let kind = obj.get("kind").and_then(Value::as_str).ok_or_else(|| {
        ResponseContractError::InvalidResponseContract(
            "response contract.kind is required".to_string(),
        )
    })?;
    if kind != "json_object_v1" {
        return Err(ResponseContractError::InvalidResponseContract(format!(
            "unsupported response contract kind: {kind}"
        )));
    }

    let required = obj
        .get("required")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ResponseContractError::InvalidResponseContract(
                "response contract.required is required".to_string(),
            )
        })?;
    if required.is_empty() {
        return Err(ResponseContractError::InvalidResponseContract(
            "response contract.required must not be empty".to_string(),
        ));
    }

    let properties = obj
        .get("properties")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            ResponseContractError::InvalidResponseContract(
                "response contract.properties is required".to_string(),
            )
        })?;
    if properties.is_empty() {
        return Err(ResponseContractError::InvalidResponseContract(
            "response contract.properties must not be empty".to_string(),
        ));
    }

    for field in required {
        let field_name = field.as_str().ok_or_else(|| {
            ResponseContractError::InvalidResponseContract(
                "response contract.required entries must be strings".to_string(),
            )
        })?;
        if field_name.trim().is_empty() {
            return Err(ResponseContractError::InvalidResponseContract(
                "response contract.required must not contain empty names".to_string(),
            ));
        }
        if !properties.contains_key(field_name) {
            return Err(ResponseContractError::InvalidResponseContract(format!(
                "required field '{field_name}' is missing from response contract.properties"
            )));
        }
    }

    for (field_name, field_schema) in properties {
        let field_obj = field_schema.as_object().ok_or_else(|| {
            ResponseContractError::InvalidResponseContract(format!(
                "response contract.properties.{field_name} must be an object"
            ))
        })?;
        let field_type = field_obj
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                ResponseContractError::InvalidResponseContract(format!(
                    "response contract.properties.{field_name}.type is required"
                ))
            })?;

        match field_type {
            "string" | "boolean" | "integer" | "number" => {}
            other => {
                return Err(ResponseContractError::InvalidResponseContract(format!(
                    "unsupported type '{other}' for response contract property '{field_name}'"
                )));
            }
        }

        if let Some(enum_value) = field_obj.get("enum") {
            let enum_items = enum_value.as_array().ok_or_else(|| {
                ResponseContractError::InvalidResponseContract(format!(
                    "response contract.properties.{field_name}.enum must be an array"
                ))
            })?;
            if field_type != "string" {
                return Err(ResponseContractError::InvalidResponseContract(format!(
                    "enum is only supported for string property '{field_name}'"
                )));
            }
            if !enum_items.iter().all(|item| item.as_str().is_some()) {
                return Err(ResponseContractError::InvalidResponseContract(format!(
                    "response contract.properties.{field_name}.enum entries must be strings"
                )));
            }
        }
    }

    Ok(())
}

/// A structured reply, the JSON object in `text`, read against `contract`.
pub fn parse_structured_response_text(
    text: &str,
    contract: &Value,
) -> Result<Map<String, Value>, ResponseContractError> {
    validate_response_contract(contract)?;
    let parsed: Value = serde_json::from_str(text).map_err(|err| {
        ResponseContractError::InvalidStructuredResponse(format!(
            "response is not valid JSON: {err}"
        ))
    })?;
    validate_structured_response_value(&parsed, contract)
}

/// A structured reply in a text payload, read against `contract`: its inline content only.
pub fn parse_structured_response_payload(
    payload: &Value,
    contract: &Value,
) -> Result<Map<String, Value>, ResponseContractError> {
    let parsed = TextV1Payload::from_value(payload).map_err(|err| {
        ResponseContractError::InvalidStructuredResponse(format!(
            "response payload is not valid text payload: {err}"
        ))
    })?;
    let Some(content) = parsed.content.as_deref() else {
        return Err(ResponseContractError::InvalidStructuredResponse(
            "response payload uses content_ref; inline content is required for structured response parsing"
                .to_string(),
        ));
    };
    parse_structured_response_text(content, contract)
}

fn validate_structured_response_value(
    value: &Value,
    contract: &Value,
) -> Result<Map<String, Value>, ResponseContractError> {
    let response_obj = value.as_object().ok_or_else(|| {
        ResponseContractError::InvalidStructuredResponse(
            "response JSON must be an object".to_string(),
        )
    })?;
    let contract_obj = contract.as_object().ok_or_else(|| {
        ResponseContractError::InvalidResponseContract(
            "response contract must be a JSON object".to_string(),
        )
    })?;
    let required = contract_obj
        .get("required")
        .and_then(Value::as_array)
        .expect("validated required array");
    let properties = contract_obj
        .get("properties")
        .and_then(Value::as_object)
        .expect("validated properties object");

    for required_name in required {
        let field_name = required_name
            .as_str()
            .expect("validated required field name");
        if !response_obj.contains_key(field_name) {
            return Err(ResponseContractError::InvalidStructuredResponse(format!(
                "response is missing required field '{field_name}'"
            )));
        }
    }

    for field_name in response_obj.keys() {
        if !properties.contains_key(field_name) {
            return Err(ResponseContractError::InvalidStructuredResponse(format!(
                "response contains unsupported field '{field_name}'"
            )));
        }
    }

    for (field_name, field_value) in response_obj {
        let field_schema = properties
            .get(field_name)
            .and_then(Value::as_object)
            .expect("validated property schema");
        validate_field_value(field_name, field_value, field_schema)?;
    }

    Ok(response_obj.clone())
}

fn validate_field_value(
    field_name: &str,
    field_value: &Value,
    field_schema: &Map<String, Value>,
) -> Result<(), ResponseContractError> {
    let field_type = field_schema
        .get("type")
        .and_then(Value::as_str)
        .expect("validated field type");

    let type_matches = match field_type {
        "string" => field_value.is_string(),
        "boolean" => field_value.is_boolean(),
        "integer" => field_value.as_i64().is_some() || field_value.as_u64().is_some(),
        "number" => field_value.is_number(),
        _ => false,
    };
    if !type_matches {
        return Err(ResponseContractError::InvalidStructuredResponse(format!(
            "response field '{field_name}' does not match expected type '{field_type}'"
        )));
    }

    if let Some(enum_items) = field_schema.get("enum").and_then(Value::as_array) {
        let field_str = field_value.as_str().ok_or_else(|| {
            ResponseContractError::InvalidStructuredResponse(format!(
                "response field '{field_name}' must be a string to match enum"
            ))
        })?;
        if !enum_items
            .iter()
            .any(|candidate| candidate.as_str() == Some(field_str))
        {
            return Err(ResponseContractError::InvalidStructuredResponse(format!(
                "response field '{field_name}' contains unsupported enum value '{field_str}'"
            )));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_response_contract() -> Value {
        json!({
            "kind":"json_object_v1",
            "required":["success","human_message"],
            "properties":{
                "success":{"type":"boolean"},
                "human_message":{"type":"string"},
                "error_code":{"type":"string","enum":["missing_data","unknown"]}
            }
        })
    }

    #[test]
    fn set_response_envelope_keeps_the_context_and_adds_the_contract() {
        let context = set_response_envelope(
            Some(json!({"io": {"conversation": {"thread_id": "thread:x"}}})),
            sample_response_contract(),
        )
        .expect("set envelope");
        assert_eq!(context[RESPONSE_ENVELOPE_FIELD], sample_response_contract());
        assert_eq!(context["io"]["conversation"]["thread_id"], "thread:x");
        let context = set_response_envelope(None, sample_response_contract()).expect("no context");
        assert_eq!(
            context,
            json!({RESPONSE_ENVELOPE_FIELD: sample_response_contract()})
        );
    }

    #[test]
    fn set_response_envelope_rejects_non_object_meta_context() {
        let err = set_response_envelope(Some(json!("bad")), sample_response_contract())
            .expect_err("should reject non-object context");
        assert!(matches!(err, ResponseContractError::InvalidMetaContext(_)));
    }

    #[test]
    fn set_response_envelope_rejects_an_invalid_contract() {
        let err = set_response_envelope(
            None,
            json!({
                "kind": "json_object_v1",
                "required": ["ok"]
            }),
        )
        .expect_err("should reject invalid contract");
        assert!(matches!(
            err,
            ResponseContractError::InvalidResponseContract(_)
        ));
    }

    #[test]
    fn parse_structured_response_text_accepts_valid_json() {
        let parsed = parse_structured_response_text(
            r#"{"success":true,"human_message":"ok","error_code":"unknown"}"#,
            &sample_response_contract(),
        )
        .expect("valid response");
        assert_eq!(
            parsed.get("human_message").and_then(Value::as_str),
            Some("ok")
        );
    }

    #[test]
    fn parse_structured_response_text_rejects_missing_required_field() {
        let err =
            parse_structured_response_text(r#"{"success":true}"#, &sample_response_contract())
                .expect_err("missing required field");
        assert!(matches!(
            err,
            ResponseContractError::InvalidStructuredResponse(_)
        ));
    }

    #[test]
    fn parse_structured_response_text_rejects_optional_null_value() {
        let err = parse_structured_response_text(
            r#"{"success":true,"human_message":"ok","error_code":null}"#,
            &sample_response_contract(),
        )
        .expect_err("optional field present as null should fail");
        assert!(matches!(
            err,
            ResponseContractError::InvalidStructuredResponse(_)
        ));
    }

    #[test]
    fn parse_structured_response_text_rejects_unexpected_property() {
        let err = parse_structured_response_text(
            r#"{"success":true,"human_message":"ok","extra":"nope"}"#,
            &sample_response_contract(),
        )
        .expect_err("unexpected property should fail");
        assert!(matches!(
            err,
            ResponseContractError::InvalidStructuredResponse(_)
        ));
    }

    #[test]
    fn parse_structured_response_payload_reads_text_payload() {
        let payload = json!({
            "type": "text",
            "content": r#"{"success":true,"human_message":"ok"}"#,
            "attachments": []
        });
        let parsed = parse_structured_response_payload(&payload, &sample_response_contract())
            .expect("parse payload");
        assert_eq!(parsed.get("success").and_then(Value::as_bool), Some(true));
    }
}
