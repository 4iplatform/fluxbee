//! Slack's Web API, as much as the node calls (docs/io/io-slack-v1.md §3, §9): `auth.test` with the
//! bot's token, who the app is in its workspace; `apps.connections.open` with the app-level token,
//! the address of a new Socket Mode connection; and, with the bot's token, a DM's messages: who a
//! user is (`users.info`), the app's DMs (`users.conversations`), what a DM holds after a message
//! (`conversations.history`), a message posted (`chat.postMessage`), and the `eyes` reaction put on
//! and taken off. And, for the ED to write first (§10): who has an email in the workspace
//! (`users.lookupByEmail`) and the DM with a user (`conversations.open`). And a file's bytes
//! (§11): read from where Slack keeps them, with the bot's token, and what Slack says of a file
//! (`files.info`); and written in Slack's three steps: the address its bytes go to
//! (`files.getUploadURLExternal`), the bytes, and the share with its text
//! (`files.completeUploadExternal`).

use std::time::Duration;

use io_skeleton::anyhow;
use io_skeleton::serde_json::{json, Value};

use crate::ts::Ts;

/// Slack's Web API.
const API: &str = "https://slack.com/api/";
/// A call's time, past which Slack counts as not reached.
const CALL_TIME: Duration = Duration::from_secs(20);
/// A file's time, from its request to the last of its bytes.
const FILE_TIME: Duration = Duration::from_secs(300);
/// How many DMs, or messages of one, a call asks for.
const PAGE: &str = "200";
/// The wait Slack asks for with a 429, when it names none, and the longest the node takes from it.
const WAIT_DEFAULT: Duration = Duration::from_secs(30);
const WAIT_MAX: Duration = Duration::from_secs(300);
/// The reaction that says a message was seen (§2, item 13).
const SEEN: &str = "eyes";
/// What the sending of a file's bytes is called in a trouble: it is no method of the Web API.
const UPLOAD: &str = "the upload of a file's bytes";
/// Slack's answer for an email nobody of the workspace has, a deactivated account's included
/// (`users.lookupByEmail`).
const NOBODY: &str = "users_not_found";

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
    /// Slack asks to wait this long before the next call (HTTP 429).
    Wait(Duration),
    /// Slack answered the call with an error of the call's own.
    Answered { method: &'static str, error: String },
}

impl Trouble {
    /// It, in words.
    pub fn why(&self) -> String {
        match self {
            Trouble::Refused(why) | Trouble::Unreachable(why) => why.clone(),
            Trouble::Wait(wait) => format!("Slack asks to wait {} s", wait.as_secs()),
            Trouble::Answered { method, error } => format!("{method}: {error}"),
        }
    }

    /// Whether the same call may go well later: Slack was not reached, asks to wait, or failed on
    /// its side.
    pub fn passes(&self) -> bool {
        match self {
            Trouble::Unreachable(_) | Trouble::Wait(_) => true,
            Trouble::Refused(_) => false,
            Trouble::Answered { error, .. } => SLACKS_OWN.contains(&error.as_str()),
        }
    }

    /// Slack's error, when it answered one of the call's own.
    pub fn error(&self) -> Option<&str> {
        match self {
            Trouble::Answered { error, .. } => Some(error),
            _ => None,
        }
    }
}

/// Slack's errors that are its own failure, not the call's: the same call may go well later.
const SLACKS_OWN: &[&str] = &[
    "internal_error",
    "fatal_error",
    "service_unavailable",
    "request_timeout",
    "ratelimited",
    "rate_limited",
];

/// One of the app's DMs, as `users.conversations` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dm {
    /// The DM, as Slack names it.
    pub channel: String,
    /// The other side's user.
    pub user: String,
    /// The other side's account is deactivated.
    pub closed: bool,
}

/// A page of a list, and the cursor of its next page when there is one.
pub type Page<T> = (Vec<T>, Option<String>);

