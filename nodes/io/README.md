# IO Slack Workspace (Integrated with fluxbee_sdk)

This subtree hosts IO crates isolated from core routing/AI crates.

## Crates

- `crates/io-common`: shared IO helpers (dedup, identity lookup, io context, inbound relay/sessionization).
- `crates/io-api`: instanced Edge ingress node. It owns one ICH, externalizes through
  `SY.admin`, receives `io.api.inbound.v1` over the router socket and has no HTTP listener.
- `crates/io-sim`: simulation IO node for local/Linux E2E tests (stdin/--once inbound, log-only outbound).
- `crates/io-slack`: Slack IO node (Socket Mode inbound, Web API outbound).
- `mail` (`io-mail`): the mail family, what every mail node shares (a mail parsed, its thread, its
  people, its quoted history cut, the machines' marks, the loop bound, attachments to blobs, a reply
  built); no transport.
- `io-imap`: a Digital Executive's mailbox, IMAP to read and SMTP to send
  (`docs/io/io-imap.md`).

## Integration status

- `io-common` and `io-slack` use `fluxbee_sdk` directly.
- Runtime transport is the same node transport used by Fluxbee (`NodeConfig` + unix socket on linux).
- Local shim crate paths were removed as part of IO cleanup.

## Install for Linux runtime

The package seeds the IO runtimes of `packaging/base-nodes.json` (`io.api` and `io.slack` among
them) into `/var/lib/fluxbee/dist/runtimes`. On a development host, build the package from the
repo root and install it (`VERSION` defaults to the installed one):

```bash
bash scripts/install.sh [VERSION]
```

IO node processes are not installed as fixed systemd services. They are spawned by
the orchestrator as managed runtime instances, with units named
`fluxbee-node-<node-name>.service`.

## Publish runtime (orchestrator v2 canonical flow)

For rollout via `SYSTEM_UPDATE` + `SPAWN_NODE`, publish IO runtimes into
`/var/lib/fluxbee/dist/runtimes`.

Publish `io.slack`:

```bash
bash scripts/publish-io-runtime.sh --kind slack --version 0.1.0 --set-current --sudo
```

Publish `io.imap`:

```bash
bash scripts/publish-io-runtime.sh --kind imap --version 0.1.0 --set-current --sudo
```

Publish `IO.sim`:

```bash
bash scripts/publish-io-runtime.sh --kind sim --version 0.1.0 --set-current --sudo
```

Publish `io.api`:

```bash
bash scripts/publish-io-api-runtime.sh --version 0.1.0 --set-current --sudo
```

Generic publish helper:

```bash
bash scripts/publish-runtime.sh --runtime io.slack --version 0.1.0 --binary nodes/io/target/release/io-slack --set-current --sudo
```

Expected output includes:
- `manifest_version=<...>`
- `manifest_hash=<...>`

Use those values with:
- `POST /hives/{id}/update` (`category=runtime`)

Then everything goes through SY.admin: `POST /hives/{hive}/nodes` launches a node, with its
tenant and config; `POST /hives/{hive}/nodes/{node}/restart` moves a running one to the new
`current`; `CONFIG_SET` changes its config; secrets go to SY.vault. Deploy runbooks:
- `docs/io/io-slack-deploy-runbook.md`
- `docs/io/io-api-node-spec.md` (§10)

## Run (linux target expected in production)

### IO.api

Managed runtime note:

- `io-api` requires `FLUXBEE_NODE_NAME`, `FLUXBEE_NODE_ILK_ID` and
  `FLUXBEE_NODE_TENANT_ID` from Orchestrator.
- It reads managed `config.json` under `/var/lib/fluxbee/nodes/IO/<node_name>/config.json`.
- It can boot unconfigured and receive the canonical business config through `CONFIG_SET`.
- `SY.admin externalize` mints and stores the Edge bearer. It is never accepted in node config or
  persisted by IO.api; a successful `CONFIG_SET` response carries a newly issued token once
  (`runtime.publication.entry_token`).
- Public requests terminate at `SY.edge`; Edge validates the bearer and forwards one message over
  the internal router socket. Requests cannot choose their tenant, ICH or destination.
- Publication state and URL are available through Admin's node `control/config-get` response under
  `runtime.publication`.

Useful helper:

- `scripts/publish-io-api-runtime.sh`

### IO.slack

Managed runtime note:

- `io-slack` runs only as a managed instance: it requires `FLUXBEE_NODE_NAME`,
  `FLUXBEE_NODE_ILK_ID` and `FLUXBEE_NODE_TENANT_ID` from Orchestrator and reads its managed
  `config.json` under `/var/lib/fluxbee/nodes/IO/<node_name>/config.json`.
