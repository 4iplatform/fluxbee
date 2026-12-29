//! A channel's contract: its name, its config's key, its fields and credentials, and how its events
//! reach it (docs/io/io-skeleton-v1.md §3), and the check of a config against it (§4, row 3).

use serde_json::{Map, Value};

/// The longest channel name identity keeps: its shared memory holds a channel's type in 32 bytes.
pub const CHANNEL_NAME_MAX_CHARS: usize = 31;
/// The keys of a config that belong to the skeleton, never to a channel.
pub const SKELETON_KEYS: [&str; 2] = ["io", "identity"];
/// The keys the orchestrator stamps on every config.
pub const STAMPED_KEYS: [&str; 2] = ["_system", "tenant_id"];
/// The longest wait for identity a config may set, in milliseconds.
pub const IDENTITY_TIMEOUT_MAX_MS: u64 = 60_000;
/// The shortest silence that closes a writer's window, in seconds: how long after a writer's last
/// message, with no other of theirs in that conversation, what they wrote goes as one (the
/// operator, 2026-12-16).
pub const SILENCE_MIN_S: u64 = 5;
/// The longest silence, in seconds.
pub const SILENCE_MAX_S: u64 = 30;
/// The silence when the config sets none, in seconds.
pub const SILENCE_DEFAULT_S: u64 = 10;
/// The longest a window stays open from its first message, in seconds, however its writer goes on
/// writing: what it holds goes then, and the next message opens another. No config changes it.
pub const WINDOW_MAX_S: u64 = 60;

/// The type of a field in a channel's config.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A text that is not blank.
    Text,
    /// A number.
    Number,
    /// Yes or no.
    Flag,
    /// A list.
    List,
    /// An object.
    Object,
}

impl Kind {
    /// The type's name, as a config's error names it.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Number => "number",
            Kind::Flag => "flag",
            Kind::List => "list",
            Kind::Object => "object",
        }
    }

    fn matches(self, value: &Value) -> bool {
        match self {
            Kind::Text => value.as_str().is_some_and(|text| !text.trim().is_empty()),
            Kind::Number => value.is_number(),
            Kind::Flag => value.is_boolean(),
            Kind::List => value.is_array(),
            Kind::Object => value.is_object(),
        }
    }
}

/// A field of a channel's config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub kind: Kind,
    pub required: bool,
}

/// A credential of a channel: a field of its config that names a secret in SY.vault, of this
/// resource type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credential {
    pub name: String,
    pub resource_type: String,
}

/// How a channel's events reach its node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// The node connects to the channel, and reports its connection.
    DialsOut,
    /// The channel calls the node through SY.edge, with messages of this family.
    CalledIn { family: String },
}

/// How a channel's messages arrive (docs/io/io-skeleton-v1-stage-2.md §2): the channel's nature,
/// declared once in its contract, never a config's choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrives {
    /// In pieces, as people write in a chat: a writer's messages in one conversation wait in a
    /// window until the writer is silent for `io.silence_seconds`, then go as one.
    InPieces,
    /// Whole, as a mail: each arrival goes alone, at once.
    Whole,
}

impl Arrives {
    /// Its name, as the contract's payload shows it.
    pub fn as_str(self) -> &'static str {
        match self {
            Arrives::InPieces => "in_pieces",
            Arrives::Whole => "whole",
        }
    }
}

/// What a config failed, with the code a `CONFIG_SET`'s answer names.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {message}")]
pub struct ConfigError {
    pub code: &'static str,
    pub message: String,
}

impl ConfigError {
    /// A config the contract refuses.
    pub fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: "invalid_config",
            message: message.into(),
        }
    }
}

/// A channel's contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contract {
    channel: String,
    key: String,
    fields: Vec<Field>,
    credentials: Vec<Credential>,
    reach: Reach,
    arrives: Arrives,
    finds_by: Option<String>,
}