/// Why a file's bytes were not read (§11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unread {
    /// Not for the moment: Slack was not reached, failed, or asks to wait.
    Later { wait: Option<Duration>, why: String },
    /// Slack does not give it: asked again it would answer the same.
    Never(String),
    /// It is longer than the most that was asked for.
    TooLong,
}

/// A file's bytes, as Slack gave them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub bytes: Vec<u8>,
    /// Slack answered a web page (`text/html`): its sign-in page stands where a file is not given.
    pub page: bool,
}

/// The Web API's client.
#[derive(Clone)]
pub struct Web {
    http: reqwest::Client,
    /// For a file's bytes: a longer time, and no redirect followed. Slack answers a file it does
    /// not give with a redirect to its sign-in page (checked live, §11), and the token goes to no
    /// address the node did not choose.
    files: reqwest::Client,
}

impl Web {
    pub fn new() -> anyhow::Result<Self> {
        let http = reqwest::Client::builder().timeout(CALL_TIME).build()?;
        let files = reqwest::Client::builder()
            .connect_timeout(CALL_TIME)
            .timeout(FILE_TIME)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self { http, files })
    }

    /// Who the app is (`auth.test`, with the bot's token).
    pub async fn auth_test(&self, bot_token: &str) -> Result<Whoami, Trouble> {
        let answer = self.call("auth.test", Token::Bot, bot_token, &[]).await?;
        whoami(&answer)
    }

    /// Who a user is (`users.info`): Slack's user object.
    pub async fn user(&self, bot_token: &str, user: &str) -> Result<Value, Trouble> {
        let mut answer = self
            .call("users.info", Token::Bot, bot_token, &[("user", user)])
            .await?;
        Ok(answer["user"].take())
    }

    /// Who has this email in the app's workspace (`users.lookupByEmail`): Slack's user object, the
    /// one `users.info` gives. None when Slack knows nobody by it.
    pub async fn user_by_email(
        &self,
        bot_token: &str,
        email: &str,
    ) -> Result<Option<Value>, Trouble> {
        let form = [("email", email)];
        match self
            .call("users.lookupByEmail", Token::Bot, bot_token, &form)
            .await
        {
            Ok(mut answer) => Ok(Some(answer["user"].take())),
            Err(trouble) if trouble.error() == Some(NOBODY) => Ok(None),
            Err(trouble) => Err(trouble),
        }
    }

    /// The DM between the app and a user of its workspace (`conversations.open`): the one there
    /// is, or a new one. Nothing is written in it.
    pub async fn open_dm(&self, bot_token: &str, user: &str) -> Result<String, Trouble> {
        let form = [("users", user)];
        let answer = self
            .call("conversations.open", Token::Bot, bot_token, &form)
            .await?;
        opened(&answer)
    }

    /// A page of the app's DMs (`users.conversations`, `types=im`).
    pub async fn dms(&self, bot_token: &str, cursor: Option<&str>) -> Result<Page<Dm>, Trouble> {
        let mut form = vec![("types", "im"), ("limit", PAGE)];
        if let Some(cursor) = cursor {
            form.push(("cursor", cursor));
        }
        let answer = self
            .call("users.conversations", Token::Bot, bot_token, &form)
            .await?;
        let dms = answer["channels"]
            .as_array()
            .map(|channels| channels.iter().filter_map(dm).collect())
            .unwrap_or_default();
        Ok((dms, next_cursor(&answer)))
    }

    /// A page of what a DM holds after `oldest`, the newest first (`conversations.history`; the
    /// message at `oldest` is not among them).
    pub async fn history(
        &self,
        bot_token: &str,
        channel: &str,
        oldest: &Ts,
        cursor: Option<&str>,
    ) -> Result<Page<Value>, Trouble> {
        let mut form = vec![
            ("channel", channel),
            ("oldest", oldest.as_str()),
            ("limit", PAGE),
        ];
        if let Some(cursor) = cursor {
            form.push(("cursor", cursor));
        }
        let mut answer = self
            .call("conversations.history", Token::Bot, bot_token, &form)
            .await?;
        let cursor = next_cursor(&answer);
        let messages = match answer["messages"].take() {
            Value::Array(messages) => messages,
            _ => Vec::new(),
        };
        Ok((messages, cursor))
    }

    /// Posts a message written as Markdown at a conversation's top level (`chat.postMessage` with
    /// `markdown_text`): its `ts`.
    pub async fn post(
        &self,
        bot_token: &str,
        channel: &str,
        markdown: &str,
    ) -> Result<Option<String>, Trouble> {
        let form = [("channel", channel), ("markdown_text", markdown)];
        let answer = self
            .call("chat.postMessage", Token::Bot, bot_token, &form)
            .await?;
        Ok(answer["ts"].as_str().map(str::to_string))
    }

    /// Puts the `eyes` reaction on a message, or takes it off. One already there, or already gone,
    /// is no trouble.
    pub async fn seen(
        &self,
        bot_token: &str,
        channel: &str,
        ts: &Ts,
        on: bool,
    ) -> Result<(), Trouble> {
        let (method, fine) = if on {
            ("reactions.add", "already_reacted")
        } else {
            ("reactions.remove", "no_reaction")
        };
        let form = [
            ("channel", channel),
            ("timestamp", ts.as_str()),
            ("name", SEEN),
        ];
        match self.call(method, Token::Bot, bot_token, &form).await {
            Ok(_) => Ok(()),
            Err(trouble) if trouble.error() == Some(fine) => Ok(()),
            Err(trouble) => Err(trouble),
        }
    }

    /// What Slack says of a file (`files.info`): its file object, the one a message carries.
    pub async fn file(&self, bot_token: &str, file: &str) -> Result<Value, Trouble> {
        let mut answer = self
            .call("files.info", Token::Bot, bot_token, &[("file", file)])
            .await?;
        Ok(answer["file"].take())
    }

    /// A file's bytes, read from `url` with the bot's token, `most` bytes at most. The caller
    /// gives only an address of Slack's files (`files::slacks`). No redirect is followed, and no
    /// error says the address.
    pub async fn download(
        &self,
        bot_token: &str,
        url: &str,
        most: u64,
    ) -> Result<Download, Unread> {
        let later = |error: reqwest::Error| Unread::Later {
            wait: None,
            why: error.without_url().to_string(),
        };
        let mut response = self
            .files
            .get(url)
            .bearer_auth(bot_token)
            .send()
            .await
            .map_err(later)?;
        let asked = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok());
        if let Some(unread) = not_given(response.status().as_u16(), asked) {
            return Err(unread);
        }
        if response
            .content_length()
            .is_some_and(|length| length > most)
        {
            return Err(Unread::TooLong);
        }
        let page = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|kind| kind.trim().to_ascii_lowercase().starts_with("text/html"));
        let mut bytes: Vec<u8> = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(later)? {
            if (bytes.len() + chunk.len()) as u64 > most {
                return Err(Unread::TooLong);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(Download { bytes, page })
    }

    /// Where a file's bytes go, and Slack's id for the file (`files.getUploadURLExternal`). The
    /// file is nobody's to see until it is shared (`share`); one never shared, Slack discards.
    pub async fn upload_place(
        &self,
        bot_token: &str,
        name: &str,
        length: usize,
    ) -> Result<(String, String), Trouble> {
        let length = length.to_string();
        let form = [("filename", name), ("length", length.as_str())];
        let answer = self
            .call("files.getUploadURLExternal", Token::Bot, bot_token, &form)
            .await?;
        let text = |field: &str| {
            answer[field]
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_string)
        };
        match (text("upload_url"), text("file_id")) {
            (Some(url), Some(id)) => Ok((url, id)),
            _ => Err(Trouble::Unreachable(
                "files.getUploadURLExternal named no address or no file".to_string(),
            )),
        }
    }

    /// Sends a file's bytes to the address Slack gave for them. No token goes with them (checked
    /// live, §11); the caller gives only an address of Slack's files (`files::slacks`). No
    /// error says the address.
    pub async fn upload(&self, url: &str, bytes: Vec<u8>) -> Result<(), Trouble> {
        let response = self
            .files
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(bytes)
            .send()
            .await
            .map_err(|error| {
                Trouble::Unreachable(format!("a file's bytes: {}", error.without_url()))
            })?;
        let asked = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok());
        match not_given(response.status().as_u16(), asked) {
            None => Ok(()),
            Some(Unread::Later {
                wait: Some(wait), ..
            }) => Err(Trouble::Wait(wait)),
            Some(Unread::Later { why, .. }) => Err(Trouble::Unreachable(why)),
            Some(Unread::Never(why)) => Err(Trouble::Answered {
                method: UPLOAD,
                error: why,
            }),
            Some(Unread::TooLong) => Ok(()),
        }
    }

    /// Shares the files uploaded (`files`: Slack's id and the name of each) in a conversation, as
    /// ONE message at its top level with `markdown` as its text when there is one
    /// (`files.completeUploadExternal` with a `markdown` block; checked live, §11): its `ts`.
    pub async fn share(
        &self,
        bot_token: &str,
        channel: &str,
        files: &[(String, String)],
        markdown: Option<&str>,
    ) -> Result<Option<String>, Trouble> {
        let listed: Vec<Value> = files
            .iter()
            .map(|(id, name)| json!({"id": id, "title": name}))
            .collect();
        let listed = Value::Array(listed).to_string();
        let blocks = markdown.map(|text| json!([{"type": "markdown", "text": text}]).to_string());
        let mut form = vec![("files", listed.as_str()), ("channel_id", channel)];
        if let Some(blocks) = blocks.as_deref() {
            form.push(("blocks", blocks));
        }
        let answer = self
            .call("files.completeUploadExternal", Token::Bot, bot_token, &form)
            .await?;
        Ok(shared_ts(&answer, channel))
    }

    /// A new Socket Mode connection's address (`apps.connections.open`, with the app-level token).
    /// It carries a ticket: it is never logged.
    pub async fn open_connection(&self, app_token: &str) -> Result<String, Trouble> {
        let answer = self
            .call("apps.connections.open", Token::App, app_token, &[])
            .await?;
        answer["url"]
            .as_str()
            .filter(|url| url.starts_with("wss://"))
            .map(str::to_string)
            .ok_or_else(|| {
                Trouble::Unreachable("apps.connections.open gave no wss:// address".to_string())
            })
    }

    async fn call(
        &self,
        method: &'static str,
        token: Token,
        value: &str,
        form: &[(&str, &str)],
    ) -> Result<Value, Trouble> {
        let mut request = self.http.post(format!("{API}{method}")).bearer_auth(value);
        if !form.is_empty() {
            request = request.form(form);
        }
        let response = request
            .send()
            .await
            .map_err(|error| Trouble::Unreachable(format!("{method}: {error}")))?;
        let status = response.status();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            let asked = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse::<u64>().ok());
            return Err(Trouble::Wait(wait(asked)));
        }
        let answer: Value = response
            .json()
            .await
            .map_err(|error| Trouble::Unreachable(format!("{method}: HTTP {status}: {error}")))?;
        verdict(method, token, answer)
    }
}

