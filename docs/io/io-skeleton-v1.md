# The IO node (v1): its spec, and the skeleton it is built on

> **Replaced in part (the operator's decisions of 2026-12-19; not built yet):** what a message carries (§3,
> rows 6 to 8 and row 10): `meta.ich` as `<channel>://<address>`, the addresses in `sender.id` and
> `conversation.id`, `entrypoint`, and the `reply_target` an answer brings back. `meta.ich` is the
> connection's `ich:<uuid>`, a message's fields carry no address, and the way back lives in the node's index.
> See [the ICH and a person's identifiers](../ich-and-identifiers-v1.md) §6 and §10. This page describes the
> code as it runs until that build's stage 3 is live.

**Status: built and live;** the operator agreed the spec on 2026-12-01. It runs since 0.1.189 with its
first channel IO, [io.email.imap](io-email-imap-v1.md); §7 says what ran live and what no channel has
used yet. Built from zero, on the Rust SDK and the system's contracts only. Nothing of the old channel
IO nodes is used or cited: they are set aside in `TOMIGRATE/` and are no reference.

## 1. What was decided

- **An IO is a channel node:** it carries messages between Fluxbee and someone outside, a person or a
  system ([io-family-v1](io-family-v1.md) §5). One node per binding: an account, a number, a mailbox.
  io.cloud, io.blob and io.web were not channel IOs: they are SY nodes since 0.1.182, SY.cloud,
  SY.blob and SY.web ([io-to-sy-v1](../io-to-sy-v1.md)).
- **What Fluxbee asks of every IO** is the list of [io-family-v1](io-family-v1.md) §7, whose rows
  §4 below follows. The operator agreed its general idea; the ED's details and kinds of
  communication that change the messages' timing come later (§8 there).
- **R1. Every IO node is the skeleton plus its channel** (2026-12-01): *"tiene que quedar claro para
  cualquier dev de ir por ahí"*. §8 makes it hold.
- **R2. From zero** (2026-12-01): *"no quiero nada de los IO viejos en las nuevas librerías ni en el
  skeleton nuevo, todo desde cero"*. The skeleton and every new IO library depend on `fluxbee-sdk`
  only. They never depend on `sy-common`, the SY services' library
  ([sy-common](../../nodes/sy/common/README.md)).
- **R3. Our own development,** in Rust, one binary and one process per node. No bridge, no program in
  another language, no module uploaded to a hive by someone else.
- **R4. The code's layout** (the operator, 2026-11-28, carried here):
  - a node depends on libraries only, never on another node;
  - a library never depends on a node, and holds nothing only one node uses;
  - a family, provider or technology crate (the mail, a provider's API, a protocol) is born when a
    second node needs it, or once the second is decided; until then its code lives in its node;
  - libraries' directories have no `io-` prefix (`skeleton`, `email`), nodes' have it (`io-<name>`);
    every crate is named `io-<name>`, and R8 says each `<name>`;
  - a node's config contract lives in the node;
  - each node builds alone, so every crate names its own dependencies and features.
- **R5. The skeleton is never adapted** to a flow built on an old node (2026-12-01, FINDINGS A-411).
  Such a flow is reviewed from its own side.
- **R6. Which identity answers an IO** never comes from its config (FINDINGS A-350). Anyone with a
  config patch could otherwise point it elsewhere.
- **R7. An IO has no frontdesk of its own** (the operator, 2026-12-01). The router sends a writer
  without an identity to the frontdesk, by its policy (`frontdesk_route` in `policy/system.rego`),
  when the message's destination is resolved. With a fixed destination, that destination attends to
  writers it does not know. One case is the router's and not the IO's: what a person the frontdesk
  is registering writes goes to the frontdesk, though the IO names its node
  ([registration-by-capability-v1](../registration-by-capability-v1.md) §3).
- **R8. An IO is named by what it does, then by its provider or technology** (the operator,
  2026-12-05): *"que los nodos nombren la funcionalidad y proveedor o tecnología en el nombre"*.
  Simpler nodes, and names that read clearly on the web and for the user. One function over several
  providers or technologies is several nodes, never one node with modes. The mail:
  - `io.email.imap`: any server that takes IMAP and SMTP with a password, cPanel and plainer ones,
    and Google or iCloud with an app password;
  - `io.email.gmail`: Google's mail by OAuth, through the Gmail API;
  - `io.email.outlook`: Microsoft 365's mail, by OAuth.

  | Name | Its form | The mail on IMAP |
  | --- | --- | --- |
  | the runtime | `io.<function>.<provider or technology>` | `io.email.imap` |
  | the contract's channel | `<function>`, or `<provider or technology>` when an address is good there alone | `email` |
  | a node's name, as its package makes it | `IO.<provider or technology>.<short id>@<hive>`, and `IO.<provider or technology>.<short id>.<address>@<hive>` when its order carries the address (below) | `IO.imap.ed4qm7k2xa.pepita_ed.fluxbee.ai@worker1` |
  | its connection package | `<function>-<provider or technology>` | `email-imap` |
  | its directory and crate | `nodes/io/io-<function>-<provider or technology>` | `nodes/io/io-email-imap`, `io-email-imap` |
  | a function's family crate (R4) | `nodes/io/<function>` | `nodes/io/email`, `io-email` |
  | a provider's or a technology's crate (R4) | `nodes/io/<provider or technology>` | `nodes/io/google`, `io-google` |

  - Each part is one word of lowercase letters and digits.
  - The contract's channel is, in identity, the type of the node's channel and of a writer's
    identifier. It is also the message family (`io.<channel>.inbound.v1`) and
    `meta.context.io.channel`. It is the function's word when every
    node of the function reaches every address, as any mailbox reaches any mail address: a person's
    address is one, whichever node brought it. An address that is good in one network alone takes that
    network's word, so `io.chat.slack`'s is `slack` (the operator, 2026-12-15,
    [io-slack-v1](io-slack-v1.md) §2, item 12); the guard takes it once that node is built.
  - A node's name keeps one middle word, since a package's middle name part has no dot: the provider
    or technology. An ED with two connections of one function, an IMAP and a Gmail one, gets two
    names; two of one technology, two addresses (below).
  - A crate that the nodes of one provider or one technology share stays apart from them, and from
    the other libraries (the operator: *"pueden aparecer commons para la tecnología de conexión
    externa compartida y quedan aislados"*).
  - A function or a provider not named yet is named in its node's talk.
  - The guard holds it (§8).

  **The address in a node's name** (the operator, 2026-12-21, FINDINGS A-516): one ED may hold several
  IOs of one technology (its system mailbox and a customer's mailboxes, all `io.email.imap`), so the
  address names the node, never a name of its own for any one of them: *"es todo el email, incluido el
  dominio, el email completo determina el nodo que se lanza"*. The runtime is the software, the node's
  name the instance. The rules:
  - The whole address follows the short id, its domain after a `_` (a domain never holds one, so the
    last `_` says where it starts; a `.` would read as one more part of the name):
    `pepita@ed.fluxbee.ai` is `IO.imap.ed4qm7k2xa.pepita_ed.fluxbee.ai@worker1`. The `@` of a node's
    name is only its hive's.
  - In lowercase, each character a node name does not take (`[a-z0-9._-]`) turned into `-`:
    `Ventas+ED@acme.com` is `IO.imap.ed4qm7k2xa.ventas-ed_acme.com@worker1`. The address itself
    stays whole in the node's config; the name is only its label. Two of one ED's mailboxes that give
    one name are refused (`ADDRESS_TAKEN`).
  - A node's full name is at most 128 bytes, what identity's shared memory holds for a node: a longer
    address is refused at its order (`BLANK_INVALID`).
  - A channel whose order carries no address keeps the name its short id gives, one per ED: a Slack
    app (`IO.slack.ed4qm7k2xa@worker1`), whose IO learns its workspace and its bot once connected. A
    second workspace, when one is asked for, brings a `workspace` blank that names it.

## 2. The layers

| Layer | Crate | What it holds |
| --- | --- | --- |
| 0 | `fluxbee-sdk` | the runtime and the router; identity's shared memory; SY.vault's client; blobs; thread ids; the managed control plane |
| 1 | `io-skeleton` (`nodes/io/skeleton`) | the main every IO runs (§4) |
| 2 | family and provider crates (`nodes/io/<name>`) | what two or more nodes of a kind or of a provider share (R4) |
| 3 | a node (`nodes/io/io-<name>`) | its channel (§3) |

- A node's `Cargo.toml` names `io-skeleton` and its family or provider crates. It never names
  `fluxbee-sdk` or `sy-common`, so it cannot call them.
- `io-skeleton` re-exports what a node needs (its types, and `async_trait`, `anyhow`, `tracing`), and
  never re-exports the SDK whole.

## 3. What a node writes

One trait. Everything else is the skeleton's.

```rust
#[async_trait]
pub trait Channel: Sized + Send + Sync + 'static {
    /// The channel's name, its config's key, its fields with their types, its credentials with their
    /// vault resource type, how events reach it (it dials out, or it is called through SY.edge), and
    /// whether its messages arrive whole.
    fn contract() -> Contract;
    /// Rules across fields that types cannot say. No credentials, no I/O. Runs before a config is
    /// taken.
    fn check(config: &Config) -> anyhow::Result<()> { let _ = config; Ok(()) }
    /// The channel, from a config that passed `check`, whose credentials the skeleton has read. A
    /// new instance is started on each config or credential change, while the one before still runs.
    /// `dir` is the node's own directory (row 3).
    async fn start(config: &Config, dir: &Path) -> anyhow::Result<Self>;
    /// The node's own address in its channel (a room, a number, a mailbox) when the channel knows it
    /// from its config. `None` when it learns it once connected, as the node of an ED's Slack
    /// account does: it tells it then with `Listen::address`. The node's channel in identity is
    /// named by its ICH and holds no address (row 10).
    fn address(&self) -> Option<String>;
    /// What a person has to do for the channel to connect, while its credential is missing or
    /// refused (row 5): config fields only, no credential, no I/O. By default: nothing to ask.
    fn setup(config: &Config, person: Option<&str>) -> Option<Map<String, Value>> { None }
    /// Runs while the node is CONFIGURED. Hands each arrival to the skeleton; a channel that is
    /// called in takes its requests here. Returning ends it, and the skeleton starts it again.
    async fn listen(&self, io: Listen) -> anyhow::Result<()>;
    /// One message for the channel. The skeleton calls it once at a time.
    async fn send(&self, out: Outbound) -> Sent;
    /// What the channel says of its own work, in the node's status (row 4). By default: nothing.
    fn status(&self) -> ChannelStatus { ChannelStatus::default() }
    /// Opens a conversation with a person's address, so the node the config names can write first
    /// (stage 2 §4). Nothing is sent. Called once at a time, with `send`. By default: not opened.
    async fn open(&self, address: &str) -> Result<Opening, String> { /* not opened */ }
    /// Who a person is in the channel, by their identifiers of the type the contract declares
    /// (`finds_people_by`), for one the node has no address of (stage 2 §4): said as a writer is,
    /// with the one of them the channel found them by. Nothing is sent. By default: nobody.
    async fn find(&self, known: &[String]) -> Result<Option<Writer>, String> { Ok(None) }
}
```

An example, a chat service the node subscribes to (it dials out):

```rust
struct Chat { client: ChatClient, room: String }

#[async_trait]
impl Channel for Chat {
    fn contract() -> Contract {
        Contract::new("chat", "chat")                   // the channel's name; its config's key
            .field("room", Kind::Text)                  // chat.room, required
            .optional("poll_seconds", Kind::Number)
            .secret("auth", "chat")                     // chat.auth: a vault_ref of resource type "chat"
            .dials_out()                                // it reports its connection
    }
    async fn start(config: &Config, _dir: &Path) -> anyhow::Result<Self> {
        let token = config.secret("auth")?.text("token")?;
        Ok(Chat { client: ChatClient::new(token), room: config.text("room")?.to_owned() })
    }
    fn address(&self) -> Option<String> { Some(self.room.clone()) }
    async fn listen(&self, io: Listen) -> anyhow::Result<()> {
        io.connection(Connection::Connecting);
        let mut feed = match self.client.subscribe(&self.room).await {
            Ok(feed) => feed,
            Err(e) => {
                io.connection(Connection::Unreachable(e.to_string()));
                return Err(e.into());
            }
        };
        io.connection(Connection::Connected);
        while let Some(event) = feed.next().await? {
            let arrival = Arrival::new(Writer::person(&event.user), Conversation::channel(&self.room),
                                       &event.id, &event.text)
                .reply("chat_post", &self.room);
            let _ = io.arrived(arrival).await;    // a feed that redelivers would keep a NotTaken
        }
        Ok(())
    }
    async fn send(&self, out: Outbound) -> Sent {
        match self.client.post(&self.room, &out.text).await {
            Ok(id) => Sent::Done(Some(id)),
            Err(e) if e.is_rate_limit() => Sent::Retry(e.retry_after()),
            Err(e) => Sent::Failed(e.to_string()),
        }
    }
}

fn main() { io_skeleton::run::<Chat>() }
```

A channel that is called in (its provider calls the channel's shared door on SY.edge, row 11)
loops on `io.request()` in `listen` instead.

**The types:**

- **`Contract`:**
  - the channel's name, which is `meta.ich`'s scheme and, in identity, the type of the node's
    channel and of a writer's identifier;
  - its config key;
  - typed fields: text, number, yes/no, list or object;
  - credentials, each with its vault resource type;
  - how events reach it: `dials_out()`, or `called_in(door)` through the channel's shared door
    on SY.edge. The door is the provider's greeting and the headers handed in (row 11);
  - how its messages arrive: in pieces, the default, or `whole_messages()`, as a mail does
    ([stage 2](io-skeleton-v1-stage-2.md) §2). It is the channel's nature, not a config's choice;
  - the type of identifier it finds its people by besides its own addresses, when it has a
    directory of them: `finds_people_by("email")` ([stage 2](io-skeleton-v1-stage-2.md) §4). None
    by default. The contract's payload shows it as `finds_by`.
- **`Arrival`**, what came in:
  - `from`: who wrote, in the channel's terms, as a person or an agent;
  - `conversation`, one of the SDK's three kinds: a thread inside a conversation, a conversation, or
    a pair;
  - `id`: the message's id in the channel, for duplicates;
  - `text`, and `files` (name, type, bytes);
  - `reply`: how to answer it (a kind, an address and the channel's own parameters);
  - `data`: the IO's own data, by name (`.data(name, value)`, [stage 2](io-skeleton-v1-stage-2.md)
    §3).
- **`Outbound`**, a message for the channel:
  - its text and its files, with the blobs already read;
  - its conversation and thread id;
  - its `reply`;
  - whether it is an answer or a notice (§4, row 9);
  - the name of the person its IO works for, as identity has it, when it has one (§4, row 10):
    for a channel that shows a name with each message, as a mail's `From`.
- **`Sent`:** `Done` (with the channel's id when there is one), `Retry` (with the wait the channel
  asked for), `Later` (with the reason: it did not go, and may once a person fixes the channel, a
  login its server refused or a server it does not trust; since 0.1.196), or `Failed` (with the
  reason).
- **`Opening`**, a conversation the channel opened to write first: its `conversation`, as the
  person's answers will arrive in it, and its `reply` ([stage 2](io-skeleton-v1-stage-2.md) §4).
- **`Listen`:**
  - `arrived(arrival)` answers `Ok` once the skeleton took it (in its window, or, for whole
    messages, once its message reached its node), or why not: a `NotTaken`, with its reason; whether
    it is lasting, the arrival's own, so that as it is it will never be taken; and otherwise how long
    to wait before it is brought again (rows 6 and 7);
  - `went()` gives word of the next window that closed, for a channel whose messages arrive in
    pieces (a `Went`): the writer's address, the conversation, the ids of the arrivals the window
    joined, and whether their one message reached its node, `Ok` or a `NotTaken` as `arrived`
    gives (rows 6 and 7). Since the Slack IO's stage 2;
  - `request()` gives the next call of the channel's shared door: its method, its path, its
    query, the declared headers as text by name, and its body's exact bytes. There is no reply
    to give. `request.passed()` tells the skeleton that the call passed the channel's check
    (row 11);
  - `connection(state)` reports the channel's connection: its link to its server for one that
    dials out, its own check of its credential for one that is called in (row 11);
  - `address(address)` tells the node's own address, for a channel that learns it once connected
    (its `address()` is `None`). Until then nothing is taken from the channel (`no_address`, for the
    moment) and nothing is sent (row 10). Since the Slack IO's stage 1.
- **`Config`:** typed fields (`text`, `number`, `flag`...) and credentials (`secret(name)`). A
  credential is an object with typed access to its fields. The skeleton's own keys never reach the
  node.

**Rules for a node:**

- `from` names who, never where: one person writing in two conversations of a channel has one
  address.
- Its config lives under its own key (`chat.*`). `io.*` and `identity.*` are the skeleton's.
- `listen` never ends the process; it returns to be started again.
- A channel that dials out logs in inside `listen`, where it reports its connection. When its login
  is refused it reports `auth_failed` and returns, and `listen` waits for a new instance (row 5).
- An arrival not taken stays with the channel, which brings it again after the refusal's `wait`,
  unless the refusal is lasting: then the channel goes on without it (rows 6 and 7).

## 4. What the skeleton does, row by row

The rows of [io-family-v1](io-family-v1.md) §7.

### Rows 1 and 2: started, connected, its log

- Its log comes first, through the SDK.
- Then it reads the node's name, ILK and tenant from the environment the orchestrator sets. Without
  the ILK or the tenant, the node runs `FAILED_CONFIG` with `managed_identity_missing`.
- It boots its config through the SDK's managed control plane. An error leaves it `FAILED_CONFIG`
  with `config_bootstrap_failed`.
- It connects to the router, retried until it answers, with three lanes (row 12).
- On `SIGTERM` it ends what it has in hand, 20 s at most, and leaves the router (row 12).

### Row 3: its config

- **Who may touch it:** a control verb counts only as the router's authority gate delivers it: a
  `system` message, with the verb in its own case.
  - `CONFIG_GET` and `CONFIG_SET` are taken only from SY.admin@motherbee.
  - `NODE_STATUS_GET` only from the node's own hive's orchestrator.
  - `PING` and `STATUS` from either.
  - These are the AI nodes' rules. They move into `fluxbee-sdk` by addition (§6).
- **`CONFIG_GET`** answers:
  - the state (`UNCONFIGURED`, `CONFIGURED` or `FAILED_CONFIG`) and its last error;
  - the config, with credentials redacted;
  - the contract, made from the node's `Contract`, with `arrives`: `in_pieces` or `whole`.
- **`CONFIG_SET`**, in this order. The first step that fails refuses the config; the running one
  stays, and the answer names the error.
  1. Shape, mode `replace`, a version that advances (`stale_config_version`).
  2. Every key known; every field of its type; `check` (`invalid_config`). The orchestrator's
     `_system` and `tenant_id` pass.
  3. The credentials read (`vault_unavailable`). One SY.vault does not hold yet
     (`missing_secret`) does not refuse it ([stage 2](io-skeleton-v1-stage-2.md) §6): the config
     is written and taken, the old instance stops, and the channel waits for SY.vault's notice of
     the credential, as at boot.
  4. A new instance started (`channel_start_failed`).
  5. The file written (`config_persist_error`).
  6. The swap: the old instance's `listen` stopped and its send in flight finished, then the new
     instance's `listen` started.
- **The skeleton's keys:**

  | Key | What it is |
  | --- | --- |
  | `io.dst_node` | where arrivals go, and the node this IO sends for ([stage 2](io-skeleton-v1-stage-2.md) §5): a node's full name, `<name>@<hive>`. Without it the router resolves arrivals, and the IO sends for no node but the frontdesk (row 8) |
  | `io.person_ilk` | an IO that works for an ED (row 10) |
  | `io.silence_seconds` | how long a writer is silent before the window that joins their pieces closes, 5 to 30 s (10 by default); only for a channel whose messages arrive in pieces, unknown for one whose messages arrive whole |
  | `identity.timeout_ms` | how long to wait for identity |

  The nodes that answer the IO come from the SDK's constants (R6).

- **The node's own directory:** `start` gets it
  (`/var/lib/fluxbee/nodes/IO/<node>/`, where the orchestrator keeps the node's `config.json`).
  - What a channel must find again after a restart is kept there, in files of its own, 0600, as an ED
    keeps its cases beside its config. The mail IO keeps its conversations' index
    ([io-email-threads-v1](io-email-threads-v1.md) §2), the first that needed it.
  - It goes with the node: one made again starts with an empty directory, so a channel that can
    build what it keeps from its server does so.
  - Two instances may have it open for a moment, the new one started before the old one stops.

### Row 4: its status

- **`NODE_STATUS_GET`** is answered on the control lane, so it never waits behind a send or an
  arrival. The answer is the SDK's managed status payload with its extensions:
  - `extensions.connection`, for a channel that dials out: `state` (`connecting`, `connected`,
    `auth_failed`, `untrusted_certificate` or `unreachable`), `detail`, and for a certificate its
    `fingerprint`, `subject` and `issuer`. These are the fields SY.deploy reads. While the channel
    waits for a credential SY.vault does not hold (at boot, after a `CONFIG_SET`, or after it was
    deleted), `state` is `waiting_credential` and `detail` says why
    ([stage 2](io-skeleton-v1-stage-2.md) §6). Once identity refused the node's channel, `listen`
    is stopped, `state` is `address_refused` and `detail` carries identity's code (row 10). While it
    is `waiting_credential`, `auth_failed` or `address_refused`, `setup` carries what the channel
    asks of a person for it to connect (`Channel::setup`, row 5), when it asks something.
    - **`connected` is "logged in, and its channel written"** (the operator, 2026-12-22, FINDINGS
      A-537). Between its server's yes and identity's, `state` is `connecting`, with the `detail`
      "its server took the login; identity has not taken the node's channel yet", and the node
      reads `DEGRADED` with `connecting`. So the first state past `connecting` is either
      `connected`, with the channel in identity, or `address_refused`: never `connected` for a
      channel identity then refuses. Until 0.1.224 the node said `connected` from its login on,
      and SY.deploy's check recorded it before identity answered.
  - `extensions.person_ilk`, for an IO with a person: `{ilk, confirmed, reason}`, which SY.deploy
    waits on.
  - `extensions.ich`, for every IO, with a person or none, once identity holds the node's channel:
    its ICH (`ich:<uuid>`). The status names the node's address by it, never as the channel writes
    it (row 10). It is left out until then, and while identity refuses the channel.
  - `extensions.sends`, how the channel's sends go (FINDINGS A-440): `state` (`ok` or `failing`),
    `sent` and `failed` since the node started, `sent_in_a_row` and `failed_in_a_row`,
    `last_sent_ms_ago` and `last_failed_ms_ago`, and `last_failure`: its `reason`, the channel's
    words on one line of 300 characters at most, and its message's `trace_id`. A send is an answer
    or a writer's notice. A refusal before the channel is called, and an open, are not sends.
  - `extensions.arrivals`, how the channel's arrivals go (FINDINGS A-442), in the sends' shape:
    `state` (`ok` or `refusing`), `taken` and `refused` since the node started, `taken_in_a_row`
    and `refused_in_a_row`, `last_taken_ms_ago` and `last_refused_ms_ago`, and `last_refusal`: its
    `reason`, on one line of 300 characters at most, and the arrival's `id` in the channel, never
    its text. What `arrived` answers is counted: `Ok` as taken, a lasting refusal as refused (rows
    6 and 7). One not taken for the moment is not counted, since the channel brings it again. While
    one waits so, `waiting` says it: its `reason`, `since_ms_ago` and `tries` (FINDINGS A-454). It
    marks nothing, and it is gone once an arrival is taken.
  - `extensions.channel`, what the channel says of its own work (`Channel::status`, its `data`), in
    the channel's terms; left out when it says nothing. The mail IO says its index's state and
    counts.
- **Health** (the operator, 2026-12-01):
  - `HEALTHY`: `CONFIGURED`, its credentials read, `listen` running, for a channel that dials out
    `connected`, its sends not failing, its arrivals not refused, and no problem of the channel's own.
  - Otherwise `DEGRADED`, with `last_error` saying why. A channel that does not run says that first.
  - **A refused login** (the operator, 2026-12-05; row 5): `last_error` is `auth_failed`, and its
    message is the channel's detail followed by *"not tried again until its credential is saved
    again or a new one comes"*. It stays so while `listen` waits, never covered by
    `listen_failed`, and `extensions.connection` keeps saying `auth_failed`.
  - **Between two tries** (the operator, 2026-12-07, FINDINGS A-450): while `listen` waits to start
    again, `last_error` is `unreachable` or `untrusted_certificate` when that is the last state the
    channel reported, with what `listen` returned as its message; `listen_failed` for any other end.
  - **Sends failing** (the operator, 2026-12-05): three sends in a row that fail (row 8) mark the
    node `DEGRADED`, with `last_error` `sends_failing`. Its message says how many failed, how long
    ago the last one, and why, since Fluxbee Cloud reads `health_state` and `last_error` and not the
    extensions. Three in a row that go out, or a new instance of the channel (a new credential or
    config), clear it.
    - The node keeps sending while marked: the mark is for whoever reads the status, never a stop.
    - It lives in memory: a node that starts again starts clear.
    - Nothing in between: one failure or two marks nothing, and a send that goes out between
      failures starts the run again.
  - **Arrivals refused** (the operator, 2026-12-05, FINDINGS A-442), the sends' rule: three
    arrivals in a row refused for good mark the node `DEGRADED`, with `last_error`
    `arrivals_refused`, since nothing then reaches its destination. Its message says how many, how
    long ago the last one, and why. Three in a row taken, or a new instance, clear it. A refusal
    between arrivals taken is counted and marks nothing. It lives in memory.
  - **No address yet:** a channel that learns its address once connected reads `DEGRADED` with
    `no_address` until it tells it (row 10).
  - **A channel identity refused** (FINDINGS A-512): `DEGRADED` with `address_refused`, its message
    carrying identity's code, until a new credential or its config given again (row 10).
  - **A channel identity does not hold yet:** `DEGRADED` with `connecting`, from its server's yes
    to identity's (above).
  - **Something of the channel's own:** when `Channel::status` names a `problem`, the node reads
    `DEGRADED` with its `code` and `detail` in `last_error`, after any of the reasons above. The
    channel goes on: one that cannot go on returns from `listen`.
  - A channel called in reports a connection as one that dials out does. It is `connected`
    once its login passed, identity holds its channel and its channel's door is open; until
    the door is open it reads `DEGRADED` with `connecting` (row 11).

### Row 5: its credentials

- **Reading:** each credential the contract names is read by its key through the SDK's vault client.
  Its resource type must be the contract's.
- **When it is read again:**
  - on a `VAULT_SECRET_CHANGED` whose key is one of its credentials' (SY.vault is one, at the
    motherbee, and its notice carries the key as stored), and on any that comes while a config is
    applied, which may be for a credential of a config not in force yet;
  - after a router reconnect, when a notice may have been missed;
  - from 5 to 60 s after a read the vault did not answer, or could not (below);
  - every 15 minutes, a slow check. A read every minute would fill SY.vault's log (FINDINGS A-410).
- **What a read gives** (the operator, 2026-12-01):
  - At boot, a vault that does not answer is tried again from 5 to 60 s. A credential the vault
    does not hold waits for its notice, at boot as after a `CONFIG_SET`: one that does not exist,
    is not assigned to the node, has no value yet, or is of another type.
  - Later, a vault that does not answer keeps the value in use, and is asked again from 5 to 60 s.
  - A vault that answers it could not do its job counts as one that does not answer, at boot and
    later (since 0.1.194, FINDINGS A-465). Such is `IDENTITY_UNAVAILABLE`: SY.vault cannot tell
    whose node asks, after a reboot of the motherbee until SY.identity writes its shared memory and,
    up to 0.1.193, while SY.identity rewrote it at each start (A-467). SY.vault announces every secret
    at its own start, so every IO asked just then. Before, the node took it as a credential that is
    gone: its channel was cut, until the next notice, a router reconnect or the slow check.
  - A credential that is gone (deleted, or of another type) cuts the channel: `DEGRADED` with
    `missing_secret`.
  - The same value changes nothing, whoever saved it again and whatever the channel waits for. A
    new value starts a new instance with it; when it does not start, the channel is cut
    (`channel_start_failed`) and its start tried again.
- **A refused login** (the operator, 2026-12-05, FINDINGS A-441): a channel whose login the server
  refuses reports `auth_failed` and returns from `listen`, and the skeleton does not start `listen`
  again until a new instance.
  - A new instance comes with a new value of the credential, or with the node's config given
    again: a `CONFIG_SET` is always a new instance, with what it held or not. That is how to say
    "try again": SY.deploy gives a connection's IO its config again when its order is sent again
    with nothing changed (`cd_upgrade`, docs/nodes/sy-deploy.md). The 15-minute check, a router
    reconnect and SY.vault's notice of the same value start none.
  - **The same credential saved again starts nothing** (the operator, 2026-12-22, FINDINGS A-538).
    The decision of 2026-12-05 was that saving it again says "try again"; it never worked for the
    same value, since SY.vault tells nobody of a put that changes nothing, and it would have left
    out the ED's own mailbox, whose key is the hive's. Until 0.1.224 the skeleton did start an
    instance on any notice of its key while it waited, so every start of SY.vault, which announces
    each secret again, tried every refused login once more (FINDINGS A-541). That is gone.
  - Why: a server locks out an account, or the address it is called from, after repeated refused
    logins (cPanel's cPHulk does), and a lock on the hive's address takes down every node of that
    server in the hive. A login tried again every minute would bring it.
  - `unreachable` and `untrusted_certificate` are tried again as before, from 5 to 60 s: they lock
    out no one, and an outage or a renewed certificate heals them alone.
- **What a person has to do** (the Slack IO's topic 5, docs/io/io-slack-v1.md): while a credential
  is missing or refused, or identity refused the node's channel (row 10), the status carries the channel's `setup` in `extensions.connection.setup`
  (row 4), for Fluxbee Cloud to guide the person: for Slack, the app's definition and its steps. The
  node owns what it says; Cloud makes the link and keeps the keys. It is built from the config's
  fields and the name of the person the IO works for, read in identity's shared memory: never from a
  credential.

### Rows 6 and 7: the writer, and what comes in made a message

- **Consolidation** (the operator, 2026-12-01): people write in pieces (a line, ENTER, a line), and
  an agent answering each piece loops.
  - A writer's messages in one conversation wait in a window. The first message opens it.
  - **It closes when its writer stops writing** (the operator, 2026-12-16, in place of the fixed
    window of 60 to 180 s; [io-slack-v1](io-slack-v1.md) §2, item 13): after `io.silence_seconds`
    with no other message of theirs in that conversation (5 to 30 s, 10 by default), and 60 s from
    the first at most, which no config changes. Each message starts the silence again. A writer
    who goes on writing gets what they wrote sent at 60 s, and their next message opens another
    window.
  - When it closes, the window goes as **one** message: its texts in order, a line each, and all its
    files.
  - **In a conversation others read, its text starts with a head, once** (the operator, 2027-01-02;
    [io-slack-v1](io-slack-v1.md) §12.17, details 8 and 9). A channel says with an arrival who else
    reads its conversation (`Arrival::read_by`: how many, and up to 10 names as its medium shows them,
    never an address); the skeleton writes one line before the window's texts, who writes and who
    else reads: `[Ana Pérez writes. Others in this conversation: Pedro Gómez, Tania Acuerdo.]`, or
    `[… 214 other people read this conversation.]` when they are not named. The message a turn
    answers names its writer nowhere else, and only the skeleton can say something once for a
    window. A conversation nobody else reads has no head.
  - A node that stops closes its windows at once, and they go (row 12).
  - The silence shows in `CONFIG_GET` and in the status (`extensions.silence_seconds`).
  - **Its channel is told what became of it** (`Listen::went`, a `Went`): the ids of the arrivals
    the window joined, the repeats it dropped among them, and whether their message reached its
    node.
    - "Reached" is a whole message's rule: it went, and no word in 300 ms that it did not arrive
      (row 9). A channel that marks what it took marks those arrivals then, and only then.
    - One that did not reach its node (`router_down` after a minute with the link down,
      `undelivered: <reason>`, `blob_failed`, `not_built`) is not lost: the skeleton forgets its
      arrivals' ids, so the channel's next delivery of them is taken, and bringing them again is
      the channel's. For the moment, the word's `wait` says how long before that, longer each
      time, and the status's `extensions.arrivals.waiting` says that they wait; lasting
      (`not_built`), the channel goes on without them, and they count as refused.
    - Word that comes later than those 300 ms stays the skeleton's (row 9): the message goes again
      from memory, or its writer is told.
    - The words are the node's, not an instance's: they wait, 4,096 at most, until an instance of
      the channel reads them, so a window opened before a new config or credential is heard of by
      the instance that follows. A node that stops holds on half a second after each word, as
      after an arrival it took, for its channel to mark it.
- **Whole messages** ([stage 2](io-skeleton-v1-stage-2.md) §2): a channel whose contract says
  `whole_messages()` has no window.
  - Each arrival goes alone and at once, as a window of one part would.
  - It is taken only once its message reached its node (FINDINGS A-454): the skeleton waits 300 ms
    for word that it did not, which the router gives at once (row 9). One that did not go
    (`not_built`, `router_down`) or did not arrive (`undelivered: <reason>`) is not taken, and its id
    is forgotten, so the channel's next delivery brings it again.
  - Neither the config nor the status has `silence_seconds`, and `went` never answers.
- **Repeats from the source** (Slack, WhatsApp, the outside):
  - a message id taken in the last 10 minutes is dropped (50,000 ids at most, in memory);
  - inside a window, the same text again, with no file, is dropped. With no window (whole messages)
    two arrivals with the same text are two messages.
- **The writer** is resolved on a window's first message (on each whole message):
  - looked up in the hive's identity shared memory by its identifier: the writer's address as the
    channel gave it, its type the contract's channel. One rule finds it, the SDK's
    `who_writes_from_hive_id` ([the ICH and a person's identifiers](../ich-and-identifiers-v1.md)
    §3.2): the ILK the installation answers for (an ED's own identifier, a Fluxbee Cloud account's
    verified email), else the ILK the node's tenant knows that identifier by, where a stranger's
    first message leaves a temporary person. So whoever is registered after writing is known from
    then on;
  - or remembered for a minute after its provision, while that memory catches up;
  - or provisioned by `ILK_PROVISION` to SY.identity@motherbee: `{type, identifier, tenant_id,
    ilk_type, name?, proven?}`, the IO's tenant (its cost center) and the writer's kind (a person
    or an agent). Identity finds the writer by the same rule, or makes a temporary ILK in the
    tenant with the identifier in that tenant's scope. The request names no channel: a writer has
    none.
    - `name` is the name the message shows for the writer (`shown_name`: the channel's, else the
      part of a mail's address before its `@`). The temporary ILK is born with it, so identity
      and the message show one name.
    - `proven` is one more identifier of the writer that the channel proved and answers for
      (`Writer::proven(kind, identifier)`): the email Slack confirmed for a member of its
      workspace. Identity takes it as writing from it, the first time it meets the writer: who a
      mail from it would be is who writes ([io-slack-v1](io-slack-v1.md) §9). Only what the
      channel itself answers for goes there, never what the writer typed. Identity takes an
      `email`, from an IO charged to the request's tenant.

  When identity does not answer, the arrival is not taken (`identity_unavailable`), and the channel
  brings it again. A message never goes with no writer.
- **Files** go to blobs through the SDK:
  - up to 100 MB each, the SDK's limit;
  - a larger file is left out, and a line in the text names it;
  - a blob that cannot be written makes the arrival not taken (`blob_failed`), and so does a text
    too long for the message, written as a blob, when that write fails.
- **`arrived`:**
  - an arrival the IO built wrong is not taken (`invalid_arrival: <the problem>`), with an ERROR: no
    id, no writer, an address past 255 bytes, its data under a skeleton's name or past 8 KiB;
  - with the router's link down, the arrival is not taken (`router_down`);
  - arrivals are taken one at a time, and a new config or credential never cuts one halfway: it would
    leave its id remembered and its message unsent;
  - `Ok` means the arrival waits in its window, and `went` says later whether its window's message
    reached its node; for whole messages, that its message reached its node.
- **Lasting or for the moment** (the operator, 2026-12-05, FINDINGS A-442): a `NotTaken` says
  which, since a channel that delivers in order and tries again itself (a mailbox) cannot tell from
  the reason's text, and reading it there would be a patch made to measure.
  - **Lasting, the arrival's own:** as it is, it will never be taken, so the channel goes on
    without it. What it does with it is its own, and it leaves it where a person can see it. These
    are `invalid_arrival`, `identity_refused: ILK_DELETED` (its writer is a deleted person), and
    `not_built` (no message can be made of it).
  - **For the moment, tried again:** `router_down`, `identity_unavailable`, `person_unconfirmed`,
    `blob_failed` and `stopped`; every other refusal of identity (`TENANT_DELETED`), since
    those refuse every arrival alike; and `undelivered: <reason>`, the router's (`NODE_NOT_FOUND`) or
    the node's (`node_busy`), except `FRAME_TOO_LARGE`, which is lasting: the message never fits.
  - **The wait before it is brought again** (FINDINGS A-454): 5 s after the first refusal, then 10,
    20, 40 and 60 s while nothing is taken. A node that restarts is back in seconds; one that is down
    for hours is tried once a minute.
  - Only what is surely the arrival's is lasting. A reason the skeleton does not know to be the
    arrival's is for the moment, so a refusal of the node never makes a channel drop its arrivals
    one by one.
  - Each lasting refusal is logged with the arrival's id and counted in the status
    (`extensions.arrivals`, row 4).
- **The message:**
  - `text/v1`;
  - `meta.src_ilk` is the writer's ILK;
  - `meta.thread_id` comes from the SDK's `compute_thread_id` (a thread, a channel or a pair);
  - `meta.ich` is `<channel>://<address>`;
  - the destination is `io.dst_node`, or the router resolves it.
- **`meta.context.io`** keeps the names the AI side reads today: `reply_target`, which an answer
  carries back (the window's last one); `channel`; `conversation` (`kind`, `id`, `thread_id`);
  `sender` (`kind`, `id`, `name`); `message` (`id`, `timestamp`, `parts`); and `entrypoint`.
  The IO's own data goes at the top, beside these names ([stage 2](io-skeleton-v1-stage-2.md) §3):
  never one of them, at most 8 KiB serialized, and in a window the last data an arrival brought.
  The skeleton never reads it; a reader with a contract for a name does (today `notice`, the AI).
  When others read the conversation, `conversation.others` says it: `{count, names}`, the fact the
  head is made of (above), which the ED's side reads for the cases a turn shows
  ([io-slack-v1](io-slack-v1.md) §12.17, detail 11).
- **The trace:** the IO's entry says `message`, and how many parts it joined.
- **No frontdesk:** a writer without a complete identity is the router's matter (R7).

### Row 8: a message to it, sent out

- **Who may make it send** ([stage 2](io-skeleton-v1-stage-2.md) §5, A-421): only the node its
  config names as `io.dst_node`, compared with the name the router stamps on the message
  (`routing.src_l2_name`), which no node writes.
  - Another sender gets `NOT_TAKEN` `not_allowed`, not retryable, and the IO logs a WARN with the
    sender and the trace, never the text. The answer never names the `dst_node`.
  - It is checked before the send queue, so a refused message never takes a place in it, and again
    when the message is sent, since the config may change while it waits.
  - An IO without `io.dst_node` sends for no node but the frontdesk (next point). With no config in
    force, the answer stays `not_configured`.
- **One more sender, bounded: the frontdesk**
  ([registration-by-capability-v1](../registration-by-capability-v1.md) §5.3, FINDINGS A-517).
  - The skeleton knows it by its fixed name, `SY.frontdesk.gov@motherbee`, compared with the
    router-stamped sender. It is never a destination: an IO sends every arrival to its `io.dst_node`,
    and the router alone takes a `registering` writer's message to the frontdesk (R7).
  - Its message goes only when the person it names (`meta.dst_ilk`) reads `registering` in this hive's
    copy of identity. A person the copy reads `temporary`, or does not hold, makes the message wait up
    to 10 s for the copy, on a task of its own; then, or for any other status, `not_allowed`.
  - Only an answer in a conversation: one that asks for a copy or carries a forward is `not_allowed`,
    and a `CONVERSATION_OPEN` stays the `io.dst_node`'s.
  - At most 64 of its messages wait at once; one more, or one that waits when the node stops, is
    `node_busy`, retryable.
- **While the channel does not run** (FINDINGS A-454): `NOT_TAKEN` `channel_not_running`, retryable,
  when the node has its config: its channel is starting, waits for its credential or is tried again.
  An answer that comes right after the IO's own restart is one. With no config, `not_configured`, not
  retryable.
- **Becoming an `Outbound`:** a message for the IO that is not a notice or a reply becomes one.
  - Its `reply` is the message's `meta.context.io.reply_target`, taken only when that context names
    this node's channel and address, as an answer carries it back.
  - Without one, the sender gets `NOT_TAKEN` `no_reply_target`. Writing first to someone opens the
    conversation before (below); a WF that writes to an IO without it is A-411.
  - An error, the payload `{"type": "error", "code", "message", "retryable"}`, that answers a
    message this IO sent is told to its writer (row 9).
  - Any other payload that is not `text/v1` gets `NOT_TAKEN` `unsupported_payload`.
- **Sending:**
  - The blobs it names are read. A file that cannot be read is named in a line of the text, and the
    rest goes (the operator, 2026-12-01: something saying what is missing is better than nothing).
  - One send at a time, in the order the messages came, within 60 s each.
  - `Retry` is tried again, five attempts at most. The wait is the one the channel asked for
    (between 1 and 30 s), or 5 s per attempt.
  - `Later` is given back at once, with no tries: nothing a try does now would change it.
  - With the send queue full (1,024 messages), or the node stopping (row 12), the sender gets
    `NOT_TAKEN` `node_busy`, retryable.
- **Writing first** ([stage 2](io-skeleton-v1-stage-2.md) §4): the IO's `io.dst_node` sends
  `CONVERSATION_OPEN`, a `system` message, with a person's ILK (`person_ilk`) or, since 0.1.197, an
  address (`address`), one of the two; with an address, `register` says whether one nobody holds is
  registered ([the ICH and a person's identifiers](../ich-and-identifiers-v1.md) §7.1, §11.4).
  - A person's address is one of their identifiers, read from identity's shared memory and never
    asked of SY.identity: of the channel's type, among the ones the IO's tenant sees. The SDK's
    `identifier_to_write_to` picks it
    ([the ICH and a person's identifiers](../ich-and-identifiers-v1.md) §3.5): the installation's
    first, then the IO's tenant's; in each, one declared at a registration, then one a later edit
    added, then one an IO wrote; in each, the oldest. With none, `no_address`.
  - An address, at most 255 bytes with no space or control character, has its holder found as a
    writer's is, by the send worker, before the channel opens. One nobody holds is registered as a
    new writer is (`ILK_PROVISION` in the IO's tenant) only when the request says `register: true`,
    which the ED's software says of an address written in the message it answers; else the open is
    refused with `not_registered`.
  - The node's own address is written to by nobody: `own_address`.
  - A person the node has no address of is asked of a channel that finds its people by one more
    type of identifier, within 20 s, and enters by the writer's door
    ([stage 2](io-skeleton-v1-stage-2.md) §4).
  - The channel's `open` makes the conversation, through the send queue, within 60 s, and sends
    nothing to the person.
  - `CONVERSATION_OPEN_RESPONSE` answers `{ok, thread_id, person_ilk, ich, channel}`: the thread,
    the person as the node found or registered them, the node's ICH and the medium's type. The way
    to write in it stays in the node's index. The message then goes as any answer does, and the
    person's answers fall in the same thread.
  - Refused, with `{ok: false, error: {code, message}}` and a WARN: `not_allowed`, `no_address`,
    `not_registered`, `own_address`, `not_opened`, `invalid_request`, `identity_unavailable`,
    `identity_refused`, `node_busy`, or why the channel does not run (`not_configured`,
    `channel_not_running`).
- **Failing:** a `Failed` send, one whose five tries ran out, or one past its 60 s, is told to the
  message's sender as `NOT_TAKEN` `not_sent`, on its trace. The IO logs a WARN with the trace, and
  counts it in `extensions.sends`: three in a row mark the node `DEGRADED` (row 4).
  - **One whose five tries ran out is retryable** (since 0.1.195, FINDINGS A-459): the channel said at
    each try that it did not go. An AI node sends it again for an hour, with row 9's waits, so a server
    that is down for minutes, or slows its clients down, loses no answer. Until 0.1.194 it was lost after
    some 50 s.
  - **So is one the channel says waits for a fix** (`Later`, since 0.1.196, FINDINGS A-459): a login
    its server refused, which waits for a new instance (row 5), or a server it does not trust. An
    answer written while a password is changed goes once the new one is saved, within the hour. Until
    0.1.195 it was lost at once, and so was a reminder that came due meanwhile.
  - **The other two are not:** the channel refused it for good, or it may have gone, and a second try
    could send it twice. In v1 an AI node only logs them (the operator, 2026-12-01).
- **No timeout notice:** a writer is never told anything because an answer takes long. A task may
  have no time limit, and the agent waits in standby when there was no error (the operator,
  2026-12-01).

### Row 9: a message that did not reach its node, or was answered with an error

**A message is not lost while its node is down** (the operator, 2026-12-07, FINDINGS A-454). The router
keeps none: what was not delivered is the interlocutors' matter (the operator, 2026-12-01). So the IO,
which sent it, keeps it and acts on the word that comes back.

- **What the skeleton remembers:** each message it sent to Fluxbee (a consolidated window, or a whole
  message), for 16 minutes and 10,000 at most, in memory: the message and how to answer its writer. It
  is remembered before it goes, since word of it can come before its send returns.
- **The word of it** (`fluxbee_sdk::delivery`), on the message's own trace:
  - the router's `UNREACHABLE` or `TTL_EXCEEDED`, which no node can send in its place;
  - a `NOT_TAKEN`, or an agent's `ai_runtime_busy` (it has no room for one more turn, or it is
    stopping), from the node the message went to (from any node when the router resolved it);
  - the same from the frontdesk, by its fixed name (`SY.frontdesk.gov@motherbee`), heard as the
    word of the node the message named. The router takes there what a person being registered
    writes, whatever node the message named, and the frontdesk gives back one that is not for it
    (`NOT_TAKEN` `no_registration`, retryable): it then goes again as one its node did not take,
    and reaches that node
    ([registration-by-capability-v1](../registration-by-capability-v1.md) §6, details 2 and 9).
- **A whole message goes back to its channel,** while `arrived` waits for that word (rows 6 and 7). So
  a mail waits in its mailbox, unmarked, for as long as its node is down. A `NOT_TAKEN` that is not
  retryable is the node's refusal of what the message says: the arrival is taken, and its writer is
  told.
- **A window's message goes back too,** in those same 300 ms (since the Slack IO's stage 2): its
  channel hears that it did not reach its node (`went`), and reads its pieces again.
- **Past that, it is sent again from memory** when the word is of something that
  passes: `NODE_NOT_FOUND`, `PEER_UNAVAILABLE`, `WAN_UNAVAILABLE`, `GATEWAY_UNAVAILABLE`, `LINK_BUSY`,
  a retryable `NOT_TAKEN`, or `ai_runtime_busy` (an agent that stops gives back the turns it did not
  start).
  - After 5, 10, 20 and 40 s, then each minute, for 15 minutes: SY.timer's delays (FINDINGS A-115).
  - A chat's message to a node that is busy goes twice more only: its writer waits in front of the
    chat (the operator, 2026-12-01).
- **What does not pass, or not in that time, is told to its writer, once:** `send` gets a notice, which
  the node shows as its channel allows. Its reason is `unavailable`, or the one a `NOT_TAKEN` that is
  not retryable gives.
- **Any other error for an answer** on such a trace, from the node the message went to or from the
  frontdesk (the operator, 2026-12-07, FINDINGS A-452), is told with the same notice, once, so a person
  whose message made the agent fail is told.
  - Its reason is `unavailable` when the error says it is `retryable`, else `failed`.
  - A retryable one that comes while `arrived` waits gives a whole message back to its channel instead:
    an agent that waits for its config says so at once (`node_not_configured`).
  - Nothing of the error goes out. A WARN has its code, its sender and the trace.
  - An error on no such trace, or on one already told, gets `NOT_TAKEN` `unsupported_payload` (row
    8).
- **An arrival that gave no way to answer it** (a machine's mail, a robot past its bound) tells nobody;
  the log says it.
- **The notice's text** is fixed, in English in v1, in the first person, as the interlocutor speaks
  (the operator, 2026-12-01; a translation waits for an AI or several languages per node):

  | Reason | Text |
  | --- | --- |
  | `unavailable` | I can't take your message right now. Please try again later. |
  | `not_expected`, `no_conversation`, `no_thread` | I wasn't expecting this message, so I couldn't take it. |
  | `invalid_input` | I couldn't read your message. Please send it again. |
  | any other | I couldn't take your message. |

- The answers to the skeleton's own requests (identity's) are taken by the requests themselves and
  never become an `Outbound`.

### Row 10: an IO that works for an ED

With `io.person_ilk` (the operator, 2026-12-01):

- **The person is confirmed** when identity's shared memory, in the IO's hive, says that the IO's own
  ILK works for that person with the role `channel`, and that the person is in the IO's tenant. The
  check runs at the instance's start, every second until the person is confirmed, and every 10 s from
  then on (FINDINGS A-453). A memory that could not be read, as while SY.identity writes it, says
  nothing: a confirmed person stays, and is checked again in a second (since 0.1.194, FINDINGS A-467).
- **Until then nothing is taken:** an arrival is not taken (`person_unconfirmed`), and the channel
  brings it again. A person set or cleared by `CONFIG_SET` applies at once, with the new instance.
- **Every message** carries the person as `dst_ilk`.
- **Its name,** identity's `display_name` read at each check, goes in every `Outbound` once the
  person is confirmed, for a channel that shows a name with each message, as a mail's `From`
  (FINDINGS A-444). A channel never keeps it in its config, a second place for the ED's data. Not
  confirmed, or with no name: none.
- **Once confirmed,** once the channel has its address, and once its server took its login, the
  node's channel is written on the person, once: `ILK_ADD_CHANNEL {ilk_id, ich_id, channel_type,
  identifier}` to SY.identity, in that one message: a channel has no switch, and exists while its
  node connects it ([the ICH and a person's identifiers](../ich-and-identifiers-v1.md) §5).
  - **One order for every channel that logs in** (the operator, 2026-12-22, FINDINGS A-539):
    1. `connecting` until its server takes the login. Nothing of the node is written in identity:
       a login its server refuses is `auth_failed`, and the ED holds nothing of it.
    2. Logged in, the skeleton writes the channel and its address on the ED.
    3. `connected` once identity took it; `address_refused` when it refuses (row 4).
    - Why: an address is proven by its node's login. Until 0.1.224 an address from the config was
      written as soon as the person was confirmed, with no login: an order with any password held
      a customer's address in the whole installation, and whoever wrote from it read as that ED.
    - A node that proved its address keeps it: a login that fails later in the instance, or in a
      later instance, takes nothing back. The channel ends when its node is retired.
    - A channel called in logs in too: its login is its own check of its credential, reported
      as a connection (row 11). Its channel is written once that passed.
    - The login proves a mailbox on the server the order names, not that the address is the
      customer's own: a whole proof would be a code the system sends to it. Not built.
  - **The address** comes from the config (`Channel::address`), or, for a channel that learns it
    once connected, as the node of an ED's Slack account does, when it tells it
    (`Listen::address`). Until it has
    one nothing is taken (`no_address`) and nothing is sent; the status reads `DEGRADED` with
    `no_address` (since the Slack IO's stage 1).
  - **The channel's id** (`ich_id`, `ich:<uuid>`) comes from the channel's type and the node's
    address (the SDK's `stable_ich_id`), so the same mailbox or app keeps its ICH when its node is
    made again. Identity's record of the channel is its id, its type, the node that operates it
    and whether it is enabled: it holds no address, and the status names the node's address by its
    ICH (`extensions.ich`), never as the channel writes it.
  - **The address goes with it as the ED's own identifier** (`identifier`), which the node's login
    proved. Identity writes it on the ED in the installation's scope, so every IO knows the ED
    when it writes (rows 6 and 7). One the ED already holds there, as the email it was born with,
    is kept as it is: an ED born with its email and no connector takes its IO later this way. What
    the skeleton still carries of a channel's addresses in its messages is FINDINGS A-513.
  - Tried again at each check while identity does not answer.
  - **A refusal** stops the channel, as a refused login does (row 5, FINDINGS A-512). Identity
    refuses a channel another ILK holds, as another ED given the same keys; one another node
    operates, until that node is retired; and an identifier somebody else holds. The person's check
    ends, `listen` is stopped (for Slack, its connection closes, so the app's events go to the ED
    that holds the channel), nothing is taken (`address_refused`) and nothing is sent. The node
    reads `DEGRADED` with `address_refused`, its message carrying identity's code, and
    `extensions.connection` says `address_refused` with the channel's `setup`. `listen` is not
    started again until a new instance: a new credential, or its config given again (row 5). The
    15-minute check, a router reconnect and SY.vault's notice of the same value start none.
  - A channel the ED already holds under this node's name stays as it is. A node holds one
    channel on its ED: when it connects another (the app was made again outside, so its ICH id
    is another), the one it held ends, with the ED's own identifier the node wrote for it, and
    the node logs what identity says ended. A retired node's channel ends with it; made again, it
    writes the channel again under the same ICH id.
- **The status** carries `extensions.person_ilk`: `{ilk, confirmed, reason}`, which SY.deploy waits
  on, and `extensions.ich` once identity holds the channel (row 4).

With no `io.person_ilk`, the IO works for nobody and its channel is written on its own ILK, which
speaks through it: the same `ILK_ADD_CHANNEL`, with no `identifier`, once the channel has its
address and its server took its login. It is tried again every 10 s while identity does not answer,
and a refusal stops the channel the same way. Its status carries `extensions.ich` and no
`person_ilk`.

The ED's notices (a copy, a machine's mail, a bounce), which the ED's conscious reads in
`meta.context.io.notice`, are the channel's own data ([stage 2](io-skeleton-v1-stage-2.md) §3), not the
skeleton's: io.email.imap makes them ([its doc](io-email-imap-v1.md) §8).

### Row 11: an endpoint, when the channel is called in

- **The family:** the contract names its message family, `io.<name>.inbound.v1`. SY.edge sends each
  call to the node as a message of that family, on the requests lane, and `listen` takes it.
- **A shared door (one address for every node of a channel):** the edge's and SY.admin's part is
  built ([edge-ingress-spec-v6](../edge-ingress-spec-v6.md) §18.11): the operator asks SY.admin
  for the channel's door, SY.admin builds the row from a running node's contract, and the edge
  answers the provider's greeting itself.
- **The skeleton's part: agreed 2026-12-31 by points, built in 0.1.241.** The operator's words
  are in [io-slack-v1](io-slack-v1.md) §12.12, and SY.admin's side of it in the edge's spec,
  §18.12. What the build made exact is at the end, under "As built".
  - **The door is declared in the channel's code, in its contract.** It is the channel's nature,
    as "arrives whole" is: never a config's field, an order's or Cloud's data.
    - `called_in` always carries its door: the provider's greeting and the headers handed in, in
      the types of `fluxbee_sdk::shared_door`, which the skeleton hands on as its own (a channel's
      node does not depend on the SDK). The bounds have one text, the SDK's, for the edge,
      SY.admin and the skeleton.
    - A declaration out of those bounds is the developer's mistake, as any of the contract's: the
      node does not start, and the channel's contract test fails in CI.
    - The door holds no secret and no id of a provider's app. The secret that signs a call stays
      the node's credential.
    - The `called_in()` with no door goes: no node uses it.
  - **A call, as the channel gets it:** its body as the exact bytes that came (the skeleton undoes
    the edge's wrapper), the declared headers that came, as text by name, and the method, the
    path after the key and the query. So the channel checks its provider's signature.
    - There is no reply to give: the edge answered the provider already.
    - A message of the family that has no door's shape is dropped with a warning.
    - The channel keeps a call that is its own and drops the rest without a word, and tells the
      skeleton when a call passed its check (its provider's signature).
    - A call that comes while the channel does not run is dropped with a warning, as today. The
      node's own sweep covers what it missed.
  - **The node asks for its channel's door.** The skeleton does, not the channel's code, as soon
    as the node runs and is on its router: before its login and whatever its login says, so the
    address is there before the first credential is.
    - The ask names the channel alone: no edge, no data.
    - Until a yes it is asked again by itself, after 5, 10, 20 and 40 seconds and then every
      minute, for as long as the node runs. Every refusal is tried again and none stops the node.
    - After the yes the node asks no more in that run. Each start asks again, and asking again
      gives the same door.
    - The yes brings no address: a node never holds its door's address.
    - Not built: a node noticing that its door was closed or lost after the yes. The next start
      of any node of the channel opens it again.
  - **Its connection.** A channel that is called in reports a connection as one that dials out
    does (row 4), its login being its own check of its credential. It is `connected` once its
    login passed, identity holds its channel and its channel's door is open.
    - Until the door is open, `state` is `connecting`, with a `detail` that carries the last
      refusal's code and words, and the node reads `DEGRADED` with `connecting`.
    - Whether the provider calls is a datum, no state: the status counts the calls that reached
      the node and the ones that passed the channel's check, with how long ago the last one
      passed.
  - **The version it runs** is in its `CONFIG_GET` answer (`runtime_version`), so SY.admin says
    which version a door was built from.
  - **As built** (`nodes/io/skeleton/src/door.rs`; the body's decoder is the SDK's,
    `fluxbee_sdk::shared_door::call_body`):
    - The ask is `externalize { channel }` to `SY.admin@motherbee`, and waits up to 60 seconds
      for each answer. It runs in a task of its own: SY.admin reads the asker's contract
      (`CONFIG_GET`) while the ask waits, and the node answers it.
    - An ask with no answer is a refusal as any other (`NO_ANSWER`), tried again.
    - A closed door stops no send: what the ED writes still goes out through the channel.
    - The status's `extensions.door` is `{ open, last_refusal: { code, message } | null,
      calls: { reached, passed, last_passed_ms_ago } }`. No address and no key: a node holds
      neither.
    - While the door is not open, `extensions.connection.detail` says "its channel's door is
      not open" with the last refusal's code and words, or that the node asked and waits for
      SY.admin's answer.
    - A header reaches the channel by its name in lower case. A header whose value is no text
      is left out.
    - No node of the repo is called in before Slack's
      ([io-slack-v1](io-slack-v1.md) §12.14): until its gate, this part is proven by the
      skeleton's tests alone.
- **An endpoint of the node's own:** the node publishes it through SY.admin's `externalize` and
  keeps it published, and answers its calls (HTTP 200 and a body; a node cannot choose the
  status). It is built with the first node that needs it. Until then the skeleton has no reply
  path: `request.reply` left it in 0.1.241, with the `called_in()` that had no door.
- A node never opens a listener of its own.

### Row 12: the main loop

- **Three lanes, through the SDK's route profile:**
  - `control`: the control plane, `VAULT_SECRET_CHANGED`, `NOT_TAKEN`, the router's notices;
  - `requests`: the family of calls in;
  - `outbound`: the rest.

  `control` never waits behind the others.
- **Its tasks:**
  - the control loop;
  - `listen`'s supervisor (backoff from 5 to 60 s, and at least 5 s between two starts; it waits while
    the node is not `CONFIGURED`, and after a refused login until a new instance, row 5);
  - the send worker;
  - the credential watcher;
  - the person check;
  - the memory of what it sent.
- **Notices and replies are never answered:** the router's own messages, `NOT_TAKEN`, and any
  `*_RESPONSE`.
- **The stop** (`SIGTERM`; FINDINGS A-454): what is in hand ends first, 20 s at most, within the 30 s
  SY.admin waits for a restart.
  - Nothing new is taken: an arrival is not taken (`stopped`), and a message for the channel gets
    `NOT_TAKEN` `node_busy`, retryable. The status is still answered.
  - What is in hand ends: an arrival, and half a second for its channel to mark it; the windows, which
    close at once; the send queue; a message that waits to go again.
  - Past the 20 s, a message that was not sent goes back to its sender with `node_busy`, retryable; the
    one being sent, with `not_sent`, not retryable, since it may have gone. One that waits to go again
    is lost, with an ERROR.
  - Then it says goodbye to the router, and ends once the router has read all it sent
    (`NodeSender::close`).

## 5. Known limits of v1

- **A message lost at a router reset.** The SDK queues what a node hands it, and drops the queue at a
  reconnect. A window's message handed over in the instant the router goes down can be lost. Every core
  deploy restarts the router. A whole message is not lost: with the link down 300 ms after it went, it
  is not taken. If its node had got it, it gets it twice.
- **One send at a time.** A slow channel delays the node's other conversations, up to 60 s for each
  send. One that its server does not take holds the rest back for its five tries, some 50 s.
- **What waits in a window is lost from memory** if the node crashes. Its channel was never told
  that it reached its node, so one that marks what it took on that word reads it again; one that
  cannot read again loses it. With the router's link down for a minute when the window closes, its
  channel is told that it did not go. A whole message waits in no window: it is taken only once it
  reached its node.
- **What is sent again from memory is lost if the IO crashes,** or stops while its node is still down.
- **A message its node got and then lost** (an agent that crashes in the middle of a turn) is not sent
  again: nobody says it was lost.
- **A message for an IO whose person is not confirmed yet** is not taken. A channel that cannot
  deliver it again (a webhook) loses it.
- **A new writer's first message, while identity does not answer,** is not taken. A channel that
  cannot deliver it again (a webhook) loses it.
- **Duplicates are kept in memory.** After a restart, a channel's redelivery of a message already
  taken passes again.
- **An arrival refused for good never reaches its destination.** The channel leaves it where a
  person can see it; the log names each one, and the status counts them and names the last.
- **A refused login waits for a person:** a server-side fix with the same credential (its password
  set back) needs the node's config given again, which starts a new instance: for a connection,
  its order sent again with nothing changed (`cd_upgrade`). Saving the same credential again does
  nothing (row 5).

## 6. Every leg

- **Packaging:** a channel IO enters `packaging/base-nodes.json` once it is built on the skeleton.
  The skeleton is a library, so the .deb builds nothing new for it.
- **Orchestrator:** no change. A node is spawned, configured and asked for its status as any node.
- **SY.admin and `mesh_access`:** no new action; `externalize` exists.
- **Router and policy:** no change. The node repeats the control plane's checks of the system policy,
  as the AI nodes do.
- **Identity:** `ILK_PROVISION` and `ILK_ADD_CHANNEL`, as SY.identity defines
  them ([the ICH and a person's identifiers](../ich-and-identifiers-v1.md) §11.1), and its shared
  memory, read through the SDK.
- **Vault:** `VAULT_GET` and `VAULT_SECRET_CHANGED`. No new resource type.
- **SY.deploy:** reads `extensions.connection` and `extensions.person_ilk`, with the fields of row 4.
- **Archi** reads `CONFIG_GET`'s contract and the status. **Cloud** reads the status alone, in
  `cd_get`: SY.cloud has no operation for a node's contract. The ED's connection packages are redone
  with each new channel IO, each shipped beside it in `packaging/solutions/`.
- **Observability:** the SDK's log, the status's extensions, and trace entries that say what arrived.
- **Posture:** managed nodes still run as root (FINDINGS A-60, parked). Nothing new listens.
- **`fluxbee-sdk`, by addition:**
  - the control plane's admission rules, today in the AI SDK: which sender may send each verb, which
    messages are notices or replies, and `VAULT_SECRET_CHANGED`. The AI SDK keeps its own until it
    is touched;
  - the managed control plane's config file written 0600, as the orchestrator writes it;
  - the word that a message did not reach its node, and when it goes again (`delivery`, FINDINGS A-454);
  - a goodbye that ends once the router has read it all (`NodeSender::close`).

  Shared code goes alone (lab/logbook/METHOD.md §9). Stage 1 ships no release, so it reaches a hive
  with the first channel IO's release.

## 7. How it is proven

**Unit tests,** in the crate, run by CI:

- **Contract and config:** a contract's own mistakes; a config checked by type, with its unknown keys
  and its credentials; a refused config leaves the running one.
- **Credentials:** one not there yet, one that changes or goes, a refused login that waits.
- **Arrivals:** the window that joins a writer's pieces; a message id remembered and claimed; which
  refusals are lasting; a writer's provision and the node's channel, for a person and for none, in
  the shape identity reads; the channel's own data; the person confirmed, and its name. The rule
  that finds a writer is the SDK's, tested there.
- **Sending:** what is for the channel and what is a notice; its `io.dst_node` makes it send, and the
  frontdesk only for a person it is registering;
  `Retry`, `Later` and `Failed`.
- **What did not reach its node:** a whole message given back to its channel; one sent again, with its
  waits, and its writer told once; an error told once.
- **The stop:** nothing new taken, what is in hand waited for, and given back past its time.
- **Status:** the connection's state, also between two tries; three failed sends or refused arrivals
  in a row, and what clears them; an arrival that waits in its channel; what a channel says of itself.
- **Writing first and calls in:** the person's identifier to write to, a conversation opened, a call
  answered once.

No test runs the node whole, with a router. That is the live gates' part.

**Live on 8.x, with io.email.imap** (gate0289 on 0.1.190 and gate0291 on 0.1.191,
[DEPLOYMENTS](../../lab/DEPLOYMENTS.md)):

- started and configured; its credential put after the order, changed, and refused;
- its person confirmed and its address registered;
- arrivals with files, from writers identity did not know;
- answers in their thread, with files; a task's later answer; another node's send refused; a send that
  failed, told in its status;
- an agent's error told to the writer;
- the server down and back, and an upgrade with the mailbox connected.

**Not run live yet,** since no channel uses it:

- messages in pieces, and their window (rows 6 and 7);
- a channel called in through SY.edge (row 11);
- an IO that works for no person;
- `CONVERSATION_OPEN` (row 8), which the ED sends to write first since 0.1.197 (FINDINGS A-114):
  that release's gate is its first live run.

The skeleton's first live run found two failures its tests had not (A-447 and A-448). So the first
channel that uses one of these proves it on 8.x before more is built on it.

**Found live on 0.1.191** (2026-12-07), fixed in 0.1.192 and proved there the same day: a message lost
while the node it goes to is down (A-454), and a writer read in shared memory in another order than
SY.identity's (A-455).

**Found live on 0.1.193** (2026-12-08Z), fixed in 0.1.194 and proved there the same day: a restart of the
motherbee that cut every mailbox, since SY.vault's answer that it could not tell who asked was taken as a
credential that is gone (A-465).

**Proved on 0.1.195** (2026-12-08): an answer whose five tries run out goes back to its agent, which sends it
again (row 8, A-459). And with the motherbee's machine shut down, no channel was cut (A-465).

## 8. Keeping every developer on it (R1)

1. **Written:** [nodes/io/README.md](../../nodes/io/README.md) is the guide to writing a channel IO
   node, and [README](README.md) opens with the rule.
2. **The compiler:** a node names only `io-skeleton` and its family or provider crates (§2).
3. **A guard in CI,** `scripts/check_io_skeleton.py`, run with the posture guards on every push. It
   reads `nodes/io`'s manifests, where a directory named `io-*` is a node, `packaging/base-nodes.json`
   and the packages in `packaging/solutions`:
   - **every node** depends on `io-skeleton`, on neither `sy-common` nor `fluxbee-sdk` (in any
     dependency table, renamed or not), and calls `io_skeleton::run::<..>()` in its `main`;
   - **every node is named by R8:** its directory is `io-<function>-<provider or technology>`, its
     crate is named the same, and its contract's channel, the literal in `Contract::new("<channel>",
     …)`, is its function, or its provider or technology (R8's table: `slack` for `io.chat.slack`);
   - **`io-skeleton` and every library** depend on no `sy-common`; a library's directory is one word,
     and its crate `io-<directory>`;
   - **a channel IO runtime** in `base-nodes.json` is `io.<function>.<provider or technology>`, built
     from that node in `nodes/io`;
   - **every IO a package launches** runs `io.<function>.<provider or technology>`, and its middle
     name part is the provider or technology; **a connection package** is
     `<function>-<provider or technology>`, of the family `<function>`;
   - **the workspace's members** are the directories that hold a crate.

   Its `--self-test` breaks a small tree one rule at a time, twenty-two ways, and fails unless each
   is caught.

## 9. Stages

1. **Stage 1, `coa/a149-io-skeleton`** (built 2026-12-01, in seven parts, each agreed before it was
   written):
   - the crate and its tests;
   - the SDK's additions;
   - the guard;
   - the guide.

   CI proves it. No release: no binary that ships changes.
2. **Stage 2, closing it** ([io-skeleton-v1-stage-2](io-skeleton-v1-stage-2.md), designed
   2026-12-03): how a channel's messages arrive, the IO's own data, opening a conversation, and who
   may make an IO send. CI proves the skeleton's part.
3. **Then the first channel IO,** io.email.imap (the operator's choice, 2026-12-03, as io.imap;
   named by R8 on 2026-12-05), with its own design
   first ([io-email-imap-v1](io-email-imap-v1.md)), written from zero on the skeleton and gated on
   8.x: live, 0.1.189 to 0.1.191 (2026-12-06 and 2026-12-07).

## 10. Later

- An endpoint of the node's own (row 11), with the first node that needs it.
- Groups in a channel, with the IO that brings them ([stage 2](io-skeleton-v1-stage-2.md) §9).
- `NODE_HELP`.