impl Contract {
    /// A contract for the channel `channel` (`meta.ich`'s scheme and identity's channel type), whose
    /// config lives under `key`. It dials out until `called_in` says otherwise, and its messages
    /// arrive in pieces until `whole_messages` says otherwise.
    pub fn new(channel: &str, key: &str) -> Self {
        Self {
            channel: channel.to_string(),
            key: key.to_string(),
            fields: Vec::new(),
            credentials: Vec::new(),
            reach: Reach::DialsOut,
            arrives: Arrives::InPieces,
            finds_by: None,
        }
    }

    /// A required field.
    pub fn field(mut self, name: &str, kind: Kind) -> Self {
        self.fields.push(Field {
            name: name.to_string(),
            kind,
            required: true,
        });
        self
    }

    /// An optional field.
    pub fn optional(mut self, name: &str, kind: Kind) -> Self {
        self.fields.push(Field {
            name: name.to_string(),
            kind,
            required: false,
        });
        self
    }

    /// A credential: the field `name` names a secret in SY.vault of the resource type
    /// `resource_type`.
    pub fn secret(mut self, name: &str, resource_type: &str) -> Self {
        self.credentials.push(Credential {
            name: name.to_string(),
            resource_type: resource_type.to_string(),
        });
        self
    }

    /// The node connects to its channel, and reports its connection.
    pub fn dials_out(mut self) -> Self {
        self.reach = Reach::DialsOut;
        self
    }

    /// The channel calls the node through SY.edge, with messages of the family
    /// `io.<channel>.inbound.v1`.
    pub fn called_in(mut self) -> Self {
        self.reach = Reach::CalledIn {
            family: format!("io.{}.inbound.v1", self.channel),
        };
        self
    }

    /// The channel's messages arrive whole, as a mail does: each goes alone, at once, with no
    /// window, and the config has no `io.silence_seconds`.
    pub fn whole_messages(mut self) -> Self {
        self.arrives = Arrives::Whole;
        self
    }

    /// The channel finds its people by an identifier of one more type, `id_type` as SY.identity
    /// names a medium (`email`), besides its own addresses: when the node the config names writes
    /// first to a person the node has no address of, the skeleton asks the channel who they are by
    /// their identifiers of that type (`Channel::find`, docs/io/io-skeleton-v1-stage-2.md §4). A
    /// channel that declares none is never asked.
    pub fn finds_people_by(mut self, id_type: &str) -> Self {
        self.finds_by = Some(id_type.to_string());
        self
    }