/// What Slack's answer says: `ok`, or its `error`, a refused token or not.
fn verdict(method: &'static str, token: Token, answer: Value) -> Result<Value, Trouble> {
    if answer["ok"].as_bool() == Some(true) {
        return Ok(answer);
    }
    let error = answer["error"].as_str().unwrap_or("no error named");
    if REFUSED.contains(&error) {
        return Err(Trouble::Refused(refused(token, error)));
    }
    Err(Trouble::Answered {
        method,
        error: error.to_string(),
    })
}

/// The `ts` of the message a share made in `channel`, as `files.completeUploadExternal` answers
/// it: in the first file's shares, under the conversation, whichever kind Slack files it by.
fn shared_ts(answer: &Value, channel: &str) -> Option<String> {
    answer["files"][0]["shares"]
        .as_object()?
        .values()
        .find_map(|kind| kind[channel][0]["ts"].as_str())
        .map(str::to_string)
}

/// What an answer's status says of a file's bytes when it does not bring them: None for a 2xx.
/// Slack asks to wait (429) or failed on its side (5xx, 408): later. Anything else, a redirect
/// among them, is Slack not giving the file: asked again it would answer the same.
fn not_given(status: u16, asked: Option<u64>) -> Option<Unread> {
    match status {
        200..=299 => None,
        429 => Some(Unread::Later {
            wait: Some(wait(asked)),
            why: "Slack asks to wait".to_string(),
        }),
        408 | 500..=599 => Some(Unread::Later {
            wait: None,
            why: format!("Slack's files answered HTTP {status}"),
        }),
        _ => Some(Unread::Never(format!(
            "Slack's files answered HTTP {status}"
        ))),
    }
}

