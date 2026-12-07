use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::UnixStream;
use tokio::sync::{mpsc, oneshot, Mutex};
use tokio::time::{self, Duration};
use uuid::Uuid;

use crate::protocol::{
    build_hello, is_system_kind, Message, NodeAnnouncePayload, NodeHelloPayload, MSG_ANNOUNCE,
};
use crate::socket::connection::{read_frame, write_frame};
use crate::split::{ConnectionInfo, ConnectionState, NodeReceiver, NodeSender, Received};

#[derive(Debug, Clone)]
pub struct NodeConfig {
    pub name: String,
    pub router_socket: PathBuf,
    pub uuid_persistence_dir: PathBuf,
    pub uuid_mode: NodeUuidMode,
    pub config_dir: PathBuf,
    pub version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NodeUuidMode {
    #[default]
    Persistent,
    Ephemeral,
}

#[derive(Debug, thiserror::Error)]
pub enum NodeError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("yaml error: {0}")]
    Yaml(#[from] serde_yaml::Error),
    #[error("uuid error: {0}")]
    Uuid(#[from] uuid::Error),
    #[error("invalid announce")]
    InvalidAnnounce,
    #[error("handshake failed: {0}")]
    HandshakeFailed(String),
    #[error("disconnected")]
    Disconnected,
    #[error("timeout")]
    Timeout,
    #[error("message too large: {size} bytes (max {max})")]
    MessageTooLarge { size: usize, max: usize },
}

#[derive(Debug, Deserialize)]
struct HiveFile {
    hive_id: String,
}

/// Open a raw `(NodeSender, NodeReceiver)` pair against the router.
///
/// Crate-private. The canonical entry point for every node/test/example
/// is `RouterDispatcher::connect_with_retry`, which wraps `connect` and
/// owns the receiver. The `no_direct_connect.sh` CI guard enforces this.
pub(crate) async fn connect(config: &NodeConfig) -> Result<(NodeSender, NodeReceiver), NodeError> {
    let parts = connect_parts(config).await?;
    let sender = NodeSender::new(parts.tx, Arc::clone(&parts.info));
    let receiver = NodeReceiver::new(parts.rx, parts.info);
    Ok((sender, receiver))
}

struct ConnectedParts {
    tx: mpsc::Sender<Vec<u8>>,
    rx: mpsc::Receiver<Result<Received, NodeError>>,
    info: Arc<ConnectionInfo>,
}

async fn connect_parts(config: &NodeConfig) -> Result<ConnectedParts, NodeError> {
    let hive_id = load_hive_id(&config.config_dir)?;
    let (full_name, base_name) = normalize_name(&config.name, &hive_id);
    let uuid = resolve_uuid(config.uuid_mode, &config.uuid_persistence_dir, &base_name)?;

    let state = Arc::new(ConnectionState::new_connected());
    let info = Arc::new(ConnectionInfo::new(
        uuid.to_string(),
        full_name.clone(),
        0,
        String::new(),
        Arc::clone(&state),
    ));
    let (app_tx, internal_rx) = mpsc::channel::<Vec<u8>>(256);
    let (internal_tx, app_rx) = mpsc::channel::<Result<Received, NodeError>>(256);
    let shared_rx = Arc::new(Mutex::new(internal_rx));

    let (announce_tx, announce_rx) = oneshot::channel::<Result<NodeAnnouncePayload, NodeError>>();
    let manager_cfg = ManagerConfig {
        router_socket: config.router_socket.clone(),
        base_name: base_name.clone(),
        uuid: uuid.to_string(),
        full_name: full_name.clone(),
        version: config.version.clone(),
    };
    let _manager_task = tokio::spawn(connection_manager_loop(
        manager_cfg,
        Arc::clone(&info),
        Arc::clone(&state),
        Arc::clone(&shared_rx),
        internal_tx,
        Some(announce_tx),
    ));

    match announce_rx.await {
        Ok(Ok(payload)) => payload,
        Ok(Err(err)) => {
            _manager_task.abort();
            return Err(err);
        }
        Err(_) => {
            _manager_task.abort();
            return Err(NodeError::HandshakeFailed("announce channel closed".into()));
        }
    };

    Ok(ConnectedParts {
        tx: app_tx,
        rx: app_rx,
        info,
    })
}

struct ManagerConfig {
    router_socket: PathBuf,
    base_name: String,
    uuid: String,
    full_name: String,
    version: String,
}

async fn connection_manager_loop(
    cfg: ManagerConfig,
    info: Arc<ConnectionInfo>,
    state: Arc<ConnectionState>,
    app_tx_rx: Arc<Mutex<mpsc::Receiver<Vec<u8>>>>,
    app_rx_tx: mpsc::Sender<Result<Received, NodeError>>,
    mut announce_tx: Option<oneshot::Sender<Result<NodeAnnouncePayload, NodeError>>>,
) {
    let mut backoff = Duration::from_millis(100);
    loop {
        // A node that said goodbye does not come back (`NodeSender::close`).
        if state.is_closing() || tx_queue_closed(&app_tx_rx).await {
            state.set_connected(false);
            break;
        }
        state.set_connected(false);
        drain_tx_queue(&app_tx_rx).await;
        match connect_stream(&cfg.router_socket, &cfg.base_name).await {
            Ok(mut stream) => match perform_handshake(&mut stream, &cfg).await {
                Ok(announce) => {
                    info.update_from_announce(&announce);
                    if let Some(tx) = announce_tx.take() {
                        let _ = tx.send(Ok(announce));
                    }
                    state.set_connected(true);
                    let (read_half, write_half) = stream.into_split();
                    let rx_state = Arc::clone(&state);
                    let tx_state = Arc::clone(&state);
                    let mut rx_task = tokio::spawn(rx_loop(read_half, app_rx_tx.clone(), rx_state));
                    let mut tx_task = tokio::spawn(tx_loop(
                        write_half,
                        Arc::clone(&app_tx_rx),
                        tx_state,
                        app_rx_tx.clone(),
                    ));
                    tokio::select! {
                        _ = &mut rx_task => { tx_task.abort(); }
                        _ = &mut tx_task => { rx_task.abort(); }
                    }
                    state.set_connected(false);
                    backoff = Duration::from_millis(100);
                    continue;
                }
                // After the first connection the caller is gone and only the log can tell: a
                // router that answers a HELLO with a close has refused it (A-44: another live
                // connection holds this node's UUID).
                Err(err) => match announce_tx.take() {
                    Some(tx) => {
                        let _ = tx.send(Err(err));
                    }
                    None => tracing::warn!(
                        node = %cfg.full_name,
                        error = %err,
                        retry_in_ms = backoff.as_millis() as u64,
                        "router handshake failed; retrying"
                    ),
                },
            },
            Err(err) => match announce_tx.take() {
                Some(tx) => {
                    let _ = tx.send(Err(err));
                }
                None => tracing::debug!(
                    node = %cfg.full_name,
                    error = %err,
                    retry_in_ms = backoff.as_millis() as u64,
                    "router socket not reachable; retrying"
                ),
            },
        }
        time::sleep(backoff).await;
        backoff = std::cmp::min(backoff * 2, Duration::from_secs(30));
    }
}

async fn connect_stream(router_socket: &Path, base_name: &str) -> Result<UnixStream, NodeError> {
    let candidates = router_socket_candidates(router_socket, base_name)?;
    let mut last_err = None;
    for socket_path in candidates {
        match UnixStream::connect(&socket_path).await {
            Ok(stream) => {
                tracing::info!(
                    socket = %socket_path.display(),
                    "connected to router socket"
                );
                return Ok(stream);
            }
            Err(err) => {
                last_err = Some(err);
            }
        }
    }
    let err = last_err.unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "no router sockets found")
    });
    Err(err.into())
}

