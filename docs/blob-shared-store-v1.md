# The blob on a shared store, v1

- **Item:** FINDINGS A-558. **State:** stage 1 (the SDK and the orchestrator) and stage 2
  (SY.admin's action, Archi's side, the docs) written (§10). Not installed, not gated.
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
- **The share is an NFS mount.** At the write the motherbee's blob root must be one
  (`BLOB_STORE_NOT_SHARED` for a local device, `BLOB_STORE_NOT_MOUNTED` for nothing mounted): of a
  local device, the same name on two hives says nothing of the same store.
- **Every hive mounts it by the same name.** The check compares the source as text: a share
  mounted by its address on one hive and by its host name on another is two shares to it.
- **One change a write:** `ai` or `blob`, never both. The section a write does not change is kept
  as the file holds it. Over a hand edit (`replace_hand_edit`) it is the last recorded version's,
  whatever the edited file says, so neither the engine nor the store changes by the way.

## 3. The store's check

- **What a hive checks:** the blob's root is a mount point, and its source is the file's `source`.
- **How:** from `/proc/self/mountinfo` alone, the path compared as text. Nothing is read from the
  share, so the check never waits on a server that does not answer.
- **Who checks:** the roles that use the blob, the motherbee and the workers. The ingress and the
  egress have nothing to check.
