//! io.chat.slack's channel: the ED as a member of a Slack workspace, behind the channel's shared
//! door (docs/io/io-slack-v1.md §12.12, §12.14). One app serves the workspace; each ED of it is a
//! member whose own Slack account authorized the app, and its node holds that account's token and
//! the app's signing secret, both in the vault entry of the ED's connection. The node checks the
//! token with `auth.test`, which says who the account is in its workspace and which permissions
//! the token holds, and refuses one short of the definition's. Slack calls the door on SY.edge,
//! which hands every call to every node of the channel: the node takes the ones the app's signing
//! secret signed (`sign`) and drops the rest without a word. A message in a DM of the account, or
//! in a group DM it is in (§12.17), is taken (`dm`), a program's as anyone's, and the ED's answer
//! goes in that DM; one in a DM of another account of the workspace is another node's, dropped and
//! counted; any other event is set aside and counted in the status: channels and threads come
//! with stage 6's next parts. What the door did
//! not bring is read from the DMs themselves, at the node's start and each hour (`dm`). The ED
//! writes first in a DM the node opens, to a person by their address in Slack or, with none, to
//! the member Slack answers for by their email (§10, `first`). An authorization revoked and an
//! account deactivated say nothing by the door, so `auth.test` runs again every 15 minutes, and
//! at once when Slack refuses the token in any call of the node's: its verdict is the
//! connection's.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use io_skeleton::anyhow::{anyhow, bail, Error, Result};
use io_skeleton::serde_json::{self, json, Map, Value};
use io_skeleton::{
    async_trait, Channel, ChannelStatus, Config, Connection, Contract, DoorDeclaration,
    DoorGreeting, GreetingIn, Listen, Opening, Outbound, Request, Sent, Writer,
};
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::task::{JoinError, JoinSet};
use tokio::time::MissedTickBehavior;

use crate::dm::{self, Dms, Job};
use crate::event::{self, Read};
use crate::first;
use crate::manifest;
use crate::sign;
use crate::web::{self, Trouble, Web, Whoami};

/// How often `auth.test` runs again: an authorization revoked and an account deactivated send
/// nothing by the door, and the token then answers `token_revoked` or `account_inactive`.
const CHECK_EVERY: Duration = Duration::from_secs(15 * 60);

/// The names of the tasks a run of `listen` keeps beside the door's calls.
const INTAKE: &str = "the worker that takes the messages";
const WORDS: &str = "the reader of the windows' words";
const SWEEP: &str = "the reading of the DMs";

/// The node's channel: the credential of the ED's connection, its DMs, and what it says of
/// itself.
pub struct Slack {
    /// The token of the ED's own Slack account.
    token: String,
    /// The signing secret of the workspace's app: what tells Slack's calls from any other.
    signing_secret: String,
    web: Web,
    dms: Arc<Dms>,
    state: Arc<Mutex<State>>,
}

/// What the status says of the node in Slack (no Slack id: no status carries the address).
#[derive(Debug, Default)]
struct State {
    /// The workspace's name, as `auth.test` gave it.
    workspace: Option<String>,
    /// The last `auth.test` that went well: the login's, then one every 15 minutes.
    checked_at: Option<Instant>,
    /// Calls of Slack's set aside: whatever is no message someone wrote in a DM or a group DM.
    events: u64,
}

/// What `auth.test` gives: who the node is, and the permissions Slack says its token holds.
type Login = Result<(Whoami, Option<String>), Trouble>;

/// A call on its way, awaited beside the door's.
type Pending<T> = Option<Pin<Box<dyn Future<Output = T> + Send>>>;

/// What woke the loop.
enum Event {
    /// A call of the door, or none: the skeleton stops this instance.
    Call(Option<Request>),
    Checked(Login),
    /// One of the run's tasks ended.
    Ended(Result<&'static str, JoinError>),
    Check,
    /// Slack refused the token in a call of the node's.
    Refused,
}

#[async_trait]
impl Channel for Slack {
    fn contract() -> Contract {
        Contract::new("slack", "slack")
            .secret("auth", "slack")
            .called_in(door())
            .finds_people_by(first::FINDS_BY)
    }

    async fn start(config: &Config, dir: &Path) -> Result<Self> {
        // A field missing is refused in `listen`, where the node waits for a new credential.
        let field = |name: &str| {
            config
                .secret("auth")
                .ok()
                .and_then(|secret| secret.text(name).ok())
                .map(str::trim)
                .unwrap_or_default()
                .to_string()
        };
        let web = Web::new()?;
        let token = field("user_token");
        Ok(Self {
            signing_secret: field("signing_secret"),
            dms: Arc::new(Dms::new(web.clone(), token.clone(), dir)),
            token,
            web,
            state: Arc::new(Mutex::new(State::default())),
        })
    }

