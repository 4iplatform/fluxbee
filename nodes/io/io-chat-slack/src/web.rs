//! Slack's Web API, as much as the node calls (docs/io/io-slack-v1.md §9, §12.14), all of it with
//! the token of the ED's own Slack account, a member of its workspace: `auth.test`, who the node
//! is in its workspace and which permissions its token holds; and a DM's messages: who a user is
//! (`users.info`), the account's DMs (`users.conversations`), what a DM holds after a message
//! (`conversations.history`), a message posted (`chat.postMessage`), and the `eyes` reaction put
//! on and taken off. And, for the ED to write first (§10): who has an email in the workspace
//! (`users.lookupByEmail`) and the DM with a user (`conversations.open`). And a file's bytes
//! (§11): read from where Slack keeps them, with the token, and what Slack says of a file
//! (`files.info`); and written in Slack's three steps: the address its bytes go to
//! (`files.getUploadURLExternal`), the bytes, and the share with its text
//! (`files.completeUploadExternal`). A call Slack refuses for the token is told to whoever waits
//! for it (`token_refused`): the node's login asks Slack who it is at once (§12.14).

use std::sync::Arc;
use std::time::Duration;

use io_skeleton::anyhow;
use io_skeleton::serde_json::{json, Value};
use tokio::sync::Notify;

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
/// Slack's answer for a conversation the token's account is not in, a DM between two other
/// members included (`conversations.info`; read live 2026-12-31, docs/io/io-slack-v1.md §12.14).
const NOT_ITS: &str = "channel_not_found";

/// Slack's errors that refuse a token. Only a person mends them (the app authorized again from the
/// account, a new token), so the node waits for a new credential (docs/io/io-skeleton-v1.md row 5).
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

/// How a member's token begins: the one Slack gives an account that authorized the app.
const MEMBERS: &str = "xoxp-";
/// The header of an answer in which Slack says the permissions the call's token holds.
const HELD: &str = "x-oauth-scopes";

/// Whether `value` is a member's token by how it begins. A token of another kind is said so, by
/// its kind and never by its value.
pub fn token_shape(value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err(
            "the credential holds no user_token: give the token of the ED's own Slack account"
                .to_string(),
        );
    }
    if value.starts_with(MEMBERS) {
        return Ok(());
    }
    let other = [("xoxb-", "a bot's token"), ("xapp-", "an app-level token")]
        .into_iter()
        .find(|(begins, _)| value.starts_with(begins));
    Err(match other {
        Some((begins, kind)) => format!(
            "the user_token is {kind} ({begins}...): the node works as a member of its workspace \
             and takes the token of the ED's own Slack account ({MEMBERS}...)"
        ),
        None => format!("the user_token does not begin with {MEMBERS}: it is not one"),
    })
}

/// Who the node is in its workspace, as `auth.test` says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Whoami {
    pub team_id: String,
    /// The workspace's name.
    pub team: String,
    /// The ED's own account, a member of the workspace.
    pub user_id: String,
}

impl Whoami {
    /// The node's address in Slack: its workspace and its account (§2, item 12). The skeleton makes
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

/// One of the account's DMs or group DMs, as `users.conversations` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dm {
    /// The DM or the group DM, as Slack names it.
    pub channel: String,
    /// The other side's user. Empty for a group DM, which has several.
    pub user: String,
    /// The other side's account is deactivated.
    pub closed: bool,
    /// A group DM: a DM of several people (docs/io/io-slack-v1.md §12.17).
    pub group: bool,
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
    /// Told when Slack refuses the token in a call that is not `auth.test`: every copy of the
    /// client shares it, and one telling is kept for whoever waits next.
    refused: Arc<Notify>,
}