- **Each hive's `/versions`** shows what it found, as `blob_store`:
  `{keeps_blob, path, store, source, mount, user}`. `mount` is `{source, fs_type}` or null when
  nothing is mounted at the blob's root; `store` and `source` are what its orchestrator runs on;
  `mount_error` says why the mount list could not be read; `user` is the `fluxbee` user's
  `{uid, gid}` on that hive (§7), `user_error` why it could not be read. An ingress and an egress
  answer `{keeps_blob: false}`.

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
- **Before anything is written,** SY.admin reads every hive's check (§3) from the motherbee's
  `/versions` of every hive, for each hive the change reaches (the motherbee and every connected
  hive; `blob_store_change_check`). An ingress or an egress keeps no blob and is never asked for
  a mount.
  - A hive not read refuses either store: `503 HIVES_NOT_CHECKED`, naming it and why (its
    `/versions` failed, its list of mounts could not be read, or its orchestrator is older than
    this release).
  - To `shared`:
    - the motherbee holds an NFS mount at its blob's root: else `409 BLOB_STORE_NOT_MOUNTED`
      (nothing there) or `409 BLOB_STORE_NOT_SHARED` (a disk of its own);
    - every other hive that keeps the blob holds a mount of the same source there: else `409
      BLOB_STORE_NOT_ON_EVERY_HIVE`, naming each hive and what it holds;
    - every hive that keeps the blob has the `fluxbee` user under the one number (§7): else `409
      BLOB_STORE_USER_DIFFERS`, naming each hive and its uid and gid.
  - To `replicated`: no two hives hold the same NFS share at the blob's root: else `409
    BLOB_STORE_STILL_SHARED`, naming them (each one's Syncthing would then write one directory).
    One hive may keep it.
  - Every refusal carries what each hive holds (`payload.hives`).
- **The body** is `{store, expected_version, replace_hand_edit?}`; anything else, a `source`
  included, is `400 INVALID_REQUEST`, and another store `422 INVALID_BLOB_STORE`.
- **The answer** is `set_installation_ai`'s, with `store_check` in `node_check`'s place: `{ran,
  store, share, hives, skipped}`. The change opens the installation's update under its own name,
  and each hive's apply is that update's pass, as for `ai`.
- **The write** goes to the motherbee's orchestrator, the only writer, as for `ai`: the next
  version, recorded with its values (the store too), `ai` kept as it is. `write.blob` takes
  `store` alone: the share is never one the request names. The same store again is
  `INSTALLATION_UNCHANGED` (no `blob` section and `replicated` are the same store).
- **The apply** on each hive is `SYSTEM_UPDATE` category `config`, as today. A hive that keeps the
  blob checks its own store again and refuses when it is not there: nothing restarts and the
  update is not recorded. A hive whose store changes records it and restarts its orchestrator
  once the update is answered (`sy-orchestrator` among the `restarted`); its start settles the
  folders and the owners (§4). Nodes keep running across that restart.

## 6. A hive whose store is not there

The case: the mode is `shared` and a hive starts with no mount at the blob's root (the share was
not mounted, or its source is another one).

- **Decided (the operator, 2026-12-28):** with the shared store configured, nothing starts
  without it; with Syncthing, a hive needs no share and starts whether one is there or not.
- **In shared mode:** the orchestrator's start waits before it creates a directory, connects to
  the router or starts a node. It says why in its log at once and at each look, raises one alert
  per reason (`blob_store_absent`), looks again every minute and goes on by itself when the store
  is there. Nothing is written under the mount point.
  - While it waits it answers nothing: no `/versions`, no update, no action on that hive.
  - On the motherbee this means no SY.admin and no Archi until the infra brings the mount back.
- **In replicated mode:** §3's check decides nothing at a start.
- **Where a start reads the mode:** the hive's own copy of the installation file, read again at
  each look. No file is a replicated blob. A file no reader can use says nothing: the store the
  hive applied last stands (`config-applied.json`), with an error in the log.
- **The way out by hand,** when the share is gone for good or comes back under another name
  (a waiting motherbee can write no version):
  1. the infra mounts what there is now at the blob's root, or nothing, to go back to a
     replicated blob;
  2. on each hive that waits, sy-orchestrator stopped, the installation file's `blob` is edited
     to what is there (`source` as the kernel names the mount, or the section removed), and
     sy-orchestrator started: it reads the file and goes on;
  3. `set_installation_blob_store` with `replace_hand_edit: true` writes that store as the next
     version, with the `ai` of the last recorded one, and every hive applies it.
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
- An NFS mount, by the same source name on every hive (§2).
- Who mounts is the infra (`fstab`), never the product.
- A plain mount, never an automount: the store's check asks nothing of the share (§3), so nothing
  would ever trigger the mount, and the kernel lists only the `autofs` placeholder until
  something does. For the retry at a boot without the server, `bg`.

**What the product gives for it: one number for the `fluxbee` user (A-560).** Over NFS a file's
owner travels as its number, and a blob is written for its owner and group alone (0640, 0750). The
`fluxbee` user and its group are uid and gid 600 on every hive (`FLUXBEE_USER_ID`), made so by
the package on a motherbee and by the orchestrator on a spoke. Each hive's `/versions` shows its
own (`blob_store.user`: `{uid, gid}`), and §5 refuses a shared store while a hive that keeps the
blob holds another. A hive made before this number keeps the one it has: changing it is a
one-time step by hand (its nodes stopped, the user and the group renumbered, what they own
re-owned), never done by an update. The package says so at each install on such a hive (a `NOTE`
line).

## 8. The transition of a running installation

Explicit, one time, reported. The stored blobs are not converted by the product.

1. The operator copies the motherbee's `blob/` into the share. `agent-assets/` and `people/` must
   be there: their files are written when an agent or a person's document is made, never again at
   a start.
2. On the motherbee and each worker: the hive's nodes stopped, the `fluxbee` user under its one
   number where the hive was made before it (§7), the share mounted at the blob's root, the nodes
   started.
3. `set_installation_blob_store shared` through Archi. A hive with no mount, or another share, is
   named in the refusal.

Between steps 2 and 3 the hives hold one directory and each one's Syncthing still declares the
blob's folders: every hive sees the same files and has nothing to send, but two hives may index
one file at the same moment. Step 3 follows step 2 at once, with no node writing blobs in between
where that can be arranged.

Going back: the share unmounted on all but one hive, then `set_installation_blob_store
replicated`; Syncthing's folders are declared again and replicate what each hive holds.

## 9. The old `hive.yaml` keys

- `system_nodes`, `blob.enabled`, `blob.sync.enabled`, `blob.sync.public_enabled`,
  `blob.sync.tool`, `dist.sync.enabled`, `dist.sync.tool`: unwritten by the join and by
  `hive.yaml.example` since 0.1.117, and ignored.
- They were kept in the files of the hives joined before, for a way back below 0.1.117. That no
  longer applies.
- **With this release:** they are taken out of the files of 8.x's four hives at the deploy. The
  orchestrator's start no longer names them: its report and the list it read are deleted from the
  code (stage 1). A file that still holds them loads, and they change nothing. Two tests keep the
  join and the shipped files from writing them again.

## 10. The build

- **Stage 1, the SDK and the orchestrator:** the file's `blob` section; the mode read at the
  start; §3's check and its place in `/versions`; §4; §6 as decided; the write and the apply of a
  `blob` change; §9's code.
- **Stage 2, SY.admin and the docs:**
  - sy-orchestrator: a hive's copy of the file shows its `blob` in `/versions`;
  - sy-admin: `set_installation_blob_store` with §5's check and refusals; the write and the apply
    it shares with `set_installation_ai` (`write_installation_change`); `get_installation` shows
    the file's `blob` and each hive's `blob_store`;
  - the installation's update: the change that opened an update, and the claim of each hive's
    apply, carry the change's own name;
  - sy-architect: a plan's wait and a run's verdict count both changes of the installation file;
  - the docs: SY.admin's, Archi's, the handbook (§4.4.3), docs/hive-config-update-v1.md,
    docs/control-path-hardening-v1.md.
- **One release.** Four pieces change: the AI SDK's installation module, sy-orchestrator,
  sy-admin and sy-architect.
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

- What starts the SY nodes and Syncthing at a boot (systemd by itself or the orchestrator): not
  read yet. §6 holds only for what the orchestrator starts, and §6's way out needs step 2 on
  every hive whose Syncthing does not run while its orchestrator waits.
- Who writes `blob/public`, and what makes the motherbee's Syncthing see a new file there when the
  tree is on NFS (a write by another host is not seen by the folder's watcher): to read in
  stage 2.
- Whether the export of 8.x's NAS squashes root. Its NFS version: the NAS serves 2, 3 and 4.0
  (read 2026-12-28); 8.x's storage went to version 3 that day, B-30's hang being on 4.0.