    /// Learned once logged in: the ED's account in its workspace (`Listen::address`).
    fn address(&self) -> Option<String> {
        None
    }

    /// The same for every ED of a workspace: the app is the workspace's.
    fn setup(_config: &Config, _person: Option<&str>) -> Option<Map<String, Value>> {
        Some(manifest::setup())
    }

    async fn listen(&self, io: Listen) -> Result<()> {
        io.connection(Connection::Connecting);
        let shapes =
            web::token_shape(&self.token).and_then(|()| sign::secret_shape(&self.signing_secret));
        if let Err(why) = shapes {
            return Err(refuse(&io, why));
        }
        let (me, held) = self
            .web
            .auth_test(&self.token)
            .await
            .map_err(|trouble| stop(&io, trouble))?;
        // Before the node tells its address: a token short of the definition's is not the ED's
        // channel yet.
        if let Some(why) = short(held.as_deref()) {
            return Err(refuse(&io, why));
        }
        io.address(&me.address());
        {
            let mut state = lock(&self.state);
            state.workspace = Some(me.team.clone());
            state.checked_at = Some(Instant::now());
        }
        // The run's tasks end with it: dropped, the set stops them.
        let (queue, jobs) = mpsc::unbounded_channel();
        let run = self.dms.run(io.clone(), me.clone(), queue.clone());
        let mut tasks: JoinSet<&'static str> = JoinSet::new();
        let (dms, shared) = (Arc::clone(&self.dms), Arc::clone(&run));
        tasks.spawn(async move {
            dms.intake(shared, jobs).await;
            INTAKE
        });
        let (dms, shared) = (Arc::clone(&self.dms), Arc::clone(&run));
        tasks.spawn(async move {
            dms.words(shared).await;
            WORDS
        });
        // The member's login passed. The skeleton says `connected` once identity holds the node's
        // channel and the channel's door is open.
        io.connection(Connection::Connected);
        tracing::info!(workspace = %me.team, "logged in to Slack as a member of its workspace");
        // For the run's life: what the door did not bring is read, at its start and each hour.
        let (dms, shared) = (Arc::clone(&self.dms), Arc::clone(&run));
        tasks.spawn(async move {
            dms.sweep(shared).await;
            SWEEP
        });
        let mut checking: Pending<Login> = None;
        // A refusal seen while a check is on its way may be newer than it: checked once more.
        let mut again = false;
        let start = tokio::time::Instant::now();
        let mut check = tokio::time::interval_at(start + CHECK_EVERY, CHECK_EVERY);
        check.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            let event = tokio::select! {
                call = io.request() => Event::Call(call),
                checked = finish(&mut checking) => Event::Checked(checked),
                Some(ended) = tasks.join_next() => Event::Ended(ended),
                _ = check.tick() => Event::Check,
                _ = self.web.token_refused() => Event::Refused,
            };
            match event {
                Event::Call(Some(call)) => self.call(&io, call, &queue, &me)?,
                Event::Call(None) => return Ok(()),
                Event::Checked(checked) => {
                    checking = None;
                    match checked {
                        Ok(_) => {
                            lock(&self.state).checked_at = Some(Instant::now());
                        }
                        Err(Trouble::Refused(why)) => return Err(refuse(&io, why)),
                        Err(other) => tracing::warn!(error = %other.why(),
                            "auth.test did not answer: the node goes on, and it is asked again later"),
                    }
                    if std::mem::take(&mut again) {
                        checking = Some(self.check());
                    }
                }
                // Each goes on for as long as the run does, so one that ended failed: listen
                // starts again.
                Event::Ended(ended) => {
                    let why = match ended {
                        Ok(task) => format!("{task} ended"),
                        Err(error) => format!("a task of the node's messages failed: {error}"),
                    };
                    io.connection(Connection::Unreachable(why.clone()));
                    bail!(why);
                }
                Event::Check => {
                    if checking.is_none() {
                        checking = Some(self.check());
                    }
                }
                // `auth.test` says whether the token is refused, and in which words: a call
                // refused for a permission of its own leaves the connection as it is.
                Event::Refused => {
                    tracing::info!(
                        "Slack refused the member's token in a call: it is asked who the node is now"
                    );
                    if checking.is_none() {
                        checking = Some(self.check());
                    } else {
                        again = true;
                    }
                }
            }
        }
    }

