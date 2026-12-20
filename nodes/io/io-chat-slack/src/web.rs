//! Slack's Web API, as much as the node calls in stage 1 (docs/io/io-slack-v1.md §3): `auth.test`
//! with the bot's token, who the app is in its workspace; and `apps.connections.open` with the
//! app-level token, the address of a new Socket Mode connection.

use std::time::Duration;

use io_skeleton::anyhow;
use io_skeleton::serde_json::Value;

/// Slack's Web API.
const API: &str = "https://slack.com/api/";
/// A call's time, past which Slack counts as not reached.
const CALL_TIME: Duration = Duration::from_secs(20);

/// Slack's errors that refuse a token. Only a person mends them (a new token, the app installed or
/// made again), so the node waits for a new credential (docs/io/io-skeleton-v1.md row 5).
const REFUSED: &[&str] = &[
    "not_authed",
    "invalid_auth",
    "account_inactive",
    "token_revoked",
    "token_expired",
    "no_permission",
    "missing_scope",
    "not_allowed_token_type",
    "team_access_not_granted",
    "ekm_access_denied",
    "org_login_required",
];

/// The two tokens of the app's credential.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    /// The bot's (`xoxb-`), for the Web API.
    Bot,
    /// The app-level token (`xapp-`), for Socket Mode.
    App,
}

impl Token {
    fn name(self) -> &'static str {
        match self {
            Token::Bot => "bot token",
            Token::App => "app-level token",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Token::Bot => "xoxb-",
            Token::App => "xapp-",
        }
    }
}

/// Whether `value` is of `token`'s kind by its prefix. Two tokens given the other way round are
/// said so (it happened in stage 0).
pub fn shape(token: Token, value: &str) -> Result<(), String> {
    let other = match token {
        Token::Bot => Token::App,
        Token::App => Token::Bot,
    };
    if value.is_empty() {
        return Err(format!(
            "the credential holds no {}: give the app's two tokens",
            token.name()
        ));
    }
    if value.starts_with(token.prefix()) {
        return Ok(());
    }
    if value.starts_with(other.prefix()) {
        return Err(format!(
            "the {} is an {} ({}...): the two were given the other way round",
            token.name(),
            other.name(),
            other.prefix()
        ));
    }
    Err(format!(
        "the {} does not begin with {}: it is not one",
        token.name(),
        token.prefix()
    ))
}

/// Who the app is in its workspace, as `auth.test` says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Whoami {
    pub team_id: String,
    /// The workspace's name.
    pub team: String,
    /// The app's bot user.
    pub user_id: String,
}

impl Whoami {
    /// The node's address in Slack: its workspace and its bot user (§2, item 12). The skeleton makes
    /// the node's ICH from it, and identity holds it as the ED's own identifier.
    pub fn address(&self) -> String {
        format!("{}/{}", self.team_id, self.user_id)
    }
}

/// Why a call gave nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// Slack refused the token: a person mends it.
    Refused(String),
    /// Slack was not reached, or failed: tried again later.
    Unreachable(String),
}

/// The Web API's client.
#[derive(Clone)]
pub struct Web {
    http: reqwest::Client,
}

impl Web {
    pub fn new() -> anyhow::Result<Self> {
        let http = reqwest::Client::builder().timeout(CALL_TIME).build()?;
        Ok(Self { http })
    }

    /// Who the app is (`auth.test`, with the bot's token).
    pub async fn auth_test(&self, bot_token: &str) -> Result<Whoami, Trouble> {
        let answer = self.call("auth.test", Token::Bot, bot_token).await?;
        whoami(&answer)
    }

    /// A new Socket Mode connection's address (`apps.connections.open`, with the app-level token).
    /// It carries a ticket: it is never logged.
    pub async fn open_connection(&self, app_token: &str) -> Result<String, Trouble> {
        let answer = self
            .call("apps.connections.open", Token::App, app_token)
            .await?;
        answer["url"]
            .as_str()
            .filter(|url| url.starts_with("wss://"))
            .map(str::to_string)
            .ok_or_else(|| {
                Trouble::Unreachable("apps.connections.open gave no wss:// address".to_string())
            })
    }

    async fn call(&self, method: &str, token: Token, value: &str) -> Result<Value, Trouble> {
        let response = self
            .http
            .post(format!("{API}{method}"))
            .bearer_auth(value)
            .send()
            .await
            .map_err(|error| Trouble::Unreachable(format!("{method}: {error}")))?;
        let status = response.status();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(Trouble::Unreachable(format!(
                "{method}: Slack asks to wait (HTTP 429)"
            )));
        }
        let answer: Value = response
            .json()
            .await
            .map_err(|error| Trouble::Unreachable(format!("{method}: HTTP {status}: {error}")))?;
        verdict(method, token, answer)
    }
}

