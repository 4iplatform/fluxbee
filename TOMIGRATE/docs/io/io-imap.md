# IO.imap: a Digital Executive's mailbox

**Status:** built in the Digital Executive's stage 4, release 4C
([digital-executive-v1-stage-4](../digital-executive-v1-stage-4.md) §3.2–§3.5). The mail family's
first node ([io-node-scheme-v1](io-node-scheme-v1.md) §4).

## 1. What it is

- **One node per mailbox credential:** the runtime `io.imap` (crate `nodes/io/io-imap`), launched
  for its tenant with `run_node` as `IO.imap.<label>@<hive>`. Its person is the ED
  (`io.person_ilk`), its destination the ED's conscious (`io.dst_node`).
- **IMAP to read, SMTP to send:** it reads the inbox, hands each mail to the conscious as a text/v1
  message, and sends the conscious's replies, with a copy in Sent.
- **The mail itself is the family's:** `nodes/io/mail` (crate `io-mail`) parses a mail, finds its
  thread, the ED's place in it, cuts its quoted history and signature, reads the machines' marks,
  keeps the loop bound, takes attachments to blobs, and builds a reply. io.imap brings the
  transport, its config and its wiring.
- **No state of its own:** its marks live in the mailbox, its threads in the headers, and what a
  reply needs travels in the message (`meta.context.io.reply_target`). It writes nothing but the
  managed `config.json` a `CONFIG_SET` replaces.

## 2. Config

Its contract is its own (`nodes/io/io-imap/src/config.rs`). `CONFIG_GET` writes back the defaults it
applied.

```json
{
  "io": {
    "address": "laura@acme.example", "dst_node": "AI.laura@worker1", "person_ilk": "ilk:…",
    "take_since": "2026-11-28T14:02:11Z"
  },
  "imap": {
    "host": "mail.acme.example", "port": 993, "security": "tls", "username": "laura@acme.example",
    "auth": {"type": "vault_ref", "resource_type": "imap", "key": "imap-laura"}
  },
  "smtp": {"host": "mail.acme.example", "port": 465, "security": "tls"},
  "tls_fingerprint": "2e83aa0ce66dc5107f1c26fdb0bfda4413b238ea42a252d8c797c2f60efe4af0",
  "poll_seconds": 60,
  "loop_bound": {"answers": 5, "minutes": 10}
}
```

| Field | Required | Rule |
| --- | --- | --- |
| `io.address` | yes | The mailbox's address, the ED's email; lowercased. |
| `imap.host`, `smtp.host` | yes | A host name or an IP address. |
| `imap.auth` | yes | `{type: "vault_ref", resource_type: "imap", key}`. The vault's value is `{password}`, used for IMAP and SMTP. |
| `imap.security`, `smtp.security` | no | `tls` or `starttls`; a plain connection is never made. Without it: IMAP's port 143 and any SMTP port but 465 mean `starttls`, any other `tls`. |
| `imap.port`, `smtp.port` | no | Without it: 993 and 465 for `tls`, 143 and 587 for `starttls`. |
| `imap.username` | no | The login for IMAP and SMTP; `io.address` by default. |
| `tls_fingerprint` | no | 64 lowercase hex: the SHA-256 of the server leaf certificate's DER (§5). |
| `poll_seconds` | no | 10 to 3600, default 60: the poll where the server has no IDLE. |
| `loop_bound` | no | `answers` 1 to 100 (5), `minutes` 1 to 1440 (10) (§3). |
| `io.take_since` | no | An RFC 3339 instant in UTC (`2026-11-28T14:02:11Z`; `+00:00` and a fraction of a second taken too, any other offset refused): the node takes only the mails that arrived at or after it (§3). Written back in that canonical form, the instant the node uses. SY.deploy writes it when it creates the connection (release 4D). Without it, the mails of the last 7 days. |
| `io.dst_node`, `io.person_ilk` | no | The IO family's: where messages go, and the person the node carries ([io-common](io-common.md) §3.4). |

The password is read from SY.vault at start, on `VAULT_SECRET_CHANGED` for `imap`, and every 60 s;
a vault key of another type, or a value with no `password`, is no password. A `CONFIG_SET` applies
at once: the reading session opens again with the new config. At start and at each `CONFIG_SET`,
the log says which mails the node takes: since `io.take_since`, or the last 7 days.

## 3. Reading

- **The session:** TCP, TLS (from the first byte, or `STARTTLS` on the plain greeting), `LOGIN`
  with the vault's password, `SELECT INBOX`. It reads the inbox only; the server's own filter
  sends spam to Junk.