    async fn send(&self, out: Outbound) -> Sent {
        self.dms.post(out).await
    }

    async fn open(&self, address: &str) -> Result<Opening, String> {
        self.dms.open(address).await
    }

    async fn find(&self, known: &[String]) -> Result<Option<Writer>, String> {
        self.dms.find(known).await
    }

    fn status(&self) -> ChannelStatus {
        let state = lock(&self.state);
        let now = Instant::now();
        let mut data = Map::new();
        if let Some(workspace) = &state.workspace {
            data.insert("workspace".to_string(), json!(workspace));
        }
        data.insert(
            "checked_ms_ago".to_string(),
            json!(state
                .checked_at
                .map(|at| now.saturating_duration_since(at).as_millis() as u64)),
        );
        data.insert("events_set_aside".to_string(), json!(state.events));
        let problem = self.dms.status(&mut data);
        ChannelStatus { data, problem }
    }
}

impl Slack {
    /// `auth.test` on its way: who the node is, when its token is still taken.
    fn check(&self) -> Pin<Box<dyn Future<Output = Login> + Send>> {
        let web = self.web.clone();
        let token = self.token.clone();
        Box::pin(async move { web.auth_test(&token).await })
    }

    /// A call of the door. One the app's signing secret did not sign is dropped without a word:
    /// every node of the channel gets every call, another workspace's app's too. Slack's is
    /// counted as passed; a message someone wrote in a DM goes to the worker that takes the
    /// messages, which tells whose the DM is, and anything else is set aside.
    fn call(
        &self,
        io: &Listen,
        mut call: Request,
        queue: &UnboundedSender<Job>,
        me: &Whoami,
    ) -> Result<()> {
        if sign::check(&self.signing_secret, &call.headers, &call.body, dm::now()).is_err() {
            return Ok(());
        }
        call.passed();
        match brings(&call.body, &me.user_id) {
            Read::Piece(piece) => {
                if queue.send(Job::Event(piece)).is_err() {
                    let why = format!("{INTAKE} is gone");
                    io.connection(Connection::Unreachable(why.clone()));
                    bail!(why);
                }
            }
            Read::Not(why) => {
                lock(&self.state).events += 1;
                tracing::debug!(why = %why, "a call of Slack's set aside");
            }
        }
        Ok(())
    }
}

/// The channel's door, as Slack calls it (docs/edge-ingress-spec-v6.md §18): the greeting Slack
/// makes when the address is saved in the app, which SY.edge answers, and the two headers a node
/// checks a call's signature with. Slack's greeting carries no token to compare.
fn door() -> DoorDeclaration {
    DoorDeclaration {
        greeting: DoorGreeting {
            method: "POST".to_string(),
            place: GreetingIn::Body,
            when: BTreeMap::from([("type".to_string(), "url_verification".to_string())]),
            give_back: "challenge".to_string(),
            token: None,
        },
        headers: vec![sign::SIGNATURE.to_string(), sign::TIMESTAMP.to_string()],
    }
}

/// What a call of Slack's brings: a message someone wrote in a DM or a group DM, or why it is
/// none the node takes. `own_user` is the node's own account.
fn brings(body: &[u8], own_user: &str) -> Read {
    let Ok(body) = serde_json::from_slice::<Value>(body) else {
        return Read::Not("its body is no JSON");
    };
    match body["type"].as_str() {
        Some("event_callback") => event::event(&body["event"], own_user),
        _ => Read::Not("no event"),
    }
}

/// Why a token is refused for its permissions, when it lacks one of the definition's. Slack says
/// what a token holds in its answer to `auth.test` (`held`). An answer that does not say it
/// refuses nothing: a permission missing is then said by the first call that needs it.
fn short(held: Option<&str>) -> Option<String> {
    let Some(held) = held else {
        tracing::warn!(
            "Slack did not say which permissions the member's token holds: they are not checked"
        );
        return None;
    };
    let missing = manifest::missing(held);
    (!missing.is_empty()).then(|| {
        format!(
            "the member's token lacks permissions of the app's definition ({}): authorize the \
             app again from the ED's Slack account, with the definition's permissions, and give \
             the token Slack gives it",
            missing.join(", ")
        )
    })
}

/// What a call on its way gives, when there is one.
async fn finish<T>(pending: &mut Pending<T>) -> T {
    match pending.as_mut() {
        Some(future) => future.await,
        None => std::future::pending().await,
    }
}

/// The node's credential is refused, by its shape or by Slack: the status says why, and the
/// skeleton waits for a new credential (or the node's config given again) before it starts
/// `listen` again.
fn refuse(io: &Listen, why: String) -> Error {
    io.connection(Connection::AuthFailed(why.clone()));
    anyhow!(why)
}