    pub fn channel(&self) -> &str {
        &self.channel
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn fields(&self) -> &[Field] {
        &self.fields
    }

    pub fn credentials(&self) -> &[Credential] {
        &self.credentials
    }

    pub fn reach(&self) -> &Reach {
        &self.reach
    }

    pub fn arrives(&self) -> Arrives {
        self.arrives
    }

    /// The type of identifier the channel finds its people by, besides its own, when it declares
    /// one (`finds_people_by`).
    pub fn finds_by(&self) -> Option<&str> {
        self.finds_by.as_deref()
    }

    /// Whether the node reports a connection of its own: it does when it dials out.
    pub fn reports_connection(&self) -> bool {
        matches!(self.reach, Reach::DialsOut)
    }

    /// The contract's own mistakes, a developer's: none for a contract the skeleton can run.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let channel_ok = !self.channel.is_empty()
            && self.channel.chars().count() <= CHANNEL_NAME_MAX_CHARS
            && self
                .channel
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !channel_ok {
            problems.push(format!(
                "the channel's name '{}' must be 1 to {CHANNEL_NAME_MAX_CHARS} lowercase letters, digits or '-'",
                self.channel
            ));
        }
        let key_ok = self
            .key
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase())
            && self
                .key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !key_ok {
            problems.push(format!(
                "the config's key '{}' must start with a lowercase letter and hold lowercase letters, digits or '_'",
                self.key
            ));
        }
        if SKELETON_KEYS.contains(&self.key.as_str()) || STAMPED_KEYS.contains(&self.key.as_str()) {
            problems.push(format!(
                "the config's key '{}' belongs to the skeleton or the orchestrator",
                self.key
            ));
        }
        let mut names: Vec<&str> = self
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .collect();
        names.extend(
            self.credentials
                .iter()
                .map(|credential| credential.name.as_str()),
        );
        for (index, name) in names.iter().enumerate() {
            if name.is_empty() {
                problems.push("a field has no name".to_string());
            } else if names[..index].contains(name) {
                problems.push(format!("the field '{name}' is named twice"));
            }
        }
        for credential in &self.credentials {
            if credential.resource_type.trim().is_empty() {
                problems.push(format!(
                    "the credential '{}' names no vault resource type",
                    credential.name
                ));
            }
        }
        if let Some(id_type) = &self.finds_by {
            // A medium's type, as identity names one: the same shape as a channel's name.
            let type_ok = !id_type.is_empty()
                && id_type.chars().count() <= CHANNEL_NAME_MAX_CHARS
                && id_type
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            if !type_ok {
                problems.push(format!(
                    "the type '{id_type}' the channel finds its people by must be 1 to {CHANNEL_NAME_MAX_CHARS} lowercase letters, digits or '-'"
                ));
            } else if *id_type == self.channel {
                problems.push(format!(
                    "the channel finds its people by '{id_type}', its own type: a person's address in the channel is found already"
                ));
            }
        }
        problems
    }

    /// Checks a whole config: the channel's part against the contract, and the skeleton's keys. The
    /// orchestrator's stamped keys pass.
    pub fn check_config(&self, config: &Value) -> Result<(), ConfigError> {
        let object = config
            .as_object()
            .ok_or_else(|| ConfigError::invalid("the config must be an object"))?;
        for key in object.keys() {
            let known = key == &self.key
                || SKELETON_KEYS.contains(&key.as_str())
                || STAMPED_KEYS.contains(&key.as_str());
            if !known {
                return Err(ConfigError::invalid(format!(
                    "the config's key '{key}' is unknown: the channel's fields live under '{}'",
                    self.key
                )));
            }
        }
        self.check_channel_part(object.get(&self.key))?;
        check_io(object.get("io"), self.arrives)?;
        check_identity(object.get("identity"))?;
        Ok(())
    }

    fn check_channel_part(&self, part: Option<&Value>) -> Result<(), ConfigError> {
        let empty = Map::new();
        let part = match part {
            None => &empty,
            Some(value) => value
                .as_object()
                .ok_or_else(|| ConfigError::invalid(format!("'{}' must be an object", self.key)))?,
        };
        for name in part.keys() {
            let known = self.fields.iter().any(|field| &field.name == name)
                || self
                    .credentials
                    .iter()
                    .any(|credential| &credential.name == name);
            if !known {
                return Err(ConfigError::invalid(format!(
                    "'{}.{name}' is not a field of this channel",
                    self.key
                )));
            }
        }
        for field in &self.fields {
            match part.get(&field.name) {
                None | Some(Value::Null) if field.required => {
                    return Err(ConfigError::invalid(format!(
                        "'{}.{}' is required",
                        self.key, field.name
                    )));
                }
                None | Some(Value::Null) => {}
                Some(value) if !field.kind.matches(value) => {
                    return Err(ConfigError::invalid(format!(
                        "'{}.{}' must be a {}",
                        self.key,
                        field.name,
                        field.kind.as_str()
                    )));
                }
                Some(_) => {}
            }
        }
        for credential in &self.credentials {
            check_vault_ref(&self.key, credential, part.get(&credential.name))?;
        }
        Ok(())
    }
}