- **Nothing until the person is confirmed:** io-common's `require_person` (§3.5 there). The session
  stays open meanwhile (IDLE or `NOOP`), and the person's confirmation wakes it.
- **Which mails:** where `PERMANENTFLAGS` takes keywords, the ones without `$FluxbeeDone`
  (`UID SEARCH UNKEYWORD $FluxbeeDone`); elsewhere the unseen ones. A mailbox's history from before
  the ED is never the ED's to answer:
  - **With `io.take_since`,** only the mails that arrived (their INTERNALDATE, the server's arrival
    time) at or after it. The search asks `SINCE` the day before the instant's UTC date, since a
    server compares the dates of its own time zone; the size and INTERNALDATE of each mail found
    are fetched before its body, and the exact cut is the INTERNALDATE's, to the second. A mail
    before it is left unmarked, and not looked at again in that session. A mail whose server names
    no INTERNALDATE is taken, with a WARN.
  - **Without it,** the mails of the last 7 days (`SINCE`).
- **Read without marking:** `BODY.PEEK[]`; a mail above 64 MiB by its header only, its body named
  as not read.
- **Marked once the router took its message:** `+FLAGS.SILENT ($FluxbeeDone)`, or `\Seen` where
  the server takes no keywords. A crash between the two can repeat one mail; the processor's
  in-memory cache drops a Message-ID it sent in the last 10 minutes, and that mail is marked.
- **Waiting:** IDLE where the server has it, renewed every 28 minutes; else a poll every
  `poll_seconds`. A session that fails opens again after 5 s, doubling up to 60 s.
- **Each mail:** io-common's inbound processor looks up or provisions its sender (channel `email`,
  the sender's address, a human), and stamps the person as `dst_ilk`. The message goes to
  `io.dst_node`, with `meta.ich` `email://<address>` and the thread id io-mail computes from the
  mailbox and the thread's root. Its `meta.context.io` has the design's shape (§3.4 there):
  `sender.ed` is identity's virtual flag of the sender's ILK, and `people.to` and `people.cc` name
  only what identity's shared memory holds for each address (an ED's address, a Cloud login, a
  person of the tenant); nobody is provisioned for them.
- **Notices,** never answered (the AI runtime's, [io-common](io-common.md) `notice`: a confirmed
  ED's conscious runs its model for a copy, a machine's mail or a bounce, and notes what matters),
  the first that holds: a delivery report (`bounce`, naming the failed recipients; a recipient the
  server refuses at the send is a `bounce` of the node's own, §4); a machine's mail
  (`machine`: `Auto-Submitted` other than `no`, `Precedence` bulk, junk, list or auto_reply,
  `List-Id`, `List-Unsubscribe`, an empty `Return-Path`, a report that is not a delivery status);
  the ED only copied (`copy`: in `Cc`, in neither `To` nor `Cc`, or the mail from its own
  address); past the loop bound (`loop_bound`: after `answers` answers to the sender in the thread
  within `minutes`). A notice's message carries no `reply_target`.
- **The text the agent reads:** the model reads the message's text and not its context, so the
  text starts with the mail's `Subject`, `From`, `To` and `Cc` lines, then what the sender wrote
  now (the quoted history and a signature after `-- ` cut; a forward kept whole), then a line per
  skipped attachment.
- **Attachments:** to blobs within text/v1's bounds (8, 20 MiB each, 40 MiB in all) and types
  (JPEG, PNG, WebP, GIF, PDF, plain text, markdown, JSON); a file sent as
  `application/octet-stream` is typed by its name. The rest are named, as
  `[attachment skipped: contract.docx (application/vnd…)]`; the inline images an HTML body shows are
  skipped silently.
- **The ED's address on the ED:** once identity confirms the person, io-common's
  `register_own_address(person, "email", address)` (§3.6 there), again for another person or
  address. A refusal (`ADDRESS_TAKEN`, `NOT_ITS_CHANNEL`) is not tried again; a failure is, every
  60 s. The log and `extensions.own_address` say how it stands.

## 4. Sending

- **The conscious's reply** carries back the mail's `reply_target` (kind `mail_reply`); a reply
  without it is dropped with a WARN. Its attachments are not sent (left for later, §11 there).
- **A session of its own:** a second IMAP session, so the reading session's IDLE is not disturbed:
  `EXAMINE INBOX`, the answered mail found by its Message-ID (`UID SEARCH HEADER Message-ID`) for
  the quote, then the copy appended to Sent.
- **The mail:** from the ED's name (identity's) and address; `To` the sender (its `Reply-To` when it
  names one) and the mail's `To`, `Cc` the mail's `Cc`, without the ED's address or repeats; a
  single `Re:`; `In-Reply-To` and `References` (the first, which roots the thread, and the latest,
  at most 20); a new Message-ID on the ED's domain; the date; text and HTML (the markdown
  flattened, and rendered with raw HTML shown as text and images as links); the answered mail
  quoted below ("On <date>, <name> wrote:" and `> ` lines, a blockquote in the HTML).