/// A call that gave nothing: a refusal waits for a person, anything else starts `listen` again.
fn stop(io: &Listen, trouble: Trouble) -> Error {
    match trouble {
        Trouble::Refused(why) => refuse(io, why),
        other => {
            let why = other.why();
            io.connection(Connection::Unreachable(why.clone()));
            anyhow!(why)
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    use io_skeleton::{Reach, Reply, Secret};

    fn config(credential: Value) -> Config {
        let mut secrets = BTreeMap::new();
        if let Value::Object(value) = credential {
            secrets.insert("auth".to_string(), Secret::new(value));
        }
        Config::new(Map::new(), secrets)
    }

    /// A member's credential, of made-up values.
    fn credential() -> Value {
        json!({"user_token": "xoxp-1", "signing_secret": "0123456789abcdef0123456789abcdef"})
    }

    #[test]
    fn the_contract_is_slacks_with_one_credential_and_is_called_in() {
        let contract = Slack::contract();
        assert!(contract.problems().is_empty(), "{:?}", contract.problems());
        assert_eq!(contract.channel(), "slack");
        assert_eq!(contract.key(), "slack");
        assert_eq!(contract.credentials().len(), 1);
        assert_eq!(contract.credentials()[0].name, "auth");
        assert_eq!(contract.credentials()[0].resource_type, "slack");
        assert!(contract.fields().is_empty());
        assert_eq!(
            contract.finds_by(),
            Some("email"),
            "a member the node has no address of is found by their email"
        );
        let Reach::CalledIn { family, door } = contract.reach() else {
            panic!("Slack calls the channel's door: {:?}", contract.reach());
        };
        assert_eq!(family, "io.slack.inbound.v1");
        // Slack's greeting when the door's address is saved in the app, answered by SY.edge.
        assert_eq!(door.greeting.method, "POST");
        assert_eq!(door.greeting.place, GreetingIn::Body);
        assert_eq!(
            door.greeting.when.get("type").map(String::as_str),
            Some("url_verification")
        );
        assert_eq!(door.greeting.give_back, "challenge");
        assert_eq!(door.greeting.token, None);
        // The two headers the signature is checked with, and no other.
        assert_eq!(
            door.headers,
            ["x-slack-signature", "x-slack-request-timestamp"]
        );
    }

    #[test]
    fn the_setup_is_the_workspaces_app_whoever_the_ed_is() {
        let setup = Slack::setup(&config(Value::Null), Some("Laura")).expect("a setup");
        assert_eq!(
            setup["manifest"]["display_information"]["name"],
            "Digital Executives"
        );
        assert!(setup["steps"].is_array());
        assert_eq!(Slack::setup(&config(Value::Null), None), Some(setup));
    }

    #[test]
    fn a_call_brings_a_persons_message_in_a_dm_and_sets_the_rest_aside() {
        let call = |body: Value| brings(body.to_string().as_bytes(), "U1");
        let message = json!({"type": "message", "channel_type": "im", "channel": "D1",
                             "user": "U2", "text": "hola", "ts": "1767225600.000100"});
        match call(json!({"type": "event_callback", "event": message.clone()})) {
            Read::Piece(piece) => {
                assert_eq!(piece.channel, "D1");
                assert_eq!(piece.user, "U2");
                assert_eq!(piece.text, "hola");
            }
            other => panic!("a person's message in a DM: {other:?}"),
        }
        // The node's own post comes by the door too, as every message of its DMs does.
        let mut own = message.clone();
        own["user"] = json!("U1");
        assert_eq!(
            call(json!({"type": "event_callback", "event": own})),
            Read::Not("its own")
        );
        // A group DM's message is taken as a DM's, and says it is one's (§12.17).
        let mut several = message.clone();
        several["channel_type"] = json!("mpim");
        several["channel"] = json!("G1");
        match call(json!({"type": "event_callback", "event": several})) {
            Read::Piece(piece) => assert!(piece.group && piece.channel == "G1"),
            other => panic!("a person's message in a group DM: {other:?}"),
        }
        // A channel's message: stage 6's next part.
        let mut channel = message.clone();
        channel["channel_type"] = json!("channel");
        assert_eq!(
            call(json!({"type": "event_callback", "event": channel})),
            Read::Not("not in a DM")
        );
        // Slack's greeting is SY.edge's to answer; whatever else is no event is not the node's.
        assert_eq!(
            call(json!({"type": "url_verification", "challenge": "c"})),
            Read::Not("no event")
        );
        assert_eq!(
            brings(b"token=1&x=2", "U1"),
            Read::Not("its body is no JSON")
        );
    }

    #[test]
    fn a_token_short_of_the_definitions_permissions_is_refused_by_what_it_lacks() {
        let whole = manifest::scopes().join(",");
        assert_eq!(short(Some(whole.as_str())), None);
        let lacking: Vec<String> = manifest::scopes()
            .into_iter()
            .filter(|scope| scope != "im:history")
            .collect();
        let why = short(Some(lacking.join(",").as_str())).expect("short of one");
        assert!(
            why.contains("(im:history)") && why.contains("authorize the app again"),
            "{why}"
        );
        // An answer that says nothing of the token's permissions refuses nothing.
        assert_eq!(short(None), None);
    }

    #[tokio::test]
    async fn a_fresh_instance_names_no_address_and_says_itself_in_the_status() {
        let dir = crate::store::tests::dir("app-fresh");
        let slack = Slack::start(
            &config(json!({"user_token": " xoxp-1 ", "signing_secret": " 0123abcd\n"})),
            &dir,
        )
        .await;
        // A machine with no root certificates cannot start one: nothing to say here then.
        let Ok(slack) = slack else { return };
        assert_eq!(slack.token, "xoxp-1", "a token is trimmed");
        assert_eq!(slack.signing_secret, "0123abcd", "and the signing secret");
        assert_eq!(slack.address(), None, "learned once logged in");
        let status = slack.status();
        assert_eq!(status.problem, None, "its store opened in its directory");
        let status = status.data;
        assert_eq!(status["events_set_aside"], 0);
        assert_eq!(status["events_of_other_accounts"], 0);
        assert_eq!(status["conversations"], 0);
        assert_eq!(status["group_dms"], 0);
        assert_eq!(status["read_again"], 0);
        assert!(status["checked_ms_ago"].is_null());
        assert!(status["read_whole_ms_ago"].is_null());
        assert!(status.get("workspace").is_none());
        // Nothing of the socket the node had before.
        assert!(status.get("renewals").is_none() && status.get("connected_ms_ago").is_none());
    }

    #[tokio::test]
    async fn an_answer_that_is_no_dms_or_says_nothing_is_not_sent() {
        let dir = crate::store::tests::dir("app-send");
        let slack = Slack::start(&config(credential()), &dir).await;
        let Ok(slack) = slack else { return };
        let out = |kind: &str, text: &str| Outbound {
            text: text.to_string(),
            files: Vec::new(),
            reply: Reply {
                kind: kind.to_string(),
                address: "D1".to_string(),
                params: json!({}),
            },
            answers: None,
            thread_id: None,
            notice: None,
            person_name: None,
            forward: None,
            cc: Vec::new(),
        };
        // Both are refused before anything is asked of Slack.
        let Sent::Failed(why) = slack.send(out("thread", "hello")).await else {
            panic!("a reply of another kind was sent");
        };
        assert!(why.contains("'thread'"), "{why}");
        // With no text and no file there is nothing to send.
        let Sent::Failed(why) = slack.send(out("dm", "  ")).await else {
            panic!("an empty message was sent");
        };
        assert!(why.contains("no text"), "{why}");
    }

    #[tokio::test]
    async fn an_instance_that_never_listened_opens_no_dm_and_finds_nobody() {
        let dir = crate::store::tests::dir("app-first");
        let slack = Slack::start(&config(credential()), &dir).await;
        let Ok(slack) = slack else { return };
        // Both are refused before anything is asked of Slack.
        let why = slack.open("T0123/U1").await.expect_err("not yet");
        assert!(why.contains("has not reached Slack yet"), "{why}");
        let why = slack
            .find(&["ana@lab.test".to_string()])
            .await
            .expect_err("not yet");
        assert!(why.contains("has not reached Slack yet"), "{why}");
    }

    #[tokio::test]
    async fn a_missing_field_starts_and_is_refused_when_it_listens() {
        let dir = crate::store::tests::dir("app-token");
        let slack = Slack::start(&config(json!({"user_token": "xoxp-1"})), &dir).await;
        let Ok(slack) = slack else { return };
        assert_eq!(slack.signing_secret, "", "refused in listen, not at start");
        // What `listen` says of it before anything is asked of Slack.
        let why = web::token_shape(&slack.token)
            .and_then(|()| sign::secret_shape(&slack.signing_secret))
            .expect_err("no signing secret");
        assert!(why.contains("holds no signing_secret"), "{why}");
    }
}
