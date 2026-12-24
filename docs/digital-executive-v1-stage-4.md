# The Digital Executive v1, stage 4: the ED's email

> **Replaced in part (the operator's decisions of 2026-12-19; not built yet):** §1.2 and §1.3 (the address an
> IO carries for its ED as a channel, and the sender looked up in four steps) and §3.4 and §3.5 (a message
> that carries its `entrypoint` and its `reply_target`). See [the ICH and a person's
> identifiers](ich-and-identifiers-v1.md) §3.2, §5, §6 and §10.

**Status:** the build design, 2026-11-28 (§2.3's birth replaced from 0.1.180, notes §61), consolidated from the identity talk of the same day
([notes](digital-executive-v1.md) §41–§52), reviewed and decided by the operator (§12). **Built and live:** 4B in 0.1.165, 4A in 0.1.166,
4C in 0.1.167, 4D in 0.1.168, each release's gate passed (lab/DEPLOYMENTS.md). 4E, Google, is on hold
(the operator, 2026-12-07; [io.email.imap v1](io/io-email-imap-v1.md) §18).

**Since then:** on 2026-12-01 4C's mail family crate and `io.imap` were set aside in `TOMIGRATE/`
with every channel IO; the mail is written again on the IO skeleton as `io.email.imap`, from its own
talk. By the IO spec's R8 (2026-12-05) Google's node is `io.email.gmail` and its package
`email-gmail` ([notes](digital-executive-v1.md) §63). From 0.1.189 a connection's check records
its IO's state and fails nothing: `CONNECTION_FAILED` and its retire (§2.3, §2.4) are gone, and a
connection's own credential may come after its order ([io.email.imap v1](io/io-email-imap-v1.md)
§4).

**What it builds:**

- **The ED's addresses in identity:** unique in the installation; the email that identifies the ED,
  from its birth; a sender looked up in order (an ED, a Cloud login, a known contact, someone new).
- **Connections:** a package kind whose blanks are the sheet Cloud draws its form from; one
  instance per credential, deployed on its own and serving an ED; the IO first, then the ED.
- **The mail:** a mail family crate and the `io.imap` node; copies and machines' mails reach the ED
  as context, with no model run.
- **A mail server of the lab's own,** for the gates.
- **Google's mail** (`io.google.email`), once Cloud's credentials are in the vault.

**What it leaves out** (§11): the ED's own memory, a second mailbox per ED, Microsoft, sending
attachments, WhatsApp's own address in identity, moving a connection to another ED, the profile
(stage 3 placed it here; it moves to stage 5), and the ED's capabilities in identity (the identity
talk's point 2).

**What it leaves working:** every node and path of today. The EDs of stages 2 and 3 keep running on
plain-ed's version 1 until they are removed.

---

## 0. What the code says (read on 2026-11-28)

**Identity** (`src/bin/sy_identity.rs`, `src/bin/sy_admin.rs`):

- `ILK_CREATE_VIRTUAL` takes `{tenant_id, display_name, company_name?, ilk_id?}` and nothing else,
  only from `SY.admin@motherbee`, on the primary. An ED is born with no channel (484–493,
  1581–1599). SY.admin's `create_virtual_person` refuses any other field (sy_admin 25655–25698).
