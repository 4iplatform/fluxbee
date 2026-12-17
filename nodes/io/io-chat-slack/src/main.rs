//! io.chat.slack: an ED's own Slack app, connected by Socket Mode, on the IO skeleton
//! (docs/io/io-slack-v1.md). Stage 1: it connects, says so in its status, and registers its address
//! on the ED; its messages come in stage 2.
#![forbid(unsafe_code)]

mod app;
mod manifest;
mod socket;
mod web;

fn main() {
    io_skeleton::run::<app::Slack>()
}