/// The wait a 429 asks for: the seconds it named, five minutes at most.
fn wait(asked: Option<u64>) -> Duration {
    match asked {
        Some(secs) => Duration::from_secs(secs.max(1)).min(WAIT_MAX),
        None => WAIT_DEFAULT,
    }
}

/// A list's next page, when its answer names one.
fn next_cursor(answer: &Value) -> Option<String> {
    answer["response_metadata"]["next_cursor"]
        .as_str()
        .map(str::trim)
        .filter(|cursor| !cursor.is_empty())
        .map(str::to_string)
}

/// One of `users.conversations`'s DMs, read.
fn dm(channel: &Value) -> Option<Dm> {
    let text = |name: &str| {
        channel[name]
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    Some(Dm {
        channel: text("id")?,
        user: text("user")?,
        closed: channel["is_user_deleted"].as_bool() == Some(true),
    })
}

/// `conversations.open`'s answer, read: the conversation, as Slack names it.
fn opened(answer: &Value) -> Result<String, Trouble> {
    answer["channel"]["id"]
        .as_str()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .ok_or_else(|| Trouble::Unreachable("conversations.open named no conversation".to_string()))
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
        let failed = verdict(
            "auth.test",
            Token::Bot,
            json!({"ok": false, "error": "internal_error"}),
        )
        .expect_err("an error");
        assert_eq!(failed.why(), "auth.test: internal_error");
        assert_eq!(failed.error(), Some("internal_error"));
        assert!(failed.passes(), "Slack's own failure: tried again later");
    }

    #[test]
    fn an_error_of_the_calls_own_does_not_pass_and_a_wait_does() {
        let own = verdict(
            "chat.postMessage",
            Token::Bot,
            json!({"ok": false, "error": "channel_not_found"}),
        )
        .expect_err("an error");
        assert!(!own.passes());
        assert!(!Trouble::Refused("no".to_string()).passes());
        assert!(Trouble::Unreachable("down".to_string()).passes());
        assert!(Trouble::Wait(Duration::from_secs(3)).passes());
        assert_eq!(
            Trouble::Wait(Duration::from_secs(3)).why(),
            "Slack asks to wait 3 s"
        );
        assert_eq!(wait(Some(7)), Duration::from_secs(7));
        assert_eq!(wait(Some(0)), Duration::from_secs(1));
        assert_eq!(wait(Some(86_400)), WAIT_MAX);
        assert_eq!(wait(None), WAIT_DEFAULT);
    }

    #[test]
    fn a_list_is_read_with_its_next_page() {
        let answer = json!({"ok": true,
            "channels": [
                {"id": "D1", "user": "U1", "is_im": true},
                {"id": "D2", "user": "U2", "is_user_deleted": true},
                {"id": "D3"},
            ],
            "response_metadata": {"next_cursor": "abc="}});
        let dms: Vec<Dm> = answer["channels"]
            .as_array()
            .expect("channels")
            .iter()
            .filter_map(dm)
            .collect();
        assert_eq!(
            dms,
            vec![
                Dm {
                    channel: "D1".to_string(),
                    user: "U1".to_string(),
                    closed: false
                },
                Dm {
                    channel: "D2".to_string(),
                    user: "U2".to_string(),
                    closed: true
                },
            ]
        );
        assert_eq!(next_cursor(&answer), Some("abc=".to_string()));
        assert_eq!(
            next_cursor(&json!({"response_metadata": {"next_cursor": ""}})),
            None
        );
        assert_eq!(next_cursor(&json!({"ok": true})), None);
    }

    #[test]
    fn a_files_answer_that_is_not_the_file_waits_or_is_final() {
        for given in [200, 206] {
            assert_eq!(not_given(given, None), None, "{given}");
        }
        // Slack asks to wait, or failed on its side: the same file may be given later.
        assert_eq!(
            not_given(429, Some(12)),
            Some(Unread::Later {
                wait: Some(Duration::from_secs(12)),
                why: "Slack asks to wait".to_string(),
            })
        );
        for failed in [408, 500, 502, 503] {
            match not_given(failed, None) {
                Some(Unread::Later { wait: None, why }) => {
                    assert!(why.contains(&failed.to_string()), "{why}")
                }
                other => panic!("{failed}: {other:?}"),
            }
        }
        // A redirect is Slack's sign-in page in place of the file (checked live), and a file gone
        // or refused stays so: asked again it would be the same.
        for never in [302, 401, 403, 404, 410] {
            match not_given(never, Some(5)) {
                Some(Unread::Never(why)) => assert!(why.contains(&never.to_string()), "{why}"),
                other => panic!("{never}: {other:?}"),
            }
        }
    }

    #[test]
    fn a_shares_ts_is_read_from_the_first_files_shares() {
        // As Slack answered for a DM (checked live): the share is filed under `private`.
        let answer = json!({"ok": true, "files": [
            {"id": "F1", "title": "a.txt",
             "shares": {"private": {"D1": [{"ts": "1700000000.000100", "reply_count": 0}]}}},
            {"id": "F2", "title": "b.txt"},
        ]});
        assert_eq!(
            shared_ts(&answer, "D1"),
            Some("1700000000.000100".to_string())
        );
        let public = json!({"ok": true, "files": [
            {"id": "F1", "shares": {"public": {"C1": [{"ts": "1700000000.000200"}]}}},
        ]});
        assert_eq!(
            shared_ts(&public, "C1"),
            Some("1700000000.000200".to_string())
        );
        // Another conversation's, or none said: the message went, and its ts is not known.
        assert_eq!(shared_ts(&answer, "D9"), None);
        assert_eq!(shared_ts(&json!({"ok": true, "files": []}), "D1"), None);
        assert_eq!(shared_ts(&json!({"ok": true}), "D1"), None);
    }

    #[test]
    fn an_opened_dm_is_named_by_its_id_alone() {
        // As Slack answers for a DM that was there, with and without `return_im`.
        let plain = json!({"ok": true, "no_op": true, "already_open": true,
                           "channel": {"id": "D1"}});
        assert_eq!(opened(&plain), Ok("D1".to_string()));
        let whole = json!({"ok": true, "channel": {"id": " D2 ", "is_im": true, "user": "U1"}});
        assert_eq!(opened(&whole), Ok("D2".to_string()));
        for none in [
            json!({"ok": true}),
            json!({"ok": true, "channel": {"id": ""}}),
        ] {
            assert!(
                matches!(opened(&none), Err(Trouble::Unreachable(_))),
                "{none}"
            );
        }
    }

    #[test]
    fn an_email_nobody_has_is_an_error_of_the_calls_own() {
        let nobody = verdict(
            "users.lookupByEmail",
            Token::Bot,
            json!({"ok": false, "error": NOBODY}),
        )
        .expect_err("an error");
        assert_eq!(nobody.error(), Some(NOBODY));
        assert!(!nobody.passes(), "asked again, Slack says the same");
        // An app made before the ED wrote first lacks the permission: a person mends it.
        assert!(matches!(
            verdict(
                "conversations.open",
                Token::Bot,
                json!({"ok": false, "error": "missing_scope"})
            ),
            Err(Trouble::Refused(_))
        ));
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
