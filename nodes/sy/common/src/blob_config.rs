//! SY.blob's configuration contract: two optional fields, `io.max_bytes` and `io.admin_hive`.
//!
//! SY.blob is a CURATOR: it takes already-authorized commands from SY.admin, curates bytes into
//! `public/` and keeps a local publication ledger. Its roots (`blob_root`, `public_root`,
//! `ledger_path`) are fixed system paths, not config. What an operator may tune:
//!
//! - **`max_bytes`**: the largest blob it publishes (a policy limit); its default without one;
//! - **`admin_hive`**: the hive of the SY.admin whose commands it takes, the local one without one.
//!
//! **There is no secret field, on purpose:** SY.blob mints and stores no tokens; access to a
//! public artifact is the edge's row's (the capability in the URL), not this node's.
//!
//! **Its defaults cover everything it does**, so with no config it is CONFIGURED on them.

use serde_json::{json, Value};

use crate::config::{ConfigContract, InvalidConfig};

pub struct BlobConfig;

impl ConfigContract for BlobConfig {
    fn node_kind(&self) -> &'static str {
        "SY.blob"
    }

    fn optional_fields(&self) -> &'static [&'static str] {
        &["config.io.admin_hive", "config.io.max_bytes"]
    }

    fn notes(&self) -> &'static [&'static str] {
        &[
            "SY.blob is a curator: it takes already-authorized commands from SY.admin, curates \
             bytes into public/, and keeps a local publication/refcount ledger.",
            "The blob roots and ledger path are FIXED system paths, NOT operator config. \
             admin_hive defaults to the local hive.",
            "There is deliberately NO secret field: SY.blob mints and stores no tokens; \
             public-artifact access is governed by the edge allowlist row (the capability lives in \
             the URL).",
        ]
    }

    /// `io.admin_hive`, when present, a hive id that is not blank; `io.max_bytes`, when present,
    /// an integer above 0 (0 would refuse every publish). Any other field is dropped.
    fn validate_and_materialize(&self, candidate: &Value) -> Result<Value, InvalidConfig> {
        let io = candidate.get("io");
        let mut io_out = serde_json::Map::new();

        match io.and_then(|io| io.get("admin_hive")) {
            None | Some(Value::Null) => {}
            Some(Value::String(raw)) => {
                let admin_hive = raw.trim();
                if admin_hive.is_empty() {
                    return Err(InvalidConfig(
                        "io.admin_hive must not be blank; omit the field to use the local hive"
                            .to_string(),
                    ));
                }
                io_out.insert("admin_hive".to_string(), json!(admin_hive));
            }
            Some(_) => {
                return Err(InvalidConfig("io.admin_hive must be a string".to_string()));
            }
        }

        match io.and_then(|io| io.get("max_bytes")) {
            None | Some(Value::Null) => {}
            Some(value) => {
                let max_bytes = value.as_u64().ok_or_else(|| {
                    InvalidConfig("io.max_bytes must be a non-negative integer".to_string())
                })?;
                if max_bytes == 0 {
                    return Err(InvalidConfig(
                        "io.max_bytes must be > 0 (0 would reject every publish); omit to use the \
                         default"
                            .to_string(),
                    ));
                }
                io_out.insert("max_bytes".to_string(), json!(max_bytes));
            }
        }

        Ok(json!({ "io": Value::Object(io_out) }))
    }
}

/// The hive of the SY.admin SY.blob takes commands from, read from its config in use. `None` =
/// the local one.
pub fn configured_admin_hive(effective: Option<&Value>) -> Option<String> {
    effective
        .and_then(|config| config.get("io"))
        .and_then(|io| io.get("admin_hive"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

/// The largest blob SY.blob publishes, read from its config in use. `None` = the default.
pub fn configured_max_bytes(effective: Option<&Value>) -> Option<u64> {
    effective
        .and_then(|config| config.get("io"))
        .and_then(|io| io.get("max_bytes"))
        .and_then(Value::as_u64)
        .filter(|max_bytes| *max_bytes > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curator_without_config_runs_on_its_defaults() {
        let out = BlobConfig
            .validate_and_materialize(&json!({}))
            .expect("a config without fields is valid");
        assert_eq!(out, json!({"io": {}}));
        assert!(configured_admin_hive(Some(&out)).is_none());
        assert!(configured_max_bytes(Some(&out)).is_none());
        assert_eq!(
            BlobConfig.missing(&out),
            None,
            "its defaults cover its work"
        );
    }

    #[test]
    fn takes_max_bytes_and_admin_hive_and_exposes_them() {
        let out = BlobConfig
            .validate_and_materialize(
                &json!({"io": {"max_bytes": 1048576, "admin_hive": " motherbee "}}),
            )
            .expect("valid config");
        assert_eq!(configured_max_bytes(Some(&out)), Some(1_048_576));
        assert_eq!(
            configured_admin_hive(Some(&out)).as_deref(),
            Some("motherbee"),
            "the whitespace is trimmed"
        );
    }

    #[test]
    fn a_zero_max_bytes_is_an_error_not_a_silence() {
        let err = BlobConfig
            .validate_and_materialize(&json!({"io": {"max_bytes": 0}}))
            .expect_err("a cap of 0 would reject EVERY publish");
        assert!(format!("{err}").contains("> 0"), "{err}");
        assert!(BlobConfig
            .validate_and_materialize(&json!({"io": {"max_bytes": "1024"}}))
            .is_err());
    }

    #[test]
    fn a_blank_admin_hive_is_an_error() {
        let err = BlobConfig
            .validate_and_materialize(&json!({"io": {"admin_hive": "   "}}))
            .expect_err("a blank admin_hive has to fail");
        assert!(format!("{err}").contains("blank"), "{err}");
    }

    /// The contract accepts NO secret: SY.blob mints and stores no tokens. Anything else sent is
    /// dropped, never carried.
    #[test]
    fn the_contract_has_no_secret_field() {
        for field in BlobConfig.optional_fields() {
            let lower = field.to_ascii_lowercase();
            assert!(
                !lower.contains("secret") && !lower.contains("token") && !lower.contains("api_key"),
                "the SY.blob contract must not have secret fields: {field}"
            );
        }
        let out = BlobConfig
            .validate_and_materialize(&json!({"io": {"max_bytes": 1024, "secret": "x"}}))
            .expect("valid");
        assert_eq!(out, json!({"io": {"max_bytes": 1024}}));
    }
}
