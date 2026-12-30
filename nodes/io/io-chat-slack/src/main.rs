//! io.chat.slack: an ED's own Slack app, connected by Socket Mode, on the IO skeleton
//! (docs/io/io-slack-v1.md). Stage 1: it connects, says so in its status, and registers its address
//! on the ED. Stage 2: it takes a person's messages in a DM with the app and writes the ED's
//! answers there. It opens a DM, and finds a member by their email, so the ED can write first.
//! Channels and threads come in stage 3.
#![forbid(unsafe_code)]

mod app;
mod dm;
mod event;
mod files;
mod first;
mod manifest;
mod mark;
mod people;
mod socket;
mod store;
mod text;
mod ts;
mod web;

fn main() {
    io_skeleton::run::<app::Slack>()
}
