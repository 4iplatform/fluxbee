# SY.blob

SY.blob is the motherbee's curator of public artifacts, a service of the hive itself
([io-to-sy-v1](../io-to-sy-v1.md)). It is not an authority and has no public channel: SY.admin
checks the producer and the publication, then sends it one of three commands. SY.blob checks the
blob, copies its bytes to `public/<sha256>`, and keeps a ledger of what it published; the edge
serves those files under `/public/` from the copy Syncthing brings to the ingress. The flow, the
commands' shapes and the edge's part are in the [blob publication spec](../io-blob-spec-v1.md)
(§4, §7, §8); the publications' ledger and actions are SY.admin's
([Publications](sy-admin.md#publications-and-the-audit-log)).

Source: `nodes/sy/blob/src/main.rs`. Its config contract is `nodes/sy/common/src/blob_config.rs`.

| | |
| --- | --- |
| Binary | `/usr/bin/sy-blob` (crate `sy-blob`, `nodes/sy/blob`; `packaging/build-deb.sh`) |
| Node name | `SY.blob@motherbee`, with no tenant; its identity is the system ILK SY.identity seeds from that name, in the root tenant |
| Role | motherbee only |
| systemd unit | `sy-blob.service` (`Restart=always`, `RestartSec=5`, `ExecCondition` on `role: motherbee`) |
| Listens on | the local router socket only; no TCP port |
| Commands | `BLOB_CURATE`, `BLOB_RELEASE`, `BLOB_STATUS_GET`, system messages from `SY.admin@<admin_hive>` alone |
| Paths | the blob root `/var/lib/fluxbee/blob`, its `public/`, and the ledger `/var/lib/fluxbee/state/io-blob/publications.json`; fixed, never config |
| Config | `/var/lib/fluxbee/nodes/SY/SY.blob@motherbee/config.json`; two optional fields |

## Where it runs, and how it starts

It runs on the motherbee alone: it reads its hive from `/etc/fluxbee/hive.yaml`, exits on
another role, and its unit does not start there. The package installs it, and SY.orchestrator
starts it with the motherbee's other SY services and keeps it running (`src/release_settings.rs`
lists it). A Fluxbee upgrade brings its new version with the rest of the core. At its start it
logs `SY.blob curator ready`, with its config's state, its size cap, its `public/` and its
ledger.

## Configuration

Two optional fields:

- `io.max_bytes`, the largest blob it publishes; the Blob SDK's limit by default
  (`BLOB_DEFAULT_MAX_BYTES`, 100 MiB); 0 is refused;
- `io.admin_hive`, the hive of the SY.admin whose commands it takes; its own by default.

Its defaults cover everything it does, so with no config it is `CONFIGURED` and `HEALTHY`. A
config the contract refuses leaves it `FAILED_CONFIG`: it curates on its defaults, its status is
`DEGRADED` with the refusal in `last_error`, and its `CONFIG_GET` is not `ok`. A `CONFIG_SET`
applies at once, with no restart. CONFIG_GET and CONFIG_SET are taken only from
`SY.admin@motherbee`:

```bash
curl -sS -X POST http://127.0.0.1:8080/hives/motherbee/nodes/SY.blob@motherbee/control/config-get -d '{}'
```

## Operating it

- **Status:** `GET /hives/motherbee/nodes/SY.blob@motherbee/status`.
- **Logs:** `journalctl -u sy-blob`. The level is `info`, or what `JSR_LOG_LEVEL` says. A command
  it refuses logs `SY.blob command rejected`, with the caller, the command and the error.

## Links

- [Blob publication spec](../io-blob-spec-v1.md): the flow, the worker (§7) and the edge's
  serving (§8).
- [SY.admin](sy-admin.md): `publish_artifact`, `unpublish_artifact` and the publication ledger.
- [SY.edge](sy-edge.md): the public `/public/` path.
- [io-to-sy-v1](../io-to-sy-v1.md): why the curator is an SY service.
- [sy-common](../../nodes/sy/common/README.md): the library the SY services share.
