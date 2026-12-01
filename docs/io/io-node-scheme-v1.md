# IO nodes: a scheme for their shared code (v1)

**Status: preliminary, 2026-11-28.** A first sketch for the talk on the IO nodes' general scheme,
the large topic left for later. Only §4 applies now, to the two mail nodes of the Digital
Executive's email (docs/digital-executive-v1.md §44, §45).

## 1. Why

The operator (2026-11-28): two mail nodes will share most of their code (`io.imap` and
`io.google.email`). No node may sit inside another. The case will come back many times, so the
shared code is laid out in order from now.

## 2. What there is today (read 2026-11-28)

- `nodes/io` is a Cargo workspace of its own: `common` (the crate `io-common`) and eight nodes
  (`io-api`, `io-blob`, `io-cloud`, `io-linkedhelper`, `io-sim`, `io-slack`, `io-wapp`, `io-web`).
- Every node depends on `io-common` and `fluxbee-sdk` only (`io-cloud` also on `gov/common`). No
  node depends on another.
- `io-common`'s own spec calls it channel-agnostic (its old spec, set aside in TOMIGRATE/) and leaves OAuth and a
  channel's own ids out of it ("Out of scope for io-common"). Yet it holds one adapter config per
  node: seven modules (`io_<node>_adapter_config.rs`), each used by its own node only. The shared
  crate knows every node, the reverse of the rule.
- `nodes/io/README.md` is stale: it names `crates/io-common` and calls the tree "IO Slack
  Workspace".

## 3. The scheme (proposed)

Layers, each depending only on the layers below it:

| Layer | Crate | What it holds | What it never holds |
| --- | --- | --- | --- |
| 0 | `fluxbee-sdk` | the node's runtime, the router, messages | anything of IO's |
| 1 | `io-common` (`nodes/io/common`) | what every IO does: identity (the provision, the person it carries, an ED's own address), inbound and relay, the control plane and its config contract, blobs, reliability | a channel's or a provider's knowledge |
| 2a | a family crate (`nodes/io/<family>`), such as `io-mail` | what one kind of channel shares, whatever carries it | a transport, a provider's API |
| 2b | a provider crate (`nodes/io/<provider>`), such as `io-google` | what one provider's nodes share: its OAuth token from the vault and its refresh, its API client | a channel's meaning |
| 3 | a node (`nodes/io/io-<name>`) | its transport, its config contract, its wiring | code another node needs |

**Since 2026-12-01** a layer sits between `io-common` and the nodes: `io-skeleton`, the main every IO
runs. A node depends on it and on its family or provider crates, never on `io-common` or the SDK
directly ([io-skeleton-v1](io-skeleton-v1.md) §2).

Rules:

1. A node depends on libraries only, never on another node.
2. A library never depends on a node, and holds nothing that only one node uses.
3. A family or provider crate is born when two nodes need it, or once the second is decided. Until
   then, the code lives in its node.
4. Directories: libraries go without the `io-` prefix (`common`, `mail`, `google`), nodes with it.
   Crates are named `io-<name>` in both cases.
5. A node's adapter config lives in the node; `io-common` keeps only the contract
   (`IoAdapterConfigContract`).
6. Each node still builds alone (`scripts/publish-io-runtime.sh`), so every crate names its own
   dependencies and features.

## 4. Applied now: the ED's email

- **`nodes/io/mail` (`io-mail`)**, the mail family:
  - a received mail (RFC 5322, MIME) parsed into one shape;
  - a reply built (`In-Reply-To`, `References`, the ED's name as the sender's name);
  - the thread, from `References` and `In-Reply-To`, or from the provider's own id, such as
    Gmail's;
  - the people in a mail (`From`, `To`, `Cc`);
  - quoted text and signatures, and HTML turned into text;
  - attachments, to blobs;
  - the machines' marks (`Auto-Submitted`, `Precedence`, `List-Id`, an empty sender) and the loop
    bound.
- **`io-common` gains an ED's own address:** an IO that works for an ED registers its address on
  it with `ILK_ADD_CHANNEL`, once identity confirms the IO. This belongs to every IO, not to mail
  only; `io.wapp` takes it too.
- **`nodes/io/io-imap`** (runtime `io.imap`): IMAP to read and SMTP to send, one node per address.
- **Built (stage 4's release 4C):** `io-mail` (`nodes/io/mail`) and `io.imap` (`nodes/io/io-imap`,
  set aside in TOMIGRATE/ on 2026-12-01), each depending on `io-common` and `fluxbee-sdk` only, and `io.imap` on
  `io-mail`; io.imap's adapter config lives in the node (rule 5). `io-mail` holds everything above
  but the provider's own thread id, which waits for `io.google.email`, its first user (rule 3).
  `io-common` gained one generic call for it, `InboundProcessor::process_inbound_with_context`: an
  inbound message whose `meta.context.io` has a shape of its own ([io-common](io-common.md) §3.8).
- **`nodes/io/google` (`io-google`) and `nodes/io/io-google-email`** (runtime `io.google.email`):
  the Gmail API, built after `io.imap`, once Cloud's credentials come. Google's calendar, named by
  the operator, is the provider crate's second user.

## 5. For the talk, later

- **The goal (the operator, 2026-11-28):** IO nodes that someone outside Fluxbee can develop.
  That takes reserved names, common communication libraries and packaging.
  **2026-12-01:** a developer, even an outside one, writes an IO in this repository, in Rust, on
  the IO skeleton; nobody uploads IO modules to a hive ([io-skeleton-v1](io-skeleton-v1.md) §1).
- Move each node's adapter config out of `io-common` (rule 5). It is a release of its own, since
  shared code goes alone (METHOD §9).
- Rewrite `nodes/io/README.md`.
- Which families the other nodes form, if any (a chat family for `io.slack` and `io.wapp`?), and
  which providers (Meta: WhatsApp now, maybe others later).
- Normalize the test-grade nodes against `io.slack`, and revamp `io.slack`.
- An IO from a package (the large topic).
