# The blob on a shared store, v1

- **Item:** FINDINGS A-558. **State:** design from the code, 2026-12-28. Nothing built.
- **Decided by the operator (2026-12-28):** the mode is chosen in the installation file, through
  Archi; the old `hive.yaml` keys leave the files; two steps, the blob first. All of dist on a
  shared store with Syncthing off is another item (A-559) and is not in this document.
- **Also decided (2026-12-28):** a hive in shared mode whose store is not there starts nothing (§6).

## 1. What changes and what does not

- **Today:** Syncthing carries the blob between hives. `blob/active` goes both ways between the
  motherbee and the workers (`fluxbee-blob`); `blob/agent-assets` and `blob/people` go from the
  motherbee to the workers (two `fluxbee-dist` folders whose paths sit under the blob's root);
  `blob/public` goes from the motherbee to the ingress (`fluxbee-blob-public`).
- **With a shared store:** the motherbee and the workers mount the same network share at the
  blob's root. `active/`, `agent-assets/` and `people/` are then one directory seen by all, and
  Syncthing stops carrying them.
- **Unchanged:**
  - dist (core, vendor, runtimes, policy, the installation file) stays on Syncthing;
  - `blob/public` still goes to the ingress by Syncthing: the DMZ never mounts the blob;
  - the cleanup of `active/` runs on the motherbee alone (A-188);
  - a factory reset and `remove_hive` never delete the blob;
  - the SDKs' toolkits: a blob is a file under the blob's root, staged and renamed.
- **The path:** most nodes use the fixed `/var/lib/fluxbee/blob`; only the orchestrator, SY.admin,
  SY.architect, SY.identity and SY.deploy read `blob.path`. The share is mounted AT
  `/var/lib/fluxbee/blob` and `blob.path` is left alone.

## 2. The setting

- **In the installation file** (`dist/installation/installation.json`,
  docs/hive-config-update-v1.md §4), beside `ai`:

  ```json
  "blob": { "store": "shared", "source": "nas.example:/export/fluxbee-blob" }
  ```

  - `store`: `replicated` (Syncthing, as today) or `shared`. No `blob` section reads as
    `replicated`.
  - `source`: for `shared` only: the share, as the motherbee's kernel names its mount. The
    motherbee's orchestrator fills it at the write; the operator states only the mode.
- **Readers on an older SDK** ignore a key they do not know: the file's `schema_version` stays 1.
- **One value for the installation**, one version on every hive, as `ai` is. A hive does not have
  a mode of its own.

## 3. The store's check

- **What a hive checks:** the blob's root is a mount point, and its source is the file's `source`.
- **How:** from `/proc/self/mountinfo` alone. Nothing is read from the share, so the check never
  waits on a server that does not answer.
- **Who checks:** the roles that use the blob, the motherbee and the workers. The ingress and the
  egress have nothing to check.
- **Each hive's `/versions`** shows what it found: the blob's root, its mount (source and file
  system type, or none), and the mode it runs with.

## 4. A hive in shared mode

All in the orchestrator, read at its start.

- **Syncthing folders:** `fluxbee-blob`, `fluxbee-dist-agent-assets` and `fluxbee-dist-people` are
  not declared, not offered to a peer, not checked by the health pass, and are taken OUT of
  Syncthing's config where a hive holds them. Today the reconcile only adds folders. The files on
  disk are not touched.
- **Ownership:** the motherbee alone sets owners on the shared tree: the root for itself and its
  Syncthing user's group (which still reads `public/`), `staging/`, `active/`, `agent-assets/` and
  `people/` root's. A worker sets none: the Syncthing user's ids differ between machines, and two
  hives setting them would undo each other. The export must let root write as root.
- **The sync hint** of channel `blob` answers that there is nothing to sync, where it answers
  `SYNC_DISABLED` today (SY.admin's publish asks for it at each publication).
- **`staging/`:** every hive's hourly pass then walks one shared `staging/`, with one rule: files
  older than a day. Harmless.

## 5. Setting the mode

- **The operator's action:** `set_installation_blob_store` (`store`, `expected_version`), in
  SY.admin, reachable by Archi with a plan the operator confirms, as `set_installation_ai` is.
  `get_installation` shows the current value and each hive's check.
- **Before anything is written,** SY.admin reads every blob hive's check (§3):
  - to `shared`: every one must hold a mount at the blob's root with the motherbee's source; else
    it refuses and names the hive and what it found;
  - to `replicated`: no two hives may hold the same share at the blob's root; else it refuses
    (Syncthing would then replicate one directory onto itself).
- **The write** goes to the motherbee's orchestrator, the only writer, as for `ai`: the next
  version, recorded with its values, `ai` kept as it is.
- **The apply** on each hive is `SYSTEM_UPDATE` category `config`, as today. A hive checks its own
  store again and refuses when it is not there. A hive whose mode changes records it and restarts
  its orchestrator, whose start settles the folders and the owners (§4). Nodes keep running across
  that restart.

## 6. A hive whose store is not there

The case: the mode is `shared` and a hive starts with no mount at the blob's root (the share was
not mounted, or its source is another one).

- **Decided (the operator, 2026-12-28):** with the shared store configured, nothing starts
  without it; with Syncthing, a hive needs no share and starts whether one is there or not.
- **In shared mode:** the orchestrator starts none of its nodes, raises an alert, keeps answering
  its own system messages, checks again every minute and goes on with its start when the store
  is there. Nothing is written under the mount point.
  - On the motherbee this means no SY.admin and no Archi until the infra brings the mount back.
- **In replicated mode:** §3's check decides nothing at a start.
- **Left out:** starting the nodes all the same (every blob written would land on the local disk
  under the mount point, unseen by the other hives and hidden once the mount returns), and
  failing each blob write in every SDK (not in this step).
- **Not covered:** a share that is mounted and does not answer (B-30). The nodes that read or
  write a blob wait on it. That is the store's risk, and no check in the product removes it.

## 7. What the infra gives

- The share mounted on the motherbee and each worker at `/var/lib/fluxbee/blob`, before the mode
  is set, and at each boot before the orchestrator starts.
- `hard`; an export that does not squash root; not NFS 4.0 against a server that discards a
  repeated request (B-30).
- Who mounts is the infra (`fstab`), never the product.

## 8. The transition of a running installation

Explicit, one time, reported. The stored blobs are not converted by the product.

1. The operator copies the motherbee's `blob/` into the share. `agent-assets/` and `people/` must
   be there: their files are written when an agent or a person's document is made, never again at
   a start.
2. On the motherbee and each worker: the hive's nodes stopped, the share mounted at the blob's
   root, the nodes started.
3. `set_installation_blob_store shared` through Archi. A hive with no mount, or another share, is
   named in the refusal.

Going back: the share unmounted on all but one hive, then `set_installation_blob_store
replicated`; Syncthing's folders are declared again and replicate what each hive holds.

## 9. The old `hive.yaml` keys

- `system_nodes`, `blob.enabled`, `blob.sync.enabled`, `blob.sync.public_enabled`,
  `blob.sync.tool`, `dist.sync.enabled`, `dist.sync.tool`: unwritten by the join and by
  `hive.yaml.example` since 0.1.117, ignored, and named once at an orchestrator's start.
- They were kept in the files of the hives joined before, for a way back below 0.1.117. That no
  longer applies.
- **With this release:** they are taken out of the files of 8.x's four hives at the deploy, and
  `SUPERSEDED_HIVE_YAML_KEYS` with its report is deleted from the code.

## 10. The build

- **Stage 1, the SDK and the orchestrator:** the file's `blob` section; the mode read at the
  start; §3's check and its place in `/versions`; §4; §6 as decided; the write and the apply of a
  `blob` change; §9's code.
- **Stage 2, SY.admin and the docs:** `set_installation_blob_store`, `get_installation`, Archi's
  catalog and help, §5's refusals; docs/hive-config-update-v1.md, the blob's specs, the handbook's
  mount and transition.
- **One release.** Three pieces change: the AI SDK's installation module, sy-orchestrator and
  sy-admin.
- **The gate on 8.x** needs a share mounted on the motherbee's and worker1's VMs: the infra's, on
  the operator's word. What it runs:
  - `shared` refused while worker1 has no mount, naming it;
  - with both mounted, the mode set: the three folders gone from Syncthing on both hives,
    `public/` still reaching the ingress;
  - an attachment written on the worker read on the motherbee at once; a publication with no sync
    warning; an ED's turn with an attachment, end to end;
  - worker1's orchestrator started with its mount away: §6;
  - back to `replicated`: the folders declared again and replicating.

## 11. Open

- What starts the SY nodes at a boot (systemd by itself or the orchestrator): to read in stage 1,
  since §6 holds only for what the orchestrator starts.
- Whether the export of 8.x's NAS squashes root, and which NFS version its guests can mount.
