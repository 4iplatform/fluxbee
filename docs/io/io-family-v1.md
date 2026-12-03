# The IO family v1: the talk's notes

**Status:** the record of the IO talk, opened on 2026-11-30. Each decision is the operator's, dated.
Each fact is read in the code on the date given. Nothing is built from it yet.

io.cloud, io.web and io.blob are SY services since 0.1.182, SY.cloud, SY.web and SY.blob, and
`io-common` is their `sy-common` ([io-to-sy-v1](../io-to-sy-v1.md)); this record names them as they
were.

---

## 1. Where it comes from

- **IO nodes from a package** (the operator, 2026-11-20;
  [digital-executive-v1](../digital-executive-v1.md) notes §1, item 1): a toolkit or skeleton,
  beyond today's SDK, where every tool the nodes use is solved inside and only the outward interface
  changes. To check first whether that is easy or possible, before a large revamp of the IO nodes.
- **IO nodes that someone outside Fluxbee can develop** (the operator, 2026-11-28;
  io-node-scheme-v1, set aside in TOMIGRATE/ on 2026-12-01; its rules are in [io-skeleton-v1](io-skeleton-v1.md) §1 §5): reserved names, common communication libraries and
  packaging.
- **io.web and io.cloud are system nodes** named as IO nodes: they should be SY.web and SY.cloud
  (the operator, 2026-11-25; FINDINGS A-363).
- **The reference is io.slack;** io.wapp and io.linkedhelper are test-grade (the operator,
  2026-10-15).
- **The family has no written standard** (FINDINGS A-149).
- **Sent here by the Digital Executive's stage 4** ([its §11](../digital-executive-v1-stage-4.md)):
  WhatsApp's own address in identity, with its sender's form; and an outside developer's
  connection, published by Archi.
- **Google's OAuth is part of the IO topic** (the operator, 2026-11-30), not something waiting on
  Cloud (notes §60).

## 2. The order of the talk (agreed, 2026-11-30)

From the outside in, one topic at a time:

1. **What an IO is, seen from Fluxbee:** the contract every IO keeps (what it takes in, what it
   gives back, its status, its config, its identity). It is the missing standard, and the skeleton
   of the rest.
2. **The package:** what the developer writes, what Fluxbee gives solved, in which language, and
   how it reaches a hive. The feasibility check the operator asked for goes here, and so does
   Google's OAuth.
3. **The ordering:** the libraries' layers (io-node-scheme-v1, set aside in TOMIGRATE/ on 2026-12-01; its rules are in [io-skeleton-v1](io-skeleton-v1.md) §1), the renames
   to SY.web and SY.cloud, and the low findings grouped by the binary they ship with.
4. **Each node against the standard:** io.slack first (its revamp), then io.wapp, io.linkedhelper,
   io.api and io.blob.

## 3. Point 1: what each IO does today (read in the code, 2026-11-30)

`nodes/io` holds nine nodes and two libraries: `io-common` (every node but io.sim uses its control
plane) and `io-mail` (io.imap's). The package ships eight of the nodes as runtimes
(`packaging/base-nodes.json`); io.sim is a test tool and is not shipped.

### 3.1 Its channel, and what flows

| IO | Its channel | In, to Fluxbee | Out, to the channel | Thread id |
| --- | --- | --- | --- | --- |
| io.slack | Slack, Socket Mode (it dials out) | messages and mentions, to the one node its config names (`io.dst_node`) | `chat.postMessage`; a "not taken" notice to the writer | its own: per channel, or per Slack thread |
| io.wapp | WhatsApp, Meta's one webhook through SY.edge, broadcast to every number's node | to `io.dst_node` | Meta's Graph API | the SDK's |
| io.imap | IMAP to read, SMTP to send: an ED's mailbox | each mail, to the ED's conscious (`io.dst_node`) | SMTP, a copy in Sent, a `bounce` notice per refused recipient | from the mail's headers (`io-mail`) |
| io.api | HTTP through SY.edge, with the bearer checked at the edge | to `io.dst_node` | **nothing:** an agent's answer is dropped as an unrelated message (A-114) | the SDK's |
| io.linkedhelper | its own HTTP listener (`/v1/poll`): the adapter polls it | to `io.dst_node` | queued on its disk, handed out at the adapter's next poll | the SDK's |
| io.sim | stdin (a test tool) | to `io.dst_node` | logged | the SDK's |
| io.cloud | Fluxbee Cloud, through SY.edge | Cloud's operations, relayed to SY.admin (no person's messages) | the operation's answer | — |
| io.blob | none: SY.admin's commands only | — | the files it publishes, served by SY.edge | — |
| io.web | HTTP from the ingress's edge, over the mesh's mTLS | — | a reverse proxy to its exposure's upstream (Archi) | — |

