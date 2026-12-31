//! io.chat.slack: the ED as a member of a Slack workspace, on the IO skeleton
//! (docs/io/io-slack-v1.md §12.12). One app serves the workspace, and Slack calls the channel's
//! shared door on SY.edge: the node logs in with the token of the ED's own Slack account, registers
//! its address on the ED, takes a person's messages in a DM with the account and writes the ED's
//! answers there. It opens a DM, and finds a member by their email, so the ED can write first.
//! Channels and threads come in stage 6.
#![forbid(unsafe_code)]

mod app;
mod dm;
mod event;
mod files;
mod first;
mod manifest;
mod mark;
mod people;
mod sign;
mod store;
mod text;
mod ts;
mod web;

fn main() {
    io_skeleton::run::<app::Slack>()
}