impl Web {
    pub fn new() -> anyhow::Result<Self> {
        let http = reqwest::Client::builder().timeout(CALL_TIME).build()?;
        let files = reqwest::Client::builder()
            .connect_timeout(CALL_TIME)
            .timeout(FILE_TIME)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            http,
            files,
            refused: Arc::new(Notify::new()),
        })
    }

    /// Waits until Slack refused the token in a call of the node's. `auth.test` is the judge of
    /// a token and tells nothing here: whoever waits asks it.
    pub async fn token_refused(&self) {
        self.refused.notified().await;
    }

    /// A call's result, as it came: one Slack refused for the token is told (`token_refused`).
    fn told<T>(&self, result: Result<T, Trouble>) -> Result<T, Trouble> {
        if matches!(result, Err(Trouble::Refused(_))) {
            self.refused.notify_one();
        }
        result
    }

    /// Who the node is (`auth.test`), and the permissions Slack says its token holds: the answer's
    /// `x-oauth-scopes` header, as Slack wrote it. None when the answer carries no such header.
    pub async fn auth_test(&self, token: &str) -> Result<(Whoami, Option<String>), Trouble> {
        let (answer, held) = self.answer("auth.test", token, &[]).await?;
        Ok((whoami(&answer)?, held))
    }

    /// Who a user is (`users.info`): Slack's user object.
    pub async fn user(&self, token: &str, user: &str) -> Result<Value, Trouble> {
        let mut answer = self.call("users.info", token, &[("user", user)]).await?;
        Ok(answer["user"].take())
    }

    /// Who has this email in the node's workspace (`users.lookupByEmail`): Slack's user object, the
    /// one `users.info` gives. None when Slack knows nobody by it.
    pub async fn user_by_email(&self, token: &str, email: &str) -> Result<Option<Value>, Trouble> {
        let form = [("email", email)];
        match self.call("users.lookupByEmail", token, &form).await {
            Ok(mut answer) => Ok(Some(answer["user"].take())),
            Err(trouble) if trouble.error() == Some(NOBODY) => Ok(None),
            Err(trouble) => Err(trouble),
        }
    }

    /// The DM between the account and a user of its workspace (`conversations.open`): the one there
    /// is, or a new one. Nothing is written in it.
    pub async fn open_dm(&self, token: &str, user: &str) -> Result<String, Trouble> {
        let form = [("users", user)];
        let answer = self.call("conversations.open", token, &form).await?;
        opened(&answer)
    }

    /// Whether a conversation is one the account is in (`conversations.info`): what tells a DM of
    /// the account's from one of another account of the workspace, whose events the channel's
    /// door brings too.
    pub async fn own(&self, token: &str, channel: &str) -> Result<bool, Trouble> {
        let form = [("channel", channel)];
        its(self.call("conversations.info", token, &form).await)
    }

    /// A page of the account's DMs and group DMs (`users.conversations`, `types=im,mpim`).
    pub async fn dms(&self, token: &str, cursor: Option<&str>) -> Result<Page<Dm>, Trouble> {
        let mut form = vec![("types", "im,mpim"), ("limit", PAGE)];
        if let Some(cursor) = cursor {
            form.push(("cursor", cursor));
        }
        let answer = self.call("users.conversations", token, &form).await?;
        let dms = answer["channels"]
            .as_array()
            .map(|channels| channels.iter().filter_map(dm).collect())
            .unwrap_or_default();
        Ok((dms, next_cursor(&answer)))
    }

    /// The users in a group DM of the account's (`conversations.members`), the account among
    /// them. One page: Slack lets a group DM hold nine people.
    pub async fn members(&self, token: &str, channel: &str) -> Result<Vec<String>, Trouble> {
        let form = [("channel", channel), ("limit", PAGE)];
        let answer = self.call("conversations.members", token, &form).await?;
        Ok(members(&answer))
    }

    /// A page of what a DM holds after `oldest`, the newest first (`conversations.history`; the
    /// message at `oldest` is not among them).
    pub async fn history(
        &self,
        token: &str,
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
        let mut answer = self.call("conversations.history", token, &form).await?;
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
        token: &str,
        channel: &str,
        markdown: &str,
    ) -> Result<Option<String>, Trouble> {
        let form = [("channel", channel), ("markdown_text", markdown)];
        let answer = self.call("chat.postMessage", token, &form).await?;
        Ok(answer["ts"].as_str().map(str::to_string))
    }

    /// Puts the `eyes` reaction on a message, or takes it off. One already there, or already gone,
    /// is no trouble.
    pub async fn seen(&self, token: &str, channel: &str, ts: &Ts, on: bool) -> Result<(), Trouble> {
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
        match self.call(method, token, &form).await {
            Ok(_) => Ok(()),
            Err(trouble) if trouble.error() == Some(fine) => Ok(()),
            Err(trouble) => Err(trouble),
        }
    }

    /// What Slack says of a file (`files.info`): its file object, the one a message carries.
    pub async fn file(&self, token: &str, file: &str) -> Result<Value, Trouble> {
        let mut answer = self.call("files.info", token, &[("file", file)]).await?;
        Ok(answer["file"].take())
    }

    /// A file's bytes, read from `url` with the member's token, `most` bytes at most. The caller
    /// gives only an address of Slack's files (`files::slacks`). No redirect is followed, and no
    /// error says the address.
    pub async fn download(&self, token: &str, url: &str, most: u64) -> Result<Download, Unread> {
        let later = |error: reqwest::Error| Unread::Later {
            wait: None,
            why: error.without_url().to_string(),
        };
        let mut response = self
            .files
            .get(url)
            .bearer_auth(token)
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
        token: &str,
        name: &str,
        length: usize,
    ) -> Result<(String, String), Trouble> {
        let length = length.to_string();
        let form = [("filename", name), ("length", length.as_str())];
        let answer = self
            .call("files.getUploadURLExternal", token, &form)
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
        token: &str,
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
            .call("files.completeUploadExternal", token, &form)
            .await?;
        Ok(shared_ts(&answer, channel))
    }

    /// A call's answer.
    async fn call(
        &self,
        method: &'static str,
        token: &str,
        form: &[(&str, &str)],
    ) -> Result<Value, Trouble> {
        self.told(
            self.answer(method, token, form)
                .await
                .map(|(answer, _)| answer),
        )
    }

    /// A call's answer and, beside it, the permissions Slack says the token holds, when it says
    /// them.
    async fn answer(
        &self,
        method: &'static str,
        token: &str,
        form: &[(&str, &str)],
    ) -> Result<(Value, Option<String>), Trouble> {
        let mut request = self.http.post(format!("{API}{method}")).bearer_auth(token);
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
        let held = response
            .headers()
            .get(HELD)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let answer: Value = response
            .json()
            .await
            .map_err(|error| Trouble::Unreachable(format!("{method}: HTTP {status}: {error}")))?;
        Ok((verdict(method, answer)?, held))
    }
}

