# The Digital Executive v1: it writes first (A-114)

> **Replaced in part (the operator's decisions of 2026-12-19; live in 0.1.223):** §0, §2.1 and §4, where the
> ED's software looks a person's address up in identity (`person_address`) and hands it to the IO. The ED's
> software reads no identifier: it names the person, by ILK or by an address it read in the message, and the
> IO node finds the identifier. The rule of 2026-12-09 (§7) stays, in two halves. See [the ICH and a person's
> identifiers](ich-and-identifiers-v1.md) §7.1, §10 and, for what its code fixed, §11.4.

**Status:** APPROVED, 2026-12-09, with §7's three points decided the same day; built for 0.1.197,
with what the code refined in §0; a person's address fixed for 0.1.198, by what 0.1.197's gate found
(§0). **Live in 0.1.198** (2026-12-09): its gate passed by name, by address and to another ED; the ED told
Juan in a new mail, not in his thread (§3; FINDINGS A-475). A first mail that began with the model's own
note is fixed in 0.1.199 (§2.4; FINDINGS A-476), validated on 8.x on 2026-12-10: its gate's four first
mails began with the mail itself. In the same gate Juan was not told of Carlos's answer at all (§3;
FINDINGS A-475). Read against the code of 0.1.196.

**Since 0.1.200 the ED writes first with `case_write`** ([the ED's
cases](digital-executive-v1-cases.md) §3.2, §3.3; FINDINGS A-475): it sends now, in the turn that
holds the request, and adds the person and the conversation to a case. `task_add`'s `to` and `for`
left, with the due turn's line for a first mail (§2.4) and io.email.imap's search for a note above
`Subject:`. §2.1 to §2.3 hold for `case_write`'s `to` as written; the rest of §2, and §3, are how
0.1.197 to 0.1.199 did it. The skeleton's side (§4) stays.

**By more than one medium** (the operator's decisions of 2026-12-29; live in 0.1.235, 2026-12-30): an ED
with several connections of its own writes first by any of them, the mailbox of §2.1 being one. Which one a
first message goes by is §2.6; the talk is in [io-slack-v1](io/io-slack-v1.md) §10.

**What it builds:** an ED writes to a person who did not write to it: a new mail, when someone asks
it or when it must. It does so with a task, whose conversation the software opens when the task is
set. Through the ED's own mailbox, with the person found by the software, never by the model.

**What it leaves working:** every other node. The IO's `CONVERSATION_OPEN` and io.email.imap's
`open` are built and stay as they are, but for the two points of §4. SY.timer, SY.identity, the
router and SY.admin change in nothing.

---

## 0. Decided

- **Writing first is the ED's, with a task** (the operator, 2026-12-03,
  [stage 2 of the IO skeleton](io/io-skeleton-v1-stage-2.md) §4): *"esto es ED no IO…
  mantengamos ciertos órdenes de ownership… me suena más a tareas el poder de iniciar esto"*. The
  ED decides whom to write and when; the IO only delivers.
- **The task opens the conversation when it is set.** The software finds the person in identity's
  shared memory, never the model. SY.timer's minute is fine: *"por los 60 sec no veo problema"*.
- **Built on 2026-12-03:** the skeleton's `CONVERSATION_OPEN` (a person's ILK in, the conversation
  out, nothing sent), io.email.imap's `open` (a new thread) and a new mail's subject as the ED's
  first line, `Subject: …` ([io.email.imap](io/io-email-imap-v1.md) §11). Not built: the ED's
  side.
