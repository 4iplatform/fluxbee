# sy-common

`sy-common` (`nodes/sy/common`) is the library of Fluxbee's SY services written as crates of their
own, `nodes/sy/<name>` (nodes/README.md): SY.cloud, SY.web and SY.blob (docs/io-to-sy-v1.md). It
holds what they use, and nothing else:

- **An SY service of the motherbee** (`node`): the hive file, the motherbee alone (another role
  does not run it, as SY.admin), its name `SY.<x>@<hive>`, its connection to the router with its
  UUID kept among the SY nodes', and its system ILK.
- **Its config** (`config`): the store, `/var/lib/fluxbee/nodes/SY/<node>/config.json`, with the
  contract's defaults when there is none; CONFIG_GET and CONFIG_SET taken from `SY.admin@motherbee`
  alone; their two answers; and the status the config gives (HEALTHY only while CONFIGURED).
- **The three contracts:** SY.cloud's `io.edge_node` (`cloud_config`), SY.blob's `io.max_bytes`
  and `io.admin_hive` (`blob_config`), SY.web's none (`web_config`).
- **SY.cloud's requests to SY.identity** (`provision`): a `register_human`'s temporary person, and
  its own door channel on its system ILK.
- **SY.cloud's handoff to the frontdesk:** its payload and the reply contract it asks for
  (`frontdesk_contract`), the reply contract in `meta.context` and the reading of the structured
  verdict (`response_envelope`), and the person's `user` message (`router_message`).

**A channel IO never depends on it** (`scripts/check_io_skeleton.py`): every channel IO is written
from zero on the IO skeleton (docs/io/io-skeleton-v1.md).
