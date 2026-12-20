# SY.cloud

SY.cloud is Fluxbee Cloud's door into the hive, a service of the hive itself on its motherbee
([io-to-sy-v1](../io-to-sy-v1.md)). Cloud calls one HTTPS endpoint, SY.cloud's channel published
on an edge, and SY.edge forwards each request to SY.cloud over the mesh. SY.cloud relays a bounded
set of operations to SY.admin, which checks each one again, answers a few identity reads itself,
and hands `register_human` to the frontdesk. Every operation, with its params and its answers, is
in [Cloud's contract](../io-cloud-api.md); this page is the node.

Source: `nodes/sy/cloud/src/main.rs`. Its config contract is
`nodes/sy/common/src/cloud_config.rs`. What it shares with SY.admin (the door's name and channel,
`CLOUD_OP_ACTIONS`, `CLOUD_LOCAL_OPS`, `CLOUD_DEPLOY_OP_PARAMS`, the catalog) is
`crates/fluxbee_sdk/src/cloud.rs`, so the two never drift.

| | |
| --- | --- |
| Binary | `/usr/bin/sy-cloud` (crate `sy-cloud`, `nodes/sy/cloud`; `packaging/build-deb.sh`) |
| Node name | `SY.cloud@motherbee` (`CLOUD_DOOR_NODE`), with no tenant; its identity is the system ILK SY.identity seeds from that name, in the root tenant |
| Role | motherbee only |
| systemd unit | `sy-cloud.service` (`Restart=always`, `RestartSec=5`, `ExecCondition` on `role: motherbee`) |
| Listens on | the local router socket only; no TCP port. Cloud's requests come through SY.edge |
| Door channel | type `cloud`, outside name `door` (`CLOUD_DOOR_CHANNEL_TYPE`, `CLOUD_DOOR_NAME`), on its own system ILK. Its id comes from both (`stable_ich_id`), `ich:ce77906d-1dab-5fdf-a00a-28f621ab4e3e` on every installation. It holds no address |
| Config | `/var/lib/fluxbee/nodes/SY/SY.cloud@motherbee/config.json`; one field, `io.edge_node` |

## Where it runs, and how it starts

It runs on the motherbee alone: it reads its hive from `/etc/fluxbee/hive.yaml`, exits on
another role, and its unit does not start there. The package installs it, and SY.orchestrator
starts it with the motherbee's other SY services and keeps it running (`src/release_settings.rs`
lists it). A Fluxbee upgrade brings its new version with the rest of the core.

At its start it connects to the router, then writes its door channel on its own ILK in
SY.identity (`ILK_ADD_CHANNEL`) and enables it when identity holds it disabled, as a new one is
born (`ICH_SET_ENABLED`; `ensure_own_ich` in `nodes/sy/common/src/provision.rs`). It asks again
while the mesh is still starting (`ensure_own_channel_with_retry`). When every try fails it
exits, and its unit starts it again.
It never opens the door itself: SY.admin's `publish_cloud_endpoint` does, on the edge the
operator names ([SY.admin](sy-admin.md), [the contract](../io-cloud-api.md) §7).

## What it takes

- **Only through the edge it trusts.** A request counts only when the router-stamped sender is
  the `SY.edge` its config names and the request is for the door's channel. Anything else is
  dropped, with a warning: `SY.cloud dropped a request for its channel: its live config
  io.edge_node does not name the SY.edge it came through`. With no edge in its config it drops
  every Cloud request.
- **The relayed set:** each op of `CLOUD_OP_ACTIONS` goes to SY.admin as its admin action.
  SY.admin admits them from `SY.cloud@motherbee` alone and checks their content again
  ([Cloud relay rules](sy-admin.md#cloud-relay-rules)).
- **Its own ops** (`CLOUD_LOCAL_OPS`): `get_ilk` and `list_ilks`, read from identity's shared
  memory; `list_cloud_actions`, from the SDK's catalog; `register_human`, which provisions the
  person by their email (`ILK_PROVISION` of the `email` identifier in the installation's scope:
  the ILK that holds it, or a new temporary person) and hands a temporary one to
  `SY.frontdesk.gov`.
- **One request at a time,** each waited for as the contract says (§6).

## Configuration

One field, `io.edge_node`: the edge it trusts, `SY.edge@<hive>`. A blank one, or one that does
not start with `SY.edge`, is refused; any other field is dropped. There is no secret field: the
door's token is minted by SY.admin into the vault.

Nobody writes it by hand, normally: `publish_cloud_endpoint` records the edge here before it
opens the door, a `CONFIG_GET` and then a `CONFIG_SET` of the config in use with the edge, and
SY.cloud trusts it at once. CONFIG_GET and CONFIG_SET are taken only from `SY.admin@motherbee`;
the operator reads it with `node_control_config_get`, and may set it with
`node_control_config_set`:

```bash
curl -sS -X POST http://127.0.0.1:8080/hives/motherbee/nodes/SY.cloud@motherbee/control/config-get -d '{}'
```

## Operating it

- **Status:** `GET /hives/motherbee/nodes/SY.cloud@motherbee/status`. It is `HEALTHY` while its
  config names an edge. Without one it is `DEGRADED`, with `last_error.code: missing_edge_node`,
  and its `CONFIG_GET` says `state: UNCONFIGURED` with the same reason (FINDINGS A-91). A
  publish of the door changes that at once.
- **Logs:** `journalctl -u sy-cloud`. The level is `info`, or what `JSR_LOG_LEVEL` says. Its start
  logs `SY.cloud door channel enabled — ready for admin-driven externalize on SY.edge`, or
  `SY.cloud door channel registration exhausted retries; exiting for restart`.

## Links

- [Cloud's contract](../io-cloud-api.md): the operations, the rules, the door's publish (§7).
- [SY.admin](sy-admin.md): the relay's checks and `publish_cloud_endpoint`.
- [SY.edge](sy-edge.md): the public door that forwards Cloud's requests.
- [io-to-sy-v1](../io-to-sy-v1.md): why the door is an SY service.
- [sy-common](../../nodes/sy/common/README.md): the library the SY services share.
