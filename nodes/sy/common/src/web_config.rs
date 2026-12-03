//! SY.web's configuration contract: no field.
//!
//! SY.web serves the exposures SY.admin pushes, and nothing about that is the operator's to
//! choose (docs/io-web-v2.md §6, §12.2; docs/io-web-v2-stage-2-1.md §1, §5.5):
//!
//! - **the port** is the shared constant `fluxbee_sdk::mesh::IO_WEB_PORT`, the one the edge dials;
//! - **the TLS material** is the motherbee's mesh leaf, at its fixed path;
//! - **who may connect** is the hive registry's connected ingress, never a list in a config;
//! - **the exposures and the keys that sign their links and sessions** come by SY.admin's push
//!   (`IO_WEB_EXPOSURES`), never by config: only Cloud asks for an exposure, through SY.cloud and
//!   SY.admin, and a config is open to more than Cloud.
//!
//! **A field under `io` is refused**, so an operator who sets one learns at once that it does
//! nothing, instead of reading it back as applied. Keys outside `io` are not carried into the
//! config in use, as in SY.blob and SY.cloud. With no config, SY.web is CONFIGURED on its
//! defaults.

use serde_json::{json, Value};

use crate::config::{ConfigContract, InvalidConfig};

pub struct WebConfig;

impl ConfigContract for WebConfig {
    fn node_kind(&self) -> &'static str {
        "SY.web"
    }

    fn optional_fields(&self) -> &'static [&'static str] {
        &[]
    }

    fn notes(&self) -> &'static [&'static str] {
        &[
            "SY.web has no configurable field: any io.* field is refused.",
            "Its port is the shared constant IO_WEB_PORT (9200), which the edge dials; its TLS \
             certificate is the motherbee's mesh leaf; it admits only a hive the registry lists as \
             a connected ingress. None of them is config.",
            "There is deliberately NO secret field: the keys come by SY.admin's push, never by \
             config (docs/io-web-v2.md §12.2: Cloud alone).",
        ]
    }

    fn validate_and_materialize(&self, candidate: &Value) -> Result<Value, InvalidConfig> {
        match candidate.get("io") {
            None | Some(Value::Null) => {}
            Some(Value::Object(io)) if io.is_empty() => {}
            Some(Value::Object(io)) => {
                let fields: Vec<String> = io.keys().map(|key| format!("io.{key}")).collect();
                return Err(InvalidConfig(format!(
                    "SY.web has no configurable field; refused: {}",
                    fields.join(", ")
                )));
            }
            Some(_) => return Err(InvalidConfig("io must be an object".to_string())),
        }
        Ok(json!({ "io": {} }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_without_fields_is_valid_and_materializes_the_defaults() {
        for candidate in [json!({}), json!({"io": {}}), json!({"io": null})] {
            let out = WebConfig
                .validate_and_materialize(&candidate)
                .unwrap_or_else(|err| panic!("{candidate}: {err}"));
            assert_eq!(out, json!({"io": {}}), "{candidate}");
            assert_eq!(WebConfig.missing(&out), None, "{candidate}");
        }
        assert!(WebConfig.optional_fields().is_empty());
    }

    /// A field under `io` is refused, never dropped: SY.web has none, and an operator who sets one
    /// must not read it back as applied.
    #[test]
    fn every_io_field_is_refused_by_name() {
        let err = WebConfig
            .validate_and_materialize(&json!({"io": {"port": 9300, "secret": "x"}}))
            .expect_err("SY.web has no field");
        let message = err.to_string();
        assert_eq!(err.code(), "invalid_config");
        assert!(
            message.contains("io.port") && message.contains("io.secret"),
            "{message}"
        );

        let err = WebConfig
            .validate_and_materialize(&json!({"io": "x"}))
            .expect_err("io must be an object");
        assert!(err.to_string().contains("object"), "{err}");
    }
}