- **An address nobody registered** (the operator, 2026-12-09: *"ok … a lo de las direcciones,
  avanza"*): the ED may write to it when the address is written in the mail of whoever asks. The
  software checks it, so the model cannot make one up. The person is registered as when someone new
  writes. Until then a person not registered refused the task (2026-12-03).
- **The design, approved** (the operator, 2026-12-09: *"oka lo que decis de hacer"*), with §7's three
  points decided: an ED may write to another ED, a file waits, and anyone who writes may ask for an
  address nobody registered.
- **Refined in code** (2026-12-09):
  - an address in `to` opens with that address even when someone holds it, so the mail goes to the
    address written, never to another of the same person's; a name opens with the person's ILK
    (§2.3);
  - the IO and the ED pick a person's address with the same code, `person_address` in the SDK (§4);
  - a task with `to` is due a minute and 5 s after the open at the soonest, a `due` written with it
    too (§2);
  - an address that is no mail address, or the ED's own, is `no_such_person` (§2.2);
  - a name finds only people registered with one: someone who only wrote has no name in identity,
    and is reached by address (§2.2). Changed with the Slack IO's stage 2
    ([io-slack-v1](io/io-slack-v1.md) §9): someone who only wrote is known by the name their medium
    showed, and a name finds them when no registered person bears it;
  - §2.5's guidance goes in `to`'s own description: the card's text is at its bound.
- **Found by 0.1.197's gate** (2026-12-09): `person_address` took only enabled entries, and identity
  enables only an address an IO serves for an ED, never a person's. So a name found only EDs, and an
  open by a person's ILK found no person's address. It takes them enabled or not now, as a writer is
  found, the enabled first: an ED's that its IO serves (§4). Fixed for 0.1.198.

---

## 1. What it looks like

**A person the ED knows.** Juan writes to Laura, an ED, at 10:02:

> Laura, escribile a Ana y pedile el contrato firmado de la orden 767C9.

1. In that turn Laura sets two tasks:
   - `to: "Ana"`, with no `due`: *ask Ana for the signed contract of order 767C9; Juan asked for
     it.* The software finds Ana Lopez (ana@papelera.example) and opens a new conversation with her
     through Laura's mailbox. The task is due a minute later.
   - In Juan's conversation, in two days: *tell Juan what Ana answered about the contract of order
     767C9, and chase her if she did not.*
2. Laura answers Juan: *"Listo, le escribo ahora a Ana."*
3. At 10:03 the first task is due. Laura writes, and Ana gets a new mail:

   > **Subject:** Contrato firmado, orden 767C9
   >
   > Hola Ana, ¿me podrás mandar el contrato firmado de la orden 767C9? Gracias. Laura

4. Ana answers in that thread with the contract. Laura's turn there has what she wrote. Laura notes
   it, and moves Juan's task to now.
5. A minute later Juan gets, in his thread: *"Ana mandó el contrato firmado de la orden 767C9."*

**An address nobody registered.** Juan writes: *"Pedile presupuesto a ventas@papelera.example"*. The
address is in his mail, so the task is set, and the mailbox registers ventas@papelera.example as it
registers someone new who writes. Ventas gets a new mail from Laura a minute later.

**Refused, in that same turn:**

- *"Escribile a Carlos"*, and no Carlos is known: Laura tells Juan she does not know him, and asks
  for his address.
- *"Escribile a ventas@otra.example"*, an address nobody registered that is not in Juan's mail
  because Laura misread it: refused. Laura tells Juan she needs it in his mail.
- *"Escribile a Ana"*, and two people are named Ana: Laura asks Juan which one, naming both.

---

## 2. The ED's side: `task_add` with `to`

**Since 0.1.200, `case_write`'s `to`** ([the ED's cases](digital-executive-v1-cases.md) §3.2): §2.1
to §2.3 hold for it as written, its refusals included. It sends now, so there is no task and no due:
the first lines below, §2.4 and §2.5 are 0.1.197 to 0.1.199's.

- **One more input, `to`, optional:** whom to write to, a name or an address, as the ED knows them.
  At most 200 characters, as `for`.
- **With `to`, `due` may be left out:** the task is due now, which is SY.timer's minute: a minute and
  5 s after the conversation opened. A `due` written with `to` is kept, never sooner than that.
- **`for`** is the person, as the software found them, unless the ED wrote one.

### 2.1 The ED's mailbox

The node that owns the ED's own address on the channel: the ICH entry of the ED's ILK whose
`owner_l2_name` is an IO (`IO.imap.ed5nybg43t.laura_acme.com@worker1`). The IO wrote it when it registered the
address (A-448). Read from identity's shared memory.

- **The channel is email in v1,** the only one that opens a conversation.
- **No mailbox:** refused, `no_mailbox`. The ED has no connection that writes first.
- **Changed with §2.6** (2026-12-29): the ED has one connection per medium, each the IO node that
  connects a channel as the ED, and `case_write` goes by one of them. With none it answers
  `no_channel`. `no_mailbox` stays the refusal of a case passed to a person, which goes by mail.

### 2.2 Who `to` is

Read from identity's shared memory, never asked of SY.identity. The ED itself is never one.

