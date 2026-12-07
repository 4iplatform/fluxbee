use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::sync::RwLock;

use serde_json;
use tokio::sync::{mpsc, Notify};
#[cfg(test)]
use tokio::time::{self, Duration};
use uuid::Uuid;

use crate::message_trace::{self, TraceNote};
use crate::message_writer;
use crate::node_client::NodeError;
use crate::protocol::NodeAnnouncePayload;
use crate::protocol::{build_withdraw, Destination, Message};
use crate::send_normalization::normalize_outbound_message;
use crate::socket::connection::MAX_FRAME_SIZE;

/// How long a closing node waits for the router to end its connection.
const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
/// How often it looks.
const CLOSE_LOOK: std::time::Duration = std::time::Duration::from_millis(5);

pub(crate) struct ConnectionState {
    connected: AtomicBool,
    /// The node said goodbye (`NodeSender::close`): its connection is not opened again.
    closing: AtomicBool,
    notify: Notify,
}

impl ConnectionState {
    pub(crate) fn new_connected() -> Self {
        Self {
            connected: AtomicBool::new(true),
            closing: AtomicBool::new(false),
            notify: Notify::new(),
        }
    }

    pub(crate) fn set_connected(&self, value: bool) {
        let prev = self.connected.swap(value, Ordering::SeqCst);
        if value && !prev {
            self.notify.notify_waiters();
        }
    }

    pub(crate) fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    pub(crate) fn is_closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }

    pub(crate) async fn wait_connected(&self) {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_connected() {
                return;
            }
            notified.await;
        }
    }
}

pub(crate) struct ConnectionInfo {
    uuid: String,
    full_name: RwLock<Arc<str>>,
    vpn_id: AtomicU32,
    router_name: RwLock<Arc<str>>,
    state: Arc<ConnectionState>,
}

impl ConnectionInfo {
    pub(crate) fn new(
        uuid: String,
        full_name: String,
        vpn_id: u32,
        router_name: String,
        state: Arc<ConnectionState>,
    ) -> Self {
        Self {
            uuid,
            full_name: RwLock::new(Arc::<str>::from(full_name)),
            vpn_id: AtomicU32::new(vpn_id),
            router_name: RwLock::new(Arc::<str>::from(router_name)),
            state,
        }
    }

    pub(crate) fn update_from_announce(&self, announce: &NodeAnnouncePayload) {
        if let Ok(mut full_name) = self.full_name.write() {
            *full_name = Arc::<str>::from(announce.name.as_str());
        }
        self.vpn_id.store(announce.vpn_id, Ordering::SeqCst);
        if let Ok(mut router_name) = self.router_name.write() {
            *router_name = Arc::<str>::from(announce.router_name.as_str());
        }
    }

    fn full_name(&self) -> Arc<str> {
        self.full_name
            .read()
            .map(|value| Arc::clone(&value))
            .unwrap_or_else(|_| Arc::<str>::from(""))
    }

    #[cfg(test)]
    fn vpn_id(&self) -> u32 {
        self.vpn_id.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    fn router_name(&self) -> Arc<str> {
        self.router_name
            .read()
            .map(|value| Arc::clone(&value))
            .unwrap_or_else(|_| Arc::<str>::from(""))
    }
}

#[derive(Clone)]
pub struct NodeSender {
    tx: mpsc::Sender<Vec<u8>>,
    info: Arc<ConnectionInfo>,
}

/// A message as it came off the router's socket, with the length of its frame. The dispatcher's
/// command channels count the bytes they hold by it (FINDINGS A-295).
pub(crate) type Received = (Message, usize);

pub(crate) struct NodeReceiver {
    rx: mpsc::Receiver<Result<Received, NodeError>>,
    info: Arc<ConnectionInfo>,
}

impl NodeSender {
    pub(crate) fn new(tx: mpsc::Sender<Vec<u8>>, info: Arc<ConnectionInfo>) -> Self {
        Self { tx, info }
    }

    pub async fn send(&self, msg: Message) -> Result<(), NodeError> {
        self.send_traced(msg, TraceNote::default()).await
    }

    /// Sends `msg` with this node's entry in its cycle's trace (docs/message-trace-v1.md): when it
    /// sends it, its own name, and what `note` adds, the destination by name and the actions it
    /// took. A message that is not the solution's carries no trace. A writer it names by ILK alone
    /// gets its name from the identity memory of this node's hive (docs/cognition-hands-v1.md §5).
    pub async fn send_traced(&self, msg: Message, note: TraceNote) -> Result<(), NodeError> {
        let data = self.frame(msg, note)?;
        self.tx.send(data).await.map_err(|_| {
            self.info.state.set_connected(false);
            NodeError::Disconnected
        })?;
        Ok(())
    }

