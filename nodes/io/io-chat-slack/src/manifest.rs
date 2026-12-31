//! The app's definition and what a person does with it (docs/io/io-slack-v1.md §12.14, point 5).
//! One app serves a workspace: each ED of it is a member whose own Slack account authorized the
//! app. The node owns the definition and says it in its status while it has no credential or Slack
//! refused it. Whoever makes the app adds the two addresses that are not the node's to say: the
//! events' Request URL, which is the connection's door, and a redirect URL of its own. The
//! permissions a member's token has to hold are the definition's: one text.

use io_skeleton::serde_json::{self, json, Map, Value};

/// The definition: no bot and no agent view, the events by HTTP, and the permissions of what
/// comes later (channels, group DMs) asked from the start, so that nobody authorizes twice.
const DEFINITION: &str = include_str!("manifest.json");
/// Where the definition lists the permissions of a member's token.
const SCOPES: &str = "/oauth_config/scopes/user";

/// What a person does with the definition, in order. Fluxbee Cloud does the same by itself.
const STEPS: [&str; 4] = [
    "Make the app once for a workspace, from this definition, with two addresses added: as the \
     events' Request URL, the address of this connection's door, which the deployment's read \
     (cd_get) shows beside this node; and, as a redirect URL, the page of whoever trades an \
     authorization's code for its token. An app the workspace already has for its Digital \
     Executives is used as it is: every ED of a workspace authorizes the same app.",
    "From the ED's own Slack account, a member of the workspace, authorize the app with the \
     definition's permissions, and give the token Slack gives that account (xoxp-...) as \
     user_token.",
    "Give the app's Signing Secret, from its Basic Information page, as signing_secret: with it \
     the node tells Slack's calls from any other.",
    "An authorization revoked, or an account deactivated and active again, is authorized again \
     from the ED's account: give its new token. The node sees either within 15 minutes.",
];

/// What a person has to do for the node to connect: `{manifest, steps}`. The same for every ED
/// of a workspace: the app is the workspace's, and it carries no ED's name.
pub fn setup() -> Map<String, Value> {
    let mut setup = Map::new();
    setup.insert("manifest".to_string(), manifest());
    setup.insert("steps".to_string(), json!(STEPS));
    setup
}

/// The definition.
pub fn manifest() -> Value {
    serde_json::from_str(DEFINITION).unwrap_or(Value::Null)
}

/// The permissions the definition asks of a member's token.
pub fn scopes() -> Vec<String> {
    manifest()
        .pointer(SCOPES)
        .and_then(Value::as_array)
        .map(|scopes| {
            scopes
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The definition's permissions a token lacks, by what Slack says it holds: `held`, the
/// `x-oauth-scopes` of an answer, its permissions between commas.
pub fn missing(held: &str) -> Vec<String> {
    let held: Vec<&str> = held.split(',').map(str::trim).collect();
    scopes()
        .into_iter()
        .filter(|scope| !held.contains(&scope.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Slack's lengths: an app's name and its short description.
    const NAME_MAX: usize = 35;
    const DESCRIPTION_MAX: usize = 140;

    fn list(manifest: &Value, pointer: &str) -> Vec<String> {
        manifest
            .pointer(pointer)
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn the_definition_is_one_apps_for_a_workspace_with_no_bot_and_no_socket() {
        let manifest = manifest();
        let text = |pointer: &str| {
            manifest
                .pointer(pointer)
                .and_then(Value::as_str)
                .unwrap_or_default()
        };
        assert_eq!(text("/display_information/name"), "Digital Executives");
        assert!(text("/display_information/name").chars().count() <= NAME_MAX);
        let description = text("/display_information/description");
        assert!(!description.is_empty() && description.chars().count() <= DESCRIPTION_MAX);
        // No bot user, no agent view, no App Home: the ED is a member, not an app.
        assert!(manifest.get("features").is_none());
        assert!(manifest.pointer("/oauth_config/scopes/bot").is_none());
        assert!(manifest
            .pointer("/settings/event_subscriptions/bot_events")
            .is_none());
        assert_eq!(manifest["settings"]["socket_mode_enabled"], false);
        assert_eq!(manifest["settings"]["token_rotation_enabled"], false);
        // The two addresses are not the node's to say.
        assert!(manifest
            .pointer("/settings/event_subscriptions/request_url")
            .is_none());
        assert!(manifest.pointer("/oauth_config/redirect_urls").is_none());
        assert_eq!(
            list(&manifest, "/settings/event_subscriptions/user_events"),
            [
                "message.im",
                "message.mpim",
                "message.channels",
                "message.groups"
            ]
        );
    }

    #[test]
    fn the_definition_asks_a_members_permissions_for_dms_channels_people_and_files() {
        let mut scopes = scopes();
        scopes.sort();
        assert_eq!(
            scopes,
            [
                "channels:history",
                "channels:read",
                "chat:write",
                "files:read",
                "files:write",
                "groups:history",
                "groups:read",
                "im:history",
                "im:read",
                "im:write",
                "mpim:history",
                "mpim:read",
                "mpim:write",
                "reactions:write",
                "users:read",
                "users:read.email",
            ]
        );
    }

    #[test]
    fn a_token_short_of_the_definition_is_told_by_what_it_lacks() {
        // As Slack says them: between commas, with a permission of its own (`identify`) too.
        let whole = format!("identify,{}", scopes().join(","));
        assert!(missing(&whole).is_empty(), "{:?}", missing(&whole));
        let spaced = scopes().join(", ");
        assert!(missing(&spaced).is_empty(), "{:?}", missing(&spaced));
        // Authorized before DMs' history and files were asked: each one lacking is named.
        let short: Vec<String> = scopes()
            .into_iter()
            .filter(|scope| scope != "im:history" && scope != "files:write")
            .collect();
        assert_eq!(missing(&short.join(",")), ["im:history", "files:write"]);
        // A name that holds another's is not it.
        assert!(missing("users:read.email").contains(&"users:read".to_string()));
        assert!(missing("mpim:history").contains(&"im:history".to_string()));
        assert_eq!(missing("").len(), scopes().len());
    }

    #[test]
    fn the_setup_holds_the_definition_and_the_steps_by_hand() {
        let setup = setup();
        assert_eq!(
            setup["manifest"]["display_information"]["name"],
            "Digital Executives"
        );
        let steps = setup["steps"].as_array().expect("steps");
        assert_eq!(steps.len(), STEPS.len());
        let says = |words: &str| {
            steps
                .iter()
                .any(|step| step.as_str().is_some_and(|step| step.contains(words)))
        };
        assert!(says("Request URL") && says("user_token") && says("signing_secret"));
        // Nothing of the app the node was before.
        assert!(!says("bot") && !says("xapp-") && !says("connections:write"));
    }
}
