//! The app's definition and what a person does with it (docs/io/io-slack-v1.md §2, item 10). The
//! node owns them and says them in its status while it has no tokens or Slack refused them; Fluxbee
//! Cloud makes the link from the definition and guides the person.

use io_skeleton::serde_json::{self, json, Map, Value};

/// v1's definition: an agent app on Socket Mode, the permissions of what comes later asked from the
/// start, and the Tasks tab off (§2, items 4 and 10; made live from it in stage 0).
const DEFINITION: &str = include_str!("manifest.json");
/// Slack's lengths: an app's name, its bot's name, an agent's description (§3).
const NAME_MAX: usize = 35;
const BOT_NAME_MAX: usize = 80;
const AGENT_DESCRIPTION_MAX: usize = 300;
/// The app's name while identity gives none.
const NO_NAME: &str = "Digital Executive";

/// What a person does with the definition, in order (§2, item 10).
const STEPS: [&str; 5] = [
    "Open the link with an account of the company that stays, or add a second collaborator to the \
     app: Slack makes the app from this definition and installs it in the workspace, and it \
     uninstalls an app when its last collaborator leaves.",
    "Copy the Bot User OAuth Token (xoxb-...) from the app's OAuth & Permissions page.",
    "In the app's Basic Information, App-Level Tokens, generate a token with the scope \
     connections:write, and copy it (xapp-...).",
    "Give both to Fluxbee: the bot token as bot_token, the app-level token as app_token. The ED \
     connects by itself.",
    "An app uninstalled is installed again from its page, and its bot token changes: give the new \
     one. An app deleted is made again from the link.",
];

/// What a person has to do for the app to connect: `{manifest, steps}`, with the name of the ED
/// it is for (`person`), as identity has it.
pub fn setup(person: Option<&str>) -> Map<String, Value> {
    let mut setup = Map::new();
    setup.insert("manifest".to_string(), manifest(person));
    setup.insert("steps".to_string(), json!(STEPS));
    setup
}

/// The definition, with the ED's name.
pub fn manifest(person: Option<&str>) -> Value {
    let name = person
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(NO_NAME);
    let Ok(mut manifest) = serde_json::from_str::<Value>(DEFINITION) else {
        return Value::Null;
    };
    manifest["display_information"]["name"] = json!(cut(name, NAME_MAX));
    manifest["features"]["bot_user"]["display_name"] = json!(cut(name, BOT_NAME_MAX));
    let description = format!(
        "{name}, a Digital Executive: write to {name} in a direct message, or mention {name} in a \
         channel {name} was invited to."
    );
    manifest["features"]["agent_view"]["agent_description"] =
        json!(cut(&description, AGENT_DESCRIPTION_MAX));
    manifest
}

/// `text`'s first `max` characters.
fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_definition_carries_the_eds_name_within_slacks_lengths() {
        let manifest = manifest(Some("  Laura Gómez "));
        assert_eq!(manifest["display_information"]["name"], "Laura Gómez");
        assert_eq!(
            manifest["features"]["bot_user"]["display_name"],
            "Laura Gómez"
        );
        let description = manifest["features"]["agent_view"]["agent_description"]
            .as_str()
            .expect("a description");
        assert!(description.starts_with("Laura Gómez, a Digital Executive"));

        let long = "A".repeat(400);
        let manifest = super::manifest(Some(&long));
        let length = |pointer: &str| {
            manifest
                .pointer(pointer)
                .and_then(Value::as_str)
                .map_or(0, |text| text.chars().count())
        };
        assert_eq!(length("/display_information/name"), NAME_MAX);
        assert_eq!(length("/features/bot_user/display_name"), BOT_NAME_MAX);
        assert_eq!(
            length("/features/agent_view/agent_description"),
            AGENT_DESCRIPTION_MAX
        );
    }

    #[test]
    fn with_no_name_the_app_is_a_digital_executive() {
        for person in [None, Some(""), Some("   ")] {
            assert_eq!(
                manifest(person)["display_information"]["name"],
                "Digital Executive"
            );
        }
    }

    #[test]
    fn the_definition_is_v1s_agent_app_on_socket_mode() {
        let manifest = manifest(None);
        assert_eq!(manifest["settings"]["socket_mode_enabled"], true);
        assert_eq!(manifest["settings"]["token_rotation_enabled"], false);
        assert_eq!(
            manifest["features"]["app_home"]["agent_tasks_enabled"],
            false
        );
        let has = |pointer: &str, value: &str| {
            manifest
                .pointer(pointer)
                .and_then(Value::as_array)
                .is_some_and(|list| list.iter().any(|item| item == value))
        };
        for scope in [
            "chat:write",
            "im:history",
            "app_mentions:read",
            "files:write",
        ] {
            assert!(has("/oauth_config/scopes/bot", scope), "{scope}");
        }
        for event in [
            "message.im",
            "app_mention",
            "app_uninstalled",
            "tokens_revoked",
        ] {
            assert!(
                has("/settings/event_subscriptions/bot_events", event),
                "{event}"
            );
        }
    }

    #[test]
    fn the_setup_holds_the_definition_and_the_steps() {
        let setup = setup(Some("Laura"));
        assert_eq!(setup["manifest"]["display_information"]["name"], "Laura");
        let steps = setup["steps"].as_array().expect("steps");
        assert_eq!(steps.len(), STEPS.len());
        assert!(steps.iter().any(|step| step
            .as_str()
            .is_some_and(|step| step.contains("connections:write"))));
    }
}