/// A credential's field: `{"type": "vault_ref", "resource_type": <the contract's>, "key": <its key>}`.
fn check_vault_ref(
    key: &str,
    credential: &Credential,
    value: Option<&Value>,
) -> Result<(), ConfigError> {
    let path = format!("{key}.{}", credential.name);
    let object = value
        .and_then(Value::as_object)
        .ok_or_else(|| ConfigError::invalid(format!("'{path}' is required: a vault_ref")))?;
    if object.get("type").and_then(Value::as_str) != Some("vault_ref") {
        return Err(ConfigError::invalid(format!(
            "'{path}.type' must be 'vault_ref'"
        )));
    }
    if object.get("resource_type").and_then(Value::as_str)
        != Some(credential.resource_type.as_str())
    {
        return Err(ConfigError::invalid(format!(
            "'{path}.resource_type' must be '{}'",
            credential.resource_type
        )));
    }
    if object
        .get("key")
        .and_then(Value::as_str)
        .is_none_or(|vault_key| vault_key.trim().is_empty())
    {
        return Err(ConfigError::invalid(format!(
            "'{path}.key' must name the secret's key in SY.vault"
        )));
    }
    if let Some(extra) = object
        .keys()
        .find(|name| !["type", "resource_type", "key"].contains(&name.as_str()))
    {
        return Err(ConfigError::invalid(format!(
            "'{path}.{extra}' is unknown: a vault_ref holds type, resource_type and key"
        )));
    }
    Ok(())
}

/// Whether `name` is a node's full name, `<name>@<hive>`, as the router stamps it on what a node
/// sends: `io.dst_node` is compared with that name (stage 2 §5), so one without its hive would never
/// match, and the IO would send for no one.
fn is_full_node_name(name: &str) -> bool {
    !name.chars().any(char::is_whitespace)
        && name
            .split_once('@')
            .is_some_and(|(node, hive)| !node.is_empty() && !hive.is_empty() && !hive.contains('@'))
}

/// The skeleton's `io` keys: `dst_node`, `person_ilk` and, for a channel whose messages arrive in
/// pieces, `silence_seconds`. An IO has no frontdesk of its own: the router sends a writer
/// without an identity there, by its policy (the operator, 2026-12-01).
fn check_io(io: Option<&Value>, arrives: Arrives) -> Result<(), ConfigError> {
    let Some(io) = io else { return Ok(()) };
    let io = io
        .as_object()
        .ok_or_else(|| ConfigError::invalid("'io' must be an object"))?;
    for (name, value) in io {
        match name.as_str() {
            "dst_node" => {
                if !value.as_str().is_some_and(is_full_node_name) {
                    return Err(ConfigError::invalid(
                        "'io.dst_node' must be a node's full name, <name>@<hive>",
                    ));
                }
            }
            "silence_seconds" if arrives == Arrives::InPieces => {
                let ok = value
                    .as_u64()
                    .is_some_and(|s| (SILENCE_MIN_S..=SILENCE_MAX_S).contains(&s));
                if !ok {
                    return Err(ConfigError::invalid(format!(
                        "'io.silence_seconds' must be a whole number from {SILENCE_MIN_S} to {SILENCE_MAX_S}"
                    )));
                }
            }
            "person_ilk" => {
                if !value
                    .as_str()
                    .is_some_and(|ilk| ilk.starts_with("ilk:") && ilk.len() > 4)
                {
                    return Err(ConfigError::invalid(
                        "'io.person_ilk' must be an ILK ('ilk:<uuid>')",
                    ));
                }
            }
            other => {
                return Err(ConfigError::invalid(format!("'io.{other}' is unknown")));
            }
        }
    }
    Ok(())
}

