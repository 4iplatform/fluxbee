//! What a channel's `listen` uses: hand an arrival over, take a call from SY.edge, report its
//! connection (docs/io/io-skeleton-v1.md §3). The skeleton holds the other ends.

use std::sync::{Arc, PoisonError};
use std::time::Instant;

use fluxbee_sdk::delivery::retry_delay;
use serde_json::{json, Map, Value};
use tokio::sync::{mpsc, oneshot, watch, Mutex};

use crate::message::{Arrival, NotTaken, STOPPED};
use crate::tally::{Tally, IN_A_ROW};

/// The connection of a channel that dials out, as its status reports it (`extensions.connection`,
/// the fields SY.deploy reads).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connection {
    Connecting,
    Connected,
    /// The channel refused the node's credentials.
    AuthFailed(String),
    /// The channel's certificate is not trusted; the user may accept it by its fingerprint.
    UntrustedCertificate {
        detail: String,
        fingerprint: String,
        subject: String,
        issuer: String,
    },
    /// The channel cannot be reached.
    Unreachable(String),
}

impl Connection {
    /// The state's name: `connecting`, `connected`, `auth_failed`, `untrusted_certificate` or
    /// `unreachable`.
    pub fn state(&self) -> &'static str {
        match self {
            Connection::Connecting => "connecting",
            Connection::Connected => "connected",
            Connection::AuthFailed(_) => "auth_failed",
            Connection::UntrustedCertificate { .. } => "untrusted_certificate",
            Connection::Unreachable(_) => "unreachable",
        }
    }

    pub fn is_connected(&self) -> bool {
        matches!(self, Connection::Connected)
    }

    /// `extensions.connection`: `{state, detail}`, and a certificate's `fingerprint`, `subject` and
    /// `issuer`.
    pub fn to_status(&self) -> Value {
        match self {
            Connection::Connecting | Connection::Connected => json!({"state": self.state()}),
            Connection::AuthFailed(detail) | Connection::Unreachable(detail) => {
                json!({"state": self.state(), "detail": detail})
            }
            Connection::UntrustedCertificate {
                detail,
                fingerprint,
                subject,
                issuer,
            } => json!({
                "state": self.state(),
                "detail": detail,
                "fingerprint": fingerprint,
                "subject": subject,
                "issuer": issuer,
            }),
        }
    }
}

/// A call from SY.edge to a channel that is called in.
#[derive(Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: Option<String>,
    pub headers: Map<String, Value>,
    /// The call's body: its JSON, or a string, as SY.edge gives it.
    pub body: Value,
    answer: Option<oneshot::Sender<Value>>,
}

impl Request {
    /// A call; `answer` takes its reply when the call waits for one.
    pub fn new(
        method: &str,
        path: &str,
        query: Option<String>,
        headers: Map<String, Value>,
        body: Value,
        answer: Option<oneshot::Sender<Value>>,
    ) -> Self {
        Self {
            method: method.to_string(),
            path: path.to_string(),
            query,
            headers,
            body,
            answer,
        }
    }

    /// Answers the call: HTTP 200 with `body`. False when the call waits for no reply, or no longer.
    pub fn reply(mut self, body: Value) -> bool {
        match self.answer.take() {
            Some(answer) => answer.send(body).is_ok(),
            None => false,
        }
    }
}

/// An arrival handed to the skeleton, with where its answer goes.
pub(crate) struct Handoff {
    pub arrival: Arrival,
    pub answer: oneshot::Sender<Result<(), NotTaken>>,
}

/// What a channel's `listen` gets. Cloning it lets a channel's own tasks use it too.
#[derive(Clone)]
pub struct Listen {
    arrivals: mpsc::Sender<Handoff>,
    requests: Arc<Mutex<mpsc::Receiver<Request>>>,
    connection: Arc<watch::Sender<Connection>>,
    /// The node's own address in its channel, once the channel knows it.
    address: Arc<watch::Sender<Option<String>>>,
    /// What `arrived` answered, for the status (FINDINGS A-442).
    tally: Arc<std::sync::Mutex<Tally>>,
}

/// The skeleton's ends of a `Listen`.
pub(crate) struct ListenEnds {
    pub arrivals: mpsc::Receiver<Handoff>,
    pub requests: mpsc::Sender<Request>,
    pub connection: watch::Receiver<Connection>,
    pub address: watch::Receiver<Option<String>>,
}