/// How long a node waits for the router's ANNOUNCE after it connects (FINDINGS A-182). The router
/// answers a HELLO at once; one that took the connection and never answers would otherwise hold the
/// node in its handshake forever, and its reconnect loop with it.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

async fn perform_handshake(
    stream: &mut UnixStream,
    cfg: &ManagerConfig,
) -> Result<NodeAnnouncePayload, NodeError> {
    perform_handshake_within(stream, cfg, HANDSHAKE_TIMEOUT).await
}

/// The handshake, bounded by `limit`: past it, a failed handshake the reconnect loop retries.
async fn perform_handshake_within(
    stream: &mut UnixStream,
    cfg: &ManagerConfig,
    limit: Duration,
) -> Result<NodeAnnouncePayload, NodeError> {
    match time::timeout(limit, handshake(stream, cfg)).await {
        Ok(answered) => answered,
        Err(_) => Err(NodeError::HandshakeFailed(format!(
            "the router sent no ANNOUNCE within {limit:?}"
        ))),
    }
}

async fn handshake(
    stream: &mut UnixStream,
    cfg: &ManagerConfig,
) -> Result<NodeAnnouncePayload, NodeError> {
    let trace_id = Uuid::new_v4().to_string();
    let hello = build_hello(
        &cfg.uuid,
        &trace_id,
        NodeHelloPayload {
            uuid: cfg.uuid.clone(),
            name: cfg.full_name.clone(),
            version: cfg.version.clone(),
        },
    );
    let payload = serde_json::to_vec(&hello)?;
    tracing::info!(name = %cfg.full_name, "sending HELLO");
    write_frame(stream, &payload).await?;

    tracing::info!("waiting for ANNOUNCE");
    let announce = read_frame(stream)
        .await?
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "announce"))?;
    let msg: Message = serde_json::from_slice(&announce)?;
    if !is_system_kind(&msg.meta.msg_type) || msg.meta.msg.as_deref() != Some(MSG_ANNOUNCE) {
        return Err(NodeError::HandshakeFailed("expected ANNOUNCE".to_string()));
    }
    Ok(serde_json::from_value(msg.payload)?)
}

