# The Digital Executive v1: Fluxbee Cloud's two asks (2026-12-03)

**Status: design, 2026-12-03, consolidated from the talk of the same day and decided by the operator
point by point.** What is marked *proposed* is a detail for the operator's review before any code.
The settings release (§1, §3) was agreed with the operator the same day and is built part by part.
**Built:** its parts 1 to 3, SY.identity's settings mode and zone check, the edit through SY.admin,
SY.cloud's `set_ed_settings` and Archi (§1.4), and ai.generic reading its person's document (§1.3).

Fluxbee Cloud asked for two things:

1. **To edit an ED's information.** Today nothing changes an ED after its birth: what it was born
   with is fixed, since the deployment it was born with cannot be removed alone
   (`DEPLOYMENT_NOT_REMOVABLE`).
2. **To add a connection before its credential.** Today the order fails with `CREDENTIAL_MISSING`,
   and a mailbox is tried when it is added. This clashes with adding a capability first and its
   connections' credentials later: a WhatsApp token from Meta can take days, and a connector's API
   key may be in someone else's hands.

The first is answered in §1, the second in §2. Neither touches the IO skeleton's design, except
one point of its control plane (§2.6), which goes into
[its stage 2](io/io-skeleton-v1-stage-2.md).

## 1. The ED's settings live in identity

**Decided (the operator, 2026-12-03):**

- **Only what is not identity:** *"solo es cambiar algunas cosas, no todo… zona horaria, y lenguaje
  tal vez… no identidad"*.
- **It lives in identity, not in something new:** *"si no están en identity no existen, la idea es
  que viva todo ahí… imaginaba info guardada del ED como parte de la info de identity, no algo
  nuevo"*. The deployment's record must not end up saying something else than identity.
- **A field comes with software:** *"si el campo no existe se debe agregar si se necesita por
  cambio de software, no en otro momento"*.
- **Languages: the default only:** *"dejá idioma por defecto"*.
- **The complex layers stay out for now:** *"para lo más complejo por ahora no lo pensábamos meter
  en identity porque es más grande que la capacidad de la memoria, crecería mucho, capas de roles,
  estructura, etc."* Later the operator will see whether some of it moves to layer 1, or the other
  way (§4).

### 1.1 What the code does today (read 2026-12-03)

- **The person's document is the ED's main layer in identity**
  ([stage 2 §1.2](digital-executive-v1-stage-2.md)). It holds:
  - the ED's names and short id;
  - `personality`: its asset's hash and the settings (`timezone`, `country_code`, `region_code`,
    `primary_language`, `additional_languages`).

  `set_person_document` writes a new version of it, for SY.deploy, the operator and Archi. The
  motherbee writes its file in the people folder, the workers receive it, and the identity SHM
  names its hash.
- **Cloud already reads the ED from it:** `cd_tree` carries each ED's document.
- **The conscious does not read it.** It takes its zone and languages from its personality asset,
  which its definition names.
  - So the same settings are in three places: the deployment's blanks, the document and the asset.
  - A document edited today would change what Cloud shows, not what the ED does.
- **SY.deploy puts its own version of the document back.** It re-sends the document whenever the
  SHM's hash differs from the one its blanks give (`push_person`). It does so only while the
  founding deployment runs: at the birth, or when a failed one resumes. An `active` deployment
  never runs again, but such a run after an edit would undo the edit.
- **The three live EDs on 8.x** carry `timezone`, `country_code` and `primary_language` in their
  documents. None carries `additional_languages`.

### 1.2 The settings

- **Which:** the fields of `personality` the system uses:
  - `timezone`, an IANA name;
  - `country_code`, the country where the ED works (a nationality is the persona's, in its
    biography);
  - `region_code`, optional;
  - `primary_language`, the language the ED speaks by default;
  - `deals_with`, optional, since 0.1.192: what the ED deals with
    ([notes §64](digital-executive-v1.md)), one paragraph of at most 1,024 bytes.
