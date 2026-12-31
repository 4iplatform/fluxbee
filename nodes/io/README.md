# nodes/io: the IO nodes

An IO node carries messages between Fluxbee and someone outside, a person or a system, over one
channel. **Every channel IO node is built on the IO skeleton:** the node writes its channel, and the
skeleton does the rest. The spec is [docs/io/io-skeleton-v1.md](../../docs/io/io-skeleton-v1.md).

## What is here

| Directory | Crate | What it is |
| --- | --- | --- |
| `skeleton` | `io-skeleton` | the main every channel IO node runs |
| `email` | `io-email` | the mail itself, with nothing of Fluxbee: a mail read, its notices, an answer or a new mail built ([io-email-imap-v1](../../docs/io/io-email-imap-v1.md) §2); io.email.imap's, and io.email.gmail's later |
| `io-email-imap` | `io-email-imap` | io.email.imap, the first channel IO node: an ED's mailbox over IMAP and SMTP ([io-email-imap-v1](../../docs/io/io-email-imap-v1.md)) |
| `io-chat-slack` | `io-chat-slack` | io.chat.slack: an ED's own Slack app, by Socket Mode ([io-slack-v1](../../docs/io/io-slack-v1.md), [its README](io-chat-slack/README.md)) |
| `io-<function>-<provider>` | `io-<function>-<provider>` | a channel IO node, as `io-email-imap` |
| `<function>`, `<provider>` or `<technology>` | `io-<directory>` | a family, provider or technology crate, once two nodes share it |

**Names** (the spec's R8): an IO is named by what it does, then by its provider or technology. One
function over several providers is several nodes, never one node with modes.

- the runtime: `io.<function>.<provider or technology>`, as `io.email.imap` and `io.email.gmail`;
- the contract's channel, which is, in identity, the type of the node's channel and of a writer's
  identifier: the function when every node of it reaches every address, as `email`; the provider when
  an address is good there alone, as `slack` for io.chat.slack;
- its connection package: `<function>-<provider or technology>`, as `email-imap`;
- a node's name, as its package makes it: `IO.<provider or technology>.<short id>@<hive>`;
- each part one word of lowercase letters and digits.

The channel IO nodes written before the skeleton are set aside in `TOMIGRATE/` and are no reference.
Fluxbee's own services (SY.cloud, SY.web, SY.blob) are SY nodes in `nodes/sy/`, with their library
`sy-common` ([nodes/sy/common/README.md](../sy/common/README.md)), on which no channel IO depends.

## Writing a channel IO node

**1. Its crate,** `nodes/io/io-<function>-<provider or technology>`, named in the workspace's
members. It depends on `io-skeleton` and its family or provider crates, never on `sy-common` or
`fluxbee-sdk`:

```toml
[package]
name = "io-chat-acme"
version = "0.1.0"
edition.workspace = true
license.workspace = true

[lints]
workspace = true

[dependencies]
io-skeleton = { path = "../skeleton" }
# the channel's own client, parser...
```

**2. Its channel,** one trait in `src/main.rs`, and the skeleton's main:

```rust
use std::path::Path;

use io_skeleton::{anyhow, async_trait, Arrival, Channel, Config, Connection, Contract, Conversation,
                  Kind, Listen, Outbound, Sent, Writer};

struct Chat { client: ChatClient, room: String }

#[async_trait]
impl Channel for Chat {
    fn contract() -> Contract {
        Contract::new("chat", "chat")                   // the channel (its function, or provider); its config's key
            .field("room", Kind::Text)                  // chat.room, required
            .secret("auth", "chat")                     // chat.auth: a vault_ref of resource type "chat"
            .dials_out()                                // or .called_in(door): its provider calls the channel's shared door on SY.edge
            // .whole_messages()                        // its messages arrive whole, as a mail does
    }
    async fn start(config: &Config, _dir: &Path) -> anyhow::Result<Self> {
        let token = config.secret("auth")?.text("token")?;
        Ok(Chat { client: ChatClient::new(token), room: config.text("room")?.to_owned() })
    }
    fn address(&self) -> Option<String> { Some(self.room.clone()) }   // None: told once connected
    async fn listen(&self, io: Listen) -> anyhow::Result<()> {
        io.connection(Connection::Connecting);
        let mut feed = self.client.subscribe(&self.room).await?;
        io.connection(Connection::Connected);
        while let Some(event) = feed.next().await? {
            let arrival = Arrival::new(Writer::person(&event.user), Conversation::channel(&self.room),
                                       &event.id, &event.text)
                .reply("chat_post", &self.room);
            let _ = io.arrived(arrival).await;
        }
        Ok(())
    }
    async fn send(&self, out: Outbound) -> Sent {
        match self.client.post(&out.reply.address, &out.text).await {
            Ok(id) => Sent::Done(Some(id)),
            Err(e) if e.is_rate_limit() => Sent::Retry(e.retry_after()),
            Err(e) => Sent::Failed(e.to_string()),
        }
    }
}

fn main() { io_skeleton::run::<Chat>() }
```

**3. Its rules:**

- `Writer`'s address names who wrote, never where: one person in two conversations has one address.
- The channel's config lives under its own key (`chat.*`). `io.*` and `identity.*` are the
  skeleton's: `io.dst_node`, `io.person_ilk`, `io.silence_seconds`, `identity.timeout_ms`.
- What the channel must find again after a restart is kept in `start`'s `dir`, the node's own
  directory, in files of its own (0600). It goes with the node, so build it again from the server when
  it is missing, and go on without it when it cannot be written: `status` says so.
- `status` says what the channel's own work keeps or lacks (the spec's row 4): `data` in the status's
  `extensions.channel`, and a `problem`, which marks the node `DEGRADED`, while the channel goes on.
