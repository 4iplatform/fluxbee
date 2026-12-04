# The package catalog from one store (v1)

**Status:** built, 2026-12-04, for 0.1.185, from the talk of the same day on FINDINGS A-427. The
direction is the operator's call: one store, which Archi writes and SY.deploy reads (*"sí, es
mejor... ahora sabemos más detalles, por eso queda claro"*). The details of §5 are the operator's
OK of the same day (*"Ok, avanza"*), and parts 1 to 5 (§6) are built, each with its CI. What the
build settled is in §9.

It replaces the publish of [stage 3](digital-executive-v1-stage-3.md) §3 and §11 call 1, and
SY.deploy's catalog copies of [stage 2](digital-executive-v1-stage-2.md) §3.3.

---

## 1. The problem

The catalog lives in two places, each with its own writer:

- **Archi's CI** holds the packages in two stores, the .deb's and its own releases, and publishes
  them to SY.deploy (`cd_publish`): at its start, then each minute for a package new or changed.
- **SY.deploy** keeps a copy of each version it is sent and its publication (offered or not). It
  takes the operator's withdrawal (`cd_unpublish`) and deletion (`cd_delete_source`).

The two disagree in both directions:

- **A withdrawal or a deletion comes back** (A-427). Archi's record of what it published lives in
  memory, so at its next start it sends every package again. A `cd_publish` of a version SY.deploy
  keeps marks it published again, over the withdrawal; one of a deleted version keeps it anew.
- **A version Fluxbee stops shipping stays offered.** SY.deploy keeps its copy and its publication
  until the operator withdraws or deletes it by hand: 0.1.180 withdrew `plain-ed` 1 and 2,
  `email-imap` 1 and `whatsapp` 1; 0.1.184 deleted ten versions.

## 2. How there came to be two

- **2026-11-25** ([design](digital-executive-v1-design.md) §5.1): SY.deploy *"reads Archi's
  sources (CI)"*. One store.
- **2026-11-26** ([logbook](../lab/logbook/2026-11-26.md), call 4;
  [stage 2](digital-executive-v1-stage-2.md) §3.3): the operator asked that SY.deploy learn what
  Archi has with no polling. Proposed and agreed:
  - a publish is one event through SY.admin, answered at once, accepted or refused with the reason;
  - SY.deploy keeps its own immutable copy, and every version a deployment runs, *"which a converge
    and a rollback need"*;
  - three versions are kept.
- **2026-11-28** ([stage 3](digital-executive-v1-stage-3.md) §11 call 1;
  [notes](digital-executive-v1.md) §39): Archi publishes its whole CI at its start; the .deb's
  solutions are only read-only for Archi.

The copy answered three needs. Checked again on 2026-12-04:

