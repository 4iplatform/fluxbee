# io.email.imap v1: an ED's mailbox over IMAP and SMTP

> **Replaced in part (the operator's decisions of 2026-12-19; not built yet):** §7 (what an arrival carries:
> the writer's address in `sender`, the route) and §9 (an answer built from the route the message brings
> back). See [the ICH and a person's identifiers](../ich-and-identifiers-v1.md) §6 and §10. This page
> describes the code as it runs until that build's stage 3 is live.

**Status: built and live.** It shipped in 0.1.189, answers its mail since 0.1.190, and 0.1.191 closed
what its gates found ([DEPLOYMENTS](../../lab/DEPLOYMENTS.md)). §17 says what was checked, and §18
what is left for later. The operator decided it point by point in the node's talk, B1 to B8
([the logbook](../../lab/logbook/2026-12-05.md)), and each part's choices as it was built
([2026-12-06](../../lab/logbook/2026-12-06.md)), on two premises:

- a gap of the skeleton is redefined in the skeleton, never patched in the node: *"si surge algo
  que deba revisar el skeleton, no lo hagas a medida para resolver el problema, redefinimos el
  skeleton"*;
- the node works with cPanel and Google alike: *"la idea es que este nodo IO pueda trabajar con los
  dos naturalmente"*.

This doc gathers those decisions; §14 to §16 are the build's plan, as it was agreed. It stands on
[the IO spec](io-skeleton-v1.md) and its [stage 2](io-skeleton-v1-stage-2.md); what they say is not
said again here.

## 1. What it is

- **The first channel IO on the skeleton:** it gives an ED its email on a mail server of its own.
  IMAP reads the inbox and SMTP sends, with one login and the mailbox's password.
- **Which mailboxes:** any server that takes IMAP and SMTP with a password, cPanel and plainer ones,
  and Google with an app password. Google opens IMAP and SMTP to no account's own password since
  early 2025; an app password still works, with 2-Step Verification on. Google by OAuth is
  `io.email.gmail`'s, and Microsoft 365 is `io.email.outlook`'s (R8).
- **Its ED:** the IO works for one ED (`io.person_ilk`, row 10), and it sends for the ED's
  conscious (`io.dst_node`); the skeleton lets the frontdesk answer through it, only a person being
  registered ([io-skeleton-v1](io-skeleton-v1.md), row 8). Its mailbox is the ED's system mailbox, born with it
  ([ed-system-mailbox-v1](../ed-system-mailbox-v1.md)), or a customer's own, one IO per mailbox, as
  many as the ED holds (FINDINGS A-516).
- **Its names (R8):** the runtime `io.email.imap`; the contract's channel `email`; a node named by
  its mailbox's address, `IO.imap.<short id>.<local part>_<domain>@<hive>`
  (`IO.imap.ed4qm7k2xa.pepita_ed.fluxbee.ai@worker1`); the package `email-imap`.

## 2. The crates (B1)

- **`nodes/io/io-email-imap`** (crate `io-email-imap`), the node: its contract, IMAP, SMTP, TLS and
  the certificates, and what it hands the skeleton.
- **`nodes/io/email`** (crate `io-email`), the mail itself, whatever carries it, with nothing of
  Fluxbee in it: a mail read into what the ED reads, its notices, and an answer or a new mail built.
  io.email.gmail will use it too (R4).
- **The skeleton** is not changed by the node. Its gaps found in the talk were redefined in it
  generically, each on its own branch: A-441, A-442 and A-444 (§15).
- **The libraries** (B1.2, compiled with Rust 1.92, CI's toolchain):
  - in `io-email`: mail-parser 0.11.9 (1.0.4 asks for Rust 1.98), with `full_encoding`, so it
    reads the charsets past the single-byte ones too (Japanese, Chinese, Korean, by encoding_rs);
    mail-builder 2.0.1 and pulldown-cmark 0.13 (§9); sha2, chrono and uuid, already in the IO
    workspace;
  - in `io-email-imap`: async-imap 0.12.0 (tokio, IDLE), lettre 0.11.25 (tokio, rustls with ring),
    tokio-rustls 0.26 (rustls 0.23 with ring, the root workspace's TLS, no OpenSSL),
    rustls-native-certs 0.8 and x509-parser 0.18 (§12; both already in the root workspace);
  - rustls held at the root workspace's 0.23.37 in the IO workspace's lock too: 0.23.48 deprecates
    ring's provider (FINDINGS A-446).

## 3. The package: `email-imap` 2 (B2.1)

- **Where:** `packaging/solutions/email-imap/2.json`, shipped with the node's first release.
  - Version 1 was withdrawn with io.imap in 0.1.180.
  - Its fixture, `src/fixtures/packages/email-imap-1.json`, goes, and SY.deploy's tests move to
    version 2.
- **Kept from version 1:**
  - the sheet: `family` `email`, `address` the blank `address`, `reports_connection` true;
  - the credential: `password`, resource type `imap`, the field `password`;
  - its `vault` entry, which gives the node its key;
  - the blanks `address`, `imap_host`, `imap_port`, `imap_security`, `smtp_host`, `smtp_port`,
    `smtp_security`, `username`, `tls_fingerprint` and `credential_key`, with their types and
    defaults (993 for tls and 143 for starttls; 465 and 587; the login, the address).
- **Its IO:** role `mailbox`, kind IO, middle `imap`, runtime `io.email.imap`, work role `channel`.
- **Its config, by the skeleton's rules:**
  - `io.dst_node`, the grouping's conscious, and `io.person_ilk`, the ED's ILK;
  - every channel field under `email`, a field per blank, `take_since` (the deployment's
    `created_at`) among them;
  - the password, a credential of the contract of resource type `imap`, named by the blank
    `credential_key`.
- **`tls_fingerprint`'s description changes** (§12): a certificate the user accepts, taken as it
  is; a public one is still taken.
- **The guard** reads the shipped packages by R8.

## 4. The order and the credential (B2.2, B2.3)

Cloud's asks §2.2 to §2.5 ([docs/digital-executive-v1-cloud-asks.md](../digital-executive-v1-cloud-asks.md)),
decided:

- **SY.vault reserves a key for its node before its value.** Its resource type is kept, and a put
  of another type is refused. It reads as no value, so the skeleton waits (`waiting_credential`).
  `list_tokens` shows it with `has_value: false`. It is deleted as any secret. It closes A-424 when
  the order goes first.
  - **How, as built** (decided 2026-12-06, [the logbook](../../lab/logbook/2026-12-06.md)):
    - A `vault_assign` that names a `resource_type` reserves a key that does not exist, for the
      nodes it names (none: `INVALID_REQUEST`), at version 0.
    - A key that exists must be of that type (`RESOURCE_TYPE_MISMATCH`, 409).
    - Its read answers `ok` with `has_value: false` and no value.
    - The type is held only while the key is reserved: once it has a value, a put is as for any
      key.
    - A reserved key is never rotated.
    - Cloud's `assign_token` never reserves, and its `[]` on a reserved key is taken as on any key.
  - **A node that resolves its key by type** (an AI, SY.*) passes a reserved one over with a WARN
    and uses its tenant's general key meanwhile (the operator: *"mejor que salta a infra y log que
    rompa"*). It comes back to its own when the put's notice names it.
- **`cd_deploy` of a connection does not answer `CREDENTIAL_MISSING`** for its own credential, at
  the order, an upgrade or a going back: an IO on the skeleton waits for its key. Another package's
  node (an AI, a WF) does not wait, and its key keeps the answer.
  - **How, as built** (decided 2026-12-06, [the logbook](../../lab/logbook/2026-12-06.md)):
    - The connection's `vault_assign` names its `resource_type`, so SY.vault reserves its key.
    - A key of its name the tenant holds of another type answers `RESOURCE_TYPE_MISMATCH` (409),
      at the order, an upgrade and a going back, naming the blank (`payload.blank`), never the key.
    - Every other credential, and the tenant's general AI key (`AI_KEY_MISSING`), counts only with
      a value (`has_value`), as ai.generic later uses it: a reserved key holds none, and one whose
      nodes Cloud's `assign_token []` cleared is general and still empty.
- **`check_connection`:**
  - it waits for the first state that is not `connecting`, up to 90 s, and records it;
  - the deployment goes `active` whatever the state says;
  - it runs at every run that gives the connection's IO a new config: the birth, an upgrade, a
    going back (A-429);
  - no state retires the IO, so `CONNECTION_FAILED` goes.
  - **Since 0.1.225 it comes after the IO's relation** (FINDINGS A-537; the operator, 2026-12-22, the
    skeleton's one order): the IO says `connected` only once its server took its login and
    identity holds its channel, which it writes for the ED it works for, so the check can no
    longer read `connected` a moment before identity refuses the channel. A refused channel reads
    `address_refused`. Before its login the IO writes nothing in identity, so a wrong password
    takes no address (FINDINGS A-539).
  - **How, as built** (decided 2026-12-06):
    - The record keeps `connection_check` `{at_ms, state, detail?, fingerprint?, subject?,
      issuer?}`, and `cd_get` shows it.
    - An IO that says only `connecting` for the 90 s is recorded `connecting`, with its detail: the
      last thing it said. `unknown` is only for a status that said nothing of its connection.
    - It runs once a run: a retry or a restart finds it recorded. An upgrade or a going back, once
      accepted, clears it, so `cd_get` shows none until the new config's check.
    - The person's check passes an IO that waits for its credential: its channel does not run, and
      it confirms its person once it runs. Its answer in the journal says so (`connection.state`).
    - With `CONNECTION_FAILED` go A-393's take-back of a failed deployment's IO and A-390's copy in
      SY.cloud's refusal (`deployment_id`, `grouping`, `failure`). A deployment failed at another
      step is resumed with its `request_key`, or removed.
- **How each state heals:**

  | State | Heals by |
  | --- | --- |
  | `waiting_credential` | Cloud's `put_token` |
  | `auth_failed` | a `put_token` of a new value on the same key; the IO connects by itself (A-441). With the right value already there, the order to try again (below) |
  | `address_refused` | once its address is free, the order to try again (below) |
  | `unreachable` | itself: the IO keeps trying |
  | `untrusted_certificate`, or a wrong host or port | `cd_upgrade` with the right blanks, or the connection removed and added again |

- **The order to try again** (the operator, 2026-12-22, FINDINGS A-538, since 0.1.225): a
  connection's `cd_upgrade` to the version it runs with no blank changed. Its IO is given its config
  once more, which is a new instance of its channel and one login, and its connection is checked
  again ([SY.deploy](../nodes/sy-deploy.md#the-order-to-try-again)). The same credential saved
  again starts nothing: A-441's *"the same one saved again"* (2026-12-05) is withdrawn, and the
  rest of A-441 stands (a refused password is never tried again by itself, a new value connects).
- **The edit:**
  - `cd_upgrade` changes a connection's blanks, and its IO takes the new config live.
  - The address is kept: a version that changes it answers `BLANK_INVALID`. The skeleton writes the
    mailbox's channel on the ED once, its id made from the address, and identity removes no
    channel, so a new address is a new connection.
  - **How, as built** (decided 2026-12-06): letter case is no change. `Laura@Lab.test` stands for
    `laura@lab.test`, since the channel's id is made from the address in lowercase, and identity
    looks an address up whatever its case; the IO reads its address in lowercase, its `From` too.
- **The mail it takes:** from its own creation (`take_since`). One added again does not take what
  arrived while it was removed (§6).

## 5. The connection (B3)

- **IMAP** on TLS (993) or STARTTLS (143), and the login with the address, or `username`, and the
  password: a cPanel mailbox and a Google app password alike. A plain connection is never made.
- **`connected` only once IMAP and SMTP both took the login.** SMTP is tried at each instance's
  start. Either refusing it is `auth_failed`, which waits for a new credential (A-441). The
  certificate is checked first (§12).
- **One SMTP connection per send:** TLS, the login, the mail, closed.
- **A login refused is not tried again in the instance,** IMAP's or SMTP's, at the start or at a
  send: the sends that follow are given back at once, with no connection, so a changed password adds
  no failed login with each answer (cPanel's cPHulk locks out on them). They are `Later` (§10): the
  ED's node sends each again, and it goes once a new credential starts a new instance.
- **A send that finds the login refused or the certificate not trusted ends the reading,** once it
  reported the state through the kept `Listen`, so the state is what the node does: `auth_failed`
  waits (A-441), and `untrusted_certificate` starts again with the skeleton's backoff, which checks
  IMAP and SMTP again. SMTP's check at the start is once per instance, and again after a send found
  either.
- **A drop once connected changes no state:** the skeleton starts the reading again, and its login
  says how it is. Gmail closes its connections now and then.
- **SMTP:** `EHLO` with the machine's host name (lettre's); a server with no `PLAIN` or `LOGIN` is
  `auth_failed`, a person's to fix; one on STARTTLS that offers none fails, never plain.
- **The times:** a step (a connection, a handshake, a command) 15 s; a mail read whole, attachments
  and all, 300 s.

## 6. Reading (B3)

- **INBOX only:** the mails without the keyword `$FluxbeeDone` since `take_since`, oldest first,
  read with `BODY.PEEK`, so reading marks nothing `\Seen`. A server that takes no keywords: the
  unseen ones, with `\Seen` as the mark. Gmail takes keywords (§17).
  - IMAP's `SINCE` reads days, so the search goes from the day before `take_since`, and the
    server's INTERNALDATE keeps those at or after it.
  - Oldest first is the order the mailbox took them (their UIDs), and only the UIDs the search found
    are taken: a FETCH the server sends unasked (another client's flags) is no mail.
- **The mark** goes after the skeleton's `Ok`.
  - An arrival refused for good (A-442) is marked too, and stays in the inbox for a person.
  - One refused for the moment ends the round, unmarked, and the next round comes after the wait the
    skeleton asks for, 5 s at first and a minute at most: a plain wait, with no IDLE, so new mail does
    not try it sooner. So a mail for an ED that is down waits in INBOX, with those behind it, and goes
    once the ED is back (FINDINGS A-454).
  - A restart between the `Ok` and the mark may bring a mail twice.
- **`take_since`** is always written in version 2, with no 7-day fallback.
  - A connection added again does not take what arrived while it was removed: removing is how Cloud
    turns an ED's mail off.
  - To move a mailbox with its history to another server: remove and add.
- **New mail:** IDLE, renewed every 10 minutes. A server with no IDLE: a round every 60 s, fixed,
  with no config field.
  - The server tells of a new mail once, with the answer of whatever command runs, and IDLE then tells
    only of what comes after. So a mail told while a round ran is looked for by another round before
    the wait (FINDINGS A-462, 0.1.193). Until then it waited for the next mail, or for the renewal.
  - The renewal keeps its own clock: async-imap's starts again with each of the server's
    keepalives, and Dovecot sends one every 2 minutes.
  - Each renewal reads a round too, in case a notice was missed.

## 7. A mail made an arrival (B4.1)

- **The writer:** `From`'s address, always a person (an auto-reply's address is someone's, and an
  ILK born an agent stays one), with its name as the mail gives it. The IO gives the address in
  lowercase, and identity looks it up whatever its case.
- **No sender** (no address in `From`, or one past 255 bytes): no arrival. The node marks it and
  leaves it in the inbox for a person, with a WARN. It stays outside `extensions.arrivals`, where
  three in a row would read `DEGRADED`.
- **The conversation:** the one the IO's index has the mail, or a mail it names, in
  ([io-email-threads-v1](io-email-threads-v1.md) §3.1); else the thread's root,
  `Conversation::channel(root)`.
  - The root is the first of `References`, else `In-Reply-To`, else the mail's own `Message-ID`. It
    is the key of the conversation its mail starts, and the key never changes.
  - The thread id comes from the mailbox and the key (the skeleton's `conversation_ids`).
- **The id:** the `Message-ID`; without one, one made of the mailbox's UIDVALIDITY and the UID.
- **The time:** `Date` in UTC, else the server's INTERNALDATE.
- **The text:** `Subject`, `From`, `To` and `Cc` first (at most 20 addresses a line, then "and N
  more"), a blank line, then the body: the text part, else the HTML as text. The subject and the
  people live in the text, with the names the mail gives and no lookup in identity.
- **The quoted history** (`>` lines; "On … wrote:" in English, Spanish, Portuguese, French, German
  and Italian; Outlook's "-----Original Message-----" and its block of `From`, `Sent`, `To` and
  `Subject`, in English, Spanish and Portuguese):
  - cut only when the mail names one the ED's memory has in that conversation, one it was given or
    one it wrote ([io-email-threads-v1](io-email-threads-v1.md) §3.3); a forward, never;
  - otherwise whole, the only history the ED has of the thread: a person adding the ED to a thread
    (*"te sumo a Laura, ¿lo podés ver?"*);
  - the cut: the attribution and its `>` lines go, and what the person wrote above or below them
    stays. An answer written between the quote's lines keeps it all, since the quote is what each
    answer answers. Outlook's history, which carries no `>`, goes from its marker or block down;
  - an attribution carries a digit, a date or an hour, so a sentence of the person's own
    (*"On the other hand, my boss wrote:"*) is not taken for one;
  - a cut that fails leaves it all.
- **The signature stays:** it is short, and it may carry what the ED needs, a phone or a title.
- **The files:**
  - the attachments as they come, to blobs;
  - inline images up to 32 KiB (logos, a signature's icons) skipped, larger ones (a pasted
    screenshot) taken;
  - an attached mail as an `.eml`;
  - a report's machine parts (its status, the mail or the headers it returns) are no files;
  - past 100 MB, the skeleton's rule: left out and named in the text;
  - what the ED's model gets of each is the AI SDK's: a file it cannot take is a line that names it
    (FINDINGS A-451; nodes/ai/ai-generic/README.md, Attachments).
- **The reply:** kind `mail_reply`, to `Reply-To`'s address, else `From`'s, with the params
  `{message_id, references, to, cc, subject, copied}`:
  - `references`, the thread's ids before the mail: `In-Reply-To`'s when it has no `References`
    (RFC 5322 §3.6.4), and past 20 the first and the last 19;
  - `to` and `cc`, its people but the ED, each once, at most 51: enough to tell an answer that it
    is past 50, with no list of 500 kept;
  - `copied`, only when true: the ED's address, or a `+` form, is in the mail's `Cc` and not in its
    `To`, so its answer goes as §9 says (A-492).
- **The IO's own data** in `meta.context.io`: `notice` alone (§8). Stage 4 §3.4's `subject`,
  `people`, `sender.ed` and `entrypoint.mailbox` go: nothing reads them.

## 8. The notices (B4.2)

They come in the shapes ai.generic reads (`notice_prompt_block`,
nodes/ai/ai-generic/src/bin/ai_node_runner.rs).

- **One per mail, the first that applies:** bounce, machine, copy.
- **bounce:** a `multipart/report` of type `delivery-status`.
  - Its data: `{failed_recipients, action, status}` from the report. The list is cut so the notice
    fits the skeleton's 8 KiB: the AI names 10 and counts the rest, and the report's own text names
    them all.
  - Its recipients are those whose `Action` is failed or delayed (not there yet). A report that
    reached them all is no bounce.
  - It goes in the conversation of the mail it returns
    ([io-email-threads-v1](io-email-threads-v1.md) §3.2), else in its own.
- **machine**, by any of these marks, every one the mail has going in `marks`:
  - `Auto-Submitted` other than `no`;
  - `Precedence` bulk, junk, list or auto_reply;
  - `List-Id`, `List-Unsubscribe`;
  - `Return-Path: <>`;
  - `X-Autoreply`, `X-Autorespond`;
  - a `multipart/report` other than a delivery's (a read receipt);
  - a sender whose local part is noreply, no-reply, donotreply, do-not-reply, mailer-daemon or
    postmaster: receipts and transactional mail often carry no other mark, and an answer to them
    ends in a bounce.
- **copy:** the ED's address is not in `To`: `cc`, or `bcc_or_list` (a Bcc, a forward, an alias).
  Wherever it is, two more are copies: `from_self` and `ed_answer`.
  - `local+tag@domain` counts as the ED's address: Google and cPanel deliver it to the same
    mailbox.
  - A mail from the ED's own address is `from_self` wherever the ED is, `To` too: answering it
    would answer the ED itself, with nobody to write to. Gmail leaves in INBOX the mails a mailbox
    sends itself.
  - **`ed_answer`, two EDs in one mail** (FINDINGS A-456): another ED's answer to someone else. Each ED
    answers everyone, so each gets the other's answer in `To`, and they answered each other.
    - Another ED wrote it when its Message-ID carries the mark of its own writer's address (§9).
    - It answers someone else when what it answers (`In-Reply-To`, else the last of `References`) is
      neither this ED's nor its own writer's.
    - Another ED's answer to this ED is answered as anyone's. So are the mails it writes first, whose
      later ones answer its own (§11; FINDINGS A-474).
  - The ED answers what is written to its address: a forward from ventas@ is a copy, and for an ED
    to answer ventas@, ventas@ is an ED's address.
- **No notice by a count (FINDINGS A-549, 2026-12-23).** Until 0.1.228 a fourth notice,
  `loop_bound`, kept the mails of an address the ED had answered 5 times in one thread within 10
  minutes: counted here, never run, nobody told. It cut a person who wrote fast (a demo: seven
  mails in seven minutes, the sixth lost). It is gone whole: the node counts nothing and keeps no
  mail for how many came before it.
  - How fast a conversation goes is a fact SY.cognition counts for every channel and the ED's
    model reads, the fact alone since FINDINGS A-550 ([cognition](../reference/cognition.md), "The
    pace"): the model decides, and no count in code cuts a conversation.
  - What code still keeps unanswered is what a mail says of itself: a machine's marks, a bounce, a
    copy.
- **Who can be answered:** bounce and machine carry no `reply`, so nothing goes to them, not even
  the skeleton's notice. A copy keeps its own, so a task the ED sets from it can write in the
  thread later.
- **The AI side as it is:** on a confirmed ED, a bounce, a machine's mail and a copy run the model,
  which notes what matters and sends nothing; a kind the runtime does not know is kept and never
  run.

## 9. The answer (B5.1)

- **From:** the ED's name and address. The name is identity's (`display_name`), which the skeleton
  hands each send (A-444). The connection's config never keeps it.
- **The recipients,** as Gmail's and Outlook's reply-all:
  - `To`: the reply's address and the original `To`; `Cc`: the original `Cc`;
  - never the ED's own address nor its `+` forms, no repeats, never a `Bcc`;
  - past 50 people in `To` and `Cc` together, the writer alone;
  - the writer with its name as the mail answered gives it, when the quote found that mail, else as
    the reply's people have it;
  - the skeleton's notice to the writer alone, as an automatic answer goes (RFC 3834).
- **The answer to a mail the ED was only copied on** (the reply's `copied`, §7; A-492,
  [the ED's layer 3](../digital-executive-v1-layer-3.md), step 3): `To` the writer alone, and the
  mail's `To` and `Cc` in `Cc`, never the ED, each once; past 50, the writer alone. A task's later
  answer to it goes the same way. The AI keeps a copy's answer; step 3 sends it when the copy comes
  from the person of a case passed to this ED, and the ED that passed the case, which the person wrote
  to in `To`, gets the answer in copy and stays silent.
- **The copies the ED asks for** (`meta.context.io.cc` names people by ILK, and the skeleton gives
  the node their addresses in `Outbound.cc`, [stage 2](io-skeleton-v1-stage-2.md) §11; A-492), as a
  pass's introduction: in `Cc` after the
  people above, each once, never the ED nor someone in `To`. One that is not a mail address is left
  out, with a WARN. The skeleton's notice copies no one.
- **The subject:** `Re: ` and the original subject without the `Re:` it carried, nor its forms in
  the quoted history's languages: *"AW: Re[2]: Informe"* answers as *"Re: Informe"*. A subject line at
  the text's start, `Subject: …` or its form in those languages (`Asunto:`, `Betreff:`; FINDINGS
  A-482), is taken out, and the subject stays: Gmail splits a conversation whose subject changes
  (§11).
- **The thread:** `In-Reply-To`, the Message-ID answered; `References`, the mail's own and that id,
  and past 20 ids, the first and the last 19.
- **The Message-ID:** `<uuid.mark@domain>`, with the domain of the ED's address.
  - The mark is 8 hex of the SHA-256 of the uuid followed by the ED's address in lowercase, so an
    address written with capitals gives the same mark. Only that mailbox knows it, so two EDs of one
    domain are not confused, and to anyone else it says nothing. It is what §7's cut reads.
  - Gmail keeps it (§17).
  - `Date` goes in UTC.
- **The body,** text and HTML:
  - a text that starts with a tag (`<`) is HTML and goes as written, a whole document or a piece (a
    `<table>`, a `<div>`); its text part is that HTML as text, by §7's conversion;
  - otherwise the text is markdown (CommonMark, with tables and strikethrough), made HTML by
    pulldown-cmark with any HTML in it untouched, and the text part is the ED's text as written;
  - a line break stays one in the HTML, as a person reads a mail: CommonMark would join
    *"Saludos,\nLaura"* into one line;
  - HTML is made text by mail-parser's own `html_to_text`;
  - the IO knows nothing of templates, used or not (*"que quede para que él ponga todo el html si
    fuera necesario, no restringir"*).
- **Images,** either way, as the HTML has them:
  - a link (`https://…`) stays untouched;
  - inside the mail (RFC 2392), when an `<img>`'s `src` names one of the message's files, as
    `cid:logo.png` or the bare `logo.png` a web page would use: that file goes inside the mail as
    the image, not attached;
  - a file whose name a Content-ID cannot carry as it is (spaces, accents: `gráfico 1.png`) goes as
    `image<N>`, its `src` pointing at it;
  - a file no image names goes attached;
  - a `cid:` that names no file stays as written, with a WARN;
  - nothing else in the HTML is touched.
- **The quote:**
  - the mail answered, looked up by its Message-ID for 10 s at most (not there, or slower: no quote):
    in INBOX, or in the folder of the mails sent when it is the ED's own (§11);
  - whole, with `>` in the text and in a `<blockquote>` in the HTML;
  - its heading has no words (`Juan Pérez <juan@…> · 2026-12-05 14:02 -0300`), so no English
    "wrote:" goes in a Spanish mail; its time is in the original mail's own zone.
- **`Auto-Submitted`:** none on the ED's mails, which write as a person; `auto-replied` on the
  skeleton's own notice (RFC 3834), which goes without a quote.
- **The copy in Sent** is kept after `Done`, in a task of the node's own, so a slow copy never makes
  a mail that went look failed within the skeleton's 60 s:
  - in the folder the server marks `\Sent` (SPECIAL-USE);
  - not on Gmail, whose SMTP keeps the copy (told by `X-GM-EXT-1`; checked, §17);
  - without the mark, in `Sent`, else `INBOX.Sent` (cPanel's);
  - without either, no copy, and a WARN once per instance;
  - marked `\Seen`, by the quote's session when there is one; once the instance knows the mailbox
    is Gmail's or has no Sent, a send logs in for no copy.

## 10. A send the server refuses (B5.2)

- **For the moment, `Retry`:** no connection, a TLS that does not complete, no answer in time before
  the mail's body, a 4xx at any step. A recipient's 4xx retries the whole mail, since nothing goes before
  `DATA`. The skeleton tries 5 times, in some 50 s, and then gives the answer back to the ED's node,
  which sends it again for an hour (since 0.1.195, FINDINGS A-459).
- **The time:** a send has 50 s, within the skeleton's 60 s a try, the quote's 10 s in it. Once the
  mail's body went, no answer in time is `Failed`, since the mail may have gone and a retry could
  send it twice; a 4xx then is `Retry`, since the server says it did not take it.
- **Until a person fixes it, `Later`:** a login the server refuses (a 5xx at the login, or no
  mechanism the node speaks), and a server whose certificate is not trusted (§12). Both come before
  `MAIL FROM`, so nothing went. The skeleton gives the answer back at once, retryable, with no tries
  of its own, and the ED's node sends it again for an hour: one written while the password is changed
  goes once the new one is saved, and so does a reminder that comes due meanwhile (since 0.1.196,
  FINDINGS A-459; until 0.1.195 both were lost at once).
- **For good, `Failed`:** a 5xx at `MAIL FROM` or at `DATA` (Gmail's daily quota, say). The
  skeleton's WARN, `not_sent` to the ED's node and A-440's count follow.
- **A recipient refused** (a 5xx at `RCPT TO`):
  - the mail goes to the rest;
  - each refused recipient is a `bounce` notice in the thread, in the shape ai.generic reads
    (`{recipient, at: "send", reply}`, A-380), its writer the ED's own address, with no reply;
  - the notices go after the send, in a task of the node's own, through the `Listen` the channel
    keeps;
  - its text names the mail's subject, the recipient and the server's answer, in English as the
    product's texts are; its id is the mail's Message-ID with `#refused:` and the recipient;
  - one the skeleton cannot take for the moment is given again, for some 15 minutes; then it is lost,
    with a WARN: the send is settled;
  - an address SMTP cannot carry counts as refused.
- **Every recipient refused:** nothing goes, `Failed`, and a notice for each.
- **lettre's `send`** goes on past a refused recipient without saying which
  (`allow_partial_recipients`), so the node runs `MAIL`, `RCPT` and `DATA` itself with lettre's
  public `command` and `message`.
- **A-440's mark as it is:** three sends in a row with every recipient refused read `DEGRADED`
  `sends_failing`, with the server's reason.
- **Most bad addresses of other domains pass the send:** they come back minutes later as a delivery
  report, §8's bounce, in the same thread. Refused at the send are mostly the server's own domain
  (cPanel refuses a mailbox of its own that does not exist) and its rules.

## 11. A mail the ED writes first (B5.3)

- **The subject** comes in the ED's text, its first line `Subject: …`, or its form in the quoted
  history's languages (FINDINGS A-482), which the IO takes out of the body. Without it, the subject is
  the text's first line cut at 78 characters, with a WARN: no mail goes without a subject. text/v1
  carries only text and files, so neither the skeleton nor the SDK changes.
  - **Its first line only** (since 0.1.200, [the ED's cases](../digital-executive-v1-cases.md) §3.3),
    as an answer's. 0.1.199 looked for it among the text's first five lines with text, for the
    model's note above it (FINDINGS A-476's (a)): the note now has its own tool, `case_note`, so
    that search left. A `Subject:` line further down is the text's own: the first line is the
    subject, with the WARN, and the mail goes whole.
  - An answer's text, which asks for no subject, loses only such a first line.
- **`open(address)`** makes the conversation's root, a Message-ID with the ED's mark. It answers
  `Conversation::channel(root)` and the reply `mail_new` to the person's address, with the params
  `{root}`. Nothing is sent.
- **The first mail** has that root as its Message-ID. So any answer to it names the root, and falls in
  the conversation the open made: the open and an arrival compute it with one function,
  `conversation_ids`.
- **Its copies:** the ones the ED asks for go in its `Cc`, never the ED nor the person it goes to; a
  later mail takes them as an answer does (§9; A-492).
- **Each later one,** a reminder or a word before the person answers, goes as an answer to the
  conversation's last mail, with its subject, its people and its quote, so a mail client shows one
  conversation ([io-email-threads-v1](io-email-threads-v1.md) §4.3). Until 0.1.200 each went with a
  subject and an id of its own, and Gmail showed them apart.
- **The ED writes first** since 0.1.197 (A-114, [its design](../digital-executive-v1-writes-first.md)),
  with `case_write` since 0.1.200 ([the ED's cases](../digital-executive-v1-cases.md) §3.3): its
  `to` opens the conversation through the ED's mailbox with `CONVERSATION_OPEN`, and its card says
  that a new mail starts with `Subject:`.

## 12. The certificates (B6)

The certificate is the server's, its administrator's to put and renew. The node checks it before
the password goes, as every mail client does, and lets the user accept one that no public authority
signed.

- **No pin:** a public authority, from the system's roots (`ca-certificates`, as SY.admin's ACME),
  and the host's name. Gmail and cPanel's AutoSSL pass with nothing to set.
- **Checked before the login,** on IMAP and SMTP, at the start (both) and at each send: the password
  never reaches a server that is not trusted.
- **How:** the TLS handshake takes any chain, its signatures verified, so the chain is the one whose
  key the server holds; the node gives its verdict on it before it sends anything. One code for
  IMAP and SMTP (lettre's `certificate_chain`).
- **Not trusted:** `untrusted_certificate`, with:
  - the fingerprint, the SHA-256 of the DER in 64 lowercase hex, the blank's format, so Cloud passes
    it back as it came;
  - the subject and the issuer;
  - a detail that names the server and why: no public authority, expired, or the names it carries.
    For a name that does not match, the detail suggests that host rather than a pin, which would
    break at each renewal.

  The skeleton starts `listen` again with its backoff, so a server whose certificate is fixed heals
  alone. At a send, `Later` with the reason (§10), and the state goes `untrusted_certificate` through
  the kept `Listen`.
- **A pin** (`tls_fingerprint`) takes that certificate as it is, with no name or date checked: the
  user accepted that one. A public certificate is still taken. Version 1's blank said "the one
  certificate the servers may present", but then a server given a valid certificate would cut off,
  and IMAP and SMTP on two hosts, one public, could not work.
- **One pin per connection,** as in version 1: enough when IMAP and SMTP share a certificate
  (cPanel, Gmail). A pin per server waits for a case, since the skeleton would have to say which
  server a certificate is from.

## 13. A forged `From` (A-443): nothing in v1

Decided by the operator, 2026-12-05: *"No hagas lo de dmarc en v1"*. Nothing in the code, in
Cloud's contract or in Archi's handbook. FINDINGS A-443 keeps what was weighed, for after v1:

- **The case:** a mail whose `From` names a person the ED knows, written by someone else, with a
  `Reply-To` of theirs. Identity resolves the address to that person's ILK, so the ED reads the mail
  as that person's.
- **Where it reaches the inbox:**
  - on Gmail, when the `From`'s domain publishes no DMARC policy of reject or quarantine;
  - on cPanel nearly always, since its Exim validates no DMARC on the mail it receives, by default.
- **What could tell:** Gmail's own verdict (`Authentication-Results: mx.google.com`). cPanel gives
  none by default, and a check of our own would flag the colleagues on the same server.
- **What a verdict of not verified would do,** in the IO alone: a note beside `From` in the text,
  and the answer to the `From` alone.

## 14. The other pieces (B7)

- **Cloud's contract,** docs/io-cloud-api.md:
  - the package version 2, so connections ship again;
  - the states and how each heals (§4);
  - `extensions.sends` and `extensions.arrivals`, with their marks (`sends_failing`,
    `arrivals_refused`);
  - `auth_failed` waiting for the credential (A-441);
  - `has_value`;
  - the new runtime.

  Cloud draws its forms from `cd_catalog`, the package's blanks and its sheet, so nothing in Cloud
  is written for this node. A notice goes on Cloud's dev page with the release.
- **SY.deploy's doc,** docs/nodes/sy-deploy.md.
- **Archi's handbook,** A-416's mail part:
  - §4.3's "not installed" note goes for the mail, and the other IOs keep it;
  - §4.4.7 goes from `CONNECTION_FAILED` to the states and how each heals;
  - how the operator makes a connection from Archi with what exists: `cd_deploy` as the operator's
    SCMD, and the password by `vault_put`, under the handbook's rule on a password written in the
    chat.
- **ai.generic's comments** that name io.imap.
- **`packaging/base-nodes.json`:** the runtime `io.email.imap`, built from `io-email-imap`, and its
  notes on the channel IOs set aside.
- **The developers' guide** (the artifact "Cómo construir un IO"): R8, the crates of §2, A-441,
  A-442 and A-444.

## 15. How it ships (B8.1)

- **One release, 0.1.189,** because the pieces prove each other only together:
  - the package launches the node;
  - an order with no password needs SY.vault's reservation;
  - `check_connection` needs the node's states;
  - the AI SDK goes in ai.generic with this release (stage 2 §8), since only a running skeleton IO
    proves it.
- **Riding along,** already in the code: in ai.generic, A-422 and stage 2 §7; in the skeleton,
  stage 2 §2 to §6, A-440, A-441, A-442 and A-444; a comment in wf.engine.
- **Four branches,** each with its CI (METHOD §9):

  | Branch | What |
  | --- | --- |
  | `coa/io-email` | the library (the mail of §7 to §11) and its tests: built, `ca9373f2` |
  | `coa/io-email-imap` | the node, and its runtime in `base-nodes.json`: built, `91c4c387` and `912196ae` |
  | `coa/vault-reserve` | SY.vault's reservation (§4): built, `189a77e1` and `77cfa7de` |
  | `coa/deploy-connections` | SY.deploy (§4), the package (§3) and its tests, the fixture gone: built, `9984f454` |

  The library goes first, since the node uses it; the other three go beside the node. Each doc goes
  with its branch (§14).
- **Then:** CI on the integrated head, the build, the deploy on 8.x with its snapshot, the gate
  (§16), and at the close Cloud's notice, `main` and `daily_merge`, and the developers' guide.

## 16. The gate, gate0289 (B8.2)

It runs on 8.x after the deploy, built on gate0267's tools, with every step timed: about 25 model
turns.

1. **The smoke:** a throwaway node by `run_node`, and a stopped one read; `cd_catalog` lists
   `email-imap` 2.
2. **The connection, on the lab's server** (§17), with a gate ED, `laura@lab.test`:
   - ordered with no password: accepted, the key reserved (`has_value: false`, and a put of another
     type refused), `waiting_credential`, the deployment `active`; then the `put_token`, and the IO
     connects by itself;
   - a wrong password: `auth_failed`, waiting; a new `put_token` heals it (A-441);
   - no pin: `untrusted_certificate` with its fingerprint; a `cd_upgrade` with it heals it, and the
     check is recorded (A-429);
   - a `cd_upgrade` that changes the address: `BLANK_INVALID`.
3. **The mail, on the lab's server:**
   - a client writes and the ED answers: the ED's name in `From` (A-444), reply-all, `Re: `, the
     thread's headers, our Message-ID, markdown made HTML, the quote, and the copy in Sent, by the
     mark and, the mark taken off, by its name;
   - the thread goes on, and the quoted history is cut only when the thread carries one of the ED's
     mails;
   - files: to blobs, a large inline image taken and a small one skipped, an `.eml`, an HTML-only
     mail;
   - the notices: bounce, machine, copy, and the robot up to the bound of 5;
   - a recipient refused at the send: the rest get the mail and the notice comes; every one
     refused: `Failed`;
   - a restart takes nothing twice, and a mail older than the connection is not taken;
   - stage 2 §8's: a task's later answer (A-422), and a send from another node refused (a throwaway
     mesh client).
4. **Gmail,** with the one mailbox there is (*"Usa un email de gmail, no tengo más"*) as a second
   gate ED's email; nothing reaches a person outside:
   - connected with no pin;
   - a mail from outside is put in its INBOX by IMAP `APPEND`, from a lab address: the IO takes it
     as any arrival, and IDLE's delay is measured;
   - the ED's answer goes out by Gmail's SMTP and is read in `[Gmail]/Sent Mail`: its headers, the
     name, the thread, our Message-ID, and no copy of the node's own;
   - Gmail cannot deliver it to the lab's domain, and its delivery report comes back to the INBOX:
     §8's bounce, in the thread;
   - `$FluxbeeDone` is set on Gmail;
   - a thread whose root no mail carries (§11): mails the mailbox sends itself, grouped or not by
     Gmail, read by `X-GM-THRID`. Outlook and Thunderbird are not checked: the lab has no such
     client.
5. **The clean:** what the gate made, by the rules; a key leaves the vault only on the operator's
   word.

## 17. Checked in the lab

- **The lab's server:** VM 104 `fb-mail` on 8.x, domain `lab.test`, internal only. Since 2026-12-07 it
  serves `ed.fluxbee.ai` too, on the Internet (port 25 alone; what an IO uses stays inside).
  - Postfix takes SMTP submission with SASL on 465 and 587; Dovecot serves IMAPS on 993, with IDLE
    and keywords.
  - Its certificate comes from a lab authority, so its connections pin it.
  - It stands for cPanel, whose IMAP server is Dovecot too: no cPanel mailbox is used.
- **Gmail,** on 2026-12-05, the operator's Google Workspace mailbox with an app password
  (`scratchpad/gate-tools/gmail_check.py`, git-ignored):
  - IMAP and SMTP took the app password, and the certificate was verified by the system's roots
    (Google Trust Services);
  - its capabilities include `IDLE`, `X-GM-EXT-1`, `SPECIAL-USE`, `UIDPLUS`, `MOVE`, `CONDSTORE`
    and `UTF8=ACCEPT`; `\Sent` is `[Gmail]/Sent Mail`;
  - **Gmail keeps our Message-ID:** a mail the mailbox sent itself with a Message-ID made as §9
    says was found by that id, labeled `\Inbox` and `\Sent`, so Gmail keeps the sent copy itself;
  - INBOX's `PERMANENTFLAGS` has `\*`, so `$FluxbeeDone` works there.
- **Seen in the gate** (gate0289, 2026-12-07):
  - the lab's server presents one certificate on IMAP and SMTP, so one pin serves both;
  - two new mails of one opened conversation show in Gmail as two threads until the person answers,
    since each has its own subject. This said that the root no mail carries split them; with one
    subject Gmail groups them, root and all (measured 2026-12-11,
    [io-email-threads-v1](io-email-threads-v1.md) §7). To weigh when the ED writes
    first (A-114).
- **Seen in gate0291** (0.1.191, 2026-12-07), the three points gate0289 left:
  - **files (A-451):** a PDF, an image and an attached mail read in one mail; an Excel file, a zip, a
    PDF with a password, one of 650 pages, a broken image and files over the size limits told by the
    ED, which answered the rest of each mail. A PDF that alone passes the model's context leaves out
    the other files of its mail too: the provider names none;
  - **an agent's error (A-452):** the writer told 3.2 s after their mail, once, with the fixed notice;
  - **the server stopped for 90 s (A-450):** its status said `unreachable` all along, and the IO
    connected again by itself 33 s after the server's start (the wait between two tries grows from
    5 s to 60 s).
- **Files the ED sends** (0.1.191, 2026-12-07, on the lab's server): asked by mail for a PDF and an
  Excel file, the ED answered in 9.7 s with both attached. Both open and say what was asked.
- **The ED's whole work over its mailbox** (0.1.191, 2026-12-07, [the logbook](../../lab/logbook/2026-12-07.md)):
  - **works:** its capabilities, a later result included; its memory across people and threads; its
    tasks; its language; a burst of mails; a mail of 150 KiB; its own upgrade;
  - **did not:** a mail or an answer was lost while the node it goes to was down (FINDINGS A-454), a
    person who wrote before Cloud registered them stayed a stranger (A-455), and two EDs in one mail
    answered each other (A-456).
- **The same on 0.1.192** (2026-12-07): the three work. With the agent stopped, a mail waited 40 s in the
  mailbox, unmarked, and was answered; with this node stopped, the agent's answer went again after 5, 10,
  20 and 40 s and arrived; two EDs in one mail answered once each. **Found there:** a mail that came while
  another was taken waited for the next one, 110 and 310 s in the gate (FINDINGS A-462; §6).
- **On 0.1.193** (2026-12-08, 00:46Z): two mails at once, eight times, the 16 answered in 1 to 3 s; ten across
  the agent's restart in 1 to 9 s; eight at once within 3 s.
- **On 0.1.195** (2026-12-08):
  - the server's ports to send closed for 3 minutes, three people's mails meanwhile: the three answers arrived
    once, 11 and 12 s after it opened. On 0.1.194 the three were lost (FINDINGS A-459; §10);
  - the motherbee cut off for 200 s and, apart, its machine shut down: the mailbox stayed connected. A mail of
    someone identity did not know waited in the mailbox (`identity_unavailable`), and was answered 86 s after the
    motherbee was back.
- **A mailbox of `ed.fluxbee.ai`** (0.1.192, 2026-12-07), the server of the lab with a public domain: its ED
  took a mail from a Google mailbox, and its answers to it arrived signed, in the inbox.

## 18. Later

- **Forwards the ED sends:** [io-email-threads-v1](io-email-threads-v1.md) §5, its stage 3.
- **io.email.gmail,** Google by OAuth, with Cloud's OAuth credentials shared into the tenant's vault
  (*"para el email de google vamos por oauth"*). **On hold** (the operator, 2026-12-07: *"Deja el io de
  Google por ahora"*): finishing the ED comes first. Google's terms of 2026-11-24 ask an external AI
  agent to use Google's MCP servers, not the Gmail API, from 2027-02-01
  ([the terms](https://workspace.google.com/terms/ai-tools)), so the way in is to be decided then.
- **io.email.outlook.**
- **A forged `From`** (A-443, §13).
- **A pin per server,** when a case needs one.
- **What a real cPanel mailbox shows:** its headers, its Sent folder, its certificate, and its SMTP
  server, Exim, where the lab's is Postfix.
