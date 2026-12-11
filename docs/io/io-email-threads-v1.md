# io.email.imap: each mail in its conversation, by an index

**Status: proposed (2026-12-11), for the operator's review.** Nothing of it is built. Stage 0's first
half is measured: Gmail groups what this design sends (§7). It answers
FINDINGS A-481, the grouping [io-email-imap-v1](io-email-imap-v1.md) §17 left open, and forwards,
on the operator's premise:

- *"tenemos que poder enviar y recibir emails con un FW o RE, lo que sea.. y si google no lo acepta
  estamos muertos.. o sea, tiene que funcionar"*;
- *"la incompatibilidad para atras no me preocupa"*;
- *"avancemos con la premisa de resolver todo lo necesario, si es necesario que el nodo IO tenga db,
  la tendra"*.

It stands on io-email-imap-v1 and changes its §7 (a mail's conversation, the history's cut), §8
(bounces, `ed_answer`), §9 (the quote) and §11 (a mail the ED writes first). What it does not name
stays as v1 says. §8 lists what the operator decides.

## 1. Why

### 1.1 How a mail finds its conversation today

- **A mail's conversation is its thread's root:** the first id of `References`, else of
  `In-Reply-To`, else its own `Message-ID` (`root`, nodes/io/email/src/read.rs). The skeleton makes
  the thread id of the mailbox and that root (`conversation_ids`), so the IO keeps nothing.
- **A conversation the ED opens** (`case_write`, a task's `to`) has a root no mail carries: `open`
  makes it, and each mail the ED writes in it names it alone in `References` (v1 §11).
- It holds while every client answers with the whole chain: the parent's `References`, then the
  parent's id (RFC 5322 §3.6.4).

### 1.2 What fails

1. **A reply without the chain (A-481).** A client that answers with `In-Reply-To` alone, or with
   the parent alone in `References`, gives its mail another root, so the mail starts another
   conversation:
   - the ED reads it without its turns before (its memory is per thread), and without the quote,
     which is cut since the mail names one of the ED's own;
   - a case does not see its person write, so its route stays the old one, and the next `case_tell`
     goes as a new mail whose first line is its subject. 0.1.200's gate sent two such mails.

   Gmail on the web gives the chain (measured 2026-12-11, A-481). Outlook, Apple Mail and phones
   are not measured; RFC 5322 asks both fields only as a SHOULD, and senders that leave out
   `References` are reported.
2. **The ED's mails in a conversation it opened (v1 §17).** Each goes as a new mail with a subject of
   its own, its text's first line, so Gmail shows two of them as two threads (gate0289). A follow-up
   before the person answers, a `case_tell` or a reminder that comes due, goes the same way.
   - It is the subject that splits them. v1 §17 blamed the root no mail carries, but gate0289's two
     mails had two subjects; stage 0 sent two with one subject and such a root, and Gmail grouped
     them (§7).
3. **Forwards.** The ED cannot forward a mail. A forward it gets can lose what it forwards to the
   history's cut: Outlook writes the forwarded mail under the same block it quotes with (`From`,
   `Sent`, `To`, `Subject`), and that block is cut when the forward names one of the ED's mails.

### 1.3 What it takes

The IO knowing which conversation each mail is in, by its id. Mail clients do the same: they keep a
table of Message-IDs and thread by `References` and `In-Reply-To` (Jamie Zawinski's algorithm, from
Netscape's mail, Thunderbird's ancestor). Nothing else gives it to the IO:

- **no library:** async-imap (the IO's, from rust-imap), rust-imap (an alpha that looks for
  maintainers) and Pimalaya's io-imap 0.12 speak the protocol and leave threads to the server;
- **not the server:** IMAP's `THREAD` (RFC 5256) threads one folder, so the ED's own mails in Sent
  are not in it, and Gmail has no `THREAD`. Checked: the lab's Dovecot announces
  `THREAD=REFERENCES`, `THREAD=REFS` and `THREAD=ORDEREDSUBJECT`; Gmail, `X-GM-EXT-1` and no
  `THREAD`.

A conversation carried in the Message-ID itself was turned down: *"es un parche"*. It does not
place a reply that names only another mail of the thread, nor does it give a follow-up its
conversation's subject, for which the IO must know the mails before it.

## 2. The index

### 2.1 Where it lives

- **One SQLite file, `threads.db`,** in the node's own directory
  (`/var/lib/fluxbee/nodes/IO/<node>/`), made as the ED's `cases.db` is (`CaseStore::open`,
  crates/fluxbee_ai_sdk/src/cases.rs): the directory 0700, the file 0600 before SQLite opens it,
  WAL, one connection behind a lock. rusqlite 0.31 with its bundled SQLite, as the root workspace
  has it.
