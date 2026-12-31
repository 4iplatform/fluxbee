//! The shared door (docs/edge-ingress-spec-v6.md §18): one public address of the edge that a
//! provider calls for a whole channel, and that hands each call to every IO node of the channel.
//!
//! What a provider needs of that address is data the channel's IO node declares in its contract,
//! never a provider's name in the edge: the one call that proves the address answers (its
//! greeting) and the request headers a node needs to check a call's signature. This module is that
//! declaration, with its bounds. It lives here because three sides have to agree on it and ship in
//! different crates: the IO skeleton declares it, SY.admin reads it from a running node and builds
//! the edge's row, and SY.edge checks the row it takes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// At most this many fields say "this call is the greeting".
pub const DOOR_MAX_WHEN: usize = 4;
/// At most this many request headers are handed inward.
pub const DOOR_MAX_HEADERS: usize = 8;
/// The longest name of a field or a header, and the longest value of a `when` field.
pub const DOOR_MAX_NAME: usize = 64;
/// The longest channel name.
pub const DOOR_MAX_CHANNEL: usize = 32;
/// Headers a door never hands inward, whatever a contract declares.
pub const DOOR_REFUSED_HEADERS: [&str; 3] = ["authorization", "cookie", "host"];

/// The vault namespace of a door's two entries, both named by the door's channel and its edge's
/// hive, never by the door's key: SY.vault's change notice names a key to every node (FINDINGS
/// A-567). Reserved from Fluxbee Cloud and from the admin API's reads and writes.
pub const DOOR_VAULT_KEY_PREFIX: &str = "edge_door_";

/// Where a greeting carries its fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GreetingIn {
    /// The address's query.
    Query,
    /// The top level of a JSON body.
    Body,
}

/// The one call a provider makes to prove a door's address answers. Meta's `hub.challenge` and
/// Slack's `url_verification` are both this, with their data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoorGreeting {
    /// Its HTTP method, `GET` or `POST`.
    pub method: String,
    /// Where its fields are read.
    #[serde(rename = "in")]
    pub place: GreetingIn,
    /// The fields that say "this call is the greeting": each holds exactly this value.
    pub when: BTreeMap<String, String>,
    /// The field whose value is the answer.
    pub give_back: String,
    /// The field whose value has to equal the door's token, when the provider sends one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

/// What a channel's IO node declares for its door: `reach.door` of its contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoorDeclaration {
    pub greeting: DoorGreeting,
    /// The request headers handed inward, by name, lower case. No other header goes in.
    #[serde(default)]
    pub headers: Vec<String>,
}

impl DoorDeclaration {
    /// The declaration within its bounds (§18.3).
    pub fn validate(&self) -> Result<(), String> {
        validate_declaration(&self.greeting, &self.headers)
    }
}

/// A field's or a header's name as a door may declare it: ASCII letters, digits, `.`, `_`, `-`.
fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= DOOR_MAX_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// A greeting and the headers handed inward, within the bounds of §18.3. SY.admin checks them when
/// it builds a door's row and the edge when it takes it: the same check.
pub fn validate_declaration(greeting: &DoorGreeting, headers: &[String]) -> Result<(), String> {
    let method = greeting.method.trim();
    let is_post = method.eq_ignore_ascii_case("POST");
    if !is_post && !method.eq_ignore_ascii_case("GET") {
        return Err(format!(
            "a door's greeting is a GET or a POST, got '{method}'"
        ));
    }
    if greeting.place == GreetingIn::Body && !is_post {
        return Err("a greeting whose fields ride in the body is a POST".to_string());
    }
    if greeting.when.is_empty() || greeting.when.len() > DOOR_MAX_WHEN {
        return Err(format!(
            "a door's greeting names 1 to {DOOR_MAX_WHEN} fields in `when`"
        ));
    }
    for (name, value) in &greeting.when {
        if !name_ok(name) || value.is_empty() || value.len() > DOOR_MAX_NAME {
            return Err(format!("a door's greeting field is not valid: '{name}'"));
        }
    }
    if !name_ok(&greeting.give_back) {
        return Err("a door's greeting names no valid field to give back".to_string());
    }
    if let Some(token_field) = &greeting.token {
        if !name_ok(token_field) {
            return Err("a door's greeting names no valid token field".to_string());
        }
    }
    if headers.len() > DOOR_MAX_HEADERS {
        return Err(format!(
            "a door hands at most {DOOR_MAX_HEADERS} headers inward"
        ));
    }
    for name in headers {
        if !name_ok(name)
            || name.bytes().any(|b| b.is_ascii_uppercase())
            || DOOR_REFUSED_HEADERS.contains(&name.as_str())
        {
            return Err(format!("a door cannot hand the header '{name}' inward"));
        }
    }
    Ok(())
}