/// What Slack's answer says: `ok`, or its `error`, a refused token or not.
fn verdict(method: &str, token: Token, answer: Value) -> Result<Value, Trouble> {
    if answer["ok"].as_bool() == Some(true) {
        return Ok(answer);
    }
    let error = answer["error"].as_str().unwrap_or("no error named");
    if REFUSED.contains(&error) {
        return Err(Trouble::Refused(refused(token, error)));
    }
    Err(Trouble::Unreachable(format!("{method}: {error}")))
}

/// A refused token, in words a person acts on.
fn refused(token: Token, error: &str) -> String {
    let what = match error {
        "account_inactive" => "the app was deleted, or its workspace closed: make the app again",
        "token_revoked" => {
            "the app was uninstalled from its workspace: install it again and give its new bot token"
        }
        "not_allowed_token_type" => {
            "it is not of its kind: the two tokens may be given the other way round"
        }
        "missing_scope" | "no_permission" => {
            "the app lacks a permission: make it again from its definition"
        }
        _ => "Slack does not take it",
    };
    format!("Slack refused the {} ({error}): {what}", token.name())
}

/// `auth.test`'s answer, read.
fn whoami(answer: &Value) -> Result<Whoami, Trouble> {
    let text = |name: &str| {
        answer[name]
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    match (text("team_id"), text("user_id")) {
        (Some(team_id), Some(user_id)) => Ok(Whoami {
            team_id,
            team: text("team").unwrap_or_else(|| "its workspace".to_string()),
            user_id,
        }),
        _ => Err(Trouble::Unreachable(
            "auth.test named no workspace or no user".to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use io_skeleton::serde_json::json;

    #[test]
    fn a_token_is_told_by_its_prefix_and_two_swapped_are_said_so() {
        assert_eq!(shape(Token::Bot, "xoxb-1-2-abc"), Ok(()));
        assert_eq!(shape(Token::App, "xapp-1-A-2-abc"), Ok(()));
        let swapped = shape(Token::Bot, "xapp-1-A-2-abc").expect_err("swapped");
        assert!(swapped.contains("other way round"), "{swapped}");
        let other = shape(Token::App, "secret").expect_err("not one");
        assert!(other.contains("does not begin with xapp-"), "{other}");
        assert!(!other.contains("secret"), "a token is never said: {other}");
        let none = shape(Token::Bot, "").expect_err("none");
        assert!(none.contains("holds no bot token"), "{none}");
    }

    #[test]
    fn a_refused_token_waits_for_a_person_and_any_other_error_is_tried_again() {
        let ok = json!({"ok": true, "team_id": "T1"});
        assert_eq!(verdict("auth.test", Token::Bot, ok.clone()), Ok(ok));
        match verdict(
            "auth.test",
            Token::Bot,
            json!({"ok": false, "error": "token_revoked"}),
        ) {
            Err(Trouble::Refused(why)) => {
                assert!(
                    why.contains("bot token") && why.contains("uninstalled"),
                    "{why}"
                )
            }
            other => panic!("refused: {other:?}"),
        }
        match verdict(
            "apps.connections.open",
            Token::App,
            json!({"ok": false, "error": "invalid_auth"}),
        ) {
            Err(Trouble::Refused(why)) => assert!(why.contains("app-level token"), "{why}"),
            other => panic!("refused: {other:?}"),
        }
        assert_eq!(
            verdict(
                "auth.test",
                Token::Bot,
                json!({"ok": false, "error": "internal_error"})
            ),
            Err(Trouble::Unreachable(
                "auth.test: internal_error".to_string()
            ))
        );
    }

    #[test]
    fn auth_test_gives_the_workspace_and_the_bot_whose_address_stays_in_the_node() {
        let me = whoami(&json!({"ok": true, "team_id": "T0123", "team": "Fluxbee",
                                "user_id": "U0456", "bot_id": "B0789"}))
        .expect("whoami");
        assert_eq!(me.team, "Fluxbee");
        assert_eq!(me.address(), "T0123/U0456");
        assert!(matches!(
            whoami(&json!({"ok": true, "team_id": "T0123"})),
            Err(Trouble::Unreachable(_))
        ));
    }
}
