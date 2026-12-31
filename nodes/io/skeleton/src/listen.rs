//! What a channel's `listen` uses: hand an arrival over, hear what became of a window's messages,
//! take a call of its channel's shared door, report its connection (docs/io/io-skeleton-v1.md §3).
//! The skeleton holds the other ends.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, PoisonError};
use std::time::Instant;

use fluxbee_sdk::delivery::retry_delay;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot, watch, Mutex, Notify};

use crate::door::Door;
use crate::message::{Arrival, NotTaken, Went, STOPPED};
use crate::tally::{Tally, IN_A_ROW};

/// How many words of closed windows wait for the channel to read them, at most: past that the
/// oldest goes, as when a channel never reads them.
const WENT_MAX: usize = 4_096;

/// The words of the windows that closed (`Went`), kept by the node for whichever instance of its
/// channel runs: a window one instance opened may close under the next (a new config or
/// credential), which reads its word.
#[derive(Default)]
pub(crate) struct WentQueue {
    words: std::sync::Mutex<VecDeque<Went>>,
    told: Notify,
}

impl WentQueue {
    /// Adds a window's word.
    pub fn push(&self, went: Went) {
        {
            let mut words = self.words.lock().unwrap_or_else(PoisonError::into_inner);
            if words.len() >= WENT_MAX {
                words.pop_front();
                tracing::debug!("nobody reads the windows' words: the oldest is dropped");
            }
            words.push_back(went);
        }
        self.told.notify_one();
    }

    fn pop(&self) -> Option<Went> {
        self.words
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }

    /// The next word, waited for. Dropped while it waits, it took none.
    pub async fn next(&self) -> Went {
        loop {
            if let Some(went) = self.pop() {
                return went;
            }
            self.told.notified().await;
        }
    }
}

/// A channel's connection, as its status reports it (`extensions.connection`, the fields SY.deploy
/// reads). Every channel reports one: for a channel that dials out it is its link to its server;
/// for one that is called in, its own check of its credential (row 11).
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

/// A call a provider made to the channel's shared door, as SY.edge handed it to every node of the
/// channel (row 11). The edge answered the provider already: there is no reply to give. The
/// channel keeps a call that is its own and drops the rest without a word.
#[derive(Debug)]
pub struct Request {
    pub method: String,
    /// The path after the door's key.
    pub path: String,
    pub query: Option<String>,
    /// The headers the contract's door declares, of those that came: by name, in lower case.
    pub headers: BTreeMap<String, String>,
    /// The call's body, the exact bytes that came: what a provider's signature is checked over.
    pub body: Vec<u8>,
    /// Where a call that passed is counted, for one the skeleton handed over.
    door: Option<Arc<Door>>,
}

impl Request {
    /// A call.
    pub fn new(
        method: &str,
        path: &str,
        query: Option<String>,
        headers: BTreeMap<String, String>,
        body: Vec<u8>,
    ) -> Self {
        Self {
            method: method.to_string(),
            path: path.to_string(),
            query,
            headers,
            body,
            door: None,
        }
    }

    /// The call, counted by `door` once the channel says it passed.
    pub(crate) fn counted_by(mut self, door: Arc<Door>) -> Self {
        self.door = Some(door);
        self
    }