- A channel's key is its type, address and scope, lowercased. The scope is the tenant; only Fluxbee
  Cloud's relay may name the installation's scope (the root tenant's id), and only for a `cloud`
  account (8735–8745, 8842–8866). `ILK_PROVISION` answers the key's holder, whatever its tenant, or
  makes a temporary person (1370–1446).
- `ILK_ADD_CHANNEL` from an IO takes the target's tenant as the scope, and checks nothing of the
  caller beyond its prefix. A virtual person takes plain channels; only merges are refused
  (1915–2011).
- A Cloud account is a `cloud` channel whose address is the email, in the installation's scope. No
  code compares an `email` channel with it. `identification.email` is a person's vouched email,
  unique within its tenant, and a registration with an ED's email answers `ILK_VIRTUAL`
  (1143–1159, 1768–1781).
- A node's ILK is found by its `identification.node_name` (1650–1656).
- Identity's shared memory holds each ILK's channels, with their scope and the IO that owns each,
  indexed by type, address and scope. The SDK reads it without asking identity
  (`src/shm/mod.rs` 466–489; `crates/fluxbee_sdk/src/identity.rs` 487–527).

**The IO nodes** (`nodes/io`):

- An IO's person (`io.person_ilk`) is confirmed in the shared memory every 10 s. Until then its
  messages go out with no `dst_ilk`; nothing is refused (`common/src/person_assignment.rs`).
- io.wapp carries what it needs to answer in `meta.context.io.reply_target`, and the AI's reply
  keeps it (`common/src/io_context.rs` 585–624; `crates/fluxbee_ai_sdk/src/message.rs` 108–125).
- An IO's credential is a `vault_ref` key, re-read every 60 s and on `VAULT_SECRET_CHANGED`. SY.vault
  sends that notice on an assignment too (`io-wapp/src/main.rs` 1426–1453; `src/bin/sy_vault.rs`,
  `handle_assign`).
- A node reports its state through the SDK's builder plus extensions of its own
  (`crates/fluxbee_sdk/src/managed_control_plane.rs` 354–367; io.wapp adds `person_ilk`).
- Files become blob refs through `BlobToolkit`. text/v1 takes up to 8 attachments of 20 MiB each,
  40 MiB in all, of a few types (`common/src/text_v1_blob.rs` 8–42).

**The AI** (`crates/fluxbee_ai_sdk`, `nodes/ai/ai-generic`):

- ai.generic answers every message that has a thread. No message is taken and left unanswered,
  except a tap's copy, which cognition never sees (`runtime.rs` 947–954).
- The router copies to cognition every message delivered to an agent with a thread, answered or not
  (`src/router/mod.rs` 7921–7979).

**SY.deploy** (`src/solution_package.rs`, `src/bin/sy_deploy/`):

- The kinds are `executive`, `capability` and `infrastructure`, each with its work roles. An
  executive founds a new ED grouping; a capability of one ED goes into that grouping as a
  deployment of its own (`solution_package.rs` 102–156, 454–462).
- plain-ed carries its io.wapp, its WhatsApp blank, and a document that lists the channel
  (`packaging/solutions/plain-ed/1.json`, since removed).
- An executive's steps: the ED's ILK, its document, then each node (assets, `run_node`, works_for,
  definition), then the vault, all journaled and converged on a retry or a restart (`steps.rs`
  171–366, `runner.rs` 203–346).
- `NUMBER_TAKEN` compares WhatsApp numbers with SY.deploy's own records only (`service.rs`
  913–928).

---

## 1. The ED's addresses in identity (4A)

### 1.1 The email that identifies the ED

- **`ILK_CREATE_VIRTUAL` takes `email`.** The verb keeps it optional; SY.deploy always sends it
  (§2.3). Identity checks its shape, and that no other ILK holds it in any of these forms; otherwise
  it answers `ADDRESS_TAKEN`:
  - an ED's address;
  - a Cloud login;
  - a vouched email (`identification.email`) in any tenant;
  - an `email` channel in any tenant.
- **Identity keeps it twice:** as the ED's `email` channel in the installation's scope, with no IO
  as its owner yet, and as its `identification.email`, so the registration rules that already guard
  a vouched email guard this one too. The idempotent answer compares the email as well.
- **SY.admin's `create_virtual_person` passes `email`.**

### 1.2 An address an IO carries for its ED

- **`ILK_ADD_CHANNEL` from an IO that works for the target ED** puts the channel in the
  installation's scope. Identity finds the caller's own ILK by its node name, and requires
  `works_for` = the ED and `work_role` = `channel`.
- **If the ED already holds that key** (its identifying email), the IO takes it over as its owner
  (its node name and its channel id). No second record is made.
- **Any other IO that adds a channel to an ED** gets `NOT_ITS_CHANNEL`: an ED takes no channel in a
  tenant's scope.
- **The uniqueness checks are §1.1's** (`ADDRESS_TAKEN`).

### 1.3 A sender, looked up in order (`ILK_PROVISION`)

1. The address in the installation's scope: an ED's, of any type.
2. For `email`: a Cloud login (the `cloud` channel with that address).
3. The key in the tenant's scope, as today.
4. For `email`: a person of the tenant whose vouched email (`identification.email`) it is.
5. Otherwise a new temporary person, as today.

A holder found in steps 1, 2 or 4 is answered as it is, with no move between tenants. The IO learns
that the sender is an ED from the shared memory (the virtual flag).

