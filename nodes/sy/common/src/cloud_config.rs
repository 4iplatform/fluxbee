//! SY.cloud's configuration contract: one field, `io.edge_node`, the SY.edge it trusts for
//! Fluxbee Cloud's requests.
//!
//! **Who writes it:** normally nobody by hand. SY.admin's `publish_cloud_endpoint` records the
//! edge here before it opens the door on that edge: a CONFIG_GET, then a CONFIG_SET of the config
//! in use with `io.edge_node` set, which is also the apply (SY.cloud keeps it and trusts that edge
//! at once). The operator can read it with CONFIG_GET and change it with CONFIG_SET.
//!
//! **There is no secret field, on purpose.** The door's token is minted by SY.admin into the
//! vault; neither the operator nor this node chooses it or sees it.
//!
//! **Its defaults do not cover its work:** with no edge to trust it drops every Cloud request. So
//! a config without `io.edge_node` is taken, and leaves SY.cloud UNCONFIGURED with
//! `missing_edge_node` as its reason (`missing`, FINDINGS A-91), which its status, CONFIG_GET and
//! the answer to such a CONFIG_SET all give.

use fluxbee_sdk::managed_control_plane::ControlPlaneErrorInfo;
use serde_json::{json, Value};

use crate::config::{ConfigContract, InvalidConfig};

pub struct CloudConfig;

/// The reason SY.cloud gives while it trusts no edge (FINDINGS A-91).
pub const MISSING_EDGE_NODE: &str = "missing_edge_node";

impl ConfigContract for CloudConfig {
    fn node_kind(&self) -> &'static str {
        "SY.cloud"
    }

    fn optional_fields(&self) -> &'static [&'static str] {
        &["config.io.edge_node"]
    }

    fn notes(&self) -> &'static [&'static str] {
        &[
            "edge_node is the SY.edge this node trusts for INBOUND traffic; a message from any \
             other origin is dropped.",
            "It is normally set for you by the publish_cloud_endpoint admin action, which publishes \
             the endpoint and applies the edge it used. CONFIG_SET is the manual override.",
            "There is deliberately NO secret field: the endpoint token is minted by SY.admin into \
             the vault, and the edge only ever receives a reference to it.",
        ]
    }

    /// `io.edge_node`, when present, an SY.edge's L2 name; any other field is dropped. A blank
    /// edge is not "no edge": it is a typo that would leave the node silently dropping everything.
    fn validate_and_materialize(&self, candidate: &Value) -> Result<Value, InvalidConfig> {
        let mut io = serde_json::Map::new();
        match candidate.get("io").and_then(|io| io.get("edge_node")) {
            None | Some(Value::Null) => {}
            Some(Value::String(raw)) => {
                let edge_node = raw.trim();
                if edge_node.is_empty() {
                    return Err(InvalidConfig(
                        "io.edge_node must not be blank; omit the field to trust no edge yet"
                            .to_string(),
                    ));
                }
                if !edge_node.starts_with("SY.edge") {
                    return Err(InvalidConfig(format!(
                        "io.edge_node must be an SY.edge L2 name (got '{edge_node}')"
                    )));
                }
                io.insert("edge_node".to_string(), json!(edge_node));
            }
            Some(_) => {
                return Err(InvalidConfig("io.edge_node must be a string".to_string()));
            }
        }
        Ok(json!({ "io": Value::Object(io) }))
    }

    /// No edge to trust: SY.cloud drops every Cloud request. The reason says how the edge gets
    /// there: `publish_cloud_endpoint` records the edge it publishes on before the door, and the
    /// record is the apply (FINDINGS A-255, A-317); so does a CONFIG_SET of `io.edge_node`.
    fn missing(&self, effective: &Value) -> Option<ControlPlaneErrorInfo> {
        trusted_edge_node(Some(effective))
            .is_none()
            .then(|| ControlPlaneErrorInfo {
                code: MISSING_EDGE_NODE.to_string(),
                message: "SY.cloud trusts no SY.edge (config io.edge_node), so it drops every \
                          Cloud request. publish_cloud_endpoint publishes its channel on an edge \
                          and applies that edge here at once; or set the edge with CONFIG_SET \
                          io.edge_node (node_control_config_set)"
                    .to_string(),
            })
    }
}

/// The edge SY.cloud trusts, read from its config in use. `None` = none yet.
pub fn trusted_edge_node(effective: Option<&Value>) -> Option<String> {
    effective
        .and_then(|config| config.get("io"))
        .and_then(|io| io.get("edge_node"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_without_an_edge_is_valid_and_says_what_it_misses() {
        // No public door yet: the config is taken, and the node misses the edge.
        let out = CloudConfig
            .validate_and_materialize(&json!({}))
            .expect("a config without an edge is valid");
        assert_eq!(out, json!({"io": {}}));
        assert!(trusted_edge_node(Some(&out)).is_none());
        let missing = CloudConfig.missing(&out).expect("the edge");
        assert_eq!(missing.code, MISSING_EDGE_NODE);
    }

    #[test]
    fn takes_a_valid_edge_and_exposes_it() {
        let out = CloudConfig
            .validate_and_materialize(&json!({"io": {"edge_node": " SY.edge@ingress1 "}}))
            .expect("valid edge");
        assert_eq!(
            trusted_edge_node(Some(&out)).as_deref(),
            Some("SY.edge@ingress1"),
            "the whitespace is trimmed"
        );
        assert_eq!(CloudConfig.missing(&out), None);
    }

    #[test]
    fn a_blank_edge_is_an_error_not_a_silence() {
        // This is what separates "I have no door yet" from "I mistyped it". Without this check, a
        // typo would leave the node dropping ALL inbound traffic without saying why.
        let err = CloudConfig
            .validate_and_materialize(&json!({"io": {"edge_node": "   "}}))
            .expect_err("a blank edge has to fail");
        assert!(format!("{err}").contains("blank"), "{err}");
    }

    #[test]
    fn the_edge_has_to_be_an_sy_edge() {
        for edge in [json!("IO.api@motherbee"), json!(7)] {
            let err = CloudConfig
                .validate_and_materialize(&json!({"io": {"edge_node": edge}}))
                .expect_err("only an SY.edge can be the door");
            assert_eq!(err.code(), "invalid_config");
        }
    }

    /// The contract has one field, and accepts NO secret: SY.admin mints the token into the vault
    /// and nobody else chooses it. Anything else sent is dropped, never carried.
    #[test]
    fn the_contract_has_one_field_and_no_secret() {
        assert_eq!(CloudConfig.optional_fields(), ["config.io.edge_node"]);
        let out = CloudConfig
            .validate_and_materialize(&json!({
                "io": {"edge_node": "SY.edge@ingress1", "secret": "x", "inbound_family": "user"},
                "tenant_id": "tnt:00000000-0000-0000-0000-000000000001",
            }))
            .expect("valid");
        assert_eq!(out, json!({"io": {"edge_node": "SY.edge@ingress1"}}));
    }
}
