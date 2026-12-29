//! io.chat.slack's channel: an ED's own Slack app, reached by Socket Mode (docs/io/io-slack-v1.md
//! §3, §7 stages 1 and 2). The node checks its tokens with `auth.test`, which also says who the app
//! is in its workspace, opens a Socket Mode connection, acknowledges every envelope at once, and
//! opens the next connection when Slack warns it will close this one. A person's message in a DM
//! with the app is taken (`dm`), and the ED's answer goes in that DM; any other event is
//! acknowledged and set aside, and counted in the status: channels and threads come with stage 3.
//! The ED writes first in a DM the node opens, to a person by their address in Slack or, with
//! none, to the member Slack answers for by their email (§10, `first`).
//! An app uninstalled says so on the socket; an app deleted says nothing, so `auth.test` runs again
//! every 15 minutes.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use io_skeleton::anyhow::{anyhow, bail, Error, Result};
use io_skeleton::serde_json::{json, Map, Value};
use io_skeleton::{
    async_trait, Channel, ChannelStatus, Config, Connection, Contract, Listen, Opening, Outbound,
    Sent, Writer,
};
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::task::{JoinError, JoinSet};
use tokio::time::MissedTickBehavior;
use tokio_tungstenite::tungstenite::{self, Message};

use crate::dm::{Dms, Job};
use crate::event::{self, Read};
use crate::first;
use crate::manifest;
use crate::socket::{self, Frame, Socket};
use crate::web::{self, Token, Trouble, Web, Whoami};

/// How often `auth.test` runs again: an app deleted sends nothing and leaves its socket silent, and
/// its bot token answers `account_inactive` (stage 0).
const CHECK_EVERY: Duration = Duration::from_secs(15 * 60);
/// How often the node pings Slack on its connections.
const PING_EVERY: Duration = Duration::from_secs(30);
/// A connection that says nothing for this long, pings answered or not, is taken as lost.
const SILENCE_MAX: Duration = Duration::from_secs(120);
/// A connection's opening, past which it counts as failed.
const OPEN_TIME: Duration = Duration::from_secs(30);

/// The names of the tasks a run of `listen` keeps beside its connection.
const INTAKE: &str = "the worker that takes the messages";
const WORDS: &str = "the reader of the windows' words";
const SWEEP: &str = "the reading of the DMs";

/// The node's channel: the app's two tokens, its DMs, and what it says of its connection.
pub struct Slack {
    bot_token: String,
    app_token: String,
    web: Web,
    tls: Arc<rustls::ClientConfig>,
    dms: Arc<Dms>,
    state: Arc<Mutex<State>>,
}

/// What the status says of the connection (no Slack id: no status carries the address).
#[derive(Debug, Default)]
struct State {
    /// The workspace's name, as `auth.test` gave it.
    workspace: Option<String>,
    connected_at: Option<Instant>,
    /// Connections that took over from one Slack closed.
    renewals: u64,
    /// The last `auth.test` that went well.
    checked_at: Option<Instant>,
    /// Events acknowledged and set aside: whatever is no person's message in a DM with the app.
    events: u64,
}

/// A call or an opening on its way, awaited beside the connections.
type Pending<T> = Option<Pin<Box<dyn Future<Output = T> + Send>>>;

/// What woke the loop.
enum Event {
    Current(Option<Result<Message, tungstenite::Error>>),
    Next(Option<Result<Message, tungstenite::Error>>),
    Opened(Result<Socket, Trouble>),
    Checked(Result<Whoami, Trouble>),
    /// One of the run's tasks ended.
    Ended(Result<&'static str, JoinError>),
    Ping,
    Check,
}

#[async_trait]
impl Channel for Slack {
    fn contract() -> Contract {
        Contract::new("slack", "slack")
            .secret("auth", "slack")
            .dials_out()
            .finds_people_by(first::FINDS_BY)
    }