### 3.2 How it keeps Fluxbee's side

| IO | Identity | A person it carries | `NODE_STATUS_GET` | Its config's contract lives in | Credentials | Runs |
| --- | --- | --- | --- | --- | --- | --- |
| io.slack | a temporary ILK for an unknown writer | — | **no answer** | `io-common` | SY.vault | per tenant, one per Slack channel binding |
| io.wapp | a temporary ILK | optional (`io.person_ilk`) | always `HEALTHY` (the SDK's default), plus the person's state | `io-common` | SY.vault | per tenant, one per number |
| io.imap | a temporary ILK; it registers its own address on the ED (`register_own_address`) | required: it takes nothing until identity confirms the person | from its config's state | the node (rule 5) | SY.vault | per tenant, one per mailbox |
| io.api | a temporary ILK | — | always `HEALTHY` | `io-common` | none of its own: the bearer is SY.admin's, checked at SY.edge | per tenant, never the root tenant |
| io.linkedhelper | a temporary ILK | — | always `HEALTHY` | `io-common` | SY.vault | per tenant |
| io.sim | a temporary ILK | — | no answer | no config | — | a test tool |
| io.cloud | Cloud's identity reads itself; account provisions | — | from its config's state | `io-common` | none of its own: the token is SY.admin's, checked at SY.edge | the motherbee, root tenant, boots with the install |
| io.blob | — | — | from its config's state | `io-common` | — | the motherbee, root tenant, boots with the install |
| io.web | — | — | from its config's state | `io-common` | SY.vault (its access keys) | the motherbee, root tenant, started once by the operator |

Drift seen on the way: io.wapp's module doc still calls it a "Phase-1 SKELETON" with its webhook and
Graph API "in later phases", which it has; `nodes/io/README.md` is stale
(io-node-scheme-v1, set aside in TOMIGRATE/ on 2026-12-01; its rules are in [io-skeleton-v1](io-skeleton-v1.md) §1 §2).

## 4. What the table shows

1. **The shared base exists, and almost every node uses it:** `io-common`'s control plane (eight of
   nine), the temporary ILK for an unknown writer, the thread id set by the IO.
2. **Where they part is what Fluxbee sees from outside:**
   - the status, three ways: from the config's state, always `HEALTHY`, or no answer;
   - the answer: io.api gives none, and only io.slack tells a writer that nothing took the
     message;
   - a person carried: io.imap and io.wapp only; its own address in identity: io.imap only.
3. **Three kinds of node share the name:**
   - five channel nodes carry messages between Fluxbee and someone outside, a person or a system:
     io.slack, io.wapp, io.imap, io.api and io.linkedhelper;
   - three system nodes carry no one's messages: io.cloud, io.blob and io.web (A-363 named two of
     them);
   - one test tool, io.sim.
4. **One fixed destination:** every channel node hands what comes in to the one node its config
   names.
5. **No IO runs an OAuth flow today.** Slack's tokens, WhatsApp's token and the mailbox's password
   sit in SY.vault as they are. Google would be the first.
6. **The shared library knows the nodes:** seven nodes' config contracts live in `io-common`.

## 5. What an IO is (decided, 2026-11-30)

- **An IO is a channel node:** it carries messages between Fluxbee and someone outside, a person or
  a system. *"Sí, son mensajes el intercambio."* Today: io.slack, io.wapp, io.imap, io.api and
  io.linkedhelper, and the ones to come (Google's, Microsoft's).
- **io.cloud, io.blob and io.web become SY nodes,** as talked before: they are integrated and
  installed with the system. The renames go to point 3.
- **io.sim** stays a test tool.

## 6. Seen the other way around (the operator, 2026-11-30)

The table of §3 looked from the IO toward the system. The operator turned it around: an IO is made
to comply with the system. So:

- **The standard** is written from the system's side: what Fluxbee asks of every IO, its inward
  face.
- **The package** is that inward face, solved once. *"Quería empaquetar pero no sé bien cómo, y
  después que vaya cambiando el afuera":* each IO then writes only its outward face, its channel.

## 7. Point 1 again: what Fluxbee asks of an IO, and who solves it today (read in the code, 2026-11-30)