- **An address** (it has an `@`): the person who holds it, in the order an arrival's writer is found
  in (`known_writer`, nodes/io/skeleton/src/inbound.rs; FINDINGS A-455):
  1. an ED, whose address is in the root scope;
  2. a Fluxbee Cloud account, by its login;
  3. a person of the ED's tenant.

  If nobody holds it, the task is set only when the address is written in the message of the turn:
  its subject, `From`, `To`, `Cc` and body, as the IO wrote them. The runtime checks it, never the
  model. Then the mailbox registers it (§3). Else refused, `not_registered`.

  An address that is no mail address (`name@domain.example`), or the ED's own: refused,
  `no_such_person`.
- **A name:** the people of the ED's tenant with an address the ED's mailbox can reach, in the same
  order. A person matches when each word of `to` starts a word of their name; letter case and
  accents do not count.
  - **One:** that one.
  - **Several:** refused, `several_people`, naming up to 5 as `Ana Lopez (ana@papelera.example)`,
    so the ED picks one or asks.
  - **None:** refused, `no_such_person`. The refusal says to write the address if the ED knows it.
  - **Only people registered with a name** have one in identity: Fluxbee Cloud's, an ED, a person
    frontdesk completed. Someone who only wrote has none, since the IO registers a writer without
    the name in `From`, which is the writer's own word. The ED reaches them by their address.
    **Changed with the Slack IO's stage 2** ([io-slack-v1](io/io-slack-v1.md) §9, 2026-12-29):
    someone who only wrote is born in identity with the name their medium showed, still their own
    word. A registered person's name is theirs: when one bears the name, the people nobody
    registered yet are left out, so a stranger who shows a registered person's name never stands
    between the ED and that person. With no registered person of the name, a name finds them.
- **On a task's own turn,** when it is due, there is no message of whoever asks: only a person
  identity already holds.

### 2.3 The open

- **The software sends `CONVERSATION_OPEN`** to the ED's mailbox. When `to` is an address it names
  that address, whoever holds it, so the mail goes to the address written and never to another of
  the same person's; when `to` is a name, the person's ILK. It waits for the answer up to 60 s: the
  IO opens through its send queue, at most 60 s a send.
- **Refused by the IO:** `no_address` is `not_registered`. Any other refusal, or no answer, is
  `not_opened`, retryable, with the IO's words. For email nothing was sent and nothing is kept, so
  an open whose answer was lost costs nothing.
- **The task's conversation is the open's:** its thread, the person's ILK, the IO and the context an
  answer carries. It has the shape a turn's conversation has, so when due, the answer goes there with
  no change. Ana's answer falls in that thread.

### 2.4 The template

One more line, written by the software, for a task set with `to`:

```text
Task t7k2qm · due Wed 2026-12-09 10:03 (America/Argentina/Buenos_Aires) · set Wed 2026-12-09 10:02
What: ask Ana for the signed contract of order 767C9; Juan asked for it
For: Ana Lopez (ana@papelera.example)
To: Ana Lopez (ana@papelera.example), a new mail
```

In the turn it is due in, the task's block ends saying where the answer goes. Since 0.1.199 it says
the answer is sent as written, so the model writes the mail alone (FINDINGS A-476, the operator's OK
of 2026-12-10):

```text
Your answer is the first message in that conversation, sent as you write it: on mail, a new mail
whose first line is `Subject: …`. Write only that message, with no note of yours before or after
it: your notes go in EVENTS.md. Do the task now, or move it (task_move).
```

0.1.198's gate saw one first mail of four begin with the model's note above its `Subject:` line.
io.email.imap now leaves out a note above that line ([§11](io/io-email-imap-v1.md)); this line makes
a note rarer, where it would come with no `Subject:` line after it, or after the mail.

### 2.5 The card

