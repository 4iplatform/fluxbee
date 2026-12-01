//! What a node reads of its config: its fields, typed, and its credentials (docs/io/io-skeleton-v1.md
//! §3). The skeleton's own keys never reach it.

use std::collections::BTreeMap;
use std::fmt;

use anyhow::{anyhow, Result};
use serde_json::{Map, Value};

/// A credential read from SY.vault: its value's fields. Its debug output never shows them.
#[derive(Clone, PartialEq)]
pub struct Secret {
    value: Map<String, Value>,
}

impl Secret {
    /// A credential whose value is `value`.
    pub fn new(value: Map<String, Value>) -> Self {
        Self { value }
    }

    /// The text field `field` of the credential's value.
    pub fn text(&self, field: &str) -> Result<&str> {
        self.value
            .get(field)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .ok_or_else(|| anyhow!("the credential has no text field '{field}'"))
    }

    /// The field `field` of the credential's value, of any type.
    pub fn value(&self, field: &str) -> Option<&Value> {
        self.value.get(field)
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Secret(<{} fields, redacted>)", self.value.len())
    }
}

/// A channel's config, as its node reads it.
#[derive(Clone, Default)]
pub struct Config {
    fields: Map<String, Value>,
    secrets: BTreeMap<String, Secret>,
}

impl Config {
    /// The channel's part of a config (the object under its key), with the credentials read for it.
    /// Before the credentials are read (a channel's `check`), `secrets` is empty.
    pub fn new(fields: Map<String, Value>, secrets: BTreeMap<String, Secret>) -> Self {
        Self { fields, secrets }
    }

    /// The field `name`, of any type, when the config has it.
    pub fn value(&self, name: &str) -> Option<&Value> {
        self.fields.get(name).filter(|value| !value.is_null())
    }

    /// The text field `name`.
    pub fn text(&self, name: &str) -> Result<&str> {
        self.value(name)
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("the config has no text field '{name}'"))
    }

    /// The text field `name`, or `default` when the config has none.
    pub fn text_or<'a>(&'a self, name: &str, default: &'a str) -> &'a str {
        self.text(name).unwrap_or(default)
    }

    /// The number field `name`.
    pub fn number(&self, name: &str) -> Result<f64> {
        self.value(name)
            .and_then(Value::as_f64)
            .ok_or_else(|| anyhow!("the config has no number field '{name}'"))
    }

    /// The number field `name`, or `default` when the config has none.
    pub fn number_or(&self, name: &str, default: f64) -> f64 {
        self.number(name).unwrap_or(default)
    }

    /// The flag `name`.
    pub fn flag(&self, name: &str) -> Result<bool> {
        self.value(name)
            .and_then(Value::as_bool)
            .ok_or_else(|| anyhow!("the config has no flag '{name}'"))
    }

    /// The flag `name`, or `default` when the config has none.
    pub fn flag_or(&self, name: &str, default: bool) -> bool {
        self.flag(name).unwrap_or(default)
    }

    /// The list field `name`.
    pub fn list(&self, name: &str) -> Result<&[Value]> {
        self.value(name)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .ok_or_else(|| anyhow!("the config has no list field '{name}'"))
    }

    /// The object field `name`.
    pub fn object(&self, name: &str) -> Result<&Map<String, Value>> {
        self.value(name)
            .and_then(Value::as_object)
            .ok_or_else(|| anyhow!("the config has no object field '{name}'"))
    }

    /// The credential `name`, read from SY.vault.
    pub fn secret(&self, name: &str) -> Result<&Secret> {
        self.secrets
            .get(name)
            .ok_or_else(|| anyhow!("the credential '{name}' is not read"))
    }
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("fields", &self.fields)
            .field("secrets", &self.secrets)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn config() -> Config {
        let fields = json!({"room": "general", "poll_seconds": 30, "archive": true, "tags": ["a"],
                            "limits": {"max": 3}, "auth": {"type": "vault_ref"}, "gone": null});
        let mut secrets = BTreeMap::new();
        secrets.insert(
            "auth".to_string(),
            Secret::new(
                json!({"token": "s3cr3t-value"})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        );
        Config::new(fields.as_object().unwrap().clone(), secrets)
    }

    #[test]
    fn fields_are_read_by_type() {
        let config = config();
        assert_eq!(config.text("room").unwrap(), "general");
        assert_eq!(config.number("poll_seconds").unwrap(), 30.0);
        assert!(config.flag("archive").unwrap());
        assert_eq!(config.list("tags").unwrap().len(), 1);
        assert_eq!(config.object("limits").unwrap()["max"], 3);
        assert!(config.text("poll_seconds").is_err());
        assert!(config.value("gone").is_none());
    }

    #[test]
    fn defaults_cover_what_is_missing() {
        let config = config();
        assert_eq!(config.text_or("topic", "none"), "none");
        assert_eq!(config.number_or("timeout", 5.0), 5.0);
        assert!(!config.flag_or("quiet", false));
    }

    #[test]
    fn a_credential_is_read_by_its_fields_and_never_shown() {
        let config = config();
        assert_eq!(
            config.secret("auth").unwrap().text("token").unwrap(),
            "s3cr3t-value"
        );
        assert!(config.secret("auth").unwrap().text("password").is_err());
        assert!(config.secret("other").is_err());
        let shown = format!("{config:?}");
        assert!(!shown.contains("s3cr3t-value"), "{shown}");
        assert!(shown.contains("redacted"));
    }
}