- **The skeleton gives a channel its directory.** `Channel::start` gets only its `Config` today
  (nodes/io/skeleton/src/channel.rs), while the skeleton knows the directory: `nodes_root` and the
  node's name (`managed_node_instance_dir_with_root`). A channel's own data is no gap of the mail's
  alone (a WhatsApp IO keeps a session), so it is the skeleton's, written in
  [the IO spec](io-skeleton-v1.md): a gap of the skeleton is redefined in the skeleton.
- **It goes with the node.** A node made again for the same mailbox builds it from the mailbox
  (§2.4).
- **The marks stay** (v1 §6): `$FluxbeeDone` says a mail was taken; the index says which
  conversation it is in.

### 2.2 What it keeps

- **Each mail the IO took or sent:**
  - its id: the `Message-ID` as the IO uses it, without `<>`, or the one the IO made for a mail
    with none;
  - its conversation; whether it came or went; its date (`Date`, else INTERNALDATE; for one the ED
    sent, the send's);
  - what continuing from it takes: its subject, its people (`From` or `Reply-To`, `To`, `Cc`, at
    most 51 as a reply's) and its chain (`References`, else `In-Reply-To`, cut at 20 as v1 §9
    cuts it);
  - where it is: INBOX's UIDVALIDITY and UID for a mail that came; the Sent folder for one the ED
    sent;
  - for the ED's own, whether it went (§4.4).
- **Each id a mail names** (`In-Reply-To`, `References`) that is no mail of the index: the
  conversation of the first mail that named it. A reply that names only an older mail of the
  thread, one the ED never got, finds its conversation too.
- **Each conversation:** its key, which is the root as today (the skeleton's
  `Conversation::channel(key)`), and its last mail.
- **No body and no file:** the mail stays in the mailbox. *"que el IO mantenga los emails que le
  llegan me parece demasiado para un IO"*: the index keeps where each mail is and which
  conversation it is in.
- **Personal data:** addresses, names and subjects, as the mailbox itself holds them.

### 2.3 Its size

- About 1 KB a mail: 100 mails a day are some 36 MB a year.
- A conversation quiet for 400 days leaves the index, once a day (§8, point 1). A reply to a mail
  that left is placed by the root, as today.
- The status counts its mails and conversations.

### 2.4 Built from the mailbox

- **When the file is not there at the start:** the first start of each node on the release, a node
  made again, a disk lost.
- **From the headers** of INBOX and of the Sent folder (on Gmail, the folder it marks `\Sent`), of
  the last 400 days, the oldest first, each placed by §3's rule. No body is read
  (`BODY.PEEK[HEADER.FIELDS (…)]`).
- **Before INBOX is read:** a mail that comes meanwhile waits in the mailbox.
- **Said once:** an INFO with the mails, the conversations and the seconds, and the status says it
  while it builds (§8, point 2).
- **The keys come out as they were** while the mailbox holds the mails. A conversation the ED opens
  keeps its key even on a server with no Sent folder: its key is its first mail's id (§4.2), which
  every reply names.

### 2.5 When it cannot be written

A full disk, a file the IO cannot open: the IO goes on by the root alone, as today, with a WARN and
the status `DEGRADED` (`index_unavailable`), until a start finds it writable.

## 3. A mail that comes: its conversation

### 3.1 The rule

1. **Its own id in the index:** that mail's conversation. A mail taken again, or one of the ED's
   own back in INBOX (Gmail leaves there the mails a mailbox sends itself).
2. **Else the first id it names that the index has:** `In-Reply-To`, then `References` from the
   last to the first, so the nearest mail decides.
3. **Else its root,** as today: the first of `References`, else `In-Reply-To`, else its own id.

- It is recorded before the skeleton takes it, so a mail the skeleton takes later keeps its
  conversation.
- A conversation's key never changes, and two conversations never merge: two that a cut chain split
  before the index stay two.
- The thread id comes from the mailbox and the key, as today: only the key a mail gets changes.

### 3.2 What follows the conversation, not the root

- **A delivery report** (v1 §8's bounce): the mail it returns is one of the ED's, which the index
  has, so the report goes in that mail's conversation. Else in the root of the headers it returns,
  as today.
- **`loop_bound`'s count and the notice of a recipient refused at the send** (v1 §10) take the
  conversation's key from the index. The root a send computes today (the first of the answered
  mail's chain) would be another once §3.1 places a mail by an id it names.

### 3.3 The history's cut

- **Cut when the mail names a mail the index has,** one that came or one the ED sent: the ED's
  memory holds that conversation's turns. Today it is cut when the mail names one of the ED's own
  (`carries_own`), so a reply that names only the person's mail before keeps its whole history, and
  one that started another conversation (A-481) lost it.
- **Whole otherwise,** as today: someone adding the ED to a thread.
- **A forward is never cut:** what it forwards is new to the ED. A forward is a mail whose subject
  starts with a forward's mark (`Fwd:`, `Fw:`, `RV:`, `Enc:`, `TR:`, `WG:`, `I:`: the quoted
  history's six languages), or whose body carries a forward's line (Gmail's
  `---------- Forwarded message ---------`, Thunderbird's `-------- Forwarded Message --------`,
  Apple Mail's `Begin forwarded message:`, and their translations).
- **A forward's conversation is §3.1's:** one that names a mail of a conversation joins it, and one
  that names none starts its own. What Gmail and Outlook write in a forward's headers is measured
  (§7), not assumed.

## 4. A mail the ED sends

### 4.1 An answer

As today (v1 §9): to the mail the route names, as a reply-all, with `Re: ` and its subject, its
chain, and its quote. It is recorded in that mail's conversation.

### 4.2 The first mail of a conversation the ED opens

- **`open` makes the key as today,** a Message-ID with the ED's mark; nothing is sent and nothing
  is kept.
- **The key is the first mail's own `Message-ID`,** no longer a root no mail carries. The first
  mail goes with no `In-Reply-To` and no `References`, and its subject is its text's first line, as
  today.
- **Any reply names it,** so it falls in its conversation by §3.1, and by the root alone too: a
  reply with `In-Reply-To` alone names that mail, where today it misses the root (A-481). Gmail does
  not ask for this change; the replies do.
- The params stay `{root}`: a conversation's first mail is its root.

### 4.3 A mail in a conversation that has mails

- **A `mail_new` whose conversation has mails goes as an answer to the conversation's last mail,**
  one that came or one the ED sent. That is a `case_tell` or a reminder before the person answers,
  or any send while the case's route is still the open's:
  - `In-Reply-To` that mail, and `References` its chain and its id;
  - `Re: ` and its subject; a first line `Subject: …` is taken out, as from an answer;
  - to its people as a reply-all builds them, the route's address first;
  - its quote (§8, point 4).
- **Only a new conversation gets a subject of its own:** `case_write` always opens one.
- **Gmail groups it** with the mail it answers: measured (§7, stage 0). Every mail after the first
  keeps the subject, its marks aside, and names a mail the person has.

### 4.4 Recorded before it goes

- **A send is recorded before SMTP and settled after it:** one that went stays; one that did not go
  leaves (a `Retry`, a `Later`, a `Failed` before the body); one that may have gone (no answer
  after the body, v1 §10) stays.
- **A conversation's first mail is claimed by that record:** of two sends at once in a new
  conversation, the second goes as an answer to the first.
- **A retry of a first mail** goes again with the key as its id, as the same mail should.

### 4.5 The quote

The mail answered, looked up where the index says it is: INBOX for one that came, the Sent folder
for one of the ED's (on Gmail, `[Gmail]/Sent Mail`, where Gmail keeps it), by its UID when the
index has it, else by its `Message-ID`. 10 s at most, as today.

### 4.6 Two EDs in one mail (v1 §8; A-456, A-474)

- **Today** another ED's mail is a copy (`ed_answer`, unanswered) when what it answers is no mail
  of this ED's (`is_eds_answer_to_another`, nodes/io/email/src/notice.rs). A first mail answers
  nothing, since its `References` name only its writer's own root.
- **With §4.3,** another ED's follow-up answers that ED's own first mail, so the ED it is written to
  would take it for an answer to someone else and leave it unanswered.
- **Proposed:** a mail of another ED that answers only mails of its own writer answers nobody else,
  and is answered as anyone's. A-456 still holds: one ED's answer to a person, which the other ED
  gets by the reply-all, answers that person's mail.

## 5. Forwards the ED sends

- **Today the ED cannot forward.** A forward, as mail clients make it, is a new mail: `Fwd: ` and
  the subject, the writer's text, then the forwarded mail's `From`, `Date`, `Subject`, `To` and
  `Cc` and its body, with its files attached.
- **The IO can make it:** it fetches the forwarded mail from the mailbox, where the index says it
  is.
- **It goes in a conversation of its own** with its recipient, as `case_write` opens one.
- **It needs more than the IO:** the ED naming the mail it forwards (the turn's mail at least), and
  the skeleton carrying that to the IO. A message that forwards an arrival is no mail's alone
  (WhatsApp and Slack forward too), so the AI SDK and the skeleton change, and it has its own talk
  before it is built (stage 3; §8, point 6).

## 6. What does not change

- The AI SDK, the cases and their routes, the tasks.
- The reply kinds and their params: `mail_reply`'s, and `mail_new`'s `{root}`.
- The thread id's function, so the ED's memory per thread holds across the release.
- The skeleton, but for the channel's directory (§2.1).
- The notices but `ed_answer` (§4.6); the files, the body, the copy in Sent (v1 §9); the sends'
  outcomes (v1 §10).

## 7. Stages and gates

### Stage 0: measured first, with no code

- **Gmail's grouping, measured 2026-12-11** by a script, from the test ED's mailbox at `ed.fluxbee.ai`
  to the gate's Gmail mailbox, read by `X-GM-THRID`:

  | Two mails | Subject | Chain | Gmail |
  |---|---|---|---|
  | this design's (§4.2, §4.3) | `S`, then `Re: S` | the second names the first in `In-Reply-To` and `References` | **one thread** |
  | the control | `S` in both | both name a root no mail carries, as today | one thread |
  | gate0289's, 2026-12-07 | two subjects | both name a root no mail carries | two threads |

  - So the subject splits them, not the root. Not isolated: a right chain under another subject,
    which this design never sends.
  - The four came to the inbox, with DKIM, SPF and DMARC passed. B-19 stays open: it is one
    mailbox.
- **What Gmail on the web writes in a forward,** pending: the operator forwards a mail to the test
  ED's mailbox once; its headers are read with A-481's tools.

### Stage 1: the index and §3

- The skeleton's directory for a channel; `threads.db`; its build from the mailbox (§2.4); §3's
  rule, what follows it, and the cut.
- On its own branch.

### Stage 2: what the ED sends

- §4.2 to §4.6.
- On its own branch, on stage 1's.
- Stages 1 and 2 go in one release: they are one binary, and the proof that the IO's own mails are
  grouped needs both (§8, point 5).

### The release's gate, on 8.x

- **The release's smoke:** `run_node`, and the standing ED's mailbox before, during and after.
- **The build at the deploy:** every io.email.imap node builds its index from its mailbox; its
  counts and seconds are read, the standing ED's included.
- **A person's conversation over three rounds,** their replies with the whole chain, with
  `In-Reply-To` alone, and with the parent alone in `References`: one conversation; the ED's
  answers use the turns before; the quote cut.
- **0.1.200's `several`, again:** a case with two people who answer with the parent alone; the case
  sees each write in their conversation, and `case_tell` answers there.
- **Gmail groups (the proof):** an ED opens a conversation with the gate's Gmail mailbox; a
  `case_tell` and a reminder before any answer; an answer from that mailbox by SMTP with
  `In-Reply-To` alone; the ED's answer to it. One `X-GM-THRID` for all.
- **Two EDs:** one opens a conversation with the other and writes twice before an answer; both
  mails are answered. A-456's mail to both: each answers once.
- **A bounce, and a recipient refused at the send:** each notice in its conversation.
- **Forwards,** in Gmail's and Outlook's shapes: never cut.
- **The index lost:** the node stopped, the file removed, the node started: it is built again, and
  a reply to an older mail is placed.
- **A restart:** nothing taken twice, the index kept.
- **The operator's Gmail, once:** a real client.
- **Timings:** a mail's placement, a send's record, the build per thousand mails.

### Stage 3: forwards the ED sends (§5)

After its own talk.

## 8. For the operator to decide

1. **How long the index keeps a conversation:** 400 days after its last mail, proposed. Past it, a
   reply is placed by its root, as today.
2. **The build at the start when the index is missing,** with no one asking but said in the log and
   the status, over the last 400 days: proposed. Without it, every node starts the release with an
   empty index, and its conversations before it rely on the root as today.
3. **A-482, here:** the IO takes out a first line that is a subject line in the quoted history's
   languages (`Asunto:`, `Assunto:`, `Objet :`, `Betreff:`, `Oggetto:`, besides `Subject:`): from an
   answer or a follow-up, the line goes; in a new mail, it is the subject. Proposed; otherwise A-482
   stays with the AI side.
4. **A follow-up quotes the conversation's last mail,** as a client's reply does: proposed.
5. **Stages 1 and 2 in one release:** proposed.
6. **Forwards the ED sends:** when their talk comes, and how the ED names the mail it forwards.