/// A `Listen` and the skeleton's ends, each queue holding `capacity` items; what `arrived` answers
/// is counted in `tally`.
pub(crate) fn listen_pair(
    capacity: usize,
    tally: Arc<std::sync::Mutex<Tally>>,
) -> (Listen, ListenEnds) {
    let (arrivals_tx, arrivals_rx) = mpsc::channel(capacity);
    let (requests_tx, requests_rx) = mpsc::channel(capacity);
    let (connection_tx, connection_rx) = watch::channel(Connection::Connecting);
    let (address_tx, address_rx) = watch::channel(None);
    (
        Listen {
            arrivals: arrivals_tx,
            requests: Arc::new(Mutex::new(requests_rx)),
            connection: Arc::new(connection_tx),
            address: Arc::new(address_tx),
            tally,
        },
        ListenEnds {
            arrivals: arrivals_rx,
            requests: requests_tx,
            connection: connection_rx,
            address: address_rx,
        },
    )
}

/// Whether an instance's channel proved the node's address: its server took its login, at least
/// once (row 10; docs/ich-and-identifiers-v1.md §5: an address is "proven by its node's login, and
/// written when it connects"). Until then nothing of the node is written in identity. A channel
/// that reports no connection logs in nowhere: it has nothing to prove.
pub(crate) struct Login {
    connection: Option<watch::Receiver<Connection>>,
    taken: bool,
}

impl Login {
    /// Of a channel that reports its connection.
    pub fn of(connection: watch::Receiver<Connection>) -> Self {
        Self {
            connection: Some(connection),
            taken: false,
        }
    }

    /// Of a channel that reports none.
    pub fn none() -> Self {
        Self {
            connection: None,
            taken: true,
        }
    }

    /// Whether the channel's server took the login, now or earlier in this instance: a login that
    /// fails later takes nothing back.
    pub fn taken(&mut self) -> bool {
        if !self.taken {
            self.taken = self
                .connection
                .as_mut()
                .is_some_and(|connection| connection.borrow_and_update().is_connected());
        }
        self.taken
    }

    /// Waits until the connection says something new. For ever once the login was taken, and once
    /// the instance's `Listen` is gone: it is being replaced, and its tasks end with it.
    pub async fn changed(&mut self) {
        if !self.taken {
            if let Some(connection) = self.connection.as_mut() {
                if connection.changed().await.is_ok() {
                    self.taken = connection.borrow_and_update().is_connected();
                    return;
                }
            }
        }
        std::future::pending::<()>().await;
    }
}

impl Listen {
    /// Hands an arrival to the skeleton. `Ok` once the skeleton took it: for a channel whose messages
    /// arrive in pieces, once it waits in its window; for one whose messages arrive whole, once its
    /// message reached its node. `NotTaken` says why not, and whether that lasts: for the moment, the
    /// channel keeps the arrival and brings it again after its `wait`; lasting, it goes on without it.
    /// The answer is counted for the status (`extensions.arrivals`).
    pub async fn arrived(&self, arrival: Arrival) -> Result<(), NotTaken> {
        let id = arrival.id.trim().to_string();
        let mut taken = self.hand_over(arrival).await;
        self.count(&id, &mut taken);
        taken
    }

    async fn hand_over(&self, arrival: Arrival) -> Result<(), NotTaken> {
        if let Some(problem) = arrival.problem() {
            tracing::error!(id = %arrival.id, problem = %problem, "the IO built an arrival wrong: not taken");
            return Err(NotTaken::lasting(&format!("invalid_arrival: {problem}")));
        }
        let (answer, answered) = oneshot::channel();
        self.arrivals
            .send(Handoff { arrival, answer })
            .await
            .map_err(|_| NotTaken::new(STOPPED))?;
        answered
            .await
            .unwrap_or_else(|_| Err(NotTaken::new(STOPPED)))
    }

    /// Counts what `arrived` answered: `Ok` as taken, a lasting refusal as refused (A-442). One not
    /// taken for the moment is neither: it waits in its channel, longer each time, and the status says
    /// so (A-454).
    fn count(&self, id: &str, taken: &mut Result<(), NotTaken>) {
        let now = Instant::now();
        let mut tally = self.tally.lock().unwrap_or_else(PoisonError::into_inner);
        match taken {
            Err(refusal) if refusal.reason == STOPPED => return,
            Err(refusal) if !refusal.lasting => {
                let tries = tally.waits(now, &refusal.reason);
                refusal.wait = retry_delay(tries);
                if tries == 1 {
                    tracing::warn!(id = %id, reason = %refusal.reason,
                        "an arrival is not taken for the moment: it waits in its channel, and is brought again");
                }
                return;
            }
            _ => {}
        }
        if let Some(waited) = tally.waited(now) {
            tracing::info!(id = %id, waited_s = waited.as_secs(),
                "the arrival that waited in its channel waits no more");
        }
        match taken {
            Ok(()) => {
                if tally.ok(now) {
                    tracing::info!(
                        in_a_row = IN_A_ROW,
                        "arrivals are taken again: the node is no longer degraded by its arrivals"
                    );
                }
            }
            Err(refusal) => {
                tracing::warn!(id = %id, reason = %refusal.reason,
                    "an arrival was refused for good: the channel goes on without it");
                let tag = Some(id).filter(|id| !id.is_empty());
                if tally.not_ok(now, &refusal.reason, tag) {
                    tracing::warn!(
                        in_a_row = IN_A_ROW,
                        "arrivals in a row were refused for good: the node reads DEGRADED \
                         (arrivals_refused) until as many are taken or a new instance starts"
                    );
                }
            }
        }
    }

