//! Slack's Socket Mode (docs/io/io-slack-v1.md §3, "Checked live in stage 0"): a WebSocket the node
//! opens at the address `apps.connections.open` gives. Slack sends `hello`, then envelopes, each
//! acknowledged within 3 s by its `envelope_id` or sent again (at some 3 s, 1 min and 6 min), and
//! `disconnect`: a `warning` some 60 s before it closes a connection, then `refresh_requested`.
//! Each event goes to one of the app's open connections.

use std::sync::Arc;

use io_skeleton::serde_json::{self, json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};

/// A Socket Mode connection.
pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// A frame from Slack, as the node reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    Hello,
    /// Slack closes this connection soon (`warning`, `refresh_requested`), or for good
    /// (`link_disabled`: Socket Mode turned off in the app's settings).
    Disconnect(String),
    /// An envelope, acknowledged at once: its id, its kind (`events_api`, ...) and its payload.
    Envelope {
        id: String,
        kind: String,
        payload: Value,
    },
    /// Anything else: nothing to do.
    Other,
}

/// What a text frame is.
pub fn read(text: &str) -> Frame {
    let Ok(frame) = serde_json::from_str::<Value>(text) else {
        return Frame::Other;
    };
    let kind = frame["type"].as_str().unwrap_or_default();
    match kind {
        "hello" => Frame::Hello,
        "disconnect" => Frame::Disconnect(
            frame["reason"]
                .as_str()
                .unwrap_or("no reason given")
                .to_string(),
        ),
        _ => match frame["envelope_id"].as_str() {
            Some(id) if !id.is_empty() => Frame::Envelope {
                id: id.to_string(),
                kind: kind.to_string(),
                payload: frame["payload"].clone(),
            },
            _ => Frame::Other,
        },
    }
}

/// An envelope's acknowledgement.
pub fn ack(id: &str) -> Message {
    Message::Text(json!({ "envelope_id": id }).to_string())
}

/// Opens a connection at `url` with the node's TLS. Its address carries a ticket: never logged.
pub async fn open(url: &str, tls: Arc<rustls::ClientConfig>) -> Result<Socket, String> {
    tokio_tungstenite::connect_async_tls_with_config(url, None, false, Some(Connector::Rustls(tls)))
        .await
        .map(|(socket, _)| socket)
        .map_err(|error| format!("the Socket Mode connection did not open: {error}"))
}

/// The node's TLS for Slack: the system's roots (`ca-certificates`), and ring's crypto, as the
/// system's (FINDINGS A-446; rustls 0.23.48 deprecates its provider, allowed here as in
/// io.email.imap).
#[allow(deprecated)]
pub fn tls() -> Result<Arc<rustls::ClientConfig>, String> {
    let mut roots = rustls::RootCertStore::empty();
    let (added, _) =
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    if added == 0 {
        return Err(
            "the system has no root certificates (is ca-certificates installed?)".to_string(),
        );
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| error.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slacks_frames_are_read_as_hello_disconnect_and_envelopes() {
        assert_eq!(
            read(r#"{"type":"hello","num_connections":1,"connection_info":{"app_id":"A1"}}"#),
            Frame::Hello
        );
        assert_eq!(
            read(r#"{"type":"disconnect","reason":"warning","debug_info":{"host":"h"}}"#),
            Frame::Disconnect("warning".to_string())
        );
        let envelope = read(
            r#"{"envelope_id":"e-1","type":"events_api","accepts_response_payload":false,
                "retry_attempt":0,"payload":{"event":{"type":"app_mention"}}}"#,
        );
        assert_eq!(
            envelope,
            Frame::Envelope {
                id: "e-1".to_string(),
                kind: "events_api".to_string(),
                payload: json!({"event": {"type": "app_mention"}}),
            }
        );
        assert_eq!(read("not json"), Frame::Other);
        assert_eq!(read(r#"{"type":"events_api"}"#), Frame::Other);
    }

    #[test]
    fn an_envelope_is_acknowledged_by_its_id() {
        let Message::Text(text) = ack("e-1") else {
            panic!("a text frame")
        };
        assert_eq!(
            serde_json::from_str::<Value>(&text).expect("json"),
            json!({"envelope_id": "e-1"})
        );
    }
}