### 1.4 A removed ED keeps its address

A marked ILK still holds its keys (`ILK_DELETED`), so a new ED cannot take that email until it is
purged, which is Fluxbee Cloud's to do.

(Gone in 0.1.225: an ED's removal frees every address it was born with, its person staying
marked with no address, so a new ED takes the email with no purge. The operator, 2026-12-22,
FINDINGS A-535, docs/ed-system-mailbox-v1.md §9. Any other marked ILK keeps its keys as above.)

---

## 2. The connection (4D)

### 2.1 The kind

`connection`: one IO node, in the work role `channel`. It deploys into an ED's grouping as a
deployment of its own (later, into the tenant's, for an infrastructure). Its package adds:

- **`family`:** `email` or `whatsapp`, and more with more IOs.
- **`address`:** the blank that holds the connection's address. A connection whose channel learns
  its address once connected leaves it out (since the Slack IO's stage 1, 2026-12-17): a Slack
  app's bot knows its own user only after its login, so the order holds no address, SY.deploy
  checks none (`ADDRESS_TAKEN` does not apply) and records the connection with `address: null`, and
  the catalog's sheet says `address: null`, so Cloud asks for none. Identity keeps it one ED's when
  the IO registers it (§1.2): a second ED's IO given the same channel is refused there, and its
  channel stops (docs/io/io-skeleton-v1.md row 10, FINDINGS A-512). An `email` always names it.
- **`credential`:** what Cloud asks for and where it goes: `{kind: password | token | oauth,
  resource_type}`, plus the value's `fields` (password and token) or the `provider` and its `scopes`
  (oauth).
- **Its blanks are its sheet.** New types: `email`, `host`, `port`, `choice` (with its `options`)
  and `fingerprint`, besides `value`, `vault_key` and `whatsapp_channel`. Each blank carries its
  description (the help) and whether it is optional.
- **`reports_connection`** (settled in the build, docs/nodes/sy-deploy.md): whether its IO's status
  says its connection's state, which SY.deploy waits for (§2.3). io.wapp keeps no connection of its
  own (Meta calls its webhook) and reports none: the `whatsapp` package says `false`, and its IO is
  not checked.

### 2.2 The credential

Cloud asks for it by its kind and writes it to the tenant's vault with `put_token`, never in the
order. It then fills the blank of type `vault_key` with the key's name. For OAuth, Cloud runs the
provider's login: the refresh token goes in that key, and the app's key (client id and secret) in
one key per installation (§7). As in stage 2, the order carries only key names.

### 2.3 An ED's birth

> **Replaced from 0.1.180** ([notes](digital-executive-v1.md) §61, the operator's call of
> 2026-12-01): an ED is born with its email and no connector, in two orders. The birth is
> `cd_deploy` of `plain-ed` 3, its email a blank of its own (Fluxbee Cloud proves it before the
> order; `ADDRESS_TAKEN` as below), and makes the ED alone; every connection, the email's too, is
> added later as in §2.4. `connections` and `EMAIL_CONNECTION_REQUIRED` are gone. What follows is
> the birth as built in 0.1.168–0.1.179.

`cd_deploy` of an executive carries `connections`, with exactly one of the family `email`
(otherwise `EMAIL_CONNECTION_REQUIRED`). Its address becomes the ED's identifying email. One
grouping holds two deployments, the executive's and the connection's. The steps:

1. **The address is checked first:** in identity's shared memory (an ED's address, a Cloud login)
   and in SY.deploy's own records. A taken address answers `ADDRESS_TAKEN` to Cloud at once. As
   built, the shared memory's `email` channels of every scope count (a person's email in a tenant
   too, which identity refuses as well); what it does not show (a marked ED's email, a vouched
   email) identity refuses at `create_virtual_person`, after the IO ran. Two email connections in
   one birth answer `ONE_EMAIL_PER_ED`.