/// What Slack's answer says: `ok`, or its `error`, a refused token or not.
fn verdict(method: &'static str, answer: Value) -> Result<Value, Trouble> {
    if answer["ok"].as_bool() == Some(true) {
        return Ok(answer);
    }
    let error = answer["error"].as_str().unwrap_or("no error named");
    if REFUSED.contains(&error) {
        return Err(Trouble::Refused(refused(error)));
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

/// One of `users.conversations`'s DMs or group DMs, read. A DM names its other side; a group DM
/// is marked as one (`is_mpim`) and names nobody. None for what is neither.
fn dm(channel: &Value) -> Option<Dm> {
    let text = |name: &str| {
        channel[name]
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    let group = channel["is_mpim"].as_bool() == Some(true);
    Some(Dm {
        channel: text("id")?,
        user: if group { String::new() } else { text("user")? },
        closed: channel["is_user_deleted"].as_bool() == Some(true),
        group,
    })
}

/// `conversations.members`'s answer, read: the users it names.
fn members(answer: &Value) -> Vec<String> {
    answer["members"]
        .as_array()
        .map(|members| {
            members
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|user| !user.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// `conversations.info`'s answer, read: the account is in the conversation, or it is not.
fn its(answer: Result<Value, Trouble>) -> Result<bool, Trouble> {
    match answer {
        Ok(_) => Ok(true),
        Err(trouble) if trouble.error() == Some(NOT_ITS) => Ok(false),
        Err(trouble) => Err(trouble),
    }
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
fn refused(error: &str) -> String {
    let what = match error {
        "account_inactive" => {
            "the ED's Slack account was deactivated, or its workspace closed: once the account is \
             there again, authorize the app from it and give its new token"
        }
        "token_revoked" => {
            "the account's authorization of the app was revoked: authorize the app again from the \
             ED's Slack account and give its new token"
        }
        "not_allowed_token_type" => {
            "it is not a member's token: give the one Slack gave the ED's own account when it \
             authorized the app (xoxp-...)"
        }
        "missing_scope" | "no_permission" => {
            "the token lacks a permission: authorize the app again from the ED's Slack account, \
             with the permissions of its definition"
        }
        _ => "Slack does not take it",
    };
    format!("Slack refused the member's token ({error}): {what}")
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
    fn a_members_token_is_told_by_how_it_begins_and_another_kind_is_said_so() {
        assert_eq!(token_shape("xoxp-1-2-3-abc"), Ok(()));
        // The tokens of the agent app the node was before: said by their kind.
        let bots = token_shape("xoxb-1-2-abc").expect_err("a bot's");
        assert!(
            bots.contains("a bot's token") && bots.contains("xoxp-"),
            "{bots}"
        );
        let apps = token_shape("xapp-1-A-2-abc").expect_err("an app's");
        assert!(apps.contains("an app-level token"), "{apps}");
        let other = token_shape("secret").expect_err("not one");
        assert!(other.contains("does not begin with xoxp-"), "{other}");
        // A token is never said.
        for said in [&bots, &apps, &other] {
            assert!(!said.contains("abc") && !said.contains("secret"), "{said}");
        }
        let none = token_shape("").expect_err("none");
        assert!(none.contains("holds no user_token"), "{none}");
    }

    #[test]
    fn a_refused_token_waits_for_a_person_and_any_other_error_is_tried_again() {
        let ok = json!({"ok": true, "team_id": "T1"});
        assert_eq!(verdict("auth.test", ok.clone()), Ok(ok));
        match verdict("auth.test", json!({"ok": false, "error": "token_revoked"})) {
            Err(Trouble::Refused(why)) => {
                assert!(
                    why.contains("member's token") && why.contains("authorize the app again"),
                    "{why}"
                )
            }
            other => panic!("refused: {other:?}"),
        }
        // A deactivated account sends nothing by the door: the node's own check finds it so.
        match verdict(
            "auth.test",
            json!({"ok": false, "error": "account_inactive"}),
        ) {
            Err(Trouble::Refused(why)) => assert!(why.contains("deactivated"), "{why}"),
            other => panic!("refused: {other:?}"),
        }
        let failed = verdict("auth.test", json!({"ok": false, "error": "internal_error"}))
            .expect_err("an error");
        assert_eq!(failed.why(), "auth.test: internal_error");
        assert_eq!(failed.error(), Some("internal_error"));
        assert!(failed.passes(), "Slack's own failure: tried again later");
    }

    #[test]
    fn an_error_of_the_calls_own_does_not_pass_and_a_wait_does() {
        let own = verdict(
            "chat.postMessage",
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
                {"id": "G1", "is_mpim": true, "is_im": false, "name": "mpdm-ana--pedro--laura-1"},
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
                    closed: false,
                    group: false
                },
                Dm {
                    channel: "D2".to_string(),
                    user: "U2".to_string(),
                    closed: true,
                    group: false
                },
                // A group DM names nobody: it is one by Slack's mark.
                Dm {
                    channel: "G1".to_string(),
                    user: String::new(),
                    closed: false,
                    group: true
                },
            ]
        );
        // The users of a group DM, as Slack names them; an answer with none names nobody.
        assert_eq!(
            members(&json!({"ok": true, "members": ["U1", " U2 ", "", 7, "U0BOT"]})),
            ["U1", "U2", "U0BOT"]
        );
        assert!(members(&json!({"ok": true})).is_empty());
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
    fn a_conversation_is_the_accounts_or_slack_says_it_is_not() {
        let asked = |answer: Value| its(verdict("conversations.info", answer));
        assert_eq!(
            asked(json!({"ok": true, "channel": {"id": "D1", "is_im": true}})),
            Ok(true)
        );
        // A DM between two other members of the workspace.
        assert_eq!(
            asked(json!({"ok": false, "error": "channel_not_found"})),
            Ok(false)
        );
        // Anything else says nothing of whose it is.
        let failed = asked(json!({"ok": false, "error": "internal_error"})).expect_err("an error");
        assert!(failed.passes());
        assert!(matches!(
            asked(json!({"ok": false, "error": "token_revoked"})),
            Err(Trouble::Refused(_))
        ));
    }

    #[test]
    fn an_email_nobody_has_is_an_error_of_the_calls_own() {
        let nobody = verdict("users.lookupByEmail", json!({"ok": false, "error": NOBODY}))
            .expect_err("an error");
        assert_eq!(nobody.error(), Some(NOBODY));
        assert!(!nobody.passes(), "asked again, Slack says the same");
        // A token that lacks the permission: a person mends it.
        assert!(matches!(
            verdict(
                "conversations.open",
                json!({"ok": false, "error": "missing_scope"})
            ),
            Err(Trouble::Refused(_))
        ));
    }

    #[test]
    fn auth_test_gives_the_workspace_and_the_account_whose_address_stays_in_the_node() {
        let me = whoami(&json!({"ok": true, "team_id": "T0123", "team": "Fluxbee",
                                "user": "laura", "user_id": "U0456"}))
        .expect("whoami");
        assert_eq!(me.team, "Fluxbee");
        assert_eq!(me.address(), "T0123/U0456");
        assert!(matches!(
            whoami(&json!({"ok": true, "team_id": "T0123"})),
            Err(Trouble::Unreachable(_))
        ));
    }

    #[tokio::test]
    async fn a_call_refused_for_the_token_is_told_once_and_no_other_trouble_is() {
        let Ok(web) = Web::new() else {
            return;
        };
        let told = |web: &Web| {
            let web = web.clone();
            async move {
                tokio::time::timeout(Duration::from_millis(50), web.token_refused())
                    .await
                    .is_ok()
            }
        };
        // What is no refusal tells nothing.
        assert_eq!(web.told(Ok(1)), Ok(1));
        let _ = web.told::<()>(Err(Trouble::Unreachable("down".to_string())));
        let _ = web.told::<()>(Err(Trouble::Wait(Duration::from_secs(3))));
        let _ = web.told::<()>(Err(Trouble::Answered {
            method: "chat.postMessage",
            error: "channel_not_found".to_string(),
        }));
        assert!(!told(&web).await);
        // A refusal is kept for whoever waits next, by any copy of the client; several make one.
        let copy = web.clone();
        let _ = copy.told::<()>(Err(Trouble::Refused("no".to_string())));
        let _ = copy.told::<()>(Err(Trouble::Refused("no".to_string())));
        assert!(told(&web).await);
        assert!(!told(&web).await, "told once");
    }
}