    /// The next call from SY.edge, for a channel that is called in. `None` once the skeleton stops
    /// this instance.
    pub async fn request(&self) -> Option<Request> {
        self.requests.lock().await.recv().await
    }

    /// Reports the connection of a channel that dials out. The last report is the status's.
    pub fn connection(&self, state: Connection) {
        self.connection.send_replace(state);
    }

    /// Tells the node's own address in its channel, once the channel knows it (a channel whose
    /// `address` is `None`). Until then nothing is taken from the channel and nothing is sent: an
    /// arrival is not taken (`no_address`), for the moment. Blank, it is not taken. The skeleton
    /// writes the node's channel in identity from it (row 10).
    pub fn address(&self, address: &str) {
        let address = address.trim();
        if address.is_empty() {
            tracing::error!("the channel told a blank address: not taken");
            return;
        }
        self.address.send_replace(Some(address.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::{Conversation, Writer};
    use crate::tally::ARRIVALS;

    fn arrival(id: &str) -> Arrival {
        Arrival::new(Writer::person("u-1"), Conversation::pair(), id, "hi")
    }

    fn tally() -> Arc<std::sync::Mutex<Tally>> {
        Arc::new(std::sync::Mutex::new(Tally::new(&ARRIVALS)))
    }

    fn pair(capacity: usize) -> (Listen, ListenEnds) {
        listen_pair(capacity, tally())
    }

    #[tokio::test]
    async fn arrived_counts_what_was_taken_and_what_was_refused_for_good() {
        let (listen, mut ends) = pair(8);
        let core = tokio::spawn(async move {
            while let Some(handoff) = ends.arrivals.recv().await {
                let answer = match handoff.arrival.id.as_str() {
                    "gone" => Err(NotTaken::lasting("identity_refused: ILK_DELETED")),
                    "later" => Err(NotTaken::new("router_down")),
                    _ => Ok(()),
                };
                handoff.answer.send(answer).expect("answer");
            }
        });
        assert_eq!(listen.arrived(arrival("m-1")).await, Ok(()));
        let refused = listen.arrived(arrival("gone")).await.unwrap_err();
        assert!(refused.lasting);
        for wait in [5, 10, 20] {
            let later = listen.arrived(arrival("later")).await.unwrap_err();
            assert!(!later.lasting, "the moment's is tried again");
            assert_eq!(later.wait.as_secs(), wait, "later each time");
        }
        let waiting = listen.tally.lock().unwrap().status(Instant::now())["waiting"].clone();
        assert_eq!(waiting["reason"], "router_down");
        assert_eq!(waiting["tries"], 3);
        let wrong = listen.arrived(arrival(" ")).await.unwrap_err();
        assert!(wrong.lasting, "an arrival built wrong is lasting");
        assert!(wrong.reason.starts_with("invalid_arrival"), "{wrong}");

        let status = listen.tally.lock().unwrap().status(Instant::now());
        assert_eq!(status["taken"], 1);
        assert_eq!(status["refused"], 2, "the moment's is not counted");
        assert!(status.get("waiting").is_none(), "nothing waits any more");
        assert_eq!(status["refused_in_a_row"], 2);
        assert_eq!(
            status["last_refusal"]["reason"],
            "invalid_arrival: the arrival has no id"
        );
        assert!(
            status["last_refusal"]["id"].is_null(),
            "an arrival with no id names none"
        );

        listen.arrived(arrival("gone")).await.unwrap_err();
        assert_eq!(
            listen.tally.lock().unwrap().status(Instant::now())["state"],
            "refusing",
            "three in a row refused for good"
        );
        drop(listen);
        core.await.expect("core");
    }

    #[tokio::test]
    async fn an_arrival_gets_the_skeletons_answer() {
        let (listen, mut ends) = pair(4);
        let core = tokio::spawn(async move {
            let first = ends.arrivals.recv().await.expect("first");
            assert_eq!(first.arrival.id, "m-1");
            first.answer.send(Ok(())).expect("answer");
            let second = ends.arrivals.recv().await.expect("second");
            second
                .answer
                .send(Err(NotTaken::new("router_down")))
                .expect("answer");
        });
        assert_eq!(listen.arrived(arrival("m-1")).await, Ok(()));
        assert_eq!(
            listen.arrived(arrival("m-2")).await,
            Err(NotTaken::new("router_down"))
        );
        core.await.expect("core");
    }

    #[tokio::test]
    async fn an_arrival_unfit_or_unanswered_is_not_taken() {
        let (listen, ends) = pair(4);
        let unfit = listen.arrived(arrival(" ")).await.unwrap_err();
        assert!(unfit.reason.starts_with("invalid_arrival"), "{unfit}");
        drop(ends);
        assert_eq!(
            listen.arrived(arrival("m-1")).await,
            Err(NotTaken::new(STOPPED))
        );
    }

    #[tokio::test]
    async fn a_request_is_answered_once() {
        let (listen, ends) = pair(4);
        let (answer, answered) = oneshot::channel();
        ends.requests
            .send(Request::new(
                "POST",
                "/",
                None,
                Map::new(),
                json!({"x": 1}),
                Some(answer),
            ))
            .await
            .expect("send");
        let request = listen.request().await.expect("request");
        assert_eq!(request.body["x"], 1);
        assert!(request.reply(json!({"ok": true})));
        assert_eq!(answered.await.expect("reply")["ok"], true);
        let no_wait = Request::new("POST", "/", None, Map::new(), Value::Null, None);
        assert!(!no_wait.reply(json!({})));
        drop(ends.requests);
        assert!(listen.request().await.is_none());
    }

    #[test]
    fn the_connection_reports_the_fields_sy_deploy_reads() {
        let (listen, ends) = pair(1);
        assert_eq!(ends.connection.borrow().state(), "connecting");
        listen.connection(Connection::UntrustedCertificate {
            detail: "self-signed".to_string(),
            fingerprint: "AB:CD".to_string(),
            subject: "CN=mail".to_string(),
            issuer: "CN=mail".to_string(),
        });
        let status = ends.connection.borrow().to_status();
        assert_eq!(status["state"], "untrusted_certificate");
        assert_eq!(status["fingerprint"], "AB:CD");
        listen.connection(Connection::Connected);
        assert!(ends.connection.borrow().is_connected());
        assert_eq!(
            Connection::AuthFailed("bad password".to_string()).to_status(),
            json!({"state": "auth_failed", "detail": "bad password"})
        );
    }

    /// The address is proven by the login (row 10): not while the channel connects or its server
    /// refuses it, from the moment its server takes it, and for good, whatever the connection says
    /// later in the instance.
    #[tokio::test]
    async fn a_login_is_taken_once_its_server_takes_it_and_stays_taken() {
        let (listen, ends) = pair(1);
        let mut login = Login::of(ends.connection.clone());
        assert!(!login.taken(), "connecting proves nothing");
        listen.connection(Connection::AuthFailed("bad password".to_string()));
        login.changed().await;
        assert!(!login.taken(), "a refused login proves nothing");
        listen.connection(Connection::Connected);
        login.changed().await;
        assert!(login.taken());
        listen.connection(Connection::Unreachable("reset".to_string()));
        assert!(login.taken(), "a later failure takes nothing back");
        // Taken, it waits for nothing more.
        let waited = tokio::time::timeout(std::time::Duration::from_millis(20), login.changed());
        assert!(waited.await.is_err());
    }

    /// A login its server took before anyone looked is taken, and a channel that reports no
    /// connection has nothing to prove.
    #[tokio::test]
    async fn a_login_taken_earlier_and_a_channel_that_reports_none_are_taken() {
        let (listen, ends) = pair(1);
        listen.connection(Connection::Connected);
        assert!(Login::of(ends.connection.clone()).taken());
        assert!(Login::none().taken());
        // Its `Listen` gone, an instance that never logged in waits for ever: its tasks end with it.
        let (listen, ends) = pair(1);
        let mut login = Login::of(ends.connection.clone());
        drop(listen);
        let waited = tokio::time::timeout(std::time::Duration::from_millis(20), login.changed());
        assert!(waited.await.is_err());
        assert!(!login.taken());
    }
}