    async fn start(config: &Config, dir: &Path) -> Result<Self> {
        // A token missing is refused in `listen`, where the node waits for a new credential.
        let token = |field: &str| {
            config
                .secret("auth")
                .ok()
                .and_then(|secret| secret.text(field).ok())
                .map(str::trim)
                .unwrap_or_default()
                .to_string()
        };
        let web = Web::new()?;
        let bot_token = token("bot_token");
        Ok(Self {
            app_token: token("app_token"),
            tls: socket::tls().map_err(|error| anyhow!(error))?,
            dms: Arc::new(Dms::new(web.clone(), bot_token.clone(), dir)),
            bot_token,
            web,
            state: Arc::new(Mutex::new(State::default())),
        })
    }

    /// Learned once connected: the app's bot user in its workspace (`Listen::address`).
    fn address(&self) -> Option<String> {
        None
    }

    fn setup(_config: &Config, person: Option<&str>) -> Option<Map<String, Value>> {
        Some(manifest::setup(person))
    }

    async fn listen(&self, io: Listen) -> Result<()> {
        io.connection(Connection::Connecting);
        for (token, value) in [(Token::Bot, &self.bot_token), (Token::App, &self.app_token)] {
            if let Err(why) = web::shape(token, value) {
                return Err(refuse(&io, why));
            }
        }
        let me = self
            .web
            .auth_test(&self.bot_token)
            .await
            .map_err(|trouble| stop(&io, trouble))?;
        io.address(&me.address());
        lock(&self.state).workspace = Some(me.team.clone());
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
        let mut connected = false;
        let mut current = self.opening().await.map_err(|trouble| stop(&io, trouble))?;
        let mut next: Option<Socket> = None;
        let mut opening: Pending<Result<Socket, Trouble>> = None;
        let mut checking: Pending<Result<Whoami, Trouble>> = None;
        let mut heard = Instant::now();
        let start = tokio::time::Instant::now();
        let mut ping = tokio::time::interval_at(start + PING_EVERY, PING_EVERY);
        ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut check = tokio::time::interval_at(start + CHECK_EVERY, CHECK_EVERY);
        check.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            let event = tokio::select! {
                frame = current.next() => Event::Current(frame),
                frame = next_frame(&mut next) => Event::Next(frame),
                opened = finish(&mut opening) => Event::Opened(opened),
                checked = finish(&mut checking) => Event::Checked(checked),
                Some(ended) = tasks.join_next() => Event::Ended(ended),
                _ = ping.tick() => Event::Ping,
                _ = check.tick() => Event::Check,
            };
            match event {
                Event::Current(Some(Ok(message))) if !matches!(message, Message::Close(_)) => {
                    heard = Instant::now();
                    let Message::Text(text) = message else {
                        continue;
                    };
                    match socket::read(&text) {
                        Frame::Hello => {
                            io.connection(Connection::Connected);
                            lock(&self.state).connected_at = Some(Instant::now());
                            tracing::info!(workspace = %me.team, "connected to Slack by Socket Mode");
                            self.dms.heard();
                            // Once in a run: what came while the node was not there is read.
                            if !connected {
                                connected = true;
                                let (dms, shared) = (Arc::clone(&self.dms), Arc::clone(&run));
                                tasks.spawn(async move {
                                    dms.sweep(shared).await;
                                    SWEEP
                                });
                            }
                        }
                        Frame::Disconnect(reason) if reason == "link_disabled" => {
                            return Err(refuse(
                                &io,
                                "Slack closed the connection for good: Socket Mode was turned off \
                                 in the app's settings; turn it on again, then save the credential \
                                 again"
                                    .to_string(),
                            ));
                        }
                        Frame::Disconnect(reason) => {
                            if next.is_none() && opening.is_none() {
                                tracing::info!(reason = %reason,
                                    "Slack closes this connection soon: the next one opens");
                                opening = Some(self.opening());
                            }
                        }
                        Frame::Envelope { id, kind, payload } => {
                            self.envelope(&io, &mut current, &queue, &id, &kind, &payload, &me)
                                .await?;
                        }
                        Frame::Other => {}
                    }
                }
                // Closed: the next connection takes over, or listen ends and starts again.
                Event::Current(_) => {
                    let renewed = match (next.take(), opening.take()) {
                        (Some(socket), _) => socket,
                        (None, Some(opened)) => {
                            opened.await.map_err(|trouble| stop(&io, trouble))?
                        }
                        (None, None) => {
                            let why = "Slack closed the Socket Mode connection".to_string();
                            io.connection(Connection::Unreachable(why.clone()));
                            bail!(why);
                        }
                    };
                    current = renewed;
                    heard = Instant::now();
                    lock(&self.state).renewals += 1;
                    tracing::info!("the next Socket Mode connection took over");
                }
                Event::Next(Some(Ok(message))) if !matches!(message, Message::Close(_)) => {
                    let Message::Text(text) = message else {
                        continue;
                    };
                    match socket::read(&text) {
                        Frame::Envelope { id, kind, payload } => {
                            if let Some(socket) = next.as_mut() {
                                self.envelope(&io, socket, &queue, &id, &kind, &payload, &me)
                                    .await?;
                            }
                        }
                        Frame::Hello => tracing::debug!("the next Socket Mode connection is open"),
                        Frame::Disconnect(_) | Frame::Other => {}
                    }
                }
                Event::Next(_) => {
                    next = None;
                    tracing::warn!("the next Socket Mode connection closed before it took over");
                }
                Event::Opened(opened) => {
                    opening = None;
                    match opened {
                        Ok(socket) => next = Some(socket),
                        Err(Trouble::Refused(why)) => return Err(refuse(&io, why)),
                        Err(other) => tracing::warn!(error = %other.why(),
                            "the next Socket Mode connection did not open: listen starts again when this one closes"),
                    }
                }
                Event::Checked(checked) => {
                    checking = None;
                    match checked {
                        Ok(_) => {
                            lock(&self.state).checked_at = Some(Instant::now());
                        }
                        Err(Trouble::Refused(why)) => return Err(refuse(&io, why)),
                        Err(other) => tracing::warn!(error = %other.why(),
                            "auth.test did not answer: the connection goes on, and it is asked again later"),
                    }
                }
                // The reading of the DMs ends when each was asked for; the two others go on for
                // as long as the run does, so one that ended failed: listen starts again.
                Event::Ended(Ok(SWEEP)) => {}
                Event::Ended(ended) => {
                    let why = match ended {
                        Ok(task) => format!("{task} ended"),
                        Err(error) => format!("a task of the node's messages failed: {error}"),
                    };
                    io.connection(Connection::Unreachable(why.clone()));
                    bail!(why);
                }
                Event::Ping => {
                    if heard.elapsed() > SILENCE_MAX {
                        let why = format!(
                            "Slack said nothing on the Socket Mode connection for {} s: it is taken as lost",
                            SILENCE_MAX.as_secs()
                        );
                        io.connection(Connection::Unreachable(why.clone()));
                        bail!(why);
                    }
                    for socket in std::iter::once(&mut current).chain(next.as_mut()) {
                        if let Err(error) = socket.send(Message::Ping(Vec::new())).await {
                            tracing::debug!(error = %error, "a ping did not go");
                        }
                    }
                    if connected {
                        self.dms.heard();
                    }
                }
                Event::Check => {
                    if checking.is_none() {
                        let web = self.web.clone();
                        let bot_token = self.bot_token.clone();
                        checking = Some(Box::pin(async move { web.auth_test(&bot_token).await }));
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
        let ms_ago = |at: Instant| now.saturating_duration_since(at).as_millis() as u64;
        let mut data = Map::new();
        if let Some(workspace) = &state.workspace {
            data.insert("workspace".to_string(), json!(workspace));
        }
        data.insert(
            "connected_ms_ago".to_string(),
            json!(state.connected_at.map(ms_ago)),
        );
        data.insert("renewals".to_string(), json!(state.renewals));
        data.insert(
            "checked_ms_ago".to_string(),
            json!(state.checked_at.map(ms_ago)),
        );
        data.insert("events_set_aside".to_string(), json!(state.events));
        let problem = self.dms.status(&mut data);
        ChannelStatus { data, problem }
    }
}

impl Slack {
    /// A new Socket Mode connection: its address from Slack, then the connection.
    fn opening(&self) -> Pin<Box<dyn Future<Output = Result<Socket, Trouble>> + Send>> {
        let web = self.web.clone();
        let app_token = self.app_token.clone();
        let tls = Arc::clone(&self.tls);
        Box::pin(async move {
            let url = web.open_connection(&app_token).await?;
            match tokio::time::timeout(OPEN_TIME, socket::open(&url, tls)).await {
                Ok(opened) => opened.map_err(Trouble::Unreachable),
                Err(_) => Err(Trouble::Unreachable(format!(
                    "the Socket Mode connection did not open in {} s",
                    OPEN_TIME.as_secs()
                ))),
            }
        })
    }

    /// An envelope, acknowledged at once on the connection it came by. One that says the app was
    /// uninstalled ends `listen` until a new credential comes. A person's message in a DM with the
    /// app goes to the worker that takes the messages; anything else is set aside.
    async fn envelope(
        &self,
        io: &Listen,
        socket: &mut Socket,
        queue: &UnboundedSender<Job>,
        id: &str,
        kind: &str,
        payload: &Value,
        me: &Whoami,
    ) -> Result<()> {
        if let Err(error) = socket.send(socket::ack(id)).await {
            tracing::warn!(error = %error, "an envelope's acknowledgement did not go: Slack sends it again");
        }
        if gone(payload, &me.user_id) {
            return Err(refuse(
                io,
                "the app was uninstalled from its workspace: install it again and give its new \
                 bot token"
                    .to_string(),
            ));
        }
        match event::event(&payload["event"], &me.user_id) {
            Read::Piece(piece) => {
                if queue.send(Job::Event(piece)).is_err() {
                    let why = format!("{INTAKE} is gone");
                    io.connection(Connection::Unreachable(why.clone()));
                    bail!(why);
                }
            }
            Read::Not(why) => {
                lock(&self.state).events += 1;
                tracing::debug!(kind = %kind, why = %why,
                    event = %payload["event"]["type"].as_str().unwrap_or_default(),
                    "an event set aside");
            }
        }
        Ok(())
    }
}

/// Whether an event says the app is gone from its workspace: `app_uninstalled`, or
/// `tokens_revoked` naming its bot user (both come on an uninstall, stage 0).
fn gone(payload: &Value, bot_user: &str) -> bool {
    let event = &payload["event"];
    match event["type"].as_str() {
        Some("app_uninstalled") => true,
        Some("tokens_revoked") => event["tokens"]["bot"]
            .as_array()
            .is_some_and(|bots| bots.iter().any(|bot| bot == bot_user)),
        _ => false,
    }
}

/// The next frame of the next connection, when there is one.
async fn next_frame(socket: &mut Option<Socket>) -> Option<Result<Message, tungstenite::Error>> {
    match socket.as_mut() {
        Some(socket) => socket.next().await,
        None => std::future::pending().await,
    }
}

/// What a call or an opening on its way gives, when there is one.
async fn finish<T>(pending: &mut Pending<T>) -> T {
    match pending.as_mut() {
        Some(future) => future.await,
        None => std::future::pending().await,
    }
}

/// Slack refused the app's tokens: the status says why, and the skeleton waits for a new credential
/// (or the node's config given again) before it starts `listen` again.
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
    use std::collections::BTreeMap;

    use io_skeleton::{File, Reply, Secret};

    fn config(tokens: Value) -> Config {
        let mut secrets = BTreeMap::new();
        if let Value::Object(value) = tokens {
            secrets.insert("auth".to_string(), Secret::new(value));
        }
        Config::new(Map::new(), secrets)
    }

    #[test]
    fn the_contract_is_slacks_with_one_credential_and_dials_out() {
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
    }

    #[test]
    fn an_uninstall_is_told_by_either_of_its_events() {
        assert!(gone(&json!({"event": {"type": "app_uninstalled"}}), "U1"));
        assert!(gone(
            &json!({"event": {"type": "tokens_revoked", "tokens": {"bot": ["U1"]}}}),
            "U1"
        ));
        assert!(!gone(
            &json!({"event": {"type": "tokens_revoked", "tokens": {"oauth": ["U1"], "bot": ["U2"]}}}),
            "U1"
        ));
        assert!(!gone(&json!({"event": {"type": "message"}}), "U1"));
    }

    #[test]
    fn the_setup_is_asked_with_the_eds_name() {
        let setup = Slack::setup(&config(Value::Null), Some("Laura")).expect("a setup");
        assert_eq!(setup["manifest"]["display_information"]["name"], "Laura");
        assert!(setup["steps"].is_array());
    }

    #[tokio::test]
    async fn a_fresh_instance_names_no_address_and_says_its_connection_in_the_status() {
        let dir = crate::store::tests::dir("app-fresh");
        let slack = Slack::start(
            &config(json!({"bot_token": " xoxb-1 ", "app_token": "xapp-1"})),
            &dir,
        )
        .await;
        // A machine with no root certificates cannot start one: nothing to say here then.
        let Ok(slack) = slack else { return };
        assert_eq!(slack.bot_token, "xoxb-1", "a token is trimmed");
        assert_eq!(slack.address(), None, "learned once connected");
        let status = slack.status();
        assert_eq!(status.problem, None, "its store opened in its directory");
        let status = status.data;
        assert_eq!(status["renewals"], 0);
        assert_eq!(status["events_set_aside"], 0);
        assert_eq!(status["conversations"], 0);
        assert_eq!(status["read_again"], 0);
        assert!(status["connected_ms_ago"].is_null());
        assert!(status.get("workspace").is_none());
    }

    #[tokio::test]
    async fn an_answer_that_is_no_dms_or_carries_files_is_not_sent() {
        let dir = crate::store::tests::dir("app-send");
        let slack = Slack::start(
            &config(json!({"bot_token": "xoxb-1", "app_token": "xapp-1"})),
            &dir,
        )
        .await;
        let Ok(slack) = slack else { return };
        let out = |kind: &str, files: Vec<File>| Outbound {
            text: "hello".to_string(),
            files,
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
        let Sent::Failed(why) = slack.send(out("thread", Vec::new())).await else {
            panic!("a reply of another kind was sent");
        };
        assert!(why.contains("'thread'"), "{why}");
        let file = File {
            name: "a.txt".to_string(),
            mime: None,
            bytes: vec![1],
        };
        let Sent::Failed(why) = slack.send(out("dm", vec![file])).await else {
            panic!("a file was sent");
        };
        assert!(why.contains("no files yet"), "{why}");
    }

    #[tokio::test]
    async fn an_instance_that_never_listened_opens_no_dm_and_finds_nobody() {
        let dir = crate::store::tests::dir("app-first");
        let slack = Slack::start(
            &config(json!({"bot_token": "xoxb-1", "app_token": "xapp-1"})),
            &dir,
        )
        .await;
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
    async fn a_missing_token_starts_and_is_refused_when_it_listens() {
        let dir = crate::store::tests::dir("app-token");
        let slack = Slack::start(&config(json!({"bot_token": "xoxb-1"})), &dir).await;
        let Ok(slack) = slack else { return };
        assert_eq!(slack.app_token, "", "refused in listen, not at start");
    }
}
