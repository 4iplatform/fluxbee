# io.email.imap: each mail in its conversation, by an index

> **Replaced in part (the operator's decisions of 2026-12-19; not built yet):** §4.1, an answer that goes to
> the mail the route names. The node reads how to answer from its index and from the mailbox alone, and what
> answers no message continues the conversation from its last mail. See [the ICH and a person's
> identifiers](../ich-and-identifiers-v1.md) §6.2 and §10. The index itself, its 400 days and §4.2 stand.

**Status: approved (the operator, 2026-12-11: §8's points 1 to 5); stages 1 and 2 live in 0.1.201
(2026-12-11), their gate passed on 8.x, the operator's own Gmail included (the same day, on 0.1.202).**
Stage 3, forwards the ED sends, was talked on 2026-12-11: its design is
[digital-executive-v1-forwards](../digital-executive-v1-forwards.md), for every channel; live in 0.1.205
(2026-12-11), its gate passed on 8.x but for a forward's subject (FINDINGS A-488, fixed in 0.1.206). It answers
FINDINGS A-481, the grouping [io-email-imap-v1](io-email-imap-v1.md) §17 left open, and forwards,
on the operator's premise:

- *"tenemos que poder enviar y recibir emails con un FW o RE, lo que sea.. y si google no lo acepta
  estamos muertos.. o sea, tiene que funcionar"*;
- *"la incompatibilidad para atras no me preocupa"*;
- *"avancemos con la premisa de resolver todo lo necesario, si es necesario que el nodo IO tenga db,
  la tendra"*.

It stands on io-email-imap-v1 and changes its §7 (a mail's conversation, the history's cut), §8
(bounces, `ed_answer`), §9 (the quote) and §11 (a mail the ED writes first). What it does not name
stays as v1 says. §8 lists what the operator decided.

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
- **Each node has its own.** Nothing is central: an IO node serves one mailbox, and its index is that
  mailbox's alone. An index of another mailbox (the node's address changed) is emptied and built
  again.
- **The skeleton gives a channel its directory,** `Channel::start`'s `dir`, and shows what the channel
  says of itself in the node's status (`Channel::status`). Neither is a gap of the mail's alone (a
  WhatsApp IO keeps a session), so both are the skeleton's, written in
  [the IO spec](io-skeleton-v1.md) (rows 3 and 4).
- **It goes with the node.** A node made again for the same mailbox builds it from the mailbox
  (§2.4). So does one whose file is broken, or of another shape.
- **The marks stay** (v1 §6): `$FluxbeeDone` says a mail was taken; the index says which
  conversation it is in.

### 2.2 What it keeps

- **Each mail of INBOX and of the Sent folder:**
  - its id: the `Message-ID` as the IO uses it, without `<>`, or the one the IO made for a mail
    with none;
  - its conversation;
  - whether the ED's memory has it: a mail the ED was given, or one it sent. One from before the
    ED's connection is in the mailbox and not in its memory (§3.3).
- **Each id a mail names** (`In-Reply-To`, `References`) that is no mail of the mailbox: the
  conversation of the first mail that named it. A reply that names only an older mail of the
  thread, one the ED never got, finds its conversation too.
- **Each conversation:** its key, which is the root as today (the skeleton's
  `Conversation::channel(key)`), and when its last mail came or went.
- **Of each conversation's last mail, and of no other** (stage 2), what continuing from it takes: the
  params of a reply to it (v1 §7) with whom it answers to among its people, and whether it went from
  the mailbox, so the quote is looked for in Sent (§4.5). A follow-up answers the last mail alone, so
  the others' would never be read. Its last mail is the last that may be answered: a bounce, a
  machine's mail (v1 §8) and the skeleton's notices are none.
- **No body and no file:** the mail stays in the mailbox. *"que el IO mantenga los emails que le
  llegan me parece demasiado para un IO"*: the index keeps which conversation each mail is in.
- **Personal data:** ids; and of each conversation's last mail its addresses, names and subject, as
  the mailbox itself holds them.

### 2.3 Its size

- **The operator's bound:** *"pensa que cada casilla de correo guarda 400*50 ... sino baja la cantidad
  de dias"*, for each node keeps its own. 50 mails a day over 400 days are 20,000 mails.
- **Measured** on a file of 20,000 mails (synthetic: ids of 75 characters), with what §2.2 keeps of
  the last mail of each conversation, and with the same kept of every mail, as first proposed:

  | The mails | The last mail's alone | Every mail's |
  |---|---|---|
  | conversations of 4, with 3 people | 9 MB | 20 MB |
  | every mail its own conversation (notices) | 13 MB | 18 MB |
  | conversations of 30, with 12 people | 8 MB | 100 MB |

  So some 10 MB a mailbox at that rate, and 1 GB for 100 of them on one hive. 400 days stay.
- A conversation quiet for 400 days leaves the index, looked at once a day (§8, point 1). A reply to a
  mail that left is placed by the root, as today.
- The status counts its mails and conversations (`extensions.channel.threads`).

### 2.4 Built from the mailbox

- **Whole when the file is new:** the first start of each node on the release, a node made again, a
  disk lost.
- **What it misses, at each start of an instance:** from a day before the last time it had it all. It
  costs little, and it heals by itself what the index could have missed: a mail sent as the node died,
  a disk that was full, a machine put back to an older snapshot, a mail a person sent from the mailbox
  by hand.
- **From the headers** of INBOX and of the Sent folder (on Gmail, the folder it marks `\Sent`), of
  the last 400 days at most, the oldest first, 500 at a time, each placed by §3's rule. No body is
  read (`BODY.PEEK[HEADER.FIELDS (…)]`) and nothing is marked. One cut short goes on from where it
  was.
- **Before INBOX is read:** a mail that comes meanwhile waits in the mailbox.
- **Never in INBOX's way:** it is tried three times, each with a new session; then the node goes on
  with what the index has, and its status says so (`DEGRADED`, `index_incomplete`).
- **Said once:** an INFO with the mails, the conversations and the time, and the status says
  `building` while it lasts (§8, point 2).
- **The keys come out as they were** while the mailbox holds the mails. A conversation the ED opens
  keeps its key even on a server with no Sent folder: its key is its first mail's id (§4.2), which
  every reply names.

### 2.5 When it cannot be written

A full disk, a file the IO cannot open: the IO goes on by the root alone, as today, with a WARN and
the status `DEGRADED` (`index_unavailable`), until a start finds it writable. That start reads what
was missed meanwhile (§2.4).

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
  as today. The ids of the mail it returns count as the nearest it names.
  The mailbox's read takes headers alone, and a report's name no mail: in an index built again it
  is a conversation of its own, which changes nothing, as no one answers it.
- **The notice of a recipient refused at the send** (v1 §10) takes the conversation's key from
  the index (so did `loop_bound`'s count, gone since 0.1.229, FINDINGS A-549). The root a send computes today (the first of the answered
  mail's chain) would be another once §3.1 places a mail by an id it names.

### 3.3 The history's cut

- **Cut when the mail names one the ED's memory has, in the conversation it falls in:** a mail the ED
  was given, or one it sent. Before the index it was cut when the mail named one of the ED's own
  (`carries_own`), so a reply that named only the person's mail before kept its whole history, and
  one that started another conversation (A-481) lost it.
  - The index has the mails from before the ED's connection too, so it can place a reply to them.
    The ED never read them: a mail that names only those keeps its history.
- **Whole otherwise,** as today: someone adding the ED to a thread.
- **A forward is never cut:** what it forwards is new to the ED. A forward is a mail whose subject
  starts with a forward's mark (`Fwd:`, `Fw:`, `RV:`, `Enc:`, `TR:`, `WG:`, `I:`: the quoted
  history's six languages), or whose body carries a forward's line (Gmail's
  `---------- Forwarded message ---------`, Thunderbird's `-------- Forwarded Message --------`,
  Apple Mail's `Begin forwarded message:`, and their translations). That line below the start of the
  quoted history is the history's: the mail answers one that forwarded.
- **A forward's conversation is §3.1's:** one that names a mail of a conversation joins it, and one
  that names none starts its own. Gmail names the mail it forwards, and its whole thread (§7), so
  forwarding to the ED a mail of its own conversation stays in it, and two forwards of one thread the
  ED never saw fall in one conversation. Outlook's is not measured.

## 4. A mail the ED sends

### 4.1 An answer

As today (v1 §9): to the mail the route names, as a reply-all, with `Re: ` and its subject, its
chain, and its quote. It is recorded in that mail's conversation.

### 4.2 The first mail of a conversation the ED opens

- **`open` makes the key as today,** a Message-ID with the ED's mark; nothing is sent. The index
  keeps the conversation, with no mail yet: so the next mail is known to be its first.
- **The key is the first mail's own `Message-ID`,** no longer a root no mail carries. The first
  mail goes with no `In-Reply-To` and no `References`, and its subject is its text's first line, as
  today.
- **Any reply names it,** so it falls in its conversation by §3.1, and by the root alone too: a
  reply with `In-Reply-To` alone names that mail, where today it misses the root (A-481). Gmail does
  not ask for this change; the replies do.
- The params stay `{root}`: a conversation's first mail is its root.
- **When the index cannot say** (it was lost after the `open`, it cannot be written, the open is from
  before the release), the mail goes as until now: an id of its own and the key in `References`.
  Never a second mail with the key as its id: Gmail shows one of two mails with one Message-ID.

### 4.3 A mail in a conversation that has mails

- **A `mail_new` whose conversation has mails goes as an answer to the conversation's last mail,**
  one that came or one the ED sent. That is a `case_tell` or a reminder before the person answers,
  or any send while the case's route is still the open's:
  - `In-Reply-To` that mail, and `References` its chain and its id;
  - `Re: ` and its subject; a first line `Subject: …` is taken out, as from an answer;
  - to the route's address first, and to its people as a reply-all has them;
  - its quote (§8, point 4).
- **Only a new conversation gets a subject of its own:** `case_write` always opens one.
- **Gmail groups it** with the mail it answers: measured (§7, stage 0). Every mail after the first
  keeps the subject, its marks aside, and names a mail the person has.

### 4.4 Recorded before it goes

- **A send is recorded before SMTP and settled after it:** one that went stays; one that did not go
  leaves (a `Retry`, a `Later`, a 5xx, every recipient refused), and the conversation's last mail is
  again the one before it; one that may have gone (no answer after the body, v1 §10) stays.
- **The second of two sends in a new conversation** answers the first: the skeleton sends one at a
  time, so it finds the first recorded.
- **A retry of a first mail** goes again with the key as its id, as the same mail should.

### 4.5 The quote

The mail answered, looked up by its `Message-ID` where the index says it is: INBOX for one that came,
the Sent folder for one of the ED's (on Gmail, `[Gmail]/Sent Mail`, where Gmail keeps it). 10 s at
most, as today.

### 4.6 Two EDs in one mail (v1 §8; A-456, A-474)

- **Until 0.1.200** another ED's mail was a copy (`ed_answer`, unanswered) when what it answers is no
  mail of this ED's (`is_eds_answer_to_another`, nodes/io/email/src/notice.rs). A first mail answered
  nothing, since its `References` named only its writer's own root.
- **With §4.3,** another ED's follow-up answers that ED's own first mail, so the ED it is written to
  would take it for an answer to someone else and leave it unanswered.
- **So** a mail of another ED that answers only mails of its own writer answers nobody else, and is
  answered as anyone's. A-456 still holds: one ED's answer to a person, which the other ED gets by
  the reply-all, answers that person's mail.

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
- The skeleton, but for the channel's directory and what it says of itself (§2.1).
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
- **What Gmail on the web writes in a forward,** measured 2026-12-11: the operator forwarded to the
  test ED's mailbox a mail that ED had sent them.
  - The subject takes `Fwd: `, and the body `---------- Forwarded message ---------` over the mail's
    `From`, `Date`, `Subject` and `To`: §3.3 tells it by either.
  - `In-Reply-To` names the mail forwarded, and `References` its whole chain and itself, as a reply's
    do. So the headers alone do not tell a forward from a reply, and §3.1 places it with no rule of
    its own.

### Stage 1: the index and §3

- The skeleton's directory for a channel and its own word in the status; `threads.db`; its build from
  the mailbox (§2.4); §3's rule, what follows it, and the cut. A mail the ED sent is recorded once it
  went; §4.4's order is stage 2's.
- On its own branch, `coa/mail-index`.

### Stage 2: what the ED sends

- §4.2 to §4.6, and §8's points 3 and 4.
- On its own branch, `coa/mail-follow-ups`, on stage 1's.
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
- **The operator's Gmail, once:** a real client. Done 2026-12-11 on 0.1.202, from Gmail on the web:
  a first mail, a reply, a reminder the ED sent by itself and a forward of one of its mails, all
  one conversation, each answer the next one's `In-Reply-To`, with the whole chain; the forward
  read whole and answered in 18 s. Every mail of the ED reached them.
- **Timings:** a mail's placement, a send's record, the build per thousand mails.

### Stage 3: forwards the ED sends (§5)

Talked on 2026-12-11; its design and gate are in
[digital-executive-v1-forwards](../digital-executive-v1-forwards.md). Live in 0.1.205 (2026-12-11).

## 8. Decided by the operator

Points 1 to 5, as proposed (2026-12-11: *"respecto de los puntos concuerdo"*), with the size in mind
(§2.3). Point 6 was decided in its own talk.

1. **How long the index keeps a conversation:** 400 days after its last mail. Past it, a reply is
   placed by its root, as today.
2. **The build at the start when the index is missing,** with no one asking but said in the log and
   the status, over the last 400 days. Without it, every node would start the release with an empty
   index, and its conversations before it would rely on the root as today.
3. **A-482, here:** the IO takes out a first line that is a subject line in the quoted history's
   languages (`Asunto:`, `Assunto:`, `Objet :`, `Betreff:`, `Oggetto:`, besides `Subject:`), its label
   in bold or not: from an answer or a follow-up, the line goes; in a new mail, it is the subject.
4. **A follow-up quotes the conversation's last mail,** as a client's reply does.
5. **Stages 1 and 2 in one release.**
6. **Forwards the ED sends:** decided in their talk (2026-12-11). The ED forwards the message of the turn
   alone, as an option `forward` of `case_write` and `case_tell`, for every channel and across channels
   ([digital-executive-v1-forwards](../digital-executive-v1-forwards.md) §0).