    /// Queues `msg` for the link as `send` sends it, without waiting. It is for the dispatcher's
    /// receive loop, which never waits: its `NOT_TAKEN` to the sender of a message a full command
    /// channel refused (FINDINGS A-295). Returns whether the message was queued. It is not queued
    /// when the link's outgoing queue (256 frames) is full, when the link is down, or when `send`
    /// would refuse it. While the link is down a queued frame would be dropped at the reconnect
    /// (`drain_tx_queue`, docs/reference/protocol.md §2.5), so it is not queued at all, and its
    /// caller counts it as not sent.
    pub(crate) fn try_send_now(&self, msg: Message) -> bool {
        if !self.is_connected() {
            return false;
        }
        let Ok(data) = self.frame(msg, TraceNote::default()) else {
            return false;
        };
        match self.tx.try_send(data) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_)) => false,
            Err(mpsc::error::TrySendError::Closed(_)) => {
                self.info.state.set_connected(false);
                false
            }
        }
    }

    /// `msg` as the frame `send_traced` sends. It carries this node's entry in its trace and the
    /// writer's name, with its long text in a blob. A frame over the limit is refused.
    fn frame(&self, mut msg: Message, note: TraceNote) -> Result<Vec<u8>, NodeError> {
        let full_name = self.full_name();
        message_trace::write_entry(&mut msg, &full_name, note);
        if let Some(hive) = message_writer::hive_of(&full_name) {
            message_writer::fill_name(&mut msg, hive);
        }
        let msg = normalize_outbound_message(msg);
        let data = serde_json::to_vec(&msg)?;
        if data.len() > MAX_FRAME_SIZE {
            tracing::error!(
                frame_len = data.len(),
                max = MAX_FRAME_SIZE,
                "FRAME_TOO_LARGE — message rejected before send; fix the sending node"
            );
            return Err(NodeError::MessageTooLarge {
                size: data.len(),
                max: MAX_FRAME_SIZE,
            });
        }
        Ok(data)
    }

    /// Says goodbye to the router (`WITHDRAW`), and waits until it ends the connection, up to 2 s: by
    /// then it has read every message sent before, where a process that ends at once can take the
    /// last ones with it (FINDINGS A-454). The connection is not opened again.
    pub async fn close(self) -> Result<(), NodeError> {
        let trace_id = Uuid::new_v4().to_string();
        let msg = build_withdraw(
            &self.info.uuid,
            Destination::Resolve,
            &trace_id,
            &self.info.uuid,
        );
        self.info.state.closing.store(true, Ordering::SeqCst);
        self.send(msg).await?;
        let state = Arc::clone(&self.info.state);
        tokio::time::timeout(CLOSE_WAIT, async move {
            while state.is_connected() {
                tokio::time::sleep(CLOSE_LOOK).await;
            }
        })
        .await
        .map_err(|_| NodeError::Timeout)
    }

    pub fn uuid(&self) -> &str {
        &self.info.uuid
    }

    pub fn full_name(&self) -> Arc<str> {
        self.info.full_name()
    }

    /// Whether the SDK currently considers the connection up. Flips to
    /// `false` when the recv loop or a write sees a disconnect; flips back
    /// to `true` after the connection manager finishes reconnecting.
    ///
    /// Callers that want to fail fast on disconnect (instead of enqueuing
    /// into the SDK's internal buffer and silently waiting for a reconnect
    /// or a timeout) should check this before any send-and-await pattern.
    pub fn is_connected(&self) -> bool {
        self.info.state.is_connected()
    }

    /// Suspend the current task until [`Self::is_connected`] would return
    /// `true`. No timeout; pair with `tokio::time::timeout` if you need one.
    pub async fn wait_connected(&self) {
        self.info.state.wait_connected().await;
    }
}

impl NodeReceiver {
    pub(crate) fn new(
        rx: mpsc::Receiver<Result<Received, NodeError>>,
        info: Arc<ConnectionInfo>,
    ) -> Self {
        Self { rx, info }
    }

    /// The next message, with its frame's length, or the error that took the link down, which comes
    /// back by itself. `None` once the link has ended for good: the node closed it
    /// (`NodeSender::close`), and nothing comes any more.
    pub(crate) async fn recv_sized(&mut self) -> Option<Result<Received, NodeError>> {
        let received = self.rx.recv().await;
        if received.is_none() {
            self.info.state.set_connected(false);
        }
        received
    }

    /// The next message, without its frame's length: for the timer client's tests.
    #[cfg(test)]
    pub(crate) async fn recv(&mut self) -> Result<Message, NodeError> {
        match self.recv_sized().await {
            Some(received) => received.map(|(msg, _)| msg),
            None => Err(NodeError::Disconnected),
        }
    }

    #[cfg(test)]
    pub(crate) async fn recv_timeout(&mut self, timeout: Duration) -> Result<Message, NodeError> {
        match time::timeout(timeout, self.recv()).await {
            Ok(result) => result,
            Err(_) => Err(NodeError::Timeout),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_info_updates_announce_metadata() {
        let info = ConnectionInfo::new(
            "uuid-1".to_string(),
            "SY.test@old".to_string(),
            1,
            "router-old".to_string(),
            Arc::new(ConnectionState::new_connected()),
        );
        let announce = NodeAnnouncePayload {
            uuid: "uuid-1".to_string(),
            name: "SY.test@new".to_string(),
            status: "ok".to_string(),
            vpn_id: 9,
            router_name: "router-new".to_string(),
        };

        info.update_from_announce(&announce);

        assert_eq!(info.full_name().as_ref(), "SY.test@new");
        assert_eq!(info.vpn_id(), 9);
        assert_eq!(info.router_name().as_ref(), "router-new");
    }

    #[tokio::test]
    async fn wait_connected_returns_after_reconnect_signal() {
        let state = Arc::new(ConnectionState::new_connected());
        state.set_connected(false);

        let waiter_state = Arc::clone(&state);
        let waiter = tokio::spawn(async move {
            waiter_state.wait_connected().await;
        });

        tokio::task::yield_now().await;
        state.set_connected(true);

        time::timeout(Duration::from_secs(1), waiter)
            .await
            .expect("wait_connected timed out")
            .expect("wait task panicked");
    }
}