async fn rx_loop(
    mut socket: OwnedReadHalf,
    tx: mpsc::Sender<Result<Received, NodeError>>,
    state: Arc<ConnectionState>,
) {
    loop {
        match read_frame(&mut socket).await {
            Ok(Some(bytes)) => match serde_json::from_slice::<Message>(&bytes) {
                Ok(msg) => {
                    if tx.send(Ok((msg, bytes.len()))).await.is_err() {
                        state.set_connected(false);
                        break;
                    }
                }
                Err(err) => {
                    if tx.send(Err(NodeError::Json(err))).await.is_err() {
                        state.set_connected(false);
                        break;
                    }
                }
            },
            // The end that the node's own goodbye asks for is no failure.
            Ok(None) | Err(_) if state.is_closing() => {
                state.set_connected(false);
                break;
            }
            Ok(None) => {
                state.set_connected(false);
                let _ = tx
                    .send(Err(NodeError::Io(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "socket closed",
                    ))))
                    .await;
                break;
            }
            Err(err) => {
                state.set_connected(false);
                let _ = tx.send(Err(NodeError::Io(err))).await;
                break;
            }
        }
    }
}

async fn tx_loop(
    mut socket: OwnedWriteHalf,
    rx: Arc<Mutex<mpsc::Receiver<Vec<u8>>>>,
    state: Arc<ConnectionState>,
    disconnect_tx: mpsc::Sender<Result<Received, NodeError>>,
) {
    loop {
        let frame = {
            let mut guard = rx.lock().await;
            guard.recv().await
        };
        match frame {
            Some(frame) => {
                if let Err(err) = write_frame(&mut socket, &frame).await {
                    state.set_connected(false);
                    tracing::warn!(error = %err, frame_len = frame.len(), "sdk: tx_loop write_frame failed");
                    let _ = disconnect_tx.send(Err(NodeError::Io(err))).await;
                    break;
                }
            }
            None => {
                state.set_connected(false);
                break;
            }
        }
    }
}

async fn drain_tx_queue(rx: &Arc<Mutex<mpsc::Receiver<Vec<u8>>>>) {
    let mut guard = rx.lock().await;
    while guard.try_recv().is_ok() {}
}