The five channel nodes. **Common:** solved by the SDK or `io-common`. **Own:** each node writes it.
**Missing:** the node does not do it.

| What Fluxbee asks | io.slack | io.wapp | io.imap | io.api | io.linkedhelper |
| --- | --- | --- | --- | --- | --- |
| 1. Started by the orchestrator, connected to the router | common | common | common | common | common |
| 2. Its log | common | common | common | common | common |
| 3. Its config (`CONFIG_GET`/`SET`, its states, kept on disk) | common store, own handler | common store, own handler | common store, own handler, its contract in the node | common store, own handler | common store, own handler |
| 4. Its status (`NODE_STATUS_GET`) | **missing** | always `HEALTHY` | from its config's state | always `HEALTHY` | always `HEALTHY` |
| 5. Its credentials from SY.vault, and their change | own | own | own | none needed | own |
| 6. The writer: a known ILK, or a temporary one | common | common | common | common | own |
| 7. What comes in, made a message (text, blobs, duplicates, thread, destination) | common | common | common | common | own |
| 8. A message to it, sent out (the answer, its retries, a failure told) | own | own | own (bounces told) | **missing** (A-114) | own (a queue on disk) |
| 9. A message nothing took, told to the writer | own | **missing** | **missing** | **missing** | **missing** |
| 10. The person it carries, and its own address (an IO working for an ED) | — | the person common; the address **missing** | both common | — | — |
| 11. An endpoint, when the channel calls in | none (it dials out) | Meta's webhook, published by the operator on SY.edge | none (it dials out) | itself, through SY.admin on SY.edge | its own HTTP listener, not SY.edge |
| 12. The main loop that dispatches all of the above | own | own | own | own | own |

**What it shows:**

- Half of the inward face is solved once already (rows 1, 2, 6 and 7, and row 3's store).
- The rest is written again in each node (rows 3's handler, 5, 8 and 12), or missing in some (rows
  4, 8, 9 and 10). That is the package's work.
- **The outward face** is what is left: how the channel's events arrive (Socket Mode, a webhook,
  IMAP, HTTP, a poll) and how a message goes out (`chat.postMessage`, the Graph API, SMTP, a queue).
- **io.linkedhelper already has the shape of a node plus an adapter:** the node keeps Fluxbee's side,
  and LinkedHelper's adapter, a program outside Fluxbee, polls it over HTTP.

Drift seen on the way: `io-common`'s spec (§2.2) describes an outbox with retries and backoff that
`io-common` does not have; each node sends on its own (row 8).

## 8. Point 1's questions, one at a time

1. **What an IO is:** decided (§5).
2. **The list of §7 as the standard,** every row required of every channel IO (row 10 only for an IO
   that works for an ED). **The operator, 2026-11-30:** the general idea holds. The details will
   come later: the ED's, and kinds of communication that change the timing of the messages inside,
   or make an IO node more complicated. *"Avancemos así y vemos."* Next, point 2.

## 9. Point 2: how I would package it (a proposal, 2026-11-30)

**Withdrawn by the operator on 2026-12-01 (§10).** It is kept below as it was proposed.

### 9.1 What there is to build on (read in the code)

- **Half the inward face** is in `io-common` and the SDK (§7).
- **Packages that run on another runtime:** a runtime package is of one of three types
  (`src/runtime_package.rs`): `full_runtime`, its own binary; `config_only` and `workflow`, files
  that run on a `runtime_base`. When it spawns such a node, the orchestrator writes the package's
  folder into the node's config (`_system.package_path`) beside its `runtime_base`, so the base
  runtime finds the package's files. Workflows run on `wf.engine` this way.
- **Publishing:** SY.admin's `publish_runtime_package` takes a package inline, or as a zip in the
  blob store (`bundle_upload`). Syncthing carries it to the hives. Archi can call it.
