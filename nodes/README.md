# Nodes: where each kind's code lives

A node's name starts with its kind (docs/reference/architecture.md §3.1). Its code lives by kind:

| kind | where | what |
|---|---|---|
| `SY` | `src/bin/sy_*.rs` (the root crate), `go/sy-*` (Go), `nodes/sy/<name>`, `nodes/gov/` | Fluxbee's system services: installed by the package, one systemd unit each, listed per hive role in `src/release_settings.rs` |
| `AI` | `nodes/ai/` | the AI runtime (`ai.generic`) and its common code |
| `IO` | `nodes/io/` | the channel IO nodes, each built on the IO skeleton (`nodes/io/README.md`, docs/io/io-skeleton-v1.md) |
| `WF` | `go/nodes/wf/` | the workflow engine (`wf.engine`) |
| tests | `nodes/test/` | nodes for the tests |

**A new SY service of Fluxbee written as a crate of its own goes in `nodes/sy/<name>`**: crate and
binary `sy-<name>`, a member of the root workspace, its shared code in `nodes/sy/common`. The
package builds and installs it as every SY node (`packaging/build-deb.sh`: its binary and its unit),
and its hive role lists it (`src/release_settings.rs`). SY.cloud, SY.web and SY.blob go there with
their move from IO (docs/io-to-sy-v1.md). The SY binaries of the root crate and the Go ones predate
this place; SY.frontdesk.gov lives in `nodes/gov/` until its own move (FINDINGS A-415).