/// The skeleton's `identity` keys: `timeout_ms`. Which node answers identity never comes from a
/// config (FINDINGS A-350).
fn check_identity(identity: Option<&Value>) -> Result<(), ConfigError> {
    let Some(identity) = identity else {
        return Ok(());
    };
    let identity = identity
        .as_object()
        .ok_or_else(|| ConfigError::invalid("'identity' must be an object"))?;
    for (name, value) in identity {
        match name.as_str() {
            "timeout_ms" => {
                let ok = value
                    .as_u64()
                    .is_some_and(|ms| (1..=IDENTITY_TIMEOUT_MAX_MS).contains(&ms));
                if !ok {
                    return Err(ConfigError::invalid(format!(
                        "'identity.timeout_ms' must be a whole number from 1 to {IDENTITY_TIMEOUT_MAX_MS}"
                    )));
                }
            }
            "target" => {
                return Err(ConfigError::invalid(
                    "'identity.target' is not a config key: the identity an IO answers to is the system's (FINDINGS A-350)",
                ));
            }
            other => {
                return Err(ConfigError::invalid(format!(
                    "'identity.{other}' is unknown"
                )));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn chat() -> Contract {
        Contract::new("chat", "chat")
            .field("room", Kind::Text)
            .optional("poll_seconds", Kind::Number)
            .secret("auth", "chat")
    }

    fn good() -> Value {
        json!({
            "chat": {
                "room": "general",
                "auth": {"type": "vault_ref", "resource_type": "chat", "key": "chat-token"}
            },
            "io": {"dst_node": "AI.sales@motherbee", "silence_seconds": 20},
            "identity": {"timeout_ms": 5000},
            "_system": {"config_version": 3},
            "tenant_id": "tnt:1"
        })
    }

    #[test]
    fn a_sound_contract_has_no_problems() {
        assert!(chat().problems().is_empty());
        assert!(chat().called_in().problems().is_empty());
    }

    #[test]
    fn a_called_in_contract_names_its_family() {
        assert_eq!(
            chat().called_in().reach(),
            &Reach::CalledIn {
                family: "io.chat.inbound.v1".to_string()
            }
        );
        assert!(chat().reports_connection());
        assert!(!chat().called_in().reports_connection());
    }

    #[test]
    fn a_contract_with_mistakes_names_each() {
        let bad = Contract::new("Chat Service", "io")
            .field("room", Kind::Text)
            .secret("room", "");
        let problems = bad.problems();
        assert_eq!(problems.len(), 4, "{problems:?}");
        let long = Contract::new(&"a".repeat(CHANNEL_NAME_MAX_CHARS + 1), "chat");
        assert_eq!(long.problems().len(), 1);
    }

    #[test]
    fn a_channel_may_find_its_people_by_one_more_type_of_identifier() {
        assert_eq!(chat().finds_by(), None);
        let finds = chat().finds_people_by("email");
        assert_eq!(finds.finds_by(), Some("email"));
        assert!(finds.problems().is_empty(), "{:?}", finds.problems());
        // Its own type is found already, and a type is named as identity names a medium.
        let long = "a".repeat(CHANNEL_NAME_MAX_CHARS + 1);
        for wrong in ["chat", "", "E mail", long.as_str()] {
            let problems = chat().finds_people_by(wrong).problems();
            assert_eq!(problems.len(), 1, "{wrong:?}: {problems:?}");
            assert!(problems[0].contains("finds its people by"), "{problems:?}");
        }
    }

    #[test]
    fn a_good_config_passes() {
        chat().check_config(&good()).expect("good config");
    }

    #[test]
    fn the_channel_part_is_checked_by_type() {
        let mut config = good();
        config["chat"]["poll_seconds"] = json!("ten");
        let err = chat().check_config(&config).unwrap_err();
        assert_eq!(err.code, "invalid_config");
        assert!(err.message.contains("chat.poll_seconds"), "{err}");

        let mut config = good();
        config["chat"]["room"] = json!("  ");
        assert!(chat().check_config(&config).is_err());

        let mut config = good();
        config["chat"].as_object_mut().unwrap().remove("room");
        assert!(chat()
            .check_config(&config)
            .unwrap_err()
            .message
            .contains("required"));

        let mut config = good();
        config["chat"]["colour"] = json!("blue");
        assert!(chat().check_config(&config).is_err());
    }

    #[test]
    fn a_credential_must_be_a_vault_ref_of_its_type() {
        for bad in [
            json!("plain-token"),
            json!({"type": "inline", "resource_type": "chat", "key": "k"}),
            json!({"type": "vault_ref", "resource_type": "slack", "key": "k"}),
            json!({"type": "vault_ref", "resource_type": "chat", "key": " "}),
            json!({"type": "vault_ref", "resource_type": "chat", "key": "k", "value": "x"}),
        ] {
            let mut config = good();
            config["chat"]["auth"] = bad.clone();
            assert!(chat().check_config(&config).is_err(), "{bad}");
        }
        let mut config = good();
        config["chat"].as_object_mut().unwrap().remove("auth");
        assert!(chat().check_config(&config).is_err());
    }

    #[test]
    fn unknown_keys_are_refused() {
        let mut config = good();
        config["slack"] = json!({});
        assert!(chat().check_config(&config).is_err());
        for (key, value) in [
            ("io", json!({"workspace_id": "T1"})),
            ("io", json!({"frontdesk": {"enabled": true}})),
            ("io", json!({"person_ilk": "person-1"})),
            ("io", json!({"silence_seconds": 4})),
            ("io", json!({"silence_seconds": 31})),
            // The fixed window of 2026-12-01 is gone with its key.
            ("io", json!({"consolidate_seconds": 60})),
            ("identity", json!({"timeout_ms": 0})),
            (
                "identity",
                json!({"timeout_ms": IDENTITY_TIMEOUT_MAX_MS + 1}),
            ),
            ("identity", json!({"retries": 3})),
        ] {
            let mut config = good();
            config[key] = value.clone();
            assert!(chat().check_config(&config).is_err(), "{key}: {value}");
        }
    }

    #[test]
    fn a_whole_channel_has_no_window_in_its_config() {
        assert_eq!(chat().arrives(), Arrives::InPieces);
        let mail = chat().whole_messages();
        assert_eq!(mail.arrives(), Arrives::Whole);
        assert!(mail.problems().is_empty());

        let err = mail.check_config(&good()).unwrap_err();
        assert_eq!(err.code, "invalid_config");
        assert!(
            err.message.contains("'io.silence_seconds' is unknown"),
            "{err}"
        );

        let mut config = good();
        config["io"] = json!({"dst_node": "AI.sales@motherbee"});
        mail.check_config(&config)
            .expect("a whole channel's config");
    }

    #[test]
    fn the_destination_is_a_nodes_full_name() {
        for name in ["AI.sales@motherbee", "AI.ed4qm7k2xa@worker1"] {
            let mut config = good();
            config["io"] = json!({"dst_node": name});
            chat().check_config(&config).expect(name);
        }
        for name in [
            json!("AI.sales"),
            json!("AI.sales@"),
            json!("@motherbee"),
            json!("AI.sales@mother@bee"),
            json!(" AI.sales@motherbee"),
            json!(""),
            json!(7),
        ] {
            let mut config = good();
            config["io"] = json!({"dst_node": name});
            let err = chat().check_config(&config).unwrap_err();
            assert!(err.message.contains("<name>@<hive>"), "{name}: {err}");
        }
    }

    #[test]
    fn the_answering_identity_never_comes_from_a_config() {
        let mut config = good();
        config["identity"] = json!({"target": "SY.identity@elsewhere"});
        let err = chat().check_config(&config).unwrap_err();
        assert!(err.message.contains("A-350"), "{err}");
    }

    #[test]
    fn a_contract_with_no_fields_takes_a_config_without_its_key() {
        let bare = Contract::new("echo", "echo").called_in();
        bare.check_config(&json!({"tenant_id": "tnt:1"}))
            .expect("bare config");
        assert!(bare.check_config(&json!(["not", "an", "object"])).is_err());
    }
}