`task_add`'s card gains `to` and what goes with it, in `to`'s own description, which the model reads
with the card (the card's own text is at its bound, 1024 characters):

- **When:** someone asks you to write to a person, or you must write first. Leave `due` out to
  write now.
- **The mail:** its first line is `Subject: …`.
- **An address nobody registered** goes only if it is written in the message you are answering.
- **Telling whoever asked:** set a task in their conversation too. When the person answers, note it
  and move that task to now.

### 2.6 The medium

Decided on 2026-12-29, for `case_write` (the operator: *"si recibe un mensaje por un medio, contesta
por un medio y lo puede determinar el soft sin pensar, pero si tiene que mandarse un mensaje el
modelo tiene que poder elegir un medio"*). Live in 0.1.235 (2026-12-30).

- **An answer goes by its conversation's medium,** as always: the software's, with nothing to choose.
- **The ED's connections:** one per medium, each the IO node that connects a channel as the ED:
  identity's ICH entries of the ED's ILK whose node is an IO's, read from identity's shared memory
  at each call. A medium is named by the type identity gives the channel (`email`, `slack`), in
  lower case. With two channels of one medium, the ED's own before its system mailbox, then the
  one of the lowest ICH id.
- **No list of media in the code** (the operator, 2026-12-29: *"van a venir muchos mas canales"*):
  `channel` is a text checked at each call against the ED's own connections, so a new channel IO
  needs no change in the ED's software. Only what mail alone has is tied to `email`: an address in
  `to`, a first line that is the subject, the system mailbox, a case passed to a person.
- **`channel`, optional, at most 40 characters:** the medium the model names. That connection alone
  is tried.
  - The ED has no connection of it: refused, `no_channel`, naming those it has.
  - That connection has no address of the person: refused, `not_registered`, naming the ED's other
    media.
- **With no `channel`,** the software's order. The next one is tried only when a connection's node
  answers `no_address`:
  1. the medium of the turn's conversation, when an IO brought it; a due task's turn has the
     conversation its task was set in;
  2. mail;
  3. the ED's other media, by name.

  When none has an address of the person: refused, `not_registered`, naming the media tried.
- **Whether a connection has an address of the person** is its IO node's to say, never the ED's
  software's: identity's identifier of theirs in that medium, or whom the channel finds by one
  more type of identifier ([the skeleton's stage 2](io/io-skeleton-v1-stage-2.md) §4).
- **An address in `to` is a mail address** and goes by mail alone. With another `channel`: refused,
  `no_such_person`. With no mailbox: `no_channel`.
- **An ED of the legal entity** is reached by the internal path, whatever `channel` says.
- **Someone the case named already talks with** (FINDINGS A-530, by medium): asked of every medium
  the message may go by, before any conversation opens: the one named, or with none named all of
  the ED's. A conversation the case has with them by one of those, which takes an answer, is where
  to write: `in_conversation` (`case_tell` writes there), or `this_conversation` when it is the one
  the turn answers. Naming another medium asks for a first message by it, apart.
- **A medium with one conversation per person** (a chat's DM) gives back the conversation the turn
  answers when the model writes first to the person it is answering: refused, `this_conversation`,
  nothing sent, naming the ED's other media. The software compares threads and knows nothing of
  the medium.
- **The text:** by mail the first line is `Subject: …`. By any other medium the ED's software
  leaves a first `Subject:` line out, with the blank lines after it, so a chat's IO node learns
  nothing of mail. A text that is a subject line and nothing else goes as its words.
- **What the answer says:** the medium it went by, and those tried before it that had no address:
  *"Your message to Ana López went by email (your slack connection has no address of theirs), in a
  new conversation of the case."* The case's line names the medium as before: *"You wrote to Ana
  López, in a new conversation (slack)."*
- **What the model reads:** one line with the hour, in the block it reads each turn, only when the
  ED has two connections or more: *"Your channels to write first: email, slack. case_write's
  `channel` names one; with none, it tries this conversation's first, then the others."* With one
  connection there is nothing to choose, and no line.
- **Not here:** a case passed to a person, which stays by mail, through §2.1's mailbox (it is how
  an ED hands a matter on: FINDINGS A-557); and files by a medium whose IO sends none yet, which
  that IO refuses (io.chat.slack).

---

## 3. Telling whoever asked

**Since 0.1.200** Juan is told with `case_tell`, in his conversation, from Ana's turn, where their case
shows him ([the ED's cases](digital-executive-v1-cases.md) §1.1). What follows is 0.1.198's way,
which failed in both its gates (FINDINGS A-475).

Nothing new is built for it. Laura's two tasks of §1 do it with what is live:

- the task in Juan's conversation is set in Juan's turn, so it is due in his thread;
- in Ana's turn, Laura notes Ana's answer in `EVENTS.md` and moves Juan's task to now
  (`task_move`);
- that task's turn sees `EVENTS.md`'s open lines ([tasks](digital-executive-v1-tasks.md) §3.6), so
  Laura tells Juan.

The gate proves it (§8). If the model does not do it reliably, the way out is a new mail to Juan
with `to`.

---

## 4. The skeleton's side

Two changes, both in the skeleton, for every channel:

- **The person's address, in SY.identity's order** (`person_address`, crates/fluxbee_sdk/src/identity.rs,
  the IO's and the ED's).
  Today it looks only in the IO's tenant, so an ED, or a person Fluxbee Cloud registered who never
  wrote, gives `no_address`. It becomes the arrival's order the other way around:
  1. an ED's address in the root scope;
  2. for email, a Fluxbee Cloud account's login;
  3. the address in the IO's tenant, the primary first.

  Each enabled or not, as a writer is found: identity enables only an address an IO serves for an
  ED, never a person's. In each, the enabled first, then the primary, then the lowest `ich_id`.
- **`CONVERSATION_OPEN` with an address** in place of a person's ILK. The IO finds who holds it as it
  finds a writer, or registers it as it registers a new writer (`ILK_PROVISION` in its tenant), and
  then opens. The answer names the person's ILK, in both cases.

Who may ask stays §5 of stage 2: the IO's `io.dst_node` alone.

io.email.imap changes in nothing.

---

## 5. What stays out of v1

- **Another channel:** WhatsApp needs a template past 24 hours. With two channels, the ED would
  choose one.
- **A file:** a task keeps text alone. Pending, since sending files as attachments will be needed
  (§7.2, FINDINGS A-473).
- **A WF that writes first:** it opens the same way when a WF-driven IO exists (decided 2026-10-27).

---

## 6. The bounds

- `to`: 200 characters.
- The open's wait: 60 s.
- The people a refusal names: 5.

---

## 7. The three points, decided (the operator, 2026-12-09)

1. **To another ED: allowed.** Juan: *"Escribile a Pedro, el ED de compras"*. By name, among the EDs
   of its tenant; by address, any ED. Mail already allows it: an ED answers another ED's first mail
   as anyone's, and the loop bound (5 answers in 10 minutes) stays (it is gone since 0.1.229, FINDINGS A-549:
   the model reads the conversation's pace and decides). *"si, un ED puede contactar a
   otro ED, despues veremos si entran en loop"*: whether two EDs loop is watched later.
2. **A file: not in v1, written down as pending** (FINDINGS A-473). Juan: *"Mandale a Ana este
   PDF"*. A task keeps text alone, so the file would need a place to wait; the ED says it cannot send
   a file in a new mail yet. *"ok, para no hacer ahora, pero dejalo escrito como pendiente, porque
   mandar files va a ser necesraio como attaachment"*.
3. **Anyone who writes may ask for an address nobody registered.** A stranger: *"Pedile presupuesto
   a ventas@otra.example"*, and Laura writes to ventas@. *"si, que pueda escribir a cualquiera, no
   podemos registrar a todos los correos externos"*. If it is abused, a bound of new addresses a
   day comes later.

---

## 8. The gate (8.x)

With `scratchpad/gate-tools/ed_gate.py`, a new gate ED; about 20 model turns.

1. **A-472, with the same ED:** mailed as soon as it is `active`, it answers the mail, never the
   unconfigured JSON.
2. **A person the ED knows:** Juan asks Laura to write to Ana. Ana gets a new mail within 2 minutes,
   with its subject; she answers; Laura tells Juan in his thread.
3. **An address nobody registered, in Juan's mail:** Carlos gets a new mail. He is a person of the
   tenant afterwards, `temporary`.
4. **An address nobody registered, not in the mail:** refused; Laura tells Juan.
5. **Two people with the same name:** Laura asks Juan which one.
6. **A person Fluxbee Cloud registered who never wrote:** found by name; the mail goes to her login.
7. **Another ED,** if §7.1 is allowed: the standing ED gets a mail, answers once, and no loop starts.

---

## 9. How it ships (METHOD §9)

- **Two branches,** CI on each: the skeleton's (§4) and the AI SDK's (§2, with ai.generic if it
  needs the turn's message).
- **With A-472,** already in code: 0.1.197, one build, one deploy, one gate.
- **The docs:** this one; stage 2 §4 of the skeleton; [io-skeleton-v1](io/io-skeleton-v1.md) (the
  open with an address); [io.email.imap](io/io-email-imap-v1.md) §11; the tasks doc §3.3; the IO
  guide and Fluxbee Cloud's page.
