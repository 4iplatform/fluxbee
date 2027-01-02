#![forbid(unsafe_code)]
//! The IO skeleton: the main every channel IO node runs (docs/io/io-skeleton-v1.md). A node writes
//! one [`Channel`] and the skeleton does the rest: its config and status, its credentials, the
//! writer's identity, the messages in and out, and its loop.
//!
//! A node depends on this crate and its family or provider crates only, never on `fluxbee-sdk` or
//! `io-common`: what it needs is here.

pub mod channel;
pub mod config;
pub mod contract;
mod control;
mod conversations;
mod door;
mod inbound;
pub mod listen;
pub mod message;
mod open;
mod outbound;
mod runtime;
mod sent;
pub mod settings;
mod tally;

pub use channel::Channel;
pub use config::{Config, Secret};
pub use contract::{
    Arrives, ConfigError, Contract, Credential, DoorDeclaration, DoorGreeting, Field, GreetingIn,
    Kind, Reach,
};
pub use listen::{Connection, Listen, Request};
pub use message::{
    Arrival, ChannelProblem, ChannelStatus, Conversation, File, Forward, NotTaken, Notice, Opening,
    Others, Outbound, Proven, Reply, Sent, Went, Writer, OTHERS_NAMED_MAX,
};
pub use runtime::run;

pub use anyhow;
pub use async_trait::async_trait;
pub use serde_json;
pub use tracing;