async fn tx_queue_closed(rx: &Arc<Mutex<mpsc::Receiver<Vec<u8>>>>) -> bool {
    let guard = rx.lock().await;
    guard.is_closed() && guard.is_empty()
}

fn load_hive_id(config_dir: &Path) -> Result<String, NodeError> {
    let path = config_dir.join("hive.yaml");
    let data = fs::read_to_string(&path)?;
    let hive: HiveFile = serde_yaml::from_str(&data)?;
    Ok(hive.hive_id)
}

fn normalize_name(name: &str, hive_id: &str) -> (String, String) {
    if let Some((base, _)) = name.split_once('@') {
        (name.to_string(), base.to_string())
    } else {
        (format!("{}@{}", name, hive_id), name.to_string())
    }
}

fn load_or_create_uuid(dir: &Path, base_name: &str) -> Result<Uuid, NodeError> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}.uuid", base_name));
    if path.exists() {
        let data = fs::read_to_string(&path)?;
        return Ok(Uuid::parse_str(data.trim())?);
    }
    let uuid = Uuid::new_v4();
    fs::write(&path, uuid.to_string())?;
    Ok(uuid)
}

fn resolve_uuid(mode: NodeUuidMode, dir: &Path, base_name: &str) -> Result<Uuid, NodeError> {
    match mode {
        NodeUuidMode::Persistent => load_or_create_uuid(dir, base_name),
        NodeUuidMode::Ephemeral => Ok(Uuid::new_v4()),
    }
}