1. **No polling.** No longer a reason.
   - Reading the store when Cloud asks for the catalog, or orders a deployment, is not polling:
     SY.deploy reads at that moment and has nothing to learn.
   - It already reads files on the motherbee itself ([SY.deploy](nodes/sy-deploy.md), "What it
     reads on the motherbee").
   - Every SY unit runs as root: only Syncthing's unit names a user
     (`src/bin/sy_orchestrator.rs:15758`).
2. **The answer at once, with the reason.** No longer a reason. The package's check is the core
   library's (`parse_package_value`, `src/solution_package.rs:708`), so Archi can run it when a
   release is staged, before CONFIRM.
3. **The version a deployment runs.** Still a reason.
   - SY.deploy needs a deployment's package each time it runs it: a birth, a retry, a resume after
     a restart (`source_of`, `src/bin/sy_deploy/service.rs:743`, for `run_deploy`,
     `src/bin/sy_deploy/runner.rs:366`).
   - A removal does not: it works from the record (`run_remove`, `runner.rs:1004`).
   - The .deb's store loses versions: dpkg deletes what a new .deb does not ship. On 8.x after
     0.1.184, `/usr/share/fluxbee/solutions` holds `plain-ed/4.json` alone.

   §3.4 keeps it as each deployment's own copy, not as a catalog.

## 3. The design

### 3.1 Who writes and who reads

All on the motherbee, as today.

| What | Where | Written by | Read by |
| --- | --- | --- | --- |
| The packages Fluxbee ships | `/usr/share/fluxbee/solutions/<id>/<version>.json` | the .deb (dpkg) | Archi, SY.deploy |
| Archi's releases | `/var/lib/fluxbee/state/packages/<id>/<version>.json`, each written once | Archi | Archi, SY.deploy |
| The withdrawals (§5 P1) | `/var/lib/fluxbee/state/packages/withdrawn.json` | Archi | Archi, SY.deploy |
| What a deployment runs | `/var/lib/fluxbee/state/sy-deploy/sources/<id>/<version>.json`, written once at its order | SY.deploy | SY.deploy |

Each datum has one writer. Archi sends nothing to SY.deploy, and nothing is copied to make a
second catalog.

### 3.2 The catalog

- **The catalog is the stores:** every package of the two stores that reads and passes the check,
  less the versions withdrawn.
- **One reader, in the core library,** for Archi's listing and SY.deploy's catalog alike: what
  Archi lists as offered is what SY.deploy offers. The stores' places and the withdrawals' file are
  the library's constants, so both nodes name the same paths.
- **Read when asked:** SY.deploy reads the stores at each `cd_catalog` and `cd_deploy`, and parses
  a file again only when it changed. There is no watcher, no polling and no event.
- **A version that does not read, or fails the check,** is left out, with one WARN per content.
  Archi's listing shows why.

### 3.3 Archi

- **A release** (`release_package`, with the operator's CONFIRM; stage 3 §11 call 3, unchanged):
  - checked whole, with the library's check, when it is staged, so a refusal comes with its reason
    before CONFIRM;
  - CONFIRM writes it once, and it is offered from that moment;
  - nothing to publish, and nothing removed after.
- **Withdraw, offer again, delete:** the operator's SCMDs, answered by Archi on its own store and
  recorded (§5 P2).
  - A withdrawal and an offer write the withdrawals' file.
  - A deletion removes one of Archi's releases.
  - A shipped version is never deleted: it is withdrawn, and it leaves with the .deb that stops
    shipping it.
- **The listing** (`list_packages`, `GET /architect/packages`): each package with its store and its
  place, and whether it is offered, withdrawn (by whom, when) or refused (why).
- **Goes:**
  - the publish at the start and each minute (`package_publish_loop`), with its record;
  - the publish's outcomes in Archi's status, which keeps the listing's counts instead (offered,
    withdrawn, refused).

### 3.4 SY.deploy

- **The catalog from the stores** (§3.2), at each call. `catalog_ready` and `CATALOG_NOT_READY`
  go: a new installation has the .deb's packages from SY.deploy's first answer.
- **An order pins its version.** Its hash goes in the record, as today, and its package's copy is
  written once under `sources/` when the record is taken. `source_of` reads that copy, so a
  deployment runs on its copy whatever the stores do after.
- **A copy goes with the last record that names it** (`cd_forget`). At its start SY.deploy removes
  a copy no record names.
- **A changed version is left out.** When the stores hold a version whose content differs from a
  copy SY.deploy keeps (the same id and version), it leaves that version out of the catalog, with
  an ERROR: a change is a new version. This is today's `PACKAGE_CHANGED`, checked at the catalog.
- **Goes:**
  - `cd_publish`, `cd_unpublish` and `cd_delete_source`;
  - the publications (`published/`);
  - the versions kept (`SOURCE_VERSIONS_KEPT`, `would_keep`, `VERSION_TOO_OLD`);
  - `SOURCE_IN_USE`, and the order's check of a version deleted while it was checked.

### 3.5 SY.admin, Cloud, the rest

- **SY.admin:** the three actions go: their rows, routes, checks and help, and Archi's mesh access
  to them. The registry goes to 34.
- **Cloud:**
  - `cd_catalog` answers as before.
  - `CATALOG_NOT_READY` goes, from the contract and from the SDK's text of `cd_deploy`.
  - A version Fluxbee stops shipping leaves the catalog with the update.
  - A withdrawn or a deleted version leaves the catalog, and the deployments that run it keep
    running.
  - A §9 entry says all of it.
- **The factory reset:** removes SY.deploy's copies with its records, since they are the records'.
  It keeps Archi's store and its withdrawals, as it keeps the .deb's packages.

### 3.6 Case by case

| Case | Today | One store |
| --- | --- | --- |
| A new installation | `CATALOG_NOT_READY` until Archi publishes | the .deb's packages, from SY.deploy's first answer |
| An update ships `plain-ed` 5 and drops 4 | 5 offered; 4 still offered until withdrawn by hand | 5 offered; 4 gone with the update; the EDs of 4 run on their copies |
| The operator withdraws `plain-ed` 5 | offered again at Archi's next start | withdrawn through every restart, until offered again |
| Archi releases `billing` 1, then it is deleted | published again at Archi's next start, from its file | out of the catalog; a deployment of it runs on its copy |
| Archi is down | SY.deploy's kept catalog | the catalog, read from the files |

## 4. What the code says (read on 2026-12-04)

- **Archi's CI** (`src/bin/sy_architect/package_ci.rs`):
  - the two stores (`:31`, `:34`), read by `read_store` (`:229`);
  - each package checked only for its place, its origin and its size (`package_place_error`,
    `:193`): *"SY.deploy checks the rest"*;
  - a release staged (`stage_release`, `:844`; a version neither store holds), written once
    (`write_once`, `:938`; a hidden file, then a hard link) and published at once
    (`confirm_release`, `:991`; a refusal removes the file);
  - the record in memory (`:540`), and the publish pass (`publish_pass`, `:652`).
- **Archi** (`src/bin/sy_architect.rs`):
  - the publish loop (`package_publish_loop`, `:15145`; every 60 s, `:15116`);
  - `list_packages` (`:4841`) and `release_package` (`:4905`);
  - the local SCMDs `GET /architect/packages[/{id}/{version}]` (`:11923`), answered before any
    SY.admin action and not recorded (`handle_scmd`, `:11835`);
  - the SCMDs of the three actions (`:14617`–`:14672`), recorded as changes
    (`is_mutating_admin_action`, `:12688`);
  - the prompt's text and the SCMD help's (`:173`, `:11911`–`:11914`).
- **SY.deploy** (`src/bin/sy_deploy/`):
  - the catalog as copies and publications (`store.rs:1`–`:7`), refreshed with three versions
    kept and those in use (`service.rs:558`);
  - `CATALOG_NOT_READY` (`service.rs:75`, `:909`);
  - `cd_publish` marking a version published again (`:2494`), `cd_unpublish` (`:2515`) and
    `cd_delete_source` (`:2574`);
  - the order's insert checking its version again under the lock (`:1144`–`:1160`);
  - `source_of` (`:743`) for `run_deploy` (`runner.rs:373`, `:648`, `:694`);
  - the removal from the record (`runner.rs:1004`).
- **SY.admin** (`src/bin/sy_admin.rs`):
  - the three actions' rows (`:6353`–`:6375`) and Archi's mesh access (`:6590`–`:6597`);
  - their HTTP routes (`:13756`–`:13790`), checks (`:16495`–`:16630`) and help (`:18117`,
    `:18389`–`:18391`);
  - the registry, 33 (`:5500`).
- **The library** (`src/solution_package.rs`): the check (`:708`), the versions kept (`:1985`),
  the shipped packages' test (`:2981`).
- **8.x:**
  - the .deb ships `plain-ed` 4 alone;
  - Archi's own store is empty;
  - SY.deploy keeps `plain-ed` 4's copy, which the standing test ED's record pins.

## 5. The details (the operator's OK, 2026-12-04)

- **P1, the withdrawals' file:** `state/packages/withdrawn.json`,
  `{"withdrawn": [{"id", "version", "by", "at_ms"}]}`.
  - Written whole (a temporary file, then renamed), by Archi alone.
  - A withdrawal of a version no store holds is refused. A line whose version no store holds any
    more goes at Archi's next write.
  - A file that does not read makes SY.deploy offer nothing, with an ERROR. It fails closed,
    never open: open would bring back what was withdrawn.
- **P2, the operator's SCMDs,** answered by Archi and recorded in the chat's operations table as
  every SCMD change; never the AI's:
  - `POST /architect/packages/{id}/{version}/withdraw`;
  - `POST /architect/packages/{id}/{version}/offer`, to offer a withdrawn version again;
  - `DELETE /architect/packages/{id}/{version}`, one of Archi's releases. A shipped one is
    refused: withdraw it.

  The SCMDs of the three SY.admin actions go, and `POST /cd/packages` with them: a package comes in
  only by a release or with the .deb (stage 3 §11 call 3).
- **P3, deleting a version a deployment runs:** allowed. The deployment runs on its copy, so
  `SOURCE_IN_USE` goes.
- **P4, three versions** (the operator's rule of 2026-11-26: *"3, not more than 5"*):
  - Archi's store keeps three versions of each package.
  - The release of a fourth removes the oldest, and its CONFIRM says so.
  - The .deb's store holds what the .deb ships.
- **P5, 8.x's transition:** no code for the old layout. After the deploy, SY.deploy's `published/`
  is removed by hand and recorded; the standing ED's copy stays as its own.
- **P6, a package's size:** the library's 128 KiB (`PACKAGE_MAX_BYTES`). Archi's bound by the
  message's frame goes, since no message carries a package any more.

## 6. The parts

One branch, `coa/one-store`, with a commit and CI per part; then one release and its gate.

1. **The library:**
   - the stores' reader, the withdrawals' file (read and write), the paths;
   - tests over temporary stores: a version dropped, one withdrawn, one that does not read, one
     changed.
2. **SY.deploy:**
   - the catalog from the reader;
   - the copy at the order, and its end;
   - the three actions and `CATALOG_NOT_READY` out;
   - its tests moved from publishing to stores.
3. **Archi:**
   - the listing from the reader, and the release's check at staging;
   - the three SCMDs (P2), and P4;
   - the publish loop and its record out;
   - the status, the prompt's text and the SCMD help's.
4. **SY.admin and Cloud's side:**
   - the three actions out, and the registry at 34;
   - SY.cloud's test of them, and the SDK's text of `cd_deploy`.
5. **The docs:**
   - the pages of SY.deploy, SY.admin and SY.architect, and Archi's handbook (§4.4.7);
   - Cloud's contract, §9 included;
   - stage 2 §3.3 and stage 3 §3, each marked replaced by this doc;
   - the .deb's and the factory reset's texts, and FINDINGS A-427.

## 7. The gate on 8.x

- **The catalog from the files:** `cd_catalog` through Cloud's door lists `plain-ed` 4, with its
  copy's hash. Archi's listing says it is offered.
- **A-427's proof:**
  1. Withdraw `plain-ed` 4 (SCMD).
  2. The door's `cd_catalog` leaves it out, and a `cd_deploy` of it answers `SOURCE_NOT_FOUND`.
  3. Restart SY.architect, then SY.deploy: it is still withdrawn.
  4. Offer it again: it is listed.
- **Delete a shipped version:** refused.
- **The standing ED:** active through it all, on its copy.
- **An ED born and removed** (`cd_deploy`, `cd_remove`, `cd_forget`): the copy stays, since the
  standing ED's record names it.
- **What it costs:** each step timed; no model call (SCMDs and the door only). A release through
  Archi's chat, if the operator wants one in the gate, takes Archi's model calls.

## 8. Withdrawn ideas

- **Archi publishes each version once,** its record on disk. It stops the withdrawal's return, but
  keeps two catalogs, and the cleanup by hand of what the .deb drops.
- **SY.deploy remembers a withdrawal and a deletion** (marks). It covers every path, but:
  - the marks stay forever;
  - an "offer it again" must tell the CI's resend from the operator's;
  - Archi is refused at each start.
- **A withdrawal removes Archi's file** (A-427's first idea). It is of no use for the .deb's
  packages, which Archi never writes, nor for a withdrawal, whose version must stay.

## 9. As built

Settled while building, within §5:

- **A release's kinds:** `executive`, `capability` and `infrastructure`. A `connection` ships with
  Fluxbee alone, with its channel IO (stage 3 §1).
- **P4 at the staging:** a release older than the three versions kept is refused before any
  CONFIRM (`VERSION_TOO_OLD`, now Archi's): its CONFIRM would remove it at once. The staged message
  of a fourth names the oldest its CONFIRM removes.
- **P1 at a release:** the withdrawals of versions no store holds go before each release, so a
  release of an id and version once withdrawn and deleted is never withdrawn by the old line. A
  release is refused while the withdrawals' file does not read (`WITHDRAWALS_UNREADABLE`).
- **An order already checked** when a withdrawal or a deletion comes is taken, on the copy it
  read: the copy is written at the order, and the deployment runs on it.
- **The operator's SCMDs** answer `payload` `{id, version, changed, message, package}`, and are
  recorded as `architect_package_withdraw`, `architect_package_offer` and
  `architect_package_delete`.

**Open, for the operator:** one of Archi's versions deleted, then released again under the same
id and version with another content, while a deployment's copy holds the old one. SY.deploy
leaves the new one out of its catalog (§3.4, with an ERROR), while Archi's listing shows it as
offered.
