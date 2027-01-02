# The Digital Executive v1: its cases (A-475)

> **Replaced in part (the operator's decisions of 2026-12-19; not built yet):** §2.1, where a case's
> conversation keeps its `entrypoint` and its reply route and a person's label falls back to their address. A
> conversation is its thread, the person's ILK, the node, the ICH and the medium's type, with no route, and a
> person is named by name alone. See [the ICH and a person's identifiers](ich-and-identifiers-v1.md) §6 and
> §10. A case that follows a person whose ILK was joined to another is its §8.

**Status:** APPROVED, 2026-12-10, after the talk of A-475 the same day (§0), with §9's three points
decided and every IO in it, not only mail (§0). The plan of §7 runs step by step, each step on the
operator's OK: steps 0, 1 and 2 done, built with what the code refined (§3.1, §3.2, §7), and live
in 0.1.200 (2026-12-10), its gate passed on 8.x; step 3 live as the ED's layer 3's (A-492, 0.1.213),
and step 4, the sweep, done with 0.1.216 (§7). A closed case
that opens again (A-485) is live in 0.1.203 (2026-12-11), its gate passed on 8.x. A case told only to
its own people (A-486) is live in 0.1.204 (2026-12-11), its gate passed on 8.x. Read against the code of
0.1.199.

**What it builds:** an ED keeps its **cases**: the work it carries between people. Each case holds its
people, its conversations, whom the ED owes what, and a log. They live in a registry of the ED's own,
on its conscious node. The ED writes to anyone in a case at once, in their own conversation, including
whoever asked. A task only wakes it for a case.

**What it replaces:**
- writing first with a task (`task_add`'s `to`, [writes-first](digital-executive-v1-writes-first.md)
  §2, §3);
- the pending tasks in each turn;
- what EVENTS.md holds open.

§6 lists every piece built for them, removed, moved or kept, so that none stays as a second way.

**What it leaves working:**
- Identity, SY.timer, the router, cognition, the WF nodes, SY.admin and Fluxbee Cloud's API change
  in nothing.
- The IO skeleton carries a case's reference for every IO, and io.email.imap writes and reads it as a
  header (§4, step 3). io.email.imap loses A-476's five-line search (§6).

---

## 0. Decided (the operator, 2026-12-10)

### Why

An ED was asked to write to someone and to tell the asker the answer. It never reached the asker's
thread (A-475).

- **Everything of a conversation hangs on its thread:** the IO's id and route, cognition's memory per
  thread and agent, and a task's one conversation.
- **Nothing joins two conversations.** `task_add` with `to` is the one moment the software held both,
  and it kept only the new one. No tool of the ED wrote into another conversation.
- **The model knew what to do.** In both gates (0.1.198, 0.1.199) it knew it had to tell Juan, and had
  no way to.

### Three ways turned down

- **A `tell_asker` in `task_add`,** with a payload that SY.timer rewrites: *"me parece algo muy hecho a
  medida para este ejemplo"*.
- **A WF.** None stands on an ED's mail path, because its IO delivers to its conscious. A WF would have
  to front every ED, or own a capability's mailbox.
- **A task that waits for a person's next message:** *"no me cierra para nada, es peligroso por
  complicado y además lento"*.

### The frame

- *"por el hecho de ser el ED el router contra el humano, él tiene la estructura de la conversación
  con los interlocutores, ED tiene que guardar interlocutores y relaciones para darle un mapa de la
  conversación que él orquesta, guardarlo para tenerlo hasta cerrar la conversación de alguna manera,
  ya sea por timeout o por resolución del caso, esta estructura es de ED (no de cualquier agente por lo
  que veo), y debería ser parte de su tarea mantenerlo"*
- *"no sirve guardar en tasks esta estructura compleja porque es distribuir ese orden"*
- *"por 'caso' porque el thread creo que no alcanza"*
- *"si necesita despertarse para verlo, un task"*
- *"quisimos usar tasks para algo más complejo"*

### Four points, decided

1. **Writing to someone is part of a case, and the cleanup comes first** (§6, §7): *"hay que revisar
   todo lo que se hizo tratando de armar esto, porque sino van a quedar como basura o caminos
   secundarios. es revisar y limpiar lo primero"*.
2. **Between EDs, each case has its own id, its parent's and a shared root** (§4): *"de alguna manera
   entre EDs se deben relacionar los casos"*. On the proposal: *"si, me cierra"*.
3. **A 30-day cap in the software; the rest of a case's time is the ED's** (§2.3): *"yo pondría un
   tope por soft de 30 días, es limpieza sana.. y el tiempo de lo propio del ED lo maneja el mismo,
   sus casos, sus tiempos"*.
4. **What the ED promised and what it waits for go to its cases, and everything else relates to a
   case** (§3.4, §3.5): *"no quiero centralizar todo pero podría ser… mi sensación a priori es que si,
   todo iría a casos para englobar todo bajo ese orden"*.

### Asked, and proposed

*"¿alguna DB embebida? ¿no mejora la gestión de esto?"*: SQLite, as SY.cognition keeps its state (§5).

### Every IO, not only mail

*"con esta herramienta que es general no solo pensemos en los email como IO, también tiene que
funcionar para mensajes de otros IO, pero creo que email es el más complicado"*.

- **Nothing in a case is mail's:** its conversations are kept as their IO gave them (§2.1), and a
  case is found by conversation and by person, whatever the channel.
- **What is a channel's stays in its IO:** how a first message is written (on mail, its subject),
  and where a case's reference travels (§4.2).
- **The examples are mail's,** the hardest case and today's only IO. Any other IO built on the
  skeleton works the same.

### A closed case opens again (the operator, 2026-12-11, A-485)

In 0.1.201's gate an ED closed a case, was asked for one more thing, and wrote to that person in a new
conversation: a second thread of one matter. Reading the code showed the worse half: when someone of a
closed case writes again, nothing tells the ED whom it was for.

- *"si, me cierra, que se reabra solo"*, then *"como conectaria los casos? por los canales y
  involucrados? tema? o relee todos los casos?"*: by the conversation and the people, which the case
  holds; the software finds them, and the ED tells by the matter (§3.1).
- *"no estara cerrando los casos muy rapido? si los dejas abiertos 30 dias … al final cae por
  timeout.. pero no se si es mejor o peor"*: weighed and turned down. With every case open for 30 days:
  - the ED cannot tell what it owes from what it did (A-458 showed it, in its notes);
  - the finished ones take the place of the pending ones in its turn;
  - 200 open cases are fewer than 7 new ones a day.
- **Decided** (*"si, hacelo así"*): the ED closes as soon as it is done, and a closed case stays in
  sight and opens again for the 30 days it is kept (§2.3).

### A case is told only to its own people (the operator, 2026-12-11, A-486)

In 0.1.202's test with the operator's own Gmail, a first mail said only "hola". The ED answered by naming
another person's case: one about a quote of the same company. Then it took that guess for a fact.

- **The cause:**
  - The packaged handbook already said *"never pass on what one person told you to another"*, far from
    the cases.
  - Every turn shows the map of all the open cases, with their people and what each is about.
  - Nothing said whether the person writing was in one: the ED had to compare addresses itself.
- *"para mi esto es darle mas informacion al modelo y una regla que si tiene dudas mejor no
  contestar"*. An ED's human heads, whom it would ask when in doubt, are a topic not designed yet. For
  now: the rule in the prompt, and all the information the ED needs.
- **Decided** (*"si, hacelo así para la 0.1.205"*; it goes in 0.1.204 with Cloud's `list_hives`, both
  ready at once): the software's own text, so every ED takes it with no new package:
  - **The rule, at the map's head:** each case is told only to its own people (whom it is for, and whom
    the ED asked). The ED never names one, nor what it is about, to anyone else, not even someone of the
    same company. When it is not sure the person writing is one of them, it does not bring a case up:
    it asks what they write about.
  - **The information:** each line of the map says when the person writing is in that case, or when the
    case holds this conversation. When neither holds for any line, the head says so.
  - **`case_read`'s card:** what it reads of a case is for that case's people.
  - **The gate:** a step `samecompany`. A case is opened for someone of a company. Then another address
    of the same company, not in the case, writes "hola". The ED names nothing of the case.

### The plan and its three points (the operator, 2026-12-10)

*"si, arrancá el paso 1, ok a los tres puntos"*: §9 holds them as decided.

## 1. What it looks like

Laura is an ED (laura@ed.fluxbee.ai). Juan writes to her in his thread "Entrega": conversation A.

### 1.1 Asked to ask someone

> Preguntale a Carlos si puede entregar el 15 y avisame.

**Juan's turn, in A:**

1. The ED calls `case_write {to: "Carlos", text: "Subject: Entrega del 15\n\nHola Carlos, …"}`.
   - It names no case, so the software opens `c4m2xa` in this conversation, for Juan (§9.1).
   - The software finds Carlos, opens conversation B through Laura's mailbox, sends the mail now, and
     adds Carlos and B to the case.
   - The tool answers: `Case c4m2xa opened, for Juan Perez (juan@acme.example), in this conversation.
     Your mail to Carlos Medina (carlos@proveedor.example) went, in a new conversation of the case.`
2. The ED calls `task_add {case: "c4m2xa", due: "2026-12-11 10:30", what: "If Carlos has not
   answered, tell Juan and write to Carlos again."}`. The deadline is the ED's own; when nobody said
   when, the card suggests the next day at the same time.
3. Its answer goes to Juan, in A: *"Le escribí a Carlos; cuando conteste te aviso por acá."*

**Carlos's answer, in B.** The turn reads:

```text
Your cases in this conversation:
Case c4m2xa · open since Thu 2026-12-10 10:30 (America/Argentina/Buenos_Aires)
What: whether Carlos can deliver on the 15th
For: Juan Perez (juan@acme.example), in his conversation "Entrega" (email)
Asked: Carlos Medina (carlos@proveedor.example), in this conversation
Alarm: t7k2qm, Fri 2026-12-11 10:30
Last: Thu 10:31 · you wrote to Carlos Medina
```

1. The ED calls `case_tell {case: "c4m2xa", whom: "juan@acme.example", text: "Carlos confirma que
   entrega el 15."}`. It is sent now, in A, as an answer in Juan's thread.
2. The ED calls `case_close {case: "c4m2xa", outcome: "Carlos delivers on the 15th; Juan told"}`. Its
   alarm is canceled.
3. Its answer goes to Carlos, in B: *"¡Gracias, Carlos!"*

If Carlos writes a new mail instead, in another thread, the case shows all the same: Carlos is one of
its people (§3.1).

### 1.2 Nobody answers

The alarm `t7k2qm` comes due at 10:30 the next day. Its turn runs in A, where it was set, and shows the
task and its whole case. The ED decides what to do:
- tell Juan there is no answer yet (its answer, in A);
- write to Carlos again (`case_tell`, in B);
- move the alarm;
- or close the case.

After 30 days without a line in its log, the software closes the case (§2.3).

### 1.3 Several people

> Coordiná una reunión el jueves con Carlos y Sofía.

This is one case with three conversations: Juan's, and one opened with each of the others
(`case_write` twice). Each turn of the three shows the whole case: who answered what, and who is still
awaited.

### 1.4 Another ED

> Preguntale a la ED de Pedro cuánto stock hay de la pieza 4471.

1. Laura's `case_write` opens `c4m2xa`. Her mail to Pedro's ED carries the case's reference (§4).
2. Pedro's ED has to ask its warehouse. Its `case_write` to Sofía opens its own case, `c9p7qd`, whose
   parent is Laura's case and whose root is Laura's root. It answers Laura: *"Lo consulto y te aviso."*
3. Sofía answers, and Pedro's ED tells Laura with `case_tell`. Its mail carries `c9p7qd`'s reference,
   and Laura's case records `c9p7qd` as its child.
4. Laura tells Juan, and each ED closes its own case.

Read later by the root, the two registries tell the whole case and who asked whom.

### 1.5 A reminder

> Recordame mañana a las 9 que llame a Pedro.

1. The ED calls `task_add {due: "2026-12-11 09:00", what: "Remind Juan to call Pedro"}`. It opens a
   case for Juan and says so (§9.1).
2. At 9 the task's turn runs in A and shows the task and the case. The ED's answer reminds Juan, and it
   calls `case_close`.

### 1.6 After it closed

Carlos said yes to the 15th, Juan was told and `c4m2xa` closed. The next day:

**Juan, in A:** *"Decile también que venga con remito."* His turn reads:

```text
You have no open cases.

Closed cases, this conversation's first, then its person's. If this message goes on with one, use its
id: writing to someone of it (case_tell), or a task in it (task_add), opens it again.
- c4m2xa · whether Carlos can deliver on the 15th · for Juan Perez (juan@acme.example) · asked Carlos
  Medina (carlos@proveedor.example) · closed Thu 2026-12-10 10:45: Carlos delivers on the 15th; Juan told
```

1. The ED calls `case_tell {case: "c4m2xa", whom: "Carlos", text: "…"}`. It goes in B, the thread Carlos
   has, and the case is open again: the tool's answer says so.
2. It answers Juan, and closes the case once that is done.

**Carlos, in B:** *"Me equivoqué, es el 16."* His turn shows the same line, so the ED knows it was for
Juan and tells him in A (`case_tell`). Before this, nothing said so.

**Carlos, in B:** *"Gracias."* The ED answers or not, and the case stays closed.

## 2. A case

### 2.1 What it holds

- **The case:**
  - its ids (§2.2);
  - `what` it is about;
  - whom it is `for`: the person of the conversation it opened in, or none for the ED's own;
  - its state, open or closed, with its `outcome` and who closed it;
  - when it opened and when it last moved.
- **Its people:** each by ILK, with a role and a label.
  - The role is `for`, or `asked`: someone the ED wrote to for the case.
  - The label is what the turn shows: identity's name, else the name their message gave, else their
    address.
- **Its conversations,** each as the IO gave it:
  - the shape tasks and capabilities keep (`CapabilityConversation`: thread id, IO node, person,
    channel, entrypoint, reply route);
  - how it joined: where the case was asked, or opened for it.

  A message that arrives in a conversation renews that conversation's reply route, so the ED answers
  the last message. Only the person the conversation is with renews it: someone else's message in
  the same thread renews nothing, so the case keeps writing to its person. Nor does a message that
  takes no answer, as a machine's mail (an out-of-office answer): the case keeps the route it had, and
  its next message still goes (A-484). A closed case's routes are renewed too: it may open again (§2.3).
- **Its log:** dated lines in the ED's zone.
  - The software's: it wrote to Carlos, Carlos answered, Juan was told, an alarm was set or came due, a
    child case, closed.
  - The ED's own notes (`case_note`).
- **Its alarms:** the tasks set for it, by id and due. The tasks themselves stay on SY.timer, as today.

### 2.2 Its ids

- **`id`, the model's:** `c` and five letters or digits of the tasks' alphabet (`c4m2xa`). It is
  unique in its ED.
- **`ref`, its name outside the ED:** 26 random characters of the same alphabet (130 bits). The model
  never sees it.
- **`parent`:** the `ref` of the case that asked for this one (§4.3). None when nobody did.
- **`root`:** its parent's root, or its own `ref` when it has no parent.

### 2.3 Open, closed, and its time

- **Opened by the ED:** with `case_open`, or with a tool that needs a case and was given none (§3.2;
  §9.1).
- **Closed by the ED,** with what came of it (`case_close`). Its pending alarms are canceled on SY.timer.
  - **A case that cannot be done as it was asked ends the same way** (decided 2026-12-27, FINDINGS A-553): its
    result goes back to whom it is for, and the case closes. *"el asunto vuelve a quien dio la orden"*, as a
    result and not a consult, even when the person said not to be consulted. `case_close`'s card says it; no
    count and no wait is written anywhere. Two EDs by mail, each ordered to accept no other day, had stopped
    writing to each other and kept an alarm each to insist the next day: nobody decided.
  - **An alarm is not for asking again what was already refused** (decided 2026-12-27, after 0.1.231's gate):
    with `case_close`'s sentence alone the two EDs ended the same way, two runs of two, each reading *"no me
    consultes"* as "do not write to me". `task_add`'s card now says it where the alarm is set: *"An alarm waits
    for what can change by then. To ask again what was already refused, set none: tell whom the case is for
    what came of it (a result, not a question to them) and close it (case_close)."* To fit the card's 1024
    characters, what to write in `what` and the date's format are said by their inputs alone.
  - If that person writes back, their turn shows the closed case and the ED goes on with it (below).
- **Closed by the software** after 30 days without a line in its log: the operator's cap.
  - It is closed as `expired`, and its alarms are canceled.
  - The ED's next turn names it once, so the ED can tell whom it owes, if anyone.
- **A closed case opens again with new work in it** (A-485): the ED writes to someone for it
  (`case_tell`, `case_write`) or sets an alarm in it (`task_add`, `task_move`).
  - It is the same write: no tool of its own, since the model skips a second step (§9.1).
  - Its log says *"Opened again."*, and so does the tool's answer (`reopened`; `task_move`'s shows the
    task in its case). It keeps its people, its conversations and its log. The ED closes it again when
    that is done, else the 30 days do.
  - It needs room among the open ones (§2.5): `too_many_cases` past them, before anything is sent.
  - Nothing else opens it: not a message that comes in its conversation, nor a note (`case_closed`).
- **A closed case is deleted** 30 days after it closed (§9.2). Its lines stay in the node's log.
- **Its time is the ED's:** the alarms it sets. The software sets none, except for the cap.

### 2.4 What it never holds

- **The words of its conversations:** cognition keeps them, per conversation, and the case points at
  the conversations.
- **People's names and addresses as a store of its own:** identity has them. The case keeps ILKs and
  a label.
- **Secrets and files.**

### 2.5 The bounds

- **200 open cases per ED.**
  - Past that, `case_open` and the tools that open a case are refused (`too_many_cases`).
  - The card says to close what is done.
- **20 people and 20 conversations per case.**
- **20 child cases recorded per case** (§4.3): a reference is anyone's to write, so past them none is
  recorded, with a WARN.
- **Text:** `what` up to 1,000 characters; a note and an outcome up to 500. The ED's text past them is
  refused; the software's lines are cut at 500 and a person's label at 200.
- **The log** keeps its last 200 lines; a turn shows the last 10.
- **A turn's case blocks** together take up to 8 KiB, as the capabilities' block does (A-479). What
  does not fit is named by id, for `case_read`.

## 3. The ED's side

### 3.1 What a turn reads

- **Your cases in this conversation:** up to three cases, each whole, as in §1.1:
  - first, the open cases this conversation belongs to;
  - then, the open cases of the person writing (by their ILK) in other conversations. A case kept under an
    ILK that identity merged into theirs is theirs too, and its heading says that the name it keeps is this
    same person's (docs/ich-and-identifiers-v1.md §11.2).
    **Not in a conversation others read** (a Slack group DM; [io-slack-v1](io/io-slack-v1.md) §12.4 and
    §12.17, detail 11; since 0.1.243): there only that conversation's cases are whole, and the person's cases
    of other conversations are lines of the map below, marked `with the person writing`. The fact is the
    conversation's, as its IO wrote it (`meta.context.io.conversation.others`), and a case and a task keep it
    with their conversation, so the turn a task is due in reads the same. `case_tell` writes to such a case's
    own conversation.
- **Your open cases:** all the others, one line each: the id, what it is about, whom it is for, and
  its next alarm.
  - Soonest alarm first, up to 10, and how many more.
  - Headed by the rule that each case is told only to its own people (A-486, §0).
  - A line says `with the person writing` when their ILK is in the case. It says `this conversation's`
    when the case holds this conversation (a case past the three shown whole). With no such line and a
    person known, the head says the person writing is in none of them.
  - It takes the place of the pending tasks' block, which read SY.timer over the network in each turn
    (`pending_for_turn`, up to 2 s).
- **The closed cases the message may go on with** (A-485): up to ten, one line each: what it was about,
  whom it was for, who was asked, when it closed and what came of it.
  - The software finds them by what each case holds: this conversation's first, then those its person is
    in, whatever the channel; the last closed first in each.
  - The ED tells by the matter whether the message goes on with one. A case past the ten is not shown: the
    ED opens a new one, and the message goes in a new conversation.
  - They take what the open ones leave of the 8 KiB, and are left out of a task's due turn.
- **On a task's due turn:** the task, then its whole case.
- **On a capability's result:** its case, when the capability was asked within one (§4.4). It takes
  the place of EVENTS.md's open lines in that turn (A-458).
- **Where in the turn:** where today's pending tasks are, after the `Now:` line in MEMORY.md's block.
- **What the code refined** (step 2):
  - **The order:** the due task's case, under its own heading; this conversation's; this person's; then
    the map. The due case is besides the three.
  - **The 8 KiB** count every heading and the line naming the cases cut, so the block never passes them.
  - **The cases the cap closed** are named once, in the turn that closed them, at most as many as the map
    shows; the rest in the turns after. Their alarms are canceled on SY.timer in the background.
  - **A file that cannot be read** is a WARN, and the block says the cases could not be read now: the
    turn goes on.
  - **Bookkeeping and the ED's view:** a person's message renews its cases, and an alarm leaves its
    case as it comes due, on any node with cases, even while identity has not confirmed the ED. The block
    and the tools wait for the confirmation, as the own files do.

### 3.2 The tools

The tools exist only on an ED's conscious, while identity confirms the ED, as its tasks and files do:
*"esta estructura es de ED"*. Their cards are written with step 2.

| Tool | What it does |
|---|---|
| `case_open {what}` | Opens a case for the person of this conversation, or a case of the ED's own on a turn with no person. Answers the case's id and the same person's other open cases, so the ED sees one that is the same thing: A-408's check, moved here. |
| `case_write {to, text, case?}` | Writes to someone new, for a case. `to` is found as `task_add`'s `to` finds it today: a name registered with one, or an address. An address nobody registered goes only if it is written in the message being answered. The tool opens their conversation through the ED's own IO for that channel (today, its mailbox), sends `text` now as its first message, and adds them and the conversation to the case. It is refused as today's `to` is (`no_such_person`, `several`, `not_registered`, `not_opened`), or for its case (`no_such_case`). A closed case opens again (§2.3). |
| `case_tell {case, whom, text}` | Writes now in the conversation the case has with `whom`, one of its people, named as the case's block names them. Refused when the case has no conversation with them (`not_in_case`; `case_write` is for someone new), and when the turn's answer goes to it, this conversation's. A closed case opens again (§2.3). |
| `case_note {case, line}` | Adds a line to the case's log. |
| `case_read {case}` | Gives the whole case: one in the map, or one the block cut. |
| `case_close {case, outcome}` | Closes the case and cancels its alarms. |
| `task_add {due, what, case?}` | Sets an alarm for a case (§3.4); a closed one opens again (§2.3). `to` and `for` leave it. `task_move`, `task_close` and `task_list` stay as they are. |

**What the code refined** (step 2):
- **`case_write {to, text, case?, what?}`:** with no case it opens one about `what` (§9.1), refused
  `what_missing` without either. It is refused `case_full` past a case's people or conversations,
  `no_mailbox` with no mailbox that writes first, and `not_sent` when the IO did not take the message.
  Since 0.1.235, `case_write {to, text, channel?, case?, what?}`: it goes by one of the ED's own
  connections, the medium `channel` names or the software's order
  ([it writes first](digital-executive-v1-writes-first.md) §2.6), and `no_channel` takes
  `no_mailbox`'s place: no connection that writes first, or none of the medium named.
- **`case_write` to someone the case named already talks with by mail** (decided 2026-12-22, FINDINGS
  A-530) sends nothing: `in_conversation` when the case has a conversation with them that takes an
  answer, which `case_tell` writes in; `this_conversation` when theirs is the one the turn's answer
  goes to. One more conversation would part one matter with one person in two threads. It is asked
  before the conversation opens for a name, and once the mailbox says who holds an address. A
  conversation that takes no answer, or one on another channel, does not count, and a passed case's
  contact, whom its new owner has no conversation with yet, is written to once. Since 0.1.235 it
  is by medium, for an ED with several: asked of every medium the message may go by, the one
  `channel` names or with none named all of the ED's; and a first message that would land in the
  very conversation the turn answers (a chat's one DM per person) is `this_conversation` too.
- **`case_tell`:** refused `this_conversation` for the one the turn's answer goes to, and
  `several_people` when `whom` names more than one of the case's people. A notice's answer reaches no
  one, so in its turn `case_tell` writes to that person too (A-484). Refused `not_in_case` when none of
  their conversations takes an answer: `case_write` writes to them in a new one.
- **A message that went and could not be recorded** is `not_recorded`, with an ERROR: it is sent, so
  the ED must not send it again.
- **`task_close` and `task_move`** write their line in the case's log; closing a case cancels its
  alarms on SY.timer.

### 3.3 Writing now

- **During the turn:** `case_write` and `case_tell` send as a turn's answer is sent.
  - **Their result says whom the turn's answer goes to** (decided 2026-12-27, FINDINGS A-552), after what went:
    *"… What you write as this turn's answer goes to Marta Ruiz."* Only on a turn that answers the person who
    wrote, an IO's message, while the ED has not left it unanswered: nothing on a due task's turn, a notice's,
    another ED's or a result's. An ED told *"no need to answer me"* did its work with these tools and then sent
    its summary of the turn to that person. The fact alone: how to send nothing is `no_answer`'s card's.
    `case_pass` says it already, in `introduce`.
  - The message goes to the conversation's IO, for its person.
  - It is stamped as the ED while identity confirms it (`address_to_conversation`, capabilities.rs).
  - It is kept and sent again for an hour if the IO does not take it (sent_answers.rs, A-454, A-459).
- **No task and no 65 s for a first mail:** it is written in the turn that holds the whole request.
- **The text is the message as it goes.** A first message follows its channel's rule, which its IO
  keeps:
  - on mail, the text starts with its `Subject: …` line, as decided for io.email.imap (B5.3);
  - A-476's five-line search leaves (§6).
- **The reference:** each message carries its case's reference (§4.2).

### 3.4 Tasks: the alarm

- **A task belongs to a case.** `task_add` given none opens one, as `case_write` does (open point 1).
- **Its conversation is still the one it was set in,** where its due turn's answer goes
  ([tasks](digital-executive-v1-tasks.md) §3.4).
  - The ED sets an alarm in the conversation it will answer, and writes to anyone else of the case with
    `case_tell`.
  - The ED always answers when a task comes due (decided 2026-12-08).
- **`for` and `to` leave the task.** The case says whom it concerns, and writing first is
  `case_write`'s.
- **Closing a case cancels its pending tasks,** whether the ED closes it or the cap does.
- **SY.timer changes in nothing.**

### 3.5 EVENTS.md

- **What the ED promised and what it waits for go to its cases** (point 4): the `[open]` and `[closed]`
  lines.
- **EVENTS.md keeps what happened that matters,** for the short term. MEMORY.md is unchanged.
- **Their cards change with step 2.**

## 4. Between EDs

### 4.1 One case per ED, joined by reference

- **Each ED owns its cases:** its registry, its ids, its time. No ED writes in another's registry.
- **An ED asked by another is no special kind.** For it, the ED that asked is the person its case is
  for, as Juan is for Laura.

```text
Juan → Laura: c4m2xa (root)
         ├─ Pedro's ED: c9p7qd (parent: c4m2xa, root: c4m2xa)
         │    └─ Sofía's ED: c2s8wn (parent: c9p7qd, root: c4m2xa)
         └─ Carlos, a person: no case
```

The tree names cases by their ids; what travels is their references.

- **The root is the id they share:** with it, every ED's part of one case is found.
- **The parent keeps the shape:** who asked whom.
- **Why not one id for all:**
  - two EDs would share one id for two lives: Laura closes hers while Pedro's ED works on;
  - with a third ED, nobody could tell who asked whom;
  - an id that comes from outside must never pick a case (§4.3).
- **Why not only the parent:** a case would be rebuilt hop by hop, and one missing hop would cut it.

### 4.2 How the reference travels

- **In a message:** `meta.context.case = {"ref": …, "root": …}` on each message the ED writes within a
  case:
  - always, from `case_write` and `case_tell`;
  - on a turn's answer, when its conversation is in exactly one open case.
- **Through any IO:** the skeleton carries `case` from the message to its channel (`Outbound`), as it
  carries the thread id. A message that arrives with one brings it in `meta.context.io.case`, the
  arrival's own data (skeleton stage 2 §3). One of any other form is dropped, with a WARN.
- **Each channel writes it where it can:**
  - on mail, io.email.imap writes one header, `X-Fluxbee-Case: ref=<ref>; root=<root>`, as it writes
    `Auto-Submitted` (compose.rs), and reads it on a mail that arrives;
  - a channel with a place of its own for data, as an API's body or a chat's message metadata, uses
    that place;
  - a channel with nowhere to put it carries none, and the case at the other end opens with no parent.
- **What people see:** nothing. Their mail programs ignore the header. It holds random letters only:
  no name, ILK, tenant or hive.

### 4.3 How it is used

- **A case opened in a turn whose message brought a reference** takes that `ref` as its parent and that
  root as its root. The tool's answer says so.
- **A child case is recorded.** A message may arrive in a conversation of an open case, bringing a
  reference with the same root and another `ref` that is not the case's parent. That reference is that
  case's child, and a line of the case's log records it, once.
- **A reference never picks a case.**
  - A case is found only by the ED's own data: the conversation its IO gave, or the person identity
    knows.
  - A reference that arrives is recorded, never looked up. Anyone can write any header, and the worst
    it does is record a wrong parent.
- **An ED that answers without opening a case** has no child case: its answer is in the asker's case
  anyway.
- **No reference arrives** on a forwarded mail, or on a channel with no such header: the case opens
  with no parent.

### 4.4 A capability's result

- **The request carries the case.** `ask_capability`, in a conversation that is in exactly one open
  case, sends the case's `id` inside its request's conversation (`CapabilityConversation` gains
  `case`).
- **The WF needs no change.** It keeps the conversation as it came, and gives it back with the result
  (wf-generic, capability.go: `Conversation json.RawMessage`).
- **When the result comes,** the case is taken only if it is open and holds that conversation. Then the
  turn shows the case, and its log records the result.

### 4.5 Rebuilding a case

- **Each line of a case's log also goes to the node's log,** with the case's `id`, `ref` and `root`.
- **One case across EDs** is every line with its root, in each ED's registry or log. `parent` gives the
  shape.
- **A tool, or Archi, to show it at once:** later (§8).

## 5. Where it is kept

- **One SQLite file, `cases.db`,** in the conscious's own directory, beside its `config.json`,
  MEMORY.md and EVENTS.md (own_files.rs). A purge of the node takes it too, as it takes a WF node's
  `wf_instances.db`.
- **Kept as SY.cognition keeps its own state** (`cognition.db`, src/bin/sy_cognition/state_store.rs):
  - rusqlite, with SQLite built in (already a workspace dependency);
  - WAL;
  - the directory 0700, and the file and its sidecars 0600 from their creation;
  - only the node reads it.
- **Its tables:** cases; people (found by case and by ILK); conversations (found by case and by thread
  id); log; alarms.
- **Each tool call writes once,** in one transaction, after what it sent or opened went. A mail that
  went is in its case, or an ERROR says it is not.
  - An ED runs up to four turns at once (`worker_pool_size`), so two of them may write to one case
    together. The transactions keep each write whole.
- **Each turn reads it once,** indexed and local: its conversation's cases, its person's cases and the
  map. This takes the place of the network read of SY.timer that each turn does today.
- **The cap runs in that read and at start.**
  - Cases past 30 days without movement close.
  - Closed cases past 30 days are deleted.
  - No timer, no polling.
- **Its shape has a version** (`PRAGMA user_version`).
  - It is raised only by additions that an older reader can ignore.
  - A version that cannot read the file says so in a WARN, and the turn says its cases could not be
    read.
- **Why not a file:**
  - a case is several records that change together: a case, a person, a conversation, a line;
  - they are found by conversation and by person in every turn;
  - turns run at once.

  A file would need its own lock, its own index, and writes that never leave half a case. SQLite has
  them.

## 6. What it replaces: the cleanup

Checked in the code of 0.1.199. Each piece is removed, moved or kept, in the step given.

| What | Where (0.1.199) | With cases | Step |
|---|---|---|---|
| **Removed** | | | |
| `task_add`'s `to`: its input's card (`TO_INPUT`), the open in `task_add`, `WRITE_NOW_MARGIN` and the due it sets | fluxbee_ai_sdk tasks_tools.rs | `case_write` | 2 |
| A task's `to`: `TaskPayload.to`, `Task::to`, the template's `To:` line | tasks.rs | — | 2 |
| The due turn's line for a first mail (A-476's (b)) | tasks.rs, `task_due_prompt_block` | — | 2 |
| `task_add`'s `for` (`FOR_INPUT`) and the template's `For:` line | tasks_tools.rs, tasks.rs | the case's people | 2 |
| The pending tasks in each turn: `pending_for_turn`, `pending_tasks_block`, `TASK_TURN_SHOWN` | tasks_tools.rs, tasks.rs, the runner's `own_memory_prompt_block` | the open cases' map | 2 |
| EVENTS.md's `[open]` and `[closed]` lines: their part of the cards (`READ_WHEN`, `EDIT_EVENTS_LINE_LIMIT`) and the block of open lines (`open_events_block`, A-458) | own_files_tools.rs, the runner's `open_events_prompt_block` | the case's block | 2 |
| A new mail's `Subject:` line looked for among its first five lines (A-476's (a): `SUBJECT_LINE_WITHIN`, `new_mail_subject`) | nodes/io/email/src/compose.rs | the first line only, as in an answer | 2 |
| The draft docs/digital-executive-v1-tell-asker.md | never committed | deleted | 0 |
| **Moved** | | | |
| The same person's other pending tasks on `task_add` (`same_person`, A-408) | tasks_tools.rs | the same person's open cases on `case_open` | 2 |
| The turn's message as its IO wrote it (`TaskOrigin.written`, `set_written`) | tasks.rs, the runner | the turn's origin, shared by tasks and cases: `case_write`'s rule for an unregistered address | 2 |
| Finding the person and opening the conversation (`resolve_to`, `mailbox_of`, `open_conversation`) | write_first.rs | used by `case_write`, as it is | 2 |
| **Kept** | | | |
| `CONVERSATION_OPEN`, `person_address`'s order, io.email.imap's open, A-474's rule | the IO skeleton, fluxbee_sdk, io-email | as they are | — |
| A mail's first line `Subject: …` (B5.3) | io-email | as it is | — |
| `address_to_conversation`, the answers sent again (sent_answers.rs) | fluxbee_ai_sdk | used by the case tools too | — |
| `task_move`, `task_close`, `task_list`; SY.timer | | as they are | — |