/// The methods a door takes: POST for its calls, and its greeting's.
pub fn door_methods(greeting: &DoorGreeting) -> Vec<String> {
    let mut methods = vec!["POST".to_string()];
    if !greeting.method.trim().eq_ignore_ascii_case("POST") {
        methods.push(greeting.method.trim().to_ascii_uppercase());
    }
    methods
}

/// Whether `channel` is a channel's name, the middle of its nodes' names (`slack` for the nodes
/// named `IO.slack.*`): lower-case letters, digits and `-`, at most 32.
pub fn channel_name_ok(channel: &str) -> bool {
    !channel.is_empty()
        && channel.len() <= DOOR_MAX_CHANNEL
        && channel
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The L2 pattern of the nodes a channel's door hands a call to: every node of the channel, in
/// every hive.
pub fn door_pattern(channel: &str) -> String {
    format!("IO.{channel}.*@*")
}

/// Whether the node named `name` (`IO.slack.ed33nqduod@worker1`, or without its hive) is one of
/// `channel`'s.
pub fn node_is_of_channel(name: &str, channel: &str) -> bool {
    name.strip_prefix("IO.")
        .and_then(|rest| rest.strip_prefix(channel))
        .is_some_and(|rest| rest.starts_with('.') && rest.len() > 1)
}

/// The vault key of a door's key, the unguessable part of its address: SY.admin's own entry, so a
/// door asked for again keeps its address, an edge reinstalled included.
pub fn door_key_vault_key(channel: &str, edge_hive: &str) -> String {
    format!("{DOOR_VAULT_KEY_PREFIX}key:{channel}:{edge_hive}")
}

/// The vault key of a door's greeting token: the edge's entry, read by the edge alone.
pub fn door_token_vault_key(channel: &str, edge_hive: &str) -> String {
    format!("{DOOR_VAULT_KEY_PREFIX}token:{channel}:{edge_hive}")
}

/// What a node's contract (`CONFIG_GET`'s `contract`) declares for a shared door: the family of a
/// call and the door's data. An error says what is missing, in words an operator reads.
pub fn declared_in(contract: &Value) -> Result<(String, DoorDeclaration), String> {
    let reach = contract
        .get("reach")
        .ok_or_else(|| "its contract says nothing of how it is reached".to_string())?;
    if reach.get("kind").and_then(Value::as_str) != Some("called_in") {
        return Err("its channel is not called in: it has no use for a door".to_string());
    }
    let family = reach
        .get("family")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|family| !family.is_empty())
        .ok_or_else(|| "its contract names no family for a call".to_string())?
        .to_string();
    let door = reach
        .get("door")
        .filter(|door| !door.is_null())
        .ok_or_else(|| "its contract declares no door".to_string())?;
    let declaration: DoorDeclaration = serde_json::from_value(door.clone())
        .map_err(|err| format!("the door its contract declares cannot be read: {err}"))?;
    declaration.validate()?;
    Ok((family, declaration))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn slack() -> Value {
        json!({
            "greeting": {
                "method": "POST",
                "in": "body",
                "when": {"type": "url_verification"},
                "give_back": "challenge",
            },
            "headers": ["x-slack-signature", "x-slack-request-timestamp"],
        })
    }

    fn meta() -> Value {
        json!({
            "greeting": {
                "method": "GET",
                "in": "query",
                "when": {"hub.mode": "subscribe"},
                "give_back": "hub.challenge",
                "token": "hub.verify_token",
            },
            "headers": ["x-hub-signature-256"],
        })
    }

    fn declaration(door: Value) -> DoorDeclaration {
        serde_json::from_value(door).expect("a declaration")
    }

    #[test]
    fn the_two_known_shapes_are_within_the_bounds() {
        assert!(declaration(slack()).validate().is_ok());
        assert!(declaration(meta()).validate().is_ok());
        assert_eq!(door_methods(&declaration(slack()).greeting), vec!["POST"]);
        assert_eq!(
            door_methods(&declaration(meta()).greeting),
            vec!["POST", "GET"]
        );
    }

    #[test]
    fn a_declaration_out_of_its_bounds_is_refused() {
        fn broken(change: impl Fn(&mut DoorDeclaration)) -> bool {
            let mut door = declaration(meta());
            change(&mut door);
            door.validate().is_err()
        }
        assert!(broken(|door| door.greeting.method = "PUT".into()));
        assert!(broken(|door| door.greeting.place = GreetingIn::Body));
        assert!(broken(|door| door.greeting.when.clear()));
        assert!(broken(|door| {
            for n in 0..DOOR_MAX_WHEN {
                door.greeting.when.insert(format!("f{n}"), "v".into());
            }
        }));
        assert!(broken(|door| {
            door.greeting.when.insert("f".into(), String::new());
        }));
        assert!(broken(|door| door.greeting.give_back = "a b".into()));
        assert!(broken(|door| door.greeting.token = Some(String::new())));
        assert!(broken(
            |door| door.greeting.give_back = "x".repeat(DOOR_MAX_NAME + 1)
        ));
        for refused in ["authorization", "cookie", "host", "X-Hub", "bad name", ""] {
            assert!(
                broken(|door| door.headers = vec![refused.to_string()]),
                "{refused}"
            );
        }
        assert!(broken(|door| {
            door.headers = (0..=DOOR_MAX_HEADERS).map(|n| format!("x-h{n}")).collect()
        }));
        // A field the declaration does not know is refused: a typo never opens half a door.
        let mut odd = meta();
        odd["greeting"]["give_bak"] = json!("x");
        assert!(serde_json::from_value::<DoorDeclaration>(odd).is_err());
    }

    #[test]
    fn a_contract_says_its_family_and_its_door() {
        let contract = json!({
            "channel": "slack",
            "reach": {"kind": "called_in", "family": "io.slack.inbound.v1", "door": slack()},
        });
        let (family, door) = declared_in(&contract).expect("a door");
        assert_eq!(family, "io.slack.inbound.v1");
        assert_eq!(door, declaration(slack()));

        let refused = |contract: Value| declared_in(&contract).expect_err("no door");
        assert!(refused(json!({})).contains("how it is reached"));
        assert!(refused(json!({"reach": {"kind": "dials_out"}})).contains("not called in"));
        assert!(
            refused(json!({"reach": {"kind": "called_in", "door": slack()}})).contains("no family")
        );
        assert!(
            refused(json!({"reach": {"kind": "called_in", "family": "io.x.inbound.v1"}}))
                .contains("declares no door")
        );
        assert!(refused(
            json!({"reach": {"kind": "called_in", "family": "io.x.inbound.v1", "door": null}})
        )
        .contains("declares no door"));
        let mut out_of_bounds = slack();
        out_of_bounds["headers"] = json!(["cookie"]);
        assert!(refused(json!({
            "reach": {"kind": "called_in", "family": "io.x.inbound.v1", "door": out_of_bounds}
        }))
        .contains("cookie"));
    }

    #[test]
    fn a_channel_names_its_nodes_its_pattern_and_its_vault_entries() {
        for good in ["slack", "wapp", "email-imap", "x1"] {
            assert!(channel_name_ok(good), "{good}");
        }
        let long = "x".repeat(DOOR_MAX_CHANNEL + 1);
        for bad in ["", "Slack", "sl ack", "a.b", "a*", "a@b", long.as_str()] {
            assert!(!channel_name_ok(bad), "{bad}");
        }
        assert_eq!(door_pattern("slack"), "IO.slack.*@*");
        assert!(node_is_of_channel("IO.slack.ed33nqduod@worker1", "slack"));
        assert!(node_is_of_channel("IO.slack.ed33nqduod", "slack"));
        assert!(!node_is_of_channel(
            "IO.slackbot.ed33nqduod@worker1",
            "slack"
        ));
        assert!(!node_is_of_channel("IO.slack@worker1", "slack"));
        assert!(!node_is_of_channel("IO.slack.", "slack"));
        assert!(!node_is_of_channel("AI.slack.x@worker1", "slack"));
        let key = door_key_vault_key("slack", "ingress1");
        let token = door_token_vault_key("slack", "ingress1");
        assert_eq!(key, "edge_door_key:slack:ingress1");
        assert_eq!(token, "edge_door_token:slack:ingress1");
        for name in [&key, &token] {
            assert!(crate::vault::vault_key_is_valid(name), "{name}");
            assert!(name.starts_with(DOOR_VAULT_KEY_PREFIX));
        }
    }
}