- The Slack tokens are never in config or env: the config names a SY.vault key
  (`nodes/io/common/src/io_slack_adapter_config.rs`).
  - Required: `slack.auth` = `{"type":"vault_ref","resource_type":"slack","key":"<vault key>"}`
    (any other `type` is refused), `io.workspace_id` and `io.conversation_id` (the Slack binding
    behind the node's own ICH).
  - Optional: `io.dst_node` (without it the router resolves the destination), `io.relay.*`,
    `identity.target`, `identity.timeout_ms`, `io.blob.*`, `node.*`, `runtime.*`.
- The vault secret behind that key is `{"app_token":"xapp-...","bot_token":"xoxb-..."}` with
  `metadata.resource_type: slack`. The node reads it at start, on a `VAULT_SECRET_CHANGED` and
  every 60 s, and runs degraded until it has it.
- Its thread records, the thread id of each Slack place it handles, are `slack_threads.db` next to
  its `config.json`, with the open menus of its posts (`docs/io/io-slack.md` §2.4).
- A WF's menu shows as buttons either way; clicks reach the node only when Interactivity is on in
  the Slack app. Without it, a click shows Slack's own error to the person, and no envelope reaches
  the node (`docs/io/io-slack.md` §3.3).
- Launch, secret and config: `docs/io/io-slack-deploy-runbook.md` §3 (steps 4 and 5) and §5.

Optional env vars (they override the managed config):

- `NODE_VERSION`, `ROUTER_SOCKET` (default `/var/run/fluxbee/routers`), `UUID_PERSISTENCE_DIR`
  (default `/var/lib/fluxbee/state/nodes`), `CONFIG_DIR` (default `/etc/fluxbee`)
- `DEV_MODE` (`true|false`, default `false`), `DEDUP_TTL_MS` (default `600000`),
  `DEDUP_MAX_ENTRIES` (default `50000`)
- `IO_SLACK_WORKSPACE_ID`, `IO_SLACK_CONVERSATION_ID`, `IDENTITY_TARGET`, `IDENTITY_TIMEOUT_MS`
- `IO_SLACK_DST_NODE` (fixed unicast destination, e.g. `AI.chat@sandbox`; for test/recovery only,
  not the production baseline)

Relay note:

- relay config now belongs to formal node config under `config.io.relay.*`
- relevant keys:
  - `config.io.relay.window_ms`
  - `config.io.relay.max_open_sessions`
  - `config.io.relay.max_fragments_per_session`
  - `config.io.relay.max_bytes_per_session`
- `config.io.relay.window_ms=0` means relay passthrough
- `config.io.relay.window_ms>0` means short-window consolidation before the router
- `IO.slack` no longer owns a private `SlackSessionizer`
- `SLACK_SESSION_*` remains only as temporary compatibility fallback for unmanaged/local env boot, not as canonical runtime surface for spawned nodes

Logging note:

- canonical runtime publish defaults include `io_common=debug`, so relay event logs should show in `journalctl`

`IO.api` logging note:

- `publish-io-api-runtime.sh` publishes `start.sh` with default `RUST_LOG=info,io_api=debug,io_common=debug,fluxbee_sdk=info`

### IO.wapp

- `io-wapp` runs as a managed instance, one per WhatsApp business number; every IO.wapp node takes
  the same fanned-out webhooks and keeps only its own number's (`docs/io-wapp-design.md` §5).
- Its config names a SY.vault key, never the credentials
  (`nodes/io/common/src/io_wapp_adapter_config.rs`).
  - Required: `wapp.auth` = `{"type":"vault_ref","resource_type":"whatsapp","key":"<vault key>"}`,
    `io.phone_number_id` and `io.waba_id`.
  - Optional: `io.dst_node` (without it the router resolves the destination), `io.person_ilk`
    (the person it carries, [below](#the-person-an-io-carries-ioperson_ilk)),
    `io.graph_api_version`, `io.blob.*`, `identity.target`, `identity.timeout_ms`, `node.*`,
    `runtime.*`.
- `NODE_STATUS_GET` answers the SDK's default status, with `extensions.person_ilk` while the config
  assigns a person.

### IO.imap

- `io-imap` runs as a managed instance, one per mailbox credential (`IO.imap.<label>@<hive>`): IMAP
  to read the inbox (IDLE, or a poll), SMTP submission to send (`docs/io/io-imap.md`).
- Its config contract is its own (`nodes/io/io-imap/src/config.rs`), and names a SY.vault key,
  never the password.
  - Required: `io.address`, `imap.host`, `smtp.host` and `imap.auth` =
    `{"type":"vault_ref","resource_type":"imap","key":"<vault key>"}`, whose value is
    `{password}`.
  - Optional: `imap.port`, `imap.security`, `imap.username`, `smtp.port`, `smtp.security`,
    `tls_fingerprint`, `poll_seconds`, `loop_bound`, `io.take_since`, `io.dst_node`,
    `io.person_ilk`.
- It takes no mail until identity confirms its person (`require_person`), and registers its address
  on the person once it does. It takes only the mails that arrived at or after `io.take_since` (an
  RFC 3339 instant in UTC), or without it, the last 7 days'.
- `NODE_STATUS_GET` answers the SDK's managed status for the config, with `extensions.connection`,
  `extensions.person_ilk`, `extensions.mailbox` and `extensions.own_address`.

Identity behavior is provision-on-miss by default in current IO nodes (no mode flag required).

### Declaring `ilk_type` at provision time

When an IO node provisions a new ILK (lookup miss → `ILK_PROVISION`), it can declare whether the external counterpart is a human user or an automated agent. This is set on `IdentityLookupInput.ilk_type` (alias `ResolveOrCreateInput`) at the call site:

- `Some("human")` — the channel represents a human user (Slack user, email sender, web visitor)
- `Some("agent")` — the channel represents an automated external agent (LinkedHelper bot, partner-system service account, scripted client behind an API token)
- `None` — leave the decision to the server, which defaults to `"human"`

`SY.identity` rejects `"system"` from IO-originated provisioning; that label is reserved for SY-internal creation paths.

The decision is **constructive of the IO node itself**: only the IO runtime knows the nature of its counterpart (by config, subdomain, header, token type, etc.). When in doubt, omit the field and let the server default to human; switch to `"agent"` only when the IO has a deterministic signal that the other side is a bot. The provisional ILK's type is overwritten when `register_ilk` later promotes it to `complete`, so a wrong default is recoverable but produces incorrect short-lived behavior in policy/routing decisions taken during the provisional window.

### The person an IO carries (`io.person_ilk`)

`io.person_ilk`, an `ilk:<uuid>` next to `io.dst_node`, assigns the person an IO carries: a
Digital Executive's channel, for one. Identity must confirm it: the IO's own ILK works for that
person in the role `channel`, and the person is of the IO's tenant. While confirmed, each inbound
message names the person as `dst_ilk`; while not, none, a WARN at most once a minute and the status
(`extensions.person_ilk`) say why. The message goes to `io.dst_node` either way, and without the key
nothing changes. The node hands the key to io-common's `InboundProcessor` as it hands on
`io.dst_node` (`InboundConfig::person_ilk`, `set_person_ilk`). io.wapp does since the Digital
Executive's release 2D: at boot, on each `CONFIG_SET` and every 10 s, so its status follows
identity with no inbound message. The other IOs read it when one needs it. See
`docs/io/io-common.md` §3.4.

## io-sim quick test

`io-sim` lets you validate `IO -> Router -> AI -> IO` without Slack integration.

Recommended (interactive, keeps process alive and logs replies):

```bash
SIM_DST_NODE="AI.chat@sandbox" \
ROUTER_SOCKET="/var/run/fluxbee/routers" \
CONFIG_DIR="/etc/fluxbee" \
UUID_PERSISTENCE_DIR="/var/lib/fluxbee/state/nodes" \
RUST_LOG=info,io_sim=debug,fluxbee_sdk=info \
cargo run --release -p io-sim
```

One-shot send:

```bash
SIM_DST_NODE="AI.chat@sandbox" \
ROUTER_SOCKET="/var/run/fluxbee/routers" \
CONFIG_DIR="/etc/fluxbee" \
UUID_PERSISTENCE_DIR="/var/lib/fluxbee/state/nodes" \
RUST_LOG=info,io_sim=debug,fluxbee_sdk=info \
cargo run -p io-sim -- --once "hello router"
```

Optional env vars for `io-sim`:

- `SIM_DST_NODE` (optional unicast destination; when omitted uses `resolve`)
- `SIM_CHANNEL` (default `sim`)
- `SIM_SENDER_ID` (default `user.local`)
- `SIM_CONVERSATION_ID` (default `sim-console`)
- `SIM_THREAD_ID` (optional)
- `SIM_TENANT_HINT` (optional)
- `SIM_REPLY_KIND` (default `sim_log`; use `slack_post` to test `IO.slack` outbound)
- `SIM_REPLY_ADDRESS` (default `stdout`; for Slack use target `channel_id`)
- `SIM_REPLY_THREAD_TS` (optional; for Slack thread replies)
- `SIM_REPLY_WORKSPACE_ID` (optional; for Slack context metadata)
- `SIM_ATTACHMENTS_JSON` (optional JSON array of `BlobRef`s, to simulate outbound attachments)
- `SIM_CONTENT_REF_JSON` (optional JSON object `BlobRef`, to simulate a text in `content_ref`)

Note:
- `SIM_DST_NODE` must match the AI registered name (`AI.chat@<hive_id>`).
- `<hive_id>` comes from `/etc/fluxbee/hive.yaml`.
