//! Tenant AI spending controls (A-569). Storage owns the counters. Identity distributes
//! only the permission to start a model call. The clock checks the copy's freshness,
//! never the tenant's credit.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::identity::DEFAULT_ROOT_TENANT_ID;

pub const MSG_USAGE_LIMIT: &str = "USAGE_LIMIT";
pub const MSG_USAGE_LIMIT_RESPONSE: &str = "USAGE_LIMIT_RESPONSE";
pub const MSG_TNT_SET_AI_ACCESS: &str = "TNT_SET_AI_ACCESS";
pub const MSG_TNT_SET_AI_ACCESS_RESPONSE: &str = "TNT_SET_AI_ACCESS_RESPONSE";
pub const ACCESS_REFRESH_SECS: u64 = 10;
pub const ACCESS_MAX_AGE_MS: u64 = 30_000;
const CLOCK_SKEW_MS: u64 = 2_000;

/// Admin to Storage. A write is identified by the pair (tenant_id, operation_id).
/// Cloud must keep that id across retries, including after a lost answer.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageLimitRequest {
    pub op: String,
    pub tenant_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_tokens: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<i64>,
}

fn check_tenant(id: &str) -> Result<(), String> {
    let canonical = id
        .strip_prefix("tnt:")
        .and_then(|s| uuid::Uuid::parse_str(s).ok())
        .is_some_and(|uuid| id == format!("tnt:{uuid}"));
    if !canonical || id == DEFAULT_ROOT_TENANT_ID {
        return Err("expected a canonical non-root tenant_id".into());
    }
    Ok(())
}

impl UsageLimitRequest {
    /// The tenant always comes from the envelope. Reject even nulls and duplicate
    /// sources of authority rather than losing them in an Option during decoding.
    pub fn parse(op: &str, tenant_id: &str, params: &Value) -> Result<Self, String> {
        let mut fields = params
            .as_object()
            .ok_or("params must be an object")?
            .clone();
        if fields.iter().any(|(key, value)| {
            value.is_null() || !matches!(key.as_str(), "operation_id" | "limit_tokens" | "tokens")
        }) {
            return Err("unexpected or null usage limit parameter".into());
        }
        fields.insert("op".into(), Value::from(op));
        fields.insert("tenant_id".into(), Value::from(tenant_id));
        let request: Self = serde_json::from_value(Value::Object(fields))
            .map_err(|_| "expected a string operation_id and integer token counts")?;
        request.validate()?;
        Ok(request)
    }

    pub fn validate(&self) -> Result<(), String> {
        check_tenant(&self.tenant_id)?;
        if self.op == "get_usage_limit" {
            return if self.operation_id.is_none()
                && self.limit_tokens.is_none()
                && self.tokens.is_none()
            {
                Ok(())
            } else {
                Err("get_usage_limit takes no parameters".into())
            };
        }
        let id = self.operation_id.as_deref().unwrap_or_default();
        if !(1..=128).contains(&id.len())
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
        {
            return Err(
                "operation_id must contain 1 to 128 ASCII letters, digits, '-', '_', '.' or ':'"
                    .into(),
            );
        }
        match (self.op.as_str(), self.limit_tokens, self.tokens) {
            ("set_usage_limit", Some(0..), None)
            | ("reset_usage", None, Some(1..))
            | ("remove_usage_limit", None, None) => Ok(()),
            _ => Err("invalid usage limit operation or token parameters".into()),
        }
    }
}

/// Complete permission set from Storage. Omission means unlimited only in a valid snapshot.
/// The revision orders policy changes. The timestamp orders refreshes of the same policy.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageAccessSnapshot {
    pub revision: u64,
    pub issued_at_ms: u64,
    /// Each limited tenant maps to its blocked flag.
    pub limited: BTreeMap<String, bool>,
}

impl UsageAccessSnapshot {
    pub fn validate(&self) -> Result<(), String> {
        if self.issued_at_ms == 0 || self.issued_at_ms >= (1 << 48) {
            return Err("invalid access timestamp".into());
        }
        self.limited.keys().try_for_each(|id| check_tenant(id))
    }

    pub fn is_fresh(&self, now_ms: u64) -> bool {
        access_is_fresh(self.issued_at_ms, now_ms)
    }
}

pub fn access_is_fresh(issued_at_ms: u64, now_ms: u64) -> bool {
    issued_at_ms != 0
        && issued_at_ms <= now_ms.saturating_add(CLOCK_SKEW_MS)
        && now_ms.saturating_sub(issued_at_ms) < ACCESS_MAX_AGE_MS
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AiAccess {
    Unlimited,
    Allowed,
    Blocked,
    Unavailable,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const TENANT: &str = "tnt:90000000-0000-0000-0000-000000000001";

    #[test]
    fn a_load_is_positive_and_distinct_from_setting_zero_or_removing() {
        for (op, params) in [
            ("get_usage_limit", json!({})),
            (
                "set_usage_limit",
                json!({"operation_id":"a-1","limit_tokens":0}),
            ),
            ("reset_usage", json!({"operation_id":"b:1","tokens":42})),
            ("remove_usage_limit", json!({"operation_id":"c.2"})),
        ] {
            let request = UsageLimitRequest::parse(op, TENANT, &params).unwrap();
            let wire = serde_json::to_value(&request).unwrap();
            assert_eq!(request, serde_json::from_value(wire).unwrap());
            assert!(UsageLimitRequest::parse(op, DEFAULT_ROOT_TENANT_ID, &params).is_err());
        }
    }

    #[test]
    fn cannot_replace_the_envelope_or_pass_a_calendar_or_invalid_amount() {
        for params in [
            json!({"tokens":1}),
            json!({"operation_id":"","tokens":1}),
            json!({"operation_id":"a b","tokens":1}),
            json!({"operation_id":"x".repeat(129),"tokens":1}),
            json!({"operation_id":"a","tokens":0}),
            json!({"operation_id":"a","tokens":-1}),
            json!({"operation_id":"a","tokens":1.1}),
            json!({"operation_id":"a","tokens":u64::MAX}),
            json!({"operation_id":"a","tokens":2,"period_end":"never"}),
            json!({"operation_id":"a","tokens":2,"tenant_id":TENANT}),
            json!({"operation_id":"a","tokens":2,"op":"get_usage_limit"}),
            json!({"operation_id":"a","tokens":2,"limit_tokens":null}),
            json!({"operation_id":"a","tokens":2,"limit_tokens":3}),
        ] {
            assert!(UsageLimitRequest::parse("reset_usage", TENANT, &params).is_err());
        }
        assert!(UsageLimitRequest::parse("get_usage_limit", "tnt:bad", &json!({})).is_err());
    }

    #[test]
    fn freshness_is_independent_of_local_heartbeat() {
        assert!(!access_is_fresh(0, 1));
        assert!(access_is_fresh(100_000, 98_000));
        assert!(!access_is_fresh(100_000, 97_999));
        assert!(access_is_fresh(100_000, 129_999));
        assert!(!access_is_fresh(100_000, 130_000));
    }
}