- **Identity, never changed this way:** the display name, the company, the email and the short id;
  and the persona: its description, biography and narrative.
- **Languages: the default only.** `additional_languages` leaves the plain ED: its blank, its
  document and its asset.
  - The model answers in the language it is written in. What the ED needs is its default.
  - This also closes A-423 for the ED: its string list is what ai.generic refused.
  - An agent Archi makes keeps its personality's `{code, level}` list, as today.
- **A new setting** comes with the software change that needs it, and that change fills it in for
  the EDs already born.

### 1.3 One place for each datum

- **After the birth, the document is the truth.** Cloud reads it (`cd_tree`, as today).
- **SY.deploy writes the document at the birth only,** when the person has none. A run of the
  founding deployment no longer compares the hash, so an edit is never undone. The deployment's
  blanks stay what the birth was ordered with: its history, never the ED's state.
- **The ED reads its settings from its person's document.**
  - The conscious already reads its own ILK's entry every 10 s, to confirm the person it speaks as
    (`speaks_as`). With the person confirmed, it also reads that person's entry and its document's
    hash.
  - When the hash changes, it reads the file, `<blob>/people/person-<uuid>_<hash16>.json`, the way it
    reads agent assets: no link followed, at most 64 KiB. Then it takes the settings, hands its zone
    over again and composes its prompt again. Live, with no restart.
  - A file that has not arrived yet (A-338): it keeps what it has and reads again at the next poll.
  - With no person confirmed, it behaves as without one, as today.
- **The asset keeps who the ED is:** its name, description, biography and narrative.
  - The plain ED's next version stops writing the settings into the asset *(proposed: plain-ed 4)*.
  - An agent that speaks as no person, such as one Archi makes, keeps its settings in its asset, as
    today. The source depends on the kind of agent; nothing overrides one datum with another.
- **The prompt** shows the settings as today, and names the language as the default:
  `Default language: es`.

### 1.4 The edit

- **One identity action, with a narrow mode.** `set_person_document` takes exactly one
  of:
  - `document`: the whole document, as today. For SY.deploy at the birth, the operator and Archi.
  - `settings`: only the fields of §1.2. SY.identity writes a new version with those fields changed
    and every other field as it was. It does so in one step on the primary, so two edits never lose
    each other.
- **Who:**
  - Cloud, through SY.cloud: a relayed op, `set_ed_settings`, as `update_tenant` is. It takes the
    `settings` mode only, and only for an ED of the tenant Cloud claims.
  - Archi and the operator.
- **Checked:**
  - The person has a document, so it is an ED that was born.
  - The zone is an IANA name. A document that names another is refused with `INVALID_REQUEST`, the
    document check's code, whatever writes it.
  - At the birth too, the plain ED's blank answers `BLANK_INVALID` for such a zone. Today a typo
    leaves the ED in UTC, with only a WARN in its log.
  - Old names still pass: two live EDs use `America/Buenos_Aires`, a link in the zone database.
- **What the ED does with it:**
  - It takes the change within 10 s, once the file has reached its hive.
  - Its pending tasks keep their instants. They already show in the ED's current zone, naming it.
  - Its memory does not change.

**Built (2026-12-03), the release's part 1: SY.identity.** `ILK_SET_DOCUMENT` takes exactly one of
`document` and `settings`. The settings are an object of at least one of `timezone`,
`country_code`, `region_code` and `primary_language`, nothing else, each text of at most 64 bytes,
not empty, with no control character (the blank's rule); `region_code: null` removes it. They are
written into the `personality` of the document the person holds, every other field as it was, and
the result is checked as a whole document. A person with no document yet, or whose document has no
`personality`, answers `INVALID_REQUEST`. Every document's `personality.timezone` is checked with
the conscious's own reading (`EdZone::is_iana_name` in the AI SDK, which the core already used: no
new dependency): the IANA database's spelling, its case, no white space around it; an old name kept
as a link, such as `America/Buenos_Aires`, passes. Identity's spec
([sy-identity](nodes/sy-identity.md), [the reference](reference/identity.md) §2.10) says it.