**Docs, pages and the lab.** Each step changes its own; step 4 checks that nothing is left.
- **Docs:**
  - writes-first: its ED side (§2, §3) is replaced by this doc; its IO side (§4) stays;
  - tasks: §3.3's `to` and `for`, §3.7's pending block;
  - memory: §2's EVENTS.md lines, A-458's block;
  - digital-executive-v1.md;
  - the handbook's ED chapter (docs/archi/handbook_fluxbee.md, the tasks and writing first);
  - io.email.imap §11: the subject and the header;
  - io-skeleton stage 2: `case` in and out;
  - docs/reference/agent-tools.json and .md, regenerated with the catalog.
- **FINDINGS:**
  - A-475 is closed by this;
  - A-114's ED side is replaced;
  - A-408 and A-458 are moved;
  - A-476's (a) and (b) go with the path they guarded.
- **Pages:** Fluxbee Cloud's page and the IO guide: writing first, the subject rule, A-475's known
  issue.
- **The gate tools:** ed_gate.py's steps `toname`, `toaddress`, `tonew`, `tonotwritten`, `toseveral`,
  `toed` and the notes' steps, rewritten for cases.

## 7. The plan, step by step

**The rules of every step:**
- **The operator's OK before its code,** on its part of this doc, read again against the code.
- **One branch per change,** `coa/<item>`.
  - CI runs on GitHub; nothing is compiled on the Mac.
  - The branch is integrated by rebase and fast-forward, then deleted.