    /// Tells the skeleton the call passed the channel's check, its provider's signature: the
    /// status counts the calls that reached the node and the ones that passed, with how long ago
    /// the last one did. Counted once for a call.
    pub fn passed(&mut self) {
        if let Some(door) = self.door.take() {
            door.call_passed(Instant::now());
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
    /// The words of the windows that closed, for a channel whose messages arrive in pieces; none
    /// for one whose messages arrive whole.
    went: Option<Arc<WentQueue>>,
}

/// The skeleton's ends of a `Listen`.
pub(crate) struct ListenEnds {
    pub arrivals: mpsc::Receiver<Handoff>,
    pub requests: mpsc::Sender<Request>,
    pub connection: watch::Receiver<Connection>,
    pub address: watch::Receiver<Option<String>>,
}

/// A `Listen` and the skeleton's ends, each queue holding `capacity` items; what `arrived` answers
/// is counted in `tally`. `went` is the node's queue of its windows' words, for a channel whose
/// messages arrive in pieces.
pub(crate) fn listen_pair(
    capacity: usize,
    tally: Arc<std::sync::Mutex<Tally>>,
    went: Option<Arc<WentQueue>>,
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
            went,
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
/// written when it connects"). Until then nothing of the node is written in identity. Every
/// channel reports its connection: one that is called in says `Connected` once its own check of
/// its credential passed (row 11).
pub(crate) struct Login {
    connection: watch::Receiver<Connection>,
    taken: bool,
}

impl Login {
    /// Of the instance whose connection `connection` reports.
    pub fn of(connection: watch::Receiver<Connection>) -> Self {
        Self {
            connection,
            taken: false,
        }
    }

    /// Whether the channel's server took the login, now or earlier in this instance: a login that
    /// fails later takes nothing back.
    pub fn taken(&mut self) -> bool {
        if !self.taken {
            self.taken = self.connection.borrow_and_update().is_connected();
        }
        self.taken
    }

    /// Waits until the connection says something new. For ever once the login was taken, and once
    /// the instance's `Listen` is gone: it is being replaced, and its tasks end with it.
    pub async fn changed(&mut self) {
        if !self.taken && self.connection.changed().await.is_ok() {
            self.taken = self.connection.borrow_and_update().is_connected();
            return;
        }
        std::future::pending::<()>().await;
    }
}

impl Listen {
    /// Hands an arrival to the skeleton. `Ok` once the skeleton took it: for a channel whose messages
    /// arrive in pieces, once it waits in its window, and `went` says later whether its window's
    /// message reached its node; for one whose messages arrive whole, once its message reached its
    /// node. `NotTaken` says why not, and whether that lasts: for the moment, the channel keeps the
    /// arrival and brings it again after its `wait`; lasting, it goes on without it. The answer is
    /// counted for the status (`extensions.arrivals`).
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
        // A piece only waits in its window: `went` says when what waited in the channel waits no more.
        let in_a_window = self.went.is_some() && taken.is_ok();
        if !in_a_window {
            if let Some(waited) = tally.waited(now) {
                tracing::info!(id = %id, waited_s = waited.as_secs(),
                    "the arrival that waited in its channel waits no more");
            }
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

    /// Word of the next window that closed, for a channel whose messages arrive in pieces: the
    /// arrivals it joined, and whether their one message reached its node. A channel that marks
    /// what it took marks them on `Ok`. Not reached for the moment, the skeleton forgot them: the
    /// channel brings them again after the word's `wait`, longer each time, and the status says
    /// that they wait (`extensions.arrivals.waiting`); lasting, it goes on without them, and they
    /// are counted as refused. The node keeps the words while no instance reads them, so a new
    /// instance reads those of the windows the one before opened. A future dropped while it waits
    /// took no word. For a channel whose messages arrive whole it never answers.
    pub async fn went(&self) -> Went {
        let Some(queue) = self.went.as_ref() else {
            return std::future::pending().await;
        };
        let mut went = queue.next().await;
        self.count_went(&mut went);
        went
    }

    /// Counts a window's word: one that did not reach its node waits in its channel (A-454), or
    /// was refused for good (A-442); one that reached it ends the wait.
    fn count_went(&self, went: &mut Went) {
        let now = Instant::now();
        let mut tally = self.tally.lock().unwrap_or_else(PoisonError::into_inner);
        match &mut went.reached {
            Ok(()) => {
                if let Some(waited) = tally.waited(now) {
                    tracing::info!(
                        waited_s = waited.as_secs(),
                        "the messages that waited in their channel wait no more"
                    );
                }
            }
            Err(refusal) if refusal.reason == STOPPED => {}
            Err(refusal) if !refusal.lasting => {
                let tries = tally.waits(now, &refusal.reason);
                refusal.wait = retry_delay(tries);
                if tries == 1 {
                    tracing::warn!(reason = %refusal.reason, messages = went.ids.len(),
                        "a window's message did not reach its node: its messages wait in their channel, and are brought again");
                }
            }
            Err(refusal) => {
                tracing::warn!(reason = %refusal.reason, messages = went.ids.len(),
                    "a window's message was refused for good: the channel goes on without its messages");
                let tag = went.ids.first().map(String::as_str);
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

    /// The next call of the channel's shared door, for a channel that is called in. `None` once
    /// the skeleton stops this instance. A call that came while no instance ran is not kept: the
    /// node's own sweep covers what it missed.
    pub async fn request(&self) -> Option<Request> {
        self.requests.lock().await.recv().await
    }

    /// Reports the channel's connection. The last report is the status's. A channel that is
    /// called in reports its own check of its credential; the skeleton says `connected` once that
    /// passed, identity holds the node's channel and the channel's door is open (row 11).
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
        listen_pair(capacity, tally(), None)
    }

    /// A `Listen` of a channel whose messages arrive in pieces, with the node's queue of words.
    fn pieces() -> (Listen, ListenEnds, Arc<WentQueue>) {
        let queue = Arc::new(WentQueue::default());
        let (listen, ends) = listen_pair(8, tally(), Some(Arc::clone(&queue)));
        (listen, ends, queue)
    }

    fn went(ids: &[&str], reached: Result<(), NotTaken>) -> Went {
        Went {
            from: "u-1".to_string(),
            conversation: Conversation::pair(),
            ids: ids.iter().map(|id| id.to_string()).collect(),
            reached,
        }
    }

    /// The words of the windows are the node's: one pushed while no instance reads is read by
    /// the next, in order, and a reader that waits is woken by the next word.
    #[tokio::test]
    async fn a_windows_word_waits_for_whichever_instance_reads_it() {
        let (first, _ends, queue) = pieces();
        queue.push(went(&["m-1", "m-2"], Ok(())));
        queue.push(went(&["m-3"], Ok(())));
        drop(first);
        let (listen, _ends) = listen_pair(8, tally(), Some(Arc::clone(&queue)));
        assert_eq!(listen.went().await.ids, ["m-1", "m-2"]);
        assert_eq!(listen.went().await.ids, ["m-3"]);
        let reader = {
            let listen = listen.clone();
            tokio::spawn(async move { listen.went().await })
        };
        tokio::task::yield_now().await;
        queue.push(went(&["m-4"], Ok(())));
        assert_eq!(reader.await.expect("the reader").ids, ["m-4"]);
        // A wait that is dropped took none.
        let dropped = tokio::time::timeout(std::time::Duration::from_millis(20), listen.went());
        assert!(dropped.await.is_err());
        queue.push(went(&["m-5"], Ok(())));
        assert_eq!(listen.went().await.ids, ["m-5"]);
    }

    /// A window whose message did not reach its node waits in its channel, longer each time, and
    /// the status says so; pieces that wait in a window again do not end that wait, the word that
    /// they reached their node does. A lasting one is counted as refused.
    #[tokio::test]
    async fn a_window_that_did_not_reach_its_node_waits_longer_each_time() {
        let (listen, mut ends, queue) = pieces();
        let core = tokio::spawn(async move {
            while let Some(handoff) = ends.arrivals.recv().await {
                handoff.answer.send(Ok(())).expect("answer");
            }
        });
        for wait in [5, 10, 20] {
            assert_eq!(listen.arrived(arrival("m-1")).await, Ok(()));
            queue.push(went(
                &["m-1"],
                Err(NotTaken::new("undelivered: NODE_NOT_FOUND")),
            ));
            let word = listen.went().await;
            let refusal = word.reached.unwrap_err();
            assert!(!refusal.lasting);
            assert_eq!(refusal.wait.as_secs(), wait, "later each time");
        }
        let status = listen.tally.lock().unwrap().status(Instant::now());
        assert_eq!(status["waiting"]["reason"], "undelivered: NODE_NOT_FOUND");
        assert_eq!(status["waiting"]["tries"], 3);
        assert_eq!(status["taken"], 3, "each piece was taken into a window");

        assert_eq!(listen.arrived(arrival("m-1")).await, Ok(()));
        queue.push(went(&["m-1"], Ok(())));
        assert_eq!(listen.went().await.reached, Ok(()));
        let status = listen.tally.lock().unwrap().status(Instant::now());
        assert!(status.get("waiting").is_none(), "nothing waits any more");

        queue.push(went(&["m-9", "m-10"], Err(NotTaken::lasting("not_built"))));
        assert!(listen.went().await.reached.unwrap_err().lasting);
        let status = listen.tally.lock().unwrap().status(Instant::now());
        assert_eq!(status["refused"], 1);
        assert_eq!(status["last_refusal"]["id"], "m-9");
        drop(listen);
        core.await.expect("core");
    }

    /// A channel whose messages arrive whole has no window: no word ever comes.
    #[tokio::test]
    async fn a_whole_channel_hears_no_word_of_windows() {
        let (listen, _ends) = pair(1);
        let waited = tokio::time::timeout(std::time::Duration::from_millis(20), listen.went());
        assert!(waited.await.is_err());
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

    /// A door's call reaches `listen` as it came, and the channel says once that it passed its
    /// check: the door counts it once.
    #[tokio::test]
    async fn a_call_reaches_listen_with_its_bytes_and_is_counted_once_when_it_passes() {
        let (listen, ends) = pair(4);
        let door = Arc::new(Door::default());
        let body = br#"{ "x": 1 }"#.to_vec();
        let headers = BTreeMap::from([("x-chat-signature".to_string(), "v0=abc".to_string())]);
        ends.requests
            .send(
                Request::new("POST", "/", Some("a=1".to_string()), headers, body.clone())
                    .counted_by(Arc::clone(&door)),
            )
            .await
            .expect("send");
        let mut request = listen.request().await.expect("request");
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/");
        assert_eq!(request.query.as_deref(), Some("a=1"));
        assert_eq!(request.headers["x-chat-signature"], "v0=abc");
        assert_eq!(request.body, body);
        fn passed(door: &Door) -> Value {
            door.status(Instant::now())["calls"]["passed"].clone()
        }
        assert_eq!(passed(&door), 0, "not before the channel says so");
        request.passed();
        request.passed();
        assert_eq!(passed(&door), 1, "once for a call");
        // One a channel's test builds is counted nowhere.
        let mut own = Request::new("POST", "/", None, BTreeMap::new(), Vec::new());
        own.passed();
        assert_eq!(passed(&door), 1);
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

    /// A login its server took before anyone looked is taken.
    #[tokio::test]
    async fn a_login_taken_earlier_is_taken() {
        let (listen, ends) = pair(1);
        listen.connection(Connection::Connected);
        assert!(Login::of(ends.connection.clone()).taken());
        // Its `Listen` gone, an instance that never logged in waits for ever: its tasks end with it.
        let (listen, ends) = pair(1);
        let mut login = Login::of(ends.connection.clone());
        drop(listen);
        let waited = tokio::time::timeout(std::time::Duration::from_millis(20), login.changed());
        assert!(waited.await.is_err());
        assert!(!login.taken());
    }
}