- `listen` returns only to be started again: the skeleton starts it again with a backoff.
- A server that tells of something new only once, as a mail server does, may do it while the node takes
  the one before: look at what it told before waiting again (FINDINGS A-462).
- A channel that dials out logs in inside `listen`. When the server refuses its login it reports
  `Connection::AuthFailed` and returns: the skeleton starts `listen` again only with a new instance
  (a new credential, or the node's config given again), so the server never locks the account out
  for logins tried again and again. Its status says so. The same credential saved again starts
  nothing.
- The node's channel and its address are written in identity once the server took the login, never
  before: a channel has nothing to do for it but report `Connection::Connected`. The status says
  `connected` once identity holds the channel.
- `send` is called once at a time and answers `Done`, `Retry`, `Later` or `Failed`. A notice
  (`out.notice`) is the skeleton's text for the writer, shown as the channel allows.
  - `out.person_name` is the name of the person the IO works for, as identity has it, for a
    channel that shows a name with each message, as a mail's `From`: `None` when the IO has no
    person, it is not confirmed, or it has no name. Never keep that name in the channel's config.
  - `Retry` only when nothing went out: the skeleton calls `send` again with the same message.
  - `Later` when nothing went out and only a person can change that: a login the server refused (the
    same send after it, too, with no new try), a server the channel does not trust. The skeleton gives
    the message back to its sender at once, and the sender sends it again for an hour.
  - `Failed` when trying again would not help, or when the message may have gone. Its reason, and
    `Later`'s, reach the status Fluxbee Cloud reads (`last_error`, `extensions.sends`): say what
    failed in the channel's terms (`535 authentication failed`), never the message's text.
  - The skeleton counts the sends. Three in a row that fail mark the node `DEGRADED`
    (`sends_failing`) until three in a row go out or a new instance starts: a node never counts its
    own failures nor marks itself.
- `open(address)`, for a channel that can write first: the conversation with that address and how to
  write in it, sending nothing (docs/io/io-skeleton-v1-stage-2.md §4). By default it is not opened.
- `io.arrived` answers `Ok` once the arrival is taken: mark it as done in the channel only then. For
  whole messages that means its message reached its node, so one for a node that is down waits in the
  channel.
- An arrival it did not take (`Err(NotTaken)`) stays with the channel, which brings it again after
  `not_taken.wait` (5 s at first, a minute at most), unless the refusal is lasting
  (`not_taken.lasting`): as it is it will never be taken, and the channel goes on without it, leaving
  it where a person can see it. The skeleton logs it and counts it in the status
  (`extensions.arrivals`): three in a row mark the node `DEGRADED` (`arrivals_refused`).
- An arrival's own data (`.data(name, value)`) goes at the top of `meta.context.io`, for a reader
  with a contract for its name (today `notice`, the AI): never one of the skeleton's names, at most
  8 KiB. What the ED must see goes in the text.

**4. What the skeleton does for it** (the spec's §4): its config (`CONFIG_GET`, `CONFIG_SET`), its
status, its credentials from SY.vault, the writer's ILK, the consolidation of a writer's pieces
(for a channel whose messages arrive in pieces), blobs, the messages out (only for the node its
`io.dst_node` names), the notices of what nothing took, the node's channel in identity (its ICH),
and the person of an IO that works for a Digital Executive.

**5. Its proof:** unit tests for the channel's own parsing and building; the real proof is the node
running on the whole system, on 8.x.

**6. Shipping it:** its runtime, `io.<function>.<provider or technology>`, enters
`packaging/base-nodes.json` once it runs on the skeleton.

## The guard

`scripts/check_io_skeleton.py` runs with the posture guards on every push. It fails when:

- a channel IO node does not depend on `io-skeleton`, depends on `sy-common` or `fluxbee-sdk`, or
  does not run `io_skeleton::run`;
- a node's directory is not `io-<function>-<provider or technology>`, its crate is named otherwise,
  or its contract's channel (`Contract::new("<channel>", …)`, a literal) is neither its function nor
  its provider or technology;
- `io-skeleton` or a library depends on `sy-common`, a library's directory is not one word, or its
  crate is not `io-<directory>`;
- a channel IO runtime in `packaging/base-nodes.json` is not `io.<function>.<provider or
  technology>` built from that node;
- in `packaging/solutions`, an IO a package launches does not run `io.<function>.<provider or
  technology>` with that provider or technology as its middle name part, or a connection package is
  not `<function>-<provider or technology>` of the family `<function>`;
- the workspace's members and the directories differ.
