//! The one trait an IO node writes (docs/io/io-skeleton-v1.md §3).

use std::path::Path;

use async_trait::async_trait;

use crate::config::Config;
use crate::contract::Contract;
use crate::listen::Listen;
use crate::message::{ChannelStatus, Opening, Outbound, Sent};

/// A channel: everything an IO node writes. The skeleton does the rest.
#[async_trait]
pub trait Channel: Sized + Send + Sync + 'static {
    /// The channel's name, its config's key, its fields with their types, its credentials with their
    /// vault resource type, and how its events reach it.
    fn contract() -> Contract;

    /// Rules across fields that types cannot say. No credentials, no I/O. Runs before a config is
    /// taken.
    fn check(config: &Config) -> anyhow::Result<()> {
        let _ = config;
        Ok(())
    }

    /// The channel, from a config that passed `check`, whose credentials the skeleton has read. A new
    /// instance is started on each config or credential change, while the one before still runs.
    /// `dir` is the node's own directory, where the channel keeps what it must find again after a
    /// restart: it goes with the node, and only this node writes in it.
    async fn start(config: &Config, dir: &Path) -> anyhow::Result<Self>;

    /// The node's own address in its channel: a room, a number, a mailbox.
    fn address(&self) -> String;

    /// Runs while the node is CONFIGURED. Hands each arrival to the skeleton; a channel that is
    /// called in takes its requests here. Returning ends it, and the skeleton starts it again.
    async fn listen(&self, io: Listen) -> anyhow::Result<()>;

    /// One message for the channel. The skeleton calls it once at a time.
    async fn send(&self, out: Outbound) -> Sent;

    /// Whether the channel makes forwards of its own from `Outbound::forward` (stage 2 §10), as a
    /// mail's `Forwarded message` block. One that does not gets the skeleton's plain forward: after
    /// the message's text, a line that names who wrote it, on which channel and when, then its text;
    /// and its files beside the message's.
    fn forwards() -> bool {
        false
    }

    /// What the channel says of its own work, in the node's status. Asked at each status, so it answers
    /// at once. A channel with nothing to say keeps this answer.
    fn status(&self) -> ChannelStatus {
        ChannelStatus::default()
    }

    /// Opens a conversation with `address`, a person's address in the channel, so the node the
    /// config names (`io.dst_node`) can write first (stage 2 §4): the conversation, as the person's
    /// answers will arrive in it, and how to write in it. Nothing is sent to the person. The
    /// skeleton calls it once at a time, with `send`. A channel that does not write first keeps this
    /// answer.
    async fn open(&self, address: &str) -> Result<Opening, String> {
        let _ = address;
        Err("this channel does not open conversations".to_string())
    }
}