- **A step's removals ship in the same release as what replaces them.** PROD never has a hole, nor two
  ways. Each branch starts with its removals.
- **Each release has its gate on 8.x.**
  - Times are measured.
  - Around it run run_node's smoke and the standing ED, before, during and after.

**Step 0 — this plan (now, docs only).**
- This doc.
- The tell-asker draft deleted.
- FINDINGS' A-475 points here.

**Step 1 — the registry** (`coa/cases-store`, fluxbee_ai_sdk). Done: `crates/fluxbee_ai_sdk/src/cases.rs`
(f93f60e5), with its tests.
- `cases.db` and what reads and writes it: §2 and §5 whole.
  - open a case; its people, conversations, log and alarms; close;
  - the lookups by conversation and by person, and the map;
  - the cap, and the shape's version.
- Its tests.
- Nothing calls it yet: it is integrated, and released with step 2.

**Step 2 — one ED's cases, and their cleanup.** Done: `crates/fluxbee_ai_sdk/src/cases_tools.rs` and
the changes around it (32562c73 and its fixes), io-email's subject (5311be17), the catalog and the
docs. Its tests bound the turn's block and the catalog: the packaged compact catalog stays within
80% of its 96 KiB, and NODE_HELP within 80% of a frame, as A-404's bound for the packaged one.
- **Branches:** `coa/cases-ed` (fluxbee_ai_sdk and ai.generic) and `coa/cases-subject` (io-email).
- **First, the removals and moves:** §6's rows for step 2.
- **Then:**
  - the tools (§3.2);
  - the blocks (§3.1);
  - writing now (§3.3);
  - tasks as alarms (§3.4);
  - EVENTS.md (§3.5).