fn router_socket_candidates(path: &Path, node_name: &str) -> Result<Vec<PathBuf>, NodeError> {
    if path.is_dir() {
        let mut sockets: Vec<PathBuf> = fs::read_dir(path)?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|entry| {
                entry
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map(|ext| ext == "sock")
                    .unwrap_or(false)
            })
            .filter(|entry| {
                entry
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| !name.starts_with("irp-"))
                    .unwrap_or(true)
            })
            .collect();
        sockets.sort();
        if sockets.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no router sockets found",
            )
            .into());
        }
        let start = (fnv1a64(node_name.as_bytes()) % sockets.len() as u64) as usize;
        let mut ordered = Vec::with_capacity(sockets.len());
        for offset in 0..sockets.len() {
            let idx = (start + offset) % sockets.len();
            ordered.push(sockets[idx].clone());
        }
        return Ok(ordered);
    }
    Ok(vec![path.to_path_buf()])
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in bytes {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock before epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("{prefix}-{nanos}"));
        fs::create_dir_all(&path).expect("create temp dir");
        path
    }

    #[test]
    fn resolve_uuid_persistent_reuses_uuid_file() {
        let dir = test_temp_dir("node-client-persistent");
        let first =
            resolve_uuid(NodeUuidMode::Persistent, &dir, "SY.test").expect("persistent uuid");
        let second = resolve_uuid(NodeUuidMode::Persistent, &dir, "SY.test")
            .expect("persistent uuid reload");
        assert_eq!(first, second);
        assert!(dir.join("SY.test.uuid").is_file());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn resolve_uuid_ephemeral_does_not_persist_uuid_file() {
        let dir = test_temp_dir("node-client-ephemeral");
        let first = resolve_uuid(NodeUuidMode::Ephemeral, &dir, "SY.test").expect("ephemeral uuid");
        let second =
            resolve_uuid(NodeUuidMode::Ephemeral, &dir, "SY.test").expect("ephemeral uuid");
        assert_ne!(first, second);
        assert!(!dir.join("SY.test.uuid").exists());
        let _ = fs::remove_dir_all(dir);
    }

    /// FINDINGS A-182: a router that takes the connection and never answers the HELLO fails the
    /// handshake once its limit passes, so the reconnect loop goes on, where it waited forever.
    #[tokio::test]
    async fn a_router_that_never_announces_fails_the_handshake_in_time() {
        let (mut socket, _router) = UnixStream::pair().expect("socket pair");
        let cfg = ManagerConfig {
            router_socket: PathBuf::from("/nonexistent"),
            base_name: "SY.test".to_string(),
            uuid: Uuid::new_v4().to_string(),
            full_name: "SY.test@motherbee".to_string(),
            version: "1".to_string(),
        };
        let started = std::time::Instant::now();
        let failed = perform_handshake_within(&mut socket, &cfg, Duration::from_millis(200)).await;
        assert!(
            matches!(&failed, Err(NodeError::HandshakeFailed(why)) if why.contains("no ANNOUNCE")),
            "{failed:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    /// FINDINGS A-454: a goodbye is whole and final. What was sent before it reaches the router,
    /// `close` returns once the router ended the connection, and the node does not connect again.
    /// Its receiver ends with no error (A-463).
    #[tokio::test]
    async fn a_closed_node_leaves_nothing_unsent_and_does_not_come_back() {
        use crate::protocol::{build_announce, build_unreachable, MSG_WITHDRAW};

        let dir = test_temp_dir("close");
        fs::write(dir.join("hive.yaml"), "hive_id: test\n").expect("hive.yaml");
        let socket = dir.join("router.sock");
        let listener = tokio::net::UnixListener::bind(&socket).expect("bind");
        let router = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept");
            let _hello = read_frame(&mut stream).await.expect("read").expect("hello");
            let announce = build_announce(
                "router",
                "node",
                "t",
                NodeAnnouncePayload {
                    uuid: "node".to_string(),
                    name: "AI.close@test".to_string(),
                    status: "ok".to_string(),
                    vpn_id: 0,
                    router_name: "RT.test".to_string(),
                },
            );
            let announce = serde_json::to_vec(&announce).expect("announce");
            write_frame(&mut stream, &announce).await.expect("write");
            let mut read = 0;
            loop {
                let frame = read_frame(&mut stream).await.expect("read").expect("frame");
                let msg: Message = serde_json::from_slice(&frame).expect("message");
                if msg.meta.msg.as_deref() == Some(MSG_WITHDRAW) {
                    break;
                }
                read += 1;
            }
            drop(stream);
            let again = time::timeout(Duration::from_millis(400), listener.accept()).await;
            (read, again.is_ok())
        });
        let (sender, mut receiver) = connect(&NodeConfig {
            name: "AI.close".to_string(),
            router_socket: socket,
            uuid_persistence_dir: dir.clone(),
            uuid_mode: NodeUuidMode::Ephemeral,
            config_dir: dir.clone(),
            version: "1".to_string(),
        })
        .await
        .expect("connect");
        for n in 0..50 {
            let msg = build_unreachable(sender.uuid(), "x", &format!("t-{n}"), "y", "LAST_WORDS");
            sender.send(msg).await.expect("send");
        }
        sender.close().await.expect("close");
        let (read, came_back) = router.await.expect("router");
        assert_eq!(read, 50, "every message sent before the goodbye");
        assert!(!came_back);
        assert!(receiver.recv_sized().await.is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn tx_loop_write_error_notifies_receiver() {
        let (socket, peer) = UnixStream::pair().expect("socket pair");
        let (_read_half, write_half) = socket.into_split();
        drop(peer);

        let (frame_tx, frame_rx) = mpsc::channel(1);
        let shared_rx = Arc::new(Mutex::new(frame_rx));
        let (disconnect_tx, mut disconnect_rx) = mpsc::channel(1);
        let state = Arc::new(ConnectionState::new_connected());

        let task = tokio::spawn(tx_loop(
            write_half,
            Arc::clone(&shared_rx),
            Arc::clone(&state),
            disconnect_tx,
        ));
        frame_tx.send(vec![1, 2, 3]).await.expect("queue frame");

        let received = time::timeout(Duration::from_secs(1), disconnect_rx.recv())
            .await
            .expect("disconnect notification timed out")
            .expect("disconnect notification channel closed");
        assert!(matches!(received, Err(NodeError::Io(_))));
        assert!(!state.is_connected());

        task.await.expect("tx loop task panicked");
    }
}