2. **The connection's IO comes first.** `run_node` with `io.person_ilk` = the ED's ILK, which
   SY.deploy has already minted, and `io.dst_node` = its conscious's name; then its vault key is
   assigned. SY.deploy reads the IO's status until the connection answers:
   - `connected`: it goes on.
   - `auth_failed`, `untrusted_certificate` or `unreachable`: the deployment fails with
     `CONNECTION_FAILED` and the IO's detail (for a certificate: its fingerprint, subject and
     issuer). The IO is retired, and no ED is born. As built, such a deployment never resumes: the
     same order again answers `CONNECTION_FAILED` (422) with its failure, and the order goes again
     under a new request key (§2.6).
   - The wait is bounded (90 s).
   - As built, the check stands while the ED's person is not there: once it is, a retry or a
     restart does not check again.
3. **Then the ED, as today:** `create_virtual_person` with its email, the document, the conscious,
   their works_for and their definitions.
4. **The IO's works_for the ED** (`channel`). Within 10 s the IO confirms its person, registers its
   address (§1.2) and starts taking mail.

### 2.4 A connection added later

WhatsApp is the first one: `cd_deploy` of the connection package into the ED's grouping (`{kind:
ed, id}`), as for a capability of one ED. The IO comes first, then its works_for. (Since 0.1.225
its connection is checked after that relation, not before: its IO says `connected` only once
identity holds its channel, which it writes for the ED it works for. FINDINGS A-537,
docs/nodes/sy-deploy.md.)

In this stage an ED holds one email connection. A second answers `ONE_EMAIL_PER_ED`. An email
connection added again after its removal must carry the ED's email (`ADDRESS_NOT_THE_EDS`). (Both
are gone in 0.1.224: an ED is born with its system mailbox and holds a customer's mailbox per
address, each IO named by its address, docs/ed-system-mailbox-v1.md §8, FINDINGS A-516.) Since
FINDINGS A-373's fix, the same package added again (the mail server changed, for one) takes back
its removed IO's retired ILK, restored before the IO is launched on it, as a removed capability's
nodes do (docs/nodes/sy-deploy.md).

### 2.5 Removal

A connection's `cd_remove` retires its IO; the ED keeps its email in identity. An ED's removal (its
whole grouping) removes its connections first, newest first, as today.

### 2.6 The certificate, pinned

- A connection may carry `tls_fingerprint`.
- An IO that meets a certificate no public authority signed reports that certificate's
  fingerprint.
- Cloud shows it with its subject and issuer. If the user accepts it, Cloud sends the order again
  with the fingerprint, under a new request key.
- The IO then takes that certificate and no other. A check is never turned off.

### 2.7 The document lists no channels

Identity holds an ED's channels, each with the IO that carries it, and the ED's agents read them
from the shared memory. plain-ed's version 2 drops them from the document.

---

## 3. The IO side

### 3.1 `io-common` (4B)

- **`provision::register_own_address(dispatcher, config, person_ilk, channel_type, address)`:** the
  IO's address added to its person with `ILK_ADD_CHANNEL`, once the person is confirmed (§1.2). Its
  channel id is `stable_ich_id(channel_type, address, <the root tenant's id>)`, the same one
  identity mints for the identifying email (§1.1), so the IO's call takes that channel over.
- **`InboundConfig.require_person`,** a mode for the IOs that take nothing until their person is
  confirmed (`io.imap`, `io.google.email`). While the person is unconfirmed, the processor sends
  nothing and answers that it waits, so the IO leaves the item untaken; the IO keeps its connection
  and reports that it waits.
- **The connection's state in the node's status:** a `ConnectionStatus` written as
  `extensions.connection {state: connecting | connected | auth_failed | untrusted_certificate |
  unreachable, detail?, fingerprint?, subject?, issuer?}`, next to `extensions.person_ilk`, through
  the SDK's builder.

### 3.2 `io-mail` (`nodes/io/mail`, the mail family, 4C)

What every mail node shares, whatever carries the mail (docs/io/io-node-scheme-v1.md §4):

- **A received mail** (RFC 5322, MIME) parsed into one shape.
- **Its thread:** the first of `References`, else `In-Reply-To`, else its own `Message-ID`; a
  provider's own thread id when it has one. The thread id is computed from the mailbox and that
  root, so nothing is kept.
- **Its people:** `From` is the interlocutor. `To` and `Cc` go along as addresses, with the names
  that identity's shared memory already holds; no temporary person is made for them.
- **The ED's place in it:** addressed (in `To`), or only a copy (`Cc`, `Bcc`, or a list).
- **The text:** the text part if there is one, else the HTML turned into text. The quoted history
  (the `>` lines, the "On … wrote:" blocks of the usual languages and clients) and a signature
  after `-- ` are cut. A cut that fails leaves the whole text, which is harmless.
- **Attachments to blobs,** within text/v1's bounds and types; the rest are named in the text as
  skipped. The inline images of signatures are skipped.
- **The machines' marks:** `Auto-Submitted` other than `no`; `Precedence` of `bulk`, `junk`, `list`
  or `auto_reply`; `List-Id` or `List-Unsubscribe`; an empty `Return-Path`. A delivery report
  (`multipart/report`) is a bounce.
- **The loop bound:** after 5 answers to one address in one thread within 10 minutes, that
  address's next mails in the thread reach the ED as a notice. It counts in memory only.
  (It is gone since 0.1.229, FINDINGS A-549.)
- **A reply built:** recipients, threading headers, subject, the previous mail quoted below, and
  text plus HTML made from the ED's markdown.

### 3.3 `io.imap` (`nodes/io/io-imap`, 4C)

- **One node per credential,** instanced, its runtime `io.imap`, shipped as a base node.
- **Config:** `io.address`; `imap.{host, port (993), security: tls | starttls}`; `smtp.{host, port
  (465), security}`; `imap.username` (defaults to the address); `imap.auth {type: vault_ref,
  resource_type: imap, key}`, whose value is `{password}`; `tls_fingerprint?`; `poll_seconds` (60);
  and the IO family's `io.dst_node` and `io.person_ilk`.
- **Reading:** IMAP IDLE on the inbox where the server has it, else a poll. The node takes the mails
  without its own keyword (`$FluxbeeDone`), or the unseen ones where the server takes no keywords.
  It marks a mail once the router has taken its message. A crash between the two can repeat one
  mail; nothing else repeats. It reads the inbox only, since the server's filter sends spam to
  Junk.
- **Sending:** SMTP submission with authentication; then a copy in Sent through IMAP `APPEND`,
  marked seen, since a plain server keeps none.
- **Certificates:** the server's name checked against a public authority, or the pinned
  fingerprint (§2.6).
- **No state of its own:** its marks live in the mailbox, its threads in the headers, and what it
  needs to answer travels in the message (§3.4).

### 3.4 What reaches the conscious

A text/v1 message from the IO to its `dst_node`, with `meta.thread_id`, `src_ilk` (the sender, per
§1.3) and `dst_ilk` (the ED), and with `meta.context.io`:

```json
{
  "channel": "email",
  "entrypoint": {"mailbox": "laura@acme.example"},
  "sender": {"address": "juan@client.example", "name": "Juan Pérez", "ed": false},
  "conversation": {"thread_id": "…", "subject": "Entrega de marzo"},
  "message": {"id": "<abc@client.example>", "date": "2026-11-28T14:02:11Z"},
  "people": {"to": [{"address": "laura@acme.example", "name": "Laura"}], "cc": []},
  "notice": null,
  "reply_target": {
    "kind": "mail_reply",
    "params": {"message_id": "<abc@client.example>", "references": ["<root@client.example>"],
               "to": ["juan@client.example"], "cc": [], "subject": "Re: Entrega de marzo"}
  }
}
```

`notice` is `{"kind": "copy" | "machine" | "bounce", "detail": …}` for a mail the ED is not to
answer (§4). Until 0.1.228 there was a fourth kind, `loop_bound` (gone since 0.1.229, FINDINGS A-549).

### 3.5 The reply

The AI's reply comes back with the same `reply_target`. The IO builds the mail from it:
- **Recipients:** the sender plus `To` and `Cc`, without the ED's own address.
- **Threading:** `In-Reply-To` and `References`, and the subject with a single `Re:`.
- **The quote:** the previous mail, quoted below, which the IO reads from the server by its
  `Message-ID`.
- **The body:** text and HTML.

It then sends the mail and keeps its copy in Sent.

---

## 4. The AI side (4B)

A message with `meta.context.io.notice` (an object whose `kind` is `copy`, `machine` or `bounce`,
with an optional `detail`) is delivered, kept by cognition (the router's copy at
delivery), and never answered. This lives in the AI SDK's runtime, checked after a tap's copy and
before a capability result's screening, for every AI node and every IO. The runtime logs each
notice with its kind.

- **On a conscious whose ED identity confirms,** a `copy`, a `machine` and a `bounce` run its
  model, so the ED notes what matters in its own files, and nothing it writes is sent
  ([the ED's memory](digital-executive-v1-memory.md) §7, since that release): the turn takes a
  worker or waits in the queue like any turn (with the queue full it is dropped, never answered
  `ai_runtime_busy`), its blocks say which notice it is, and the runtime drops its answer.
- **A kind the runtime does not know never runs the model.** Until 0.1.228 `loop_bound` was
  kept the same way; no IO node sends it now (FINDINGS A-549).
- **Every other node, and a conscious whose ED is not confirmed yet,** runs none of them: no model
  is spent, and the agent finds them in its thread's history when someone later asks it there.

---

## 5. Cloud and Archi (4D)

- **`cd_catalog`** lists the connection packages with their sheets (blanks, credential, family) for
  Cloud's forms.
- **`cd_deploy`** takes an executive's `connections` (§2.3) and a connection into an ED (§2.4).
- **`cd_tree`** shows each ED's connections among its deployments; its IOs are already among its
  parts.
- **SY.admin's help** names the new field and codes; Archi's SCMD help follows.
- **Archi's CI** reads the kind from the .deb's store and publishes it at start, as the others.
  (Since 0.1.185 nothing is published: SY.deploy reads the same stores,
  [package-catalog-one-store-v1](package-catalog-one-store-v1.md).)
  Archi's own releases stay limited to the three kinds of today; a connection made by an outside
  developer comes with the IO-scheme talk.

---

## 6. The packages shipped (4D)

| Package | Kind | What changes |
| --- | --- | --- |
| `plain-ed` version 2 | executive | No io.wapp, no WhatsApp blank, no channels in its document. |
| `email-imap` version 1 | connection, `email` | `io.imap`; credential `password` (`imap`); the sheet: address, IMAP and SMTP servers, ports, security, user, fingerprint. |
| `whatsapp` version 1 | connection, `whatsapp` | `io.wapp` as plain-ed version 1 had it; credential `token` (`whatsapp`); `NUMBER_TAKEN` as today. |
| `email-google` version 1 (4E) | connection, `email` | `io.google.email`; credential `oauth`, provider `google`. |

---

## 7. Google (4E)

- **`nodes/io/google` (`io-google`), the provider crate:** the token renewed with the refresh token
  and the app's key from the vault. A renewal refused leaves the connection to reconnect: the node
  reports it, and Cloud asks the user to log in again.
- **`nodes/io/io-google-email`** (runtime `io.google.email`): the Gmail API, with the mail family:
  - **Reading:** new mail found through the mailbox's history; a message fetched raw and parsed by
    `io-mail`.
  - **Sending:** a message sent raw.
  - **Threads and marks:** Gmail's own thread id; a label of its own as the mark.
  - **The account:** checked against the connection's address at start.
- **What Cloud writes:** the refresh token per connection, and the app's key once per installation
  and at each rotation.
- **Open with Cloud:** which Gmail scopes its app asks for, and whether it is verified or in testing
  (tokens lasting 7 days).

---

## 8. The lab's mail server (4C)

- **A VM on 8.x** with Postfix (SMTP submission with authentication) and Dovecot (IMAP with IDLE and
  keywords), close to a cPanel server, for a `lab.test` domain.
- **Internal only:** no MX, no way out, never a relay.
- **Its certificate** comes from a lab authority and is pinned in the connections.
- **Mailboxes:** the ED, a client, a second ED, a person registered in Cloud, and a robot that
  answers everything with no mark.

---

## 9. What it looks like

**An ED's birth as built in 0.1.168–0.1.179** (through Cloud, to SY.admin's `POST
/cd/deployments`; from 0.1.180 the birth carries the email among its blanks and no connection,
§2.3):

```json
{
  "tenant_id": "tnt:…",
  "request_key": "ed-laura-1",
  "source": {"id": "plain-ed", "version": "2"},
  "grouping": {"kind": "ed"},
  "blanks": {"display_name": "Laura", "company_name": "Acme", "personality": {"…": "…"}},
  "connections": [{
    "source": {"id": "email-imap", "version": "1"},
    "blanks": {
      "address": "laura@acme.example",
      "imap_host": "mail.acme.example", "imap_port": 993, "imap_security": "tls",
      "smtp_host": "mail.acme.example", "smtp_port": 465, "smtp_security": "tls",
      "credential_key": "imap-laura"
    }
  }]
}
```

**Its answers:**
- `202` with the grouping and both deployments, if accepted.
- `ADDRESS_TAKEN` at once, if another ED or a Cloud login holds the address.
- A failed deployment with `CONNECTION_FAILED` (`auth_failed`, or `untrusted_certificate` with its
  fingerprint), if the mailbox refuses.

---

## 10. How it ships (METHOD §9)

- **4A, identity alone:** §1, and SY.admin's `email`.
  - **Its gate:** an ED created with an email, its channel in the shared memory; that email
    provisioned from another tenant's IO finds the ED; a Cloud login's email provisioned as `email`
    finds the person, with no duplicate; `ADDRESS_TAKEN` for a second ED with that email or a Cloud
    login's; today's WhatsApp and Slack paths unchanged.
- **4B, shared:** `io-common` (§3.1) and the AI SDK's notices (§4).
  - **Its gate:** today's IOs unchanged; a message with a notice reaches the conscious, gets no
    answer and no model, and is in cognition's turns.
- **4C, the mail:** `io-mail`, `io.imap` as a base node, and the lab's server.
  - **Its gate:** an ED of today with `io.imap` set by hand. A client's mail answered in its thread,
    with the copy in Sent and the mark on the server. A mail to two EDs: one answers all, the other,
    only in `Cc`, reads, and each finds the other. A Cloud user found by the email. A machine's
    mail not answered. The robot stopped by the bound. A bounce told. An attachment in a blob. An
    HTML-only mail. The IO restarted with no mail taken twice. The pinned certificate. The IO
    unconfirmed takes nothing.
- **4D, the connections:** §2, §5 and §6.
  - **Its gate:** the ED born from Cloud's door with its email: the IO first, the times measured. A
    wrong password: no ED. `ADDRESS_TAKEN`. WhatsApp added as a connection (stage 2's gate, redone).
    The connection removed, and the ED keeps its email. The ED removed. A throwaway node run after
    the deploy.
- **4E, Google:** §7, gated once Cloud's credentials are in the vault.

---

## 11. Left for later

| What | Where it goes |
| --- | --- |
| The ED's own memory (EVENTS.md, MEMORY.md) | Its own topic: [its design](digital-executive-v1-memory.md) (notes §50, §51, §53, §55, §56) |
| A second mailbox per ED, and an address freed when its connection goes | When an ED needs one |
| Microsoft's mail (OAuth; it rotates its refresh tokens) | After Google |
| Sending attachments | When a capability needs it |
| WhatsApp's own address in identity, and its sender's form | With the IO-scheme talk |
| Moving a connection to another ED | Dropped (notes §48): remove it and add another |
| The names in `To` and `Cc` beyond what the shared memory holds | With the ED's memory |
| An outside developer's connection, published by Archi | The IO-scheme talk (docs/io/io-node-scheme-v1.md) |
| The profile (position, boss, responsibilities) | Stage 5 |
| The ED's capabilities in identity (the identity talk's point 2) | The identity talk's last point |

---

## 12. The operator's review (2026-11-28)

**Decided:**

1. **The lookup's step 4** (§1.3): an `email` from a person whose vouched email it is, in the
   tenant, finds that person instead of making a new one (the operator: look first, matching by
   the email).
2. **One email per ED in this stage** (§2.4), the one that identifies it. A second mailbox, and
   freeing an address when its connection goes, wait until an ED needs them.
3. **The document lists no channels** (§2.7): identity holds them, with their IOs, and nothing keeps
   a copy in step.
4. **An ED takes no channel in a tenant's scope** (§1.2): an IO that does not work for it is
   refused.
5. **The loop bound's numbers** (§3.2): 5 answers to one address in one thread within 10 minutes.
   (The bound is gone since 0.1.229, FINDINGS A-549.)
6. **Office files** (Word, Excel) are not among text/v1's types today, so an attachment of theirs
   is named as skipped. Widening the types is a change of its own. (Since 0.1.191 it is the agent
   that is told, and the rest of the mail is answered: FINDINGS A-451. Since 0.1.217 a Word
   document or an Excel workbook goes as its text: FINDINGS A-504.)