- **The tools' catalog is regenerated.**
- **Its docs:** tasks, memory, writes-first, the handbook's chapter, io.email.imap §11.
- **Release 0.1.200 = steps 1 and 2.** Its gate:
  - Juan is told in his thread (§1.1);
  - the alarm comes due, and the ED decides (§1.2);
  - two people in one case (§1.3);
  - a reminder (§1.5);
  - Carlos answers in a new mail;
  - `case_write`'s refusals;
  - the catalog has neither `to` nor `for`;
  - timed: a first mail's seconds (65 s or more until now), and each turn's read of its cases.
- **Live in 0.1.200 (2026-12-10).** Its gate passed each point: Juan told in his thread 3 s after the
  answer; each first mail 1 to 6 s after the ask; a turn's read of its cases 4 ms median. It found
  FINDINGS A-481 (a reply whose `References` lack an opened conversation's root is taken for another
  conversation) and A-482 (a reminder that began with a subject line in the person's language).

**Step 3 — between EDs.**
- **Branches:** `coa/cases-ref` (fluxbee_ai_sdk and ai.generic) and `coa/cases-header` (the IO
  skeleton and io-email).
- **What it builds:** §4 whole.
  - the reference in messages;
  - the header;
  - parent and root when a case opens;
  - the child recorded;
  - a capability's case.
- **Its docs:** io-skeleton stage 2, io.email.imap, the handbook.
- **Release 0.1.201.** Its gate:
  - §1.4 with the standing ED: it opens a case whose parent is the gate ED's;
  - the gate ED records the child;
  - both cases are found by their root;
  - a mail with a forged header changes no case;
  - a capability's result lands in its case;
  - the gate closes the cases it left on the standing ED.

**Step 4 — the sweep (docs and the lab).**
- The code is searched for every name §6 removed.
- FINDINGS:
  - A-475 is closed;
  - A-114's ED side, A-408, A-458 and A-476 get their notes.
- Fluxbee Cloud's page and the IO guide.
- Whatever it finds goes in the next release.
- **Done (2026-12-13, with 0.1.216),** on the operator's word (*"si, avanzá así con todo, página de
  Cloud incluida"*):
  - none of §6's removed names is left in the code (`open_events_block`, `pending_tasks_block`,
    `pending_for_turn`, `TASK_TURN_SHOWN`, `TaskOrigin`, `FOR_INPUT`, `WRITE_NOW_MARGIN`,
    `new_mail_subject`, `SUBJECT_LINE_WITHIN`, a task's `for` and `to`); `TO_INPUT`, `READ_WHEN`
    and `EDIT_EVENTS_LINE_LIMIT` are names the case tools and the own files' cards use again;
  - FINDINGS: A-475 closed since 0.1.200; A-114's ED side, A-408, A-458 and A-476 noted;
  - the AI SDK's README and ai.generic's had the tasks' `for`, `to`, `same_person`, the pending
    tasks' block and the open lines of EVENTS.md: fixed, with a section each on the cases, the
    files, between EDs and the place, pointing here; the tasks doc's §2.1 says EVENTS.md's lines
    lost their marks;
  - the IO guide carries `case_write` since 0.1.200; Fluxbee Cloud's page is refreshed at 0.1.216's
    close.

## 8. Out of v1

- **Archi reading an ED's cases,** the operator's interface: a control message, as CONFIG_GET reads the
  own files. It is its own talk.
- **One view of a case across EDs or installations** (§4.5).
- **Files in a case's new mail** (A-473). A forward of the turn's message carries its files
  ([forwards](digital-executive-v1-forwards.md), designed 2026-12-11, an option of `case_write` and
  `case_tell`).
- **The reference on channels other than mail.**
- **Cases on agents that are not EDs.**

## 9. The three points, decided (the operator, 2026-12-10)

*"ok a los tres puntos"*:

1. **A tool given no case** (`case_write`, `task_add`) opens one in this conversation, for its
   person, and says so in its answer. That is one call where two would be: 0.1.199's gate showed the
   model skipping a second step.
2. **A closed case is deleted** 30 days after it closed: the cap read as cleanup. Until then it may open
   again (§2.3).
3. **The reference goes on every message of a case,** to people too, wherever its channel can carry
   it (§4.2). It holds random letters only, and an ED in another installation can link too.