- **Connection packages** (the ED's stage 4): the sheet Cloud draws its form from, naming the IO's
  runtime (`email-imap`, `whatsapp`).
- **`python3`** is among the motherbee's .deb dependencies (`packaging/build-deb.sh`).

### 9.2 Three pieces

1. **`io-kit`, a Rust crate: the inward face, solved once.** It owns the node's `main` and does
   §7's rows. A Rust IO implements one trait, its outward face:

   ```rust
   pub trait Channel: Send + Sync + 'static {
       /// Its config's fields, which of them are credentials in SY.vault, and whether the
       /// channel calls in (an endpoint on SY.edge) or the node dials out.
       fn contract(&self) -> ChannelContract;
       /// Runs while the node runs. Each event goes in with `kit.inbound(event)`: who wrote, in
       /// which conversation, its id, its text and files. `kit.connected(..)` feeds the status.
       async fn run(&self, kit: Kit) -> anyhow::Result<()>;
       /// A message for the channel, an answer or a notice. The kit retries a failure that is not
       /// permanent, and tells the system of one that is.
       async fn send(&self, out: Outbound) -> SendResult;
   }
   ```

   The kit turns an event into Fluxbee's message (the ILK, the thread, text/v1 and blobs,
   duplicates, the destination), and a message from Fluxbee into an `Outbound`, a "not taken"
   included. The config's `io.*` keys are the kit's, reserved; the channel's own fields go under
   `channel.*`.
2. **`io.bridge`, a runtime Fluxbee ships, built with `io-kit`, for any language.** Its outward face
   is a program of the developer's. It starts the program as its child and talks with it in JSON
   lines over stdin and stdout. The program never reaches the router or SY.vault: it gets its config
   and the credentials its contract names, and nothing else. An outside developer's IO is a
   `config_only` package on `runtime_base: io.bridge`, with the program and its `channel.json`.
3. **The connection package,** as today: the sheet for Cloud's form, naming the runtime.

### 9.3 An example: a Telegram IO in Python, from someone outside Fluxbee

```text
io.acme.telegram/0.1.0/
  package.json    {"name": "io.acme.telegram", "type": "config_only", "runtime_base": "io.bridge", ...}
  channel.json    {"program": "telegram.py", "fields": {"bot_name": "string"},
                   "credentials": {"token": "telegram"}, "calls_in": false}
  telegram.py     reads Telegram's updates (long polling) and sends with sendMessage
```

What the program and the bridge say to each other:

```text
bridge  → program  {"start": {"config": {"bot_name": "Acme"}, "secrets": {"token": "..."}}}
program → bridge   {"status": "connected"}
program → bridge   {"in": {"from": "@juan", "conversation": "8812", "id": "m-88", "text": "hola"}}
bridge  → program  {"send": {"ref": 17, "to": "@juan", "conversation": "8812", "text": "Hola Juan"}}
program → bridge   {"sent": 17}      or      {"failed": 17, "reason": "...", "permanent": false}
```

Everything else is the bridge's: the identity, the thread, the config and its states, the status,
the vault and its changes, the retries, "not taken", the log. A channel that calls in gets
`{"webhook": {...}}` from the bridge, and answers with its events and the HTTP status.

### 9.4 Fluxbee's own, on `io-kit`: io.wapp as the example

It keeps its outward face: the webhook's parsing and signature (`webhook.rs`, 458 lines) and its
Graph API send. It leaves to the kit its config handler, its vault loop, its status, its main loop.

### 9.5 What it takes

1. **`io-kit`:** §7's rows 3, 4, 5, 8, 9 and 12 move into one crate on top of `io-common`.
2. **A proof:** one node on the kit (io.wapp, or a new small one), measured before going on.
3. **`io.bridge`.**
4. **Later:** Archi publishing an outside developer's IO, its connection package for Cloud, the
   names.

**Known before outside code runs on a hive:** managed nodes run as root (FINDINGS A-60, parked).

### 9.6 For the operator

1. Both pieces, the kit first (the bridge is built on it)?
2. The bridge's languages at first: `python3` (on every motherbee) and any self-contained binary.
3. The names: Fluxbee's own `io.<name>`; an outside developer's `io.<vendor>.<name>`.
4. Before the design: a proof on a branch (`io-kit` and one IO), or a panel's review.

## 10. Point 2 decided: the IO skeleton (the operator, 2026-12-01)

- **§9 withdrawn.** *"Veo problemas de velocidad, de lenguaje (peligroso y lento), dos servicios
  corriendo… no pretendo que suba módulos de IO cualquiera a la infra.. va a ser dev nuestro. Es más
  bien ordenar el quilombo de los IO."* An IO is our own development, in Rust, one binary and one
  process.
- **io-common and the SDK stay toolboxes.** What was missing is a skeleton that solves what every IO
  must have, the node writing only its channel; nothing of a node moves into io-common.
- **Every IO goes through the skeleton,** and it must be clear to any developer. Old and new never
  mix: today's nodes stay as they are until their replacement, built from zero on the skeleton,
  lands; all of them move in the end.
- **The order:** first the skeleton, then io.slack fully tested.
- **The build design:** [io-skeleton-v1](io-skeleton-v1.md).