**Built (2026-12-03), part 2: SY.admin, SY.cloud, the SDK and Archi.** SY.admin's
`set_person_document` takes exactly one of `document` and `settings`, each an object (a `null` one
is absent), and sends it to SY.identity as it came. SY.cloud's `set_ed_settings` takes
`params.ilk_id` and `params.settings` alone, with the tenant Cloud claims, and relays them as that
action's settings mode, in the SDK's one list of Cloud's ops and exposed actions. Cloud's path has
SY.admin's three checks: the door's name for an exposed action; the content (the claimed tenant,
never the root one, and `ilk_id` and `settings` alone, never a document: `UNAUTHORIZED`); and,
read from identity's shared memory, an ED of that tenant (a virtual person charged to it), which
any other ILK is not: `ILK_NOT_FOUND`, as one that does not exist, so Cloud never learns of
another tenant's ED. A memory that cannot be read answers `IDENTITY_UNAVAILABLE`, retryable. The
tenant is checked in SY.admin and never sent to SY.identity, which stays the same for every
caller. Archi needed no code: its SCMD passes the body as it is, and its handbook names the
settings mode. Cloud's contract ([io-cloud-api](io-cloud-api.md) §5.9) has the op's section.

**Built (2026-12-03), part 3: ai.generic.** Its definition poll (every 10 s) takes the person the
AI runtime confirms the conscious speaks as, reads that person's `document_hash` from identity's
shared memory, and reads `<blob>/people/person-<uuid>_<hash16>.json` as it reads an agent asset: no
link followed, at most 64 KiB, and only if its SHA-256 starts with those 16 hex. Its settings are
that document's `personality` fields; with no person confirmed, or a person with no document yet,
its personality asset's `system_fields`, now optional (an asset that has them is checked as
before). One source, never mixed field by field. The document's hash is part of what the poll
compares, so a new document composes the prompt again and hands the zone over again at the next
poll, with no restart. A document not there yet, an identity memory that cannot be read, or a file
whose bytes are not its name's: the definition stays, `definition.last_poll_error` says why, the
poll logs a WARN, and the next poll tries again; before its first definition, the agent composes
one without the settings. With no settings, no zone is handed and none is said missing: the store
dates in UTC. The prompt says `Default language: es` from either source, and `Additional languages`
only from an asset's. `CONFIG_GET` shows `definition.settings_source` (`document` or `asset`) and
`definition.person_document_hash` ([ai.generic's README](../nodes/ai/ai-generic/README.md#its-settings)).

**Built (2026-12-07), a fifth setting, `deals_with`** (notes §64, live in 0.1.192): what the ED deals
with, in one paragraph. Its rule is its peers': text, not empty, with no control character, at most
1,024 bytes; `null` removes it, as the region. It is optional in the blank, and `plain-ed` 5 writes it
into the document; an ED of `plain-ed` 4 takes it with `set_ed_settings`. The conscious reads it with
the others, from the document alone, and its prompt says it with what to do about the rest: in a
message others got too, leave it to them (`no_answer`), or answer only its part; asked alone, say in one
line that it does not deal with it. What its capabilities do and the reminders people ask it for are its
own too. With no `deals_with`, the ED answers as before. `plain-ed` 5's role and handbook no longer ask
it to answer what is not its own.

**Example.** Laura, an ED, moves to Madrid. Cloud sends `set_ed_settings` with Laura's ILK and
`{"timezone": "Europe/Madrid", "country_code": "ES"}`.
1. Identity writes the second version of her document.
2. Within seconds her conscious reads it, and her prompt names Europe/Madrid. When Juan asks for
   "tomorrow at 9", it is Madrid's 9.
3. A task she set earlier for Friday 09:00 (America/Argentina/Buenos_Aires) now shows as Friday
   13:00 (Europe/Madrid): the same instant.
4. Cloud's tree shows the new values.

## 2. A connection that waits for its credential (B)

**Decided (the operator, 2026-12-03):** B.
- A connection may be ordered before its credential.
- A connection that does not connect stays, with its state.
- A connection is edited by a version, its address excepted (§2.5). B said it was not; the
  operator, 2026-12-05: *"esto de no editar una conexión tampoco puede quedar escrito en piedra"*.
- The key is a matter between the node and the vault (§2.3).

### 2.1 What the code does today (read 2026-12-03)

- **`cd_deploy` checks each credential its blanks name** in the tenant's vault, before anything is
  recorded: `CREDENTIAL_MISSING` (409). It also guards each key's assignment: a key goes to one
  node, so it refuses with `CREDENTIAL_IN_USE`.
- **A connection's steps:**
  1. Its IO is launched.
  2. The key is assigned to the IO (`vault_assign`). SY.vault refuses that for a key it does not
     hold.
  3. `check_connection` waits up to 90 s for `connected`.

  An `auth_failed`, an `untrusted_certificate`, an `unreachable`, or no answer retires the IO and
  fails the deployment with `CONNECTION_FAILED`. Such a deployment never resumes: the order goes
  again under a new request key.
- **The IO skeleton contradicts itself.** At boot, a credential SY.vault does not hold waits for
  SY.vault's notice. `CONFIG_SET` refuses the same config (`missing_secret`).
- **SY.vault broadcasts each change** (`VAULT_SECRET_CHANGED`) to every node but the DMZ's.
- **Who reads a key is SY.vault's call:**
  - its owner;
  - the nodes it is assigned to;
  - when it names neither, every node of its tenant: a general key.

  A put that names no nodes keeps the ones the key had.
- **So today a connection's credential is general for a while.** Cloud stores it before its order,
  when the IO does not exist yet. Until the order assigns the key, every node of the tenant may read
  it, and forever if no order comes (A-424).
- **The skeleton's node reads its credentials again** on SY.vault's notice, after a router
  reconnect, and every 15 minutes.
- **Since 0.1.179 Fluxbee ships no connection.** io.email.imap (named io.imap until 2026-12-05) brings its own (`email-imap`), and
  WhatsApp's will come with its IO.

### 2.2 The order

- **Taken without its credential:** a credential the connection's IO reads no longer answers
  `CREDENTIAL_MISSING`, at the order, an upgrade or a going back. SY.deploy assigns it as today,
  which reserves it (§2.3).
- **Only a connection's** (decided, 2026-12-05): its IO, built on the skeleton, waits for its key
  (`waiting_credential`). A node of another package does not wait, so a key of its (an AI's or a
  WF's) still answers `CREDENTIAL_MISSING`.
- **`CREDENTIAL_IN_USE` stays:** a key goes to one node.
- **The tenant's general AI key is not a connection's:** `AI_KEY_MISSING` stays.
- **Cloud's flow:** one order, then the credentials, until the connection connects.

### 2.3 The key: between the node and the vault

**Decided (the operator, 2026-12-03):** SY.deploy launches a node with its key and does nothing
more with it. The key is either the node's own (assigned to it) or the tenant's general one:
*"después es un tema entre el nodo y el vault"*. SY.deploy never waits for a key, and never follows
one.

- **An assignment may come before its value** (in SY.vault; decided, the operator, 2026-12-05):
  1. SY.deploy's `vault_assign`, at the node's launch as today, reserves the key for the node, with
     no value yet.
  2. Cloud's `put_token` gives the key its value and keeps the assignment: a put that names no nodes
     keeps them, as today.
  3. SY.vault's notice wakes the node, which also reads again every 15 minutes.
- **A reserved key** (decided, 2026-12-05):
  - carries its `resource_type`, the one the package's credential names, and a put of another type
    is refused;
  - reads as having no value, so the node waits (`missing_secret`,
    [the skeleton's stage 2](io/io-skeleton-v1-stage-2.md) §6);
  - shows in `list_tokens` with `has_value: false`, so Cloud sees what is missing;
  - is deleted as any secret is: by Cloud, or with its tenant.
- **Never general.** With the order first, a connection's credential is never readable by the
  tenant's other nodes (A-424). Cloud may still store a credential first: the order then assigns it,
  as today.

### 2.4 The connection's state, never a retire

- **The IO reports `extensions.connection.state`:** `waiting_credential` (built in [the skeleton's stage 2](io/io-skeleton-v1-stage-2.md) §6),
  `connecting`, `connected`, `auth_failed`, `untrusted_certificate` or `unreachable`.
- **`check_connection` waits for the first state that is not `connecting`,** up to 90 s, and writes
  it into the record. The deployment goes `active` whatever the state said (decided, 2026-12-05).
- **It runs at every run that gives the connection's IO a new config:** the birth, an upgrade, a
  going back (§2.5; decided, 2026-12-05, A-429).
- **No state retires the IO.** `CONNECTION_FAILED` and its "never resumes" go away.
- **How each state heals:**
  - `waiting_credential`: Cloud's `put_token`.
  - `auth_failed`: another `put_token` on the same key. The IO reads it again and connects by
    itself.
  - `unreachable`: the IO keeps trying, so a passing outage heals alone. Today an outage during the
    check at the creation retires the connection.
  - `untrusted_certificate`, or a wrong host or port: an upgrade with the right blanks (§2.5). Or
    `cd_remove` and the connection added again: its IO comes back with the same identity in 4 to
    10 s (0.1.170).
- **Cloud follows the state** in each node's status (`cd_get`, `cd_tree`), which always shows what
  is missing.

### 2.5 The edit of a connection

**Decided (the operator, 2026-12-05):** *"esto de no editar una conexión tampoco puede quedar
escrito en piedra"*. A connection is edited by a version, as SY.deploy already allows.

- **A password** changes in place: `put_token` on the same key.
- **The rest of its blanks** (its hosts, ports, security, user, pinned certificate, the key's name)
  change with `cd_upgrade`, to the version it runs or another. Its IO takes the new config live.
- **Every run that gives the connection's IO a new config checks the connection** (the birth, an
  upgrade, a going back), and records its state as the birth does, never failing the run (§2.4).
  Today only the birth checks it (A-429).
- **Its address is kept:** a version that changes it answers `BLANK_INVALID`, as one that changes
  an executive's person does.
  - The skeleton registers its address on the ED once
    ([the IO spec, row 10](io/io-skeleton-v1.md)), and identity has no request that removes a
    channel, so the old address would stay on the ED.
  - A new address is a new connection: `cd_remove`, and the connection added again.
  - This follows from that rule of the skeleton, not from a principle: if the rule changes, so does
    this.
- **Removing and adding again** stays Cloud's simple way, no longer the only one.
- **The mail a connection takes** (io.email.imap's talk, B3; decided by the operator,
  2026-12-05): from its own creation (`take_since`, the deployment's `created_at`).
  - A connection that waited days for its credential takes the mail since its order. The ED sees
    each mail's date.
  - The mail that arrived while a connection was removed is not taken by the one added again. With
    the edit, removing is how Cloud turns an ED's mail off, and taking the gap would hand the ED a
    pause's whole mail, each one a model turn. (This replaces "it continues from the last mail it
    took", written when removing was the only way to change a host.)
  - **To move a mailbox to another server with its history,** the connection is removed and added
    again. An edit that moves it would take that history again since `take_since`, as the marks of
    what it took stay behind on the old server.

### 2.6 The skeleton's part

`CONFIG_SET` takes a config whose credential SY.vault does not hold, and waits for it as at boot.
Its status says `waiting_credential` meanwhile. This goes into
[the skeleton's stage 2](io/io-skeleton-v1-stage-2.md) §6.

## 3. How it ships *(proposed)*

- **The ED's settings (§1): a release of their own, before io.email.imap.** It touches:
  - SY.identity: the `settings` mode and the IANA check;
  - SY.admin and SY.cloud: the op;
  - SY.deploy: the document at the birth only, and the blank's IANA check;
  - the personality asset's builder (`src/agent_assets.rs`): it accepts an asset without settings,
    while Archi's tool still asks for them;
  - ai.generic: it reads the person's document, and takes an asset without settings;
  - plain-ed 4.

  ai.generic and plain-ed 4 go in the same release: until the former changes, it refuses an asset
  without settings.

  **Agreed with the operator (2026-12-03),** in five parts, each built on its own and checked by
  CI: (1) SY.identity; (2) SY.admin, SY.cloud, the SDK and Archi; (3) ai.generic; (4) SY.deploy,
  the blank, the builder and plain-ed 4; (5) the docs. **A clean cut** (*"corte limpio, borra
  todo"*): plain-ed 3 leaves the repo and is withdrawn after the deploy, and `additional_languages`
  leaves the blank, the document, the asset and Cloud's contract, with no transition. Cloud's team
  hears of both changes (version 4, no `additional_languages`) before the deploy. The EDs born
  before keep running as they are.

  Its gate on 8.x:
  1. A plain-ed 4 ED is born in the lab's test tenant. Its definition composes whole, and its zone
     comes from its document. It stays until io.email.imap's gate, which gives it its email connection,
     and is removed after it (`cd_remove` with its `grouping_id`).
  2. The standing test ED's zone is changed through Cloud's door. Its conscious takes the zone
     within about 10 s, with no restart.
  3. A task set before the edit shows in the new zone, the same instant: a turn through a
     throwaway mesh client (3 or 4 model calls).
  4. The tree shows the change.
  5. A zone that is not IANA is refused, both at the birth (`BLANK_INVALID`, nothing recorded) and
     at the edit (`INVALID_REQUEST`). Cloud's door refuses the document mode and another tenant's
     ED.
  6. The test ED's zone goes back.
- **B (§2.2 to §2.5): with io.email.imap's first release,** since its `email-imap` package is the first
  connection since 0.1.179. It touches:
  - SY.vault: the reservation;
  - SY.deploy: no `CREDENTIAL_MISSING` for a connection's credential, the new `check_connection`
    at every run that gives a connection's IO a new config, and a connection's address kept;
  - Cloud's contract: `list_tokens`' `has_value`, the connection's states, and its edit.

  Its gate:
  1. A connection is ordered before its credential. `list_tokens` shows its key with no value, and
     the IO says `waiting_credential`.
  2. The credential arrives and the connection connects.
  3. A wrong password, then its fix.
  4. An upgrade to a port where nothing answers ends `active` and records `unreachable`; one back
     records `connected`. One that changes the address is refused (`BLANK_INVALID`).
- **The skeleton's part (§2.6):** with its stage 2, by CI.
- **Cloud's contract** ([docs/io-cloud-api.md](io-cloud-api.md)) changes with each release, and
  Cloud's team gets it with that release:
  - the new op;
  - the blank without `additional_languages`;
  - `BLANK_INVALID` for a zone;
  - B's states, and the edit of a connection (`BLANK_INVALID` for its address).

## 4. Later

- **The profile** (stage 5: position, boss, responsibilities), with the operator's call that the
  complex layers (roles, structure) stay out of identity for now. A fact for that talk: the
  document is a file of at most 64 KiB in the people folder, and the identity SHM carries only its
  hash.
- **Layer 1 and layer 2:** which data moves where.
- **Layer 1, published, with no synchronization** (the internet identity's stage; agreed with the
  operator, 2026-12-03).
  - Layer 1 lives in the same document, under its `public` key, reserved and empty today.
  - Whoever writes the document writes its public JSON in the same step. When a new version changes
    layer 1, identity generates the DID document, and later the card, where the edge serves them.
    The people folder never reaches the edge.
  - One writer, one moment: nothing watches for changes, SY.deploy included.
  - Still open for that stage: which node serves the files behind the edge, and the DID's signatures
    and keys.
- **Any other node that reads a credential** a blank names follows B's rule; the skeleton's IOs are
  the first.