- **SMTP submission,** a small client of the node's own, since the verification path is IMAP's
  (§5): TLS from the first byte (465) or `STARTTLS` (587), `EHLO` with the host's name,
  `AUTH PLAIN` or `AUTH LOGIN`, `MAIL FROM` the ED's address, a `RCPT TO` per recipient, `DATA`. A
  failure that may pass is tried again, three times in all; a refusal is not.
- **A recipient the server refuses** at `RCPT TO` does not get the reply, and the others do; when
  it refuses them all, the mail is not sent. A WARN names each, and the conscious is told of each
  as of a delivery report: one message to `io.dst_node` per refused recipient, in the reply's
  thread, with `meta.context.io.notice = {"kind": "bounce", "detail": {"recipient", "reply",
  "at": "send"}}` (the address, and the server's reply), so it is kept and not answered.
  - **Built as a received mail's message is** (§3), through io-common's inbound processor: its
    context is the reply's own (the ED as the sender, the reply's Message-ID, date, subject and
    people), with no `reply_target`.
  - **Its text** is a note, `[the reply was not delivered to <address>: the mail server refused
    that recipient (<reply>)]`.
  - **Written by the node:** its own ILK is the message's `src_ilk`, so nobody is looked up or
    provisioned. The ED is `dst_ilk`, as for every message.
  - **Its dedup key is its own** (the reply's Message-ID and the address), so a refusal is told
    once.
- **The copy in Sent:** in the mailbox with the `\Sent` special use, else one named `Sent`, else
  `Sent` (made when the server answers `TRYCREATE`), marked `\Seen`.
- **The loop bound** counts an answer to each recipient the server took.

## 5. Certificates

One verification path for IMAP and SMTP, rustls on `ring` only:

- **Without `tls_fingerprint`:** the certificate chains to a public authority (Mozilla's roots, as
  webpki-roots carries them) and names the host.
- **With it:** exactly the leaf certificate whose DER's SHA-256 it is, and no other, whatever its
  name or issuer; the handshake's signature is still checked against that certificate's key with
  ring's algorithms.
- **A certificate refused** is named in the status: `untrusted_certificate`, its fingerprint (as
  `tls_fingerprint` would pin it), subject and issuer, for the user to accept in Cloud
  (stage 4 §2.6). A check is never turned off.

## 6. Status

`NODE_STATUS_GET` answers the SDK's managed status for the config (`HEALTHY` only while
`CONFIGURED`, its reason in `last_error`), with the node's extensions; `STATUS` carries them too.

```json
{
  "status": "ok", "health_state": "HEALTHY", "lifecycle_state": "CONFIGURED",
  "extensions": {
    "connection": {"state": "connected"},
    "person_ilk": {"ilk": "ilk:…", "confirmed": true},
    "mailbox": {"idle": true, "keywords": true, "last_check_at_ms": 1795874531000},
    "own_address": {"address": "laura@acme.example", "person_ilk": "ilk:…", "state": "registered"}
  }
}
```

- **`connection`** (io-common's `ConnectionStatus`, §3.7 there): IMAP's state; once IMAP is
  connected, SMTP's, which is checked at each new config or password and every minute while it
  fails: `connecting` until it is checked. So `connected` means both servers take the login.
  `auth_failed`, `untrusted_certificate` (with `fingerprint`, `subject`, `issuer`) and
  `unreachable` carry the server's detail, `IMAP:` or `SMTP:` first.
- **`person_ilk`:** whether identity confirms the person (io-common §3.4).
- **`mailbox`:** whether the server has IDLE and takes the keyword (null until a session selects the
  inbox), and when the node last looked for new mail.
- **`own_address`:** `pending`, `registered`, `refused` or `failed`, with identity's detail.

## 7. Limits

- The inbox only, one mailbox per node, one email per ED (stage 4 §2.4).
- A mail that arrived before `io.take_since` is never taken; without it, a mail older than 7 days,
  even one that came while the node was down longer.
- Sending attachments is left for later; so is a provider's own thread id (Gmail's, release 4E).
- Without encoding_rs's tables, a mail in a multi-byte Asian charset (Shift_JIS, GB2312, Big5,
  EUC-KR) is read as best effort.
- The loop bound and the dedup cache live in memory: a restart forgets them.
