# The IO skeleton v1, stage 2: closing it before the first channel IO

> **Replaced in part (the operator's decisions of 2026-12-19; not built yet):** §3 (the IO's own data carried
> in `meta.context.io`), §4 (the open that answers with the route) and §5 (an answer taken by its
> `entrypoint` and its `reply_target`). See [the ICH and a person's identifiers](../ich-and-identifiers-v1.md)
> §6, §7.1 and §10. This page describes the code as it runs until that build's stages 3 and 4 are live. §4's
> address, one of the person's identifiers, already follows that build's stage 1.

**Status: closed, 2026-12-05.** Designed on 2026-12-03 from the talk of the same day, decided by the
operator point by point, and built: §2 to §7. On 2026-12-05 the operator dropped §5's seal and
decided §8's shipping. It continues [the spec](io-skeleton-v1.md), whose §10 left the ED's details
(its notices, its timing) and writing first (FINDINGS A-114) for later. What is left for later is in
§9.

**The order (the operator, 2026-12-03):** zigzag between IO and ED, the ED first. The skeleton closes
before the first channel IO, io.imap, and the two never mix: *"primero cerrá el skeleton, después
empezá io.imap, guarda porque se pueden mezclar y quedamos con un skeleton mal planteado"*. A
channel's need enters the skeleton only as a rule said without that channel's terms.

## 1. What stays out of the skeleton

- **"Not for the ED" is the email IO's alone.** A copy, a machine's mail and the loop bound come from
  a mail's headers, so io.imap decides them, from its config with defaults, in its own talk (the loop
  bound is gone since 0.1.229, FINDINGS A-549). *"me
  parece que es solo del nodo email"*. Nothing is dropped by default: an IO that drops a promotion
  takes away the ED's chance to judge it, *"tal vez sea útil, tal vez no"*.
  - WhatsApp and Instagram are one person with the ED's number: everything that comes is for the
    ED, and the model runs.
  - In a group (a Slack channel), the ED reads and decides whether to answer. The IO that brings
    groups talks it.
- **An IO's common events and errors are log,** a failed send among them, as today: the 2026-12-01
  call stands. *"yo para todo el sistema me imagino un watchdog AI pero no existe hoy. Es todo
  log."* What is special in a channel (a mail's bounce report) goes to that IO's talk.
- **A subject links nothing.** Tasks stop writing where they were set (§7). *"un humano te manda
  CUALQUIER subject, rara vez conecta con lo real del email… que la tarea la largue el agente con su
  descripción propia, cosa de él, su tarea"*.
- **Agents do not talk through IOs.** Between agents it stays capabilities
  ([stage 3](../digital-executive-v1-stage-3.md): `ask_capability`, a WF at the door, `reply`, or
  `pending` then `notify`). The back-and-forth stays inside the door's WF, with its cap of 8 agent
  calls per trigger (A-125). The ED is the agent with two powers: it delegates to a WF, and with a
  task it opens a conversation (§4).

## 2. How a channel's messages arrive: whole or in pieces

**Decided (the operator, 2026-12-03):** *"los emails no tienen que consolidarse como los chats"*.
Each IO says in its code, once, how its channel's messages arrive. It is the channel's nature, not
the operator's choice, so it is not config.

- **In pieces** (WhatsApp, Slack, Instagram): the window of rows 6 and 7. It was a fixed
  `io.consolidate_seconds`, from 60 to 180 s; since the Slack IO's stage 2 it closes on its
  writer's silence, `io.silence_seconds` from 5 to 30 s, 10 by default, and 60 s at most.
- **Whole** (a mail; a system posting by API): each arrival goes alone, at once. With no window:
  - `io.silence_seconds` is not a key of its config: `CONFIG_SET` refuses it as any unknown key;
  - its status carries no `extensions.silence_seconds`;
  - the window's repeat check (the same text again) does not apply; the 10-minute check by message
    id does.
- **Per IO, not per message:** no channel mixes the two. If one ever does, it moves to the arrival.
- **Where:** the `Contract`, beside its channel, fields, credentials and reach:
  `Contract::whole_messages()`; in pieces stays the default. `CONFIG_GET`'s contract says which
  (`arrives`: `in_pieces` or `whole`).
- **Sending** does not change: no wait, one send at a time.

**Example.** Juan writes "hola", "quería consultarte" and "¿tenés el presupuesto?" on WhatsApp
within 20 s: when the window closes, the ED gets one message of three lines and answers once. Two
mails from Juan in one thread within a minute reach the ED as two messages, each at once.

**Built (2026-12-03),** with the details above agreed before the code. One more came with it: a
whole message waits in no window, so it is taken only once it went. One that did not go is not taken
(`not_built`, or `router_down`) and its id is forgotten, so the channel's next delivery brings it
again. Its writer is resolved on each message. The spec's rows 6 and 7 say it, and what changed since:
it is taken only once its message reached its node (FINDINGS A-454).

## 3. The IO's own data in `meta.context.io`

**Decided (the operator, 2026-12-03):** *"me cierra todo"*.

- **The place:** an arrival may carry an object of the IO's own data. The skeleton puts its keys at
  the top of `meta.context.io`, beside its own, and never reads them.
- **`notice` is no longer the skeleton's reserved name.** An IO that needs it (io.imap) puts it
  there, where the AI side already reads it ([stage 4](../digital-executive-v1-stage-4.md)), so the
  AI does not change.
- **The skeleton's names stay its own:** `channel`, `entrypoint`, `sender`, `conversation`,
  `message`, `reply_target`. An IO that uses one has a bug: the arrival is not taken
  (`invalid_arrival`, naming the key), with an ERROR. No message goes out where a skeleton name
  means something else.
- **In a window** (in pieces), the last data an arrival brought goes, as `reply_target` does today.
- **At most 8 KiB,** serialized. Past it the arrival is not taken (`invalid_arrival`, with its
  size), with an ERROR. It never goes without its data: a copy without its `notice` would reach the ED
  as a direct mail. Keeping the data small is the IO's work. A message travels in a frame of at most
  128 KiB, and its text uses up to 64 KiB before it goes to a blob.
- **A name is read only where a reader has a contract for it.** Today only `notice` has one, the AI.
  Anything else travels and stays in the thread's history, but no code reads it and the model does
  not see it: what the ED must see goes in the text.

**Built (2026-12-03),** with the details agreed before the code:

- An IO adds its data by name: `Arrival::data("notice", json!({...}))`. The same name again replaces
  it.
- Both refusals use the reason an arrival the IO built wrong already had, `invalid_arrival: <the
  problem>`, in place of two new names: for the channel both are a bug to fix in the IO's code.
  Every `invalid_arrival` now logs an ERROR; none did before.
- In a window, the data of the last arrival that brought any replaces the earlier: they do not
  merge. A dropped repeat changes nothing. A whole message carries its own.

**The readers of `meta.context.io` today** (read in the code): `notice` (the AI runtime and the
runner's block), `reply_target` (answers, tasks, capabilities), `sender` (a hint, the frontdesk),
`channel` (the tasks' `from`, which §7 removes) and `conversation.thread_id` (the SY nodes' router
messages). The way back already exists: `reply_target.params` is the IO's, carried and handed back
to `send` as it is.

**Example.** io.imap marks a copy with `{"notice": {"kind": "copy", "detail": {"place": "cc"}}}`,
and the AI reads it at `meta.context.io.notice`.

## 4. Writing first (A-114)

**Decided (the operator, 2026-12-03):** writing first is the ED's, not the IO's. *"esto es ED no
IO… mantengamos ciertos órdenes de ownership… me suena más a tareas el poder de iniciar esto"*. The
ED decides whom to write and when, with a task; the IO only delivers. It is for people, through IOs.

**The flow.** Decided: the task opens the conversation when it is created.

1. Juan writes to Laura, an ED: "Escribile a Ana y pedile el contrato firmado".
2. In that turn Laura sets a task to write to Ana by mail. The software resolves, from identity's
   shared memory and never from the model:
   - **Ana:** her ILK and her address on that channel, one of her identifiers (below);
   - **the node:** the one that operates Laura's own channel of that type
     (`IdentityChannel.node`, `IO.imap.laura@<hive>`).

   A person not registered, or without an address there, refuses the task in that turn.
3. The software asks that IO to open the conversation with Ana, and keeps it in the task, as it keeps
   a turn's conversation today.
4. The task fires and Laura writes the mail. It goes the way every task's answer goes, already in
   its thread, so when Ana answers, Laura's turn has what she wrote. SY.timer's floor is 60 s by
   design: *"por los 60 sec no veo problema"*.

**The skeleton's part: opening a conversation.**

- **A request,** `CONVERSATION_OPEN`, from the IO's `io.dst_node` only (§5), naming a person's ILK,
  or, since 0.1.197, an address (below). Since 0.1.223 an address comes with `register`: one nobody
  holds is registered only when it says `true`, else the open is refused with `not_registered`; and
  the node's own address is refused with `own_address`
  ([the ICH and a person's identifiers](../ich-and-identifiers-v1.md) §11.4).
- **The address:** one of the person's identifiers, read in identity's shared memory, as writers
  are, the other way around. Nothing is asked of SY.identity. Which one: below.
- **The channel opens it its own way:** a new trait method, `open(address)`, which answers the
  conversation and the reply. A new mail's thread, WhatsApp's pair, a Slack DM
  (`conversations.open`). Nothing is sent to the person at the open.
- **The answer,** `CONVERSATION_OPEN_RESPONSE`: the conversation's `thread_id`, the person's ILK,
  the node's ICH and the medium's type. Until 0.1.221 it carried the `meta.context.io` of an answer;
  since 0.1.222 the way to write in the conversation stays in the node's index. The message then
  goes by row 8.
- **Refused,** to the sender and in the IO's log: `not_allowed` (another sender), `no_address` (no
  such person here, or no address on the channel, nor anyone the channel finds for them: below),
  `not_opened` (the channel could not).
- **Each channel's rules** stay with its IO: WhatsApp past 24 hours wants a template; a new mail's
  details.
- **The ED's side,** a task for a person (the tool, its card, the resolution above), is the ED's own
  design, after this stage. A WF that writes first names the IO and the person's ILK (decided
  2026-10-27); it opens the same way, when a WF-driven IO exists.

**Built (2026-12-03),** with the details agreed before the code:

- `CONVERSATION_OPEN` is a `system` message, as the requests between nodes are (`ILK_PROVISION`,
  `TIMER_*`), with `{"person_ilk": "ilk:<uuid>"}`. The router does not guard it, since it is no
  protected action: the IO checks who asks, by §5's rule.
- Of a person's identifiers of the channel's type, one rule picks (below), so the same entries
  always give the same address.
- `open(address)` has a default that answers not opened, so a channel that does not write first
  (io.api) writes nothing. It runs through the send queue, never at once with a `send`, within the
  60 s of a send.
- The answer's `thread_id` comes from the same `compute_thread_id` an arrival's does, with the
  person as the other party, so the person's answers fall in that thread.
- Refusals carry `{ok: false, error: {code, message}}`. With the three above come those the request
  needs: `invalid_request` (no `person_ilk`), `identity_unavailable` (its shared memory not read),
  `node_busy` (the send queue full), and why the channel does not run (`not_configured`,
  `channel_not_running`).

**Changed in 0.1.197** for the ED's side (A-114, [the ED writes first](../digital-executive-v1-writes-first.md)
§4), in the skeleton, for every channel:

- **The person's address** is one of their identifiers of the channel's type, among the ones the
  IO's tenant sees. The SDK's `identifier_to_write_to` picks it
  ([the ICH and a person's identifiers](../ich-and-identifiers-v1.md) §3.5): the installation's
  first (an ED's own, a Fluxbee Cloud account's verified email), then the IO's tenant's; in each,
  one declared at a registration, then one a later edit added, then one an IO wrote; in each, the
  oldest. So an ED, or a person Fluxbee Cloud registered who never wrote, has an address.
- **An address in place of a person's ILK,** `{"address": "<address>"}`, for one nobody may hold
  yet. The request names one of the two, or it is `invalid_request`; an address takes at most 255
  bytes, with no space or control character. The send worker finds who holds it as it finds a
  writer, or registers it as it registers a new writer (`ILK_PROVISION`, a person of the IO's
  tenant), and then the channel opens. Without SY.identity's answer, `identity_unavailable`; refused
  by it, `identity_refused`. Nothing is opened then.
- **The answer names the person,** `person_ilk`, in both cases.

**Added 2026-12-29: a person the node has no address of, whom its channel may find.** Decided by the
operator in the talk on writing first by Slack (*"si, vamos con la regla general en el esqueleto"*),
as a rule for every channel, said with no channel's terms. A channel's own lookup and its
conditions stay in its node.

- **What it is for.** A person identity knows by one medium may be someone another channel can
  write to: a member of a chat's workspace whom identity knows by their mail alone. Until now the
  open answered `no_address`.
- **The contract declares it,** `finds_people_by(<type>)`: the type of identifier, as SY.identity
  names a medium, by which the channel finds its people besides its own addresses. None by
  default, and then nothing changes. It cannot be the channel's own type. The contract's payload
  shows it, `finds_by`.
- **When.** Only at an open that names a person's ILK, when none of their identifiers of the
  channel's type is one the IO's tenant sees. An open by address does not change.
- **What the skeleton hands the channel:** the person's identifiers of the declared type that the
  IO's tenant sees, the installation's and its own, in the order `identifier_to_write_to` gives
  them, each once, 5 at most. With none, `no_address` as before. They are read in identity's shared
  memory; nothing is asked of SY.identity yet.
- **The channel answers,** `find(known)`, through the send queue, within 20 s: who that is in the
  channel, said as it says a writer (their address, the name it shows) with the one of `known` it
  found them by, which it proves (`Writer::proven`); or nobody. Nothing is sent to the person.
- **What the skeleton takes of that answer:** a person, never a program; an address identity can
  keep; and an identifier that is one of those it handed, of the declared type, letter case aside.
  So a channel cannot tie an address to an identifier the person does not hold.
- **How the address is written:** by the writer's door, the same `ILK_PROVISION` an arrival makes,
  with the name and what the channel proved (0.1.234). SY.identity says whose the address is, by
  its own rule, and writes it on them in the IO's tenant. SY.identity did not change.
- **The person must be the one asked.** The conversation opens only when the ILK SY.identity
  answers is the request's person, or one merged with it. An address identity already knows as
  another person's opens nothing.
- **Refused:** `no_address` when the channel finds nobody, finds a program, or whom it finds is
  another person: this channel cannot write to them, and the sender may use another medium.
  `not_opened` when the channel could not look, took longer than 20 s, or answered what it was not
  asked. `identity_unavailable` and `identity_refused` as for an address. No refusal's text holds
  an address.
- **What stays written.** The address is on the person's ILK from the moment someone writes to
  them first, before they ever write; like a writer's, nobody takes it away.

**Limits:**

- SY.identity takes as proven an `email` alone, beside an identifier of another type
  (`checked_proven_email`): a channel that finds its people by another type needs that door
  widened first.
- When identity's shared memory and SY.identity disagree for a moment, whom the channel found may
  enter as someone new: nothing opens, and they are met again as that person when they write.
- One channel declares it today: io.chat.slack, by `email` ([io-slack-v1](io-slack-v1.md) §10, part 2).

## 5. Who may make an IO send (A-421)

**Found:** row 8 takes any `reply_target` whose context names the IO's channel and own address. It
does not look at who sent the message or whether the conversation was ever opened, so any node the
router lets reach the IO can make it send anywhere.

**Decided (the operator, 2026-12-03): control 1.**

- An IO sends, and opens a conversation, only for its `io.dst_node`, compared with the name the
  router stamps on the message (`routing.src_l2_name`).
- Every decided flow fits. An ED's IO sends for its conscious: answers, tasks and capabilities' late
  results all come from it. A company number's IO sends for its WF. A capability never talks to
  people.
- Another sender gets `NOT_TAKEN` `not_allowed`, and the IO logs a WARN.
- An IO without `io.dst_node`, whose arrivals the router resolves (R7), sends for no one. None runs
  today, and every ED's IO has one.

**Control 1 built (2026-12-03),** with the details agreed before the code:

- It is checked before the send queue, so a refused message never takes a place in it or delays the
  ED's sends, and again when the message is sent, since the config may change while it waits.
- `not_allowed` is not retryable, and its detail never names the `dst_node`. The WARN carries the
  sender and the trace, never the text.
- With no config in force, the answer stays `not_configured`. With one, `not_allowed` comes first,
  then the other answers as before (`channel_not_running`, `node_busy`, `no_reply_target`).
- The IO's own notices to a writer are its own, and this control does not apply to them.
- `io.dst_node` is a node's full name, `<name>@<hive>`: `CONFIG_SET` refuses one without its hive.

**One more sender since 2026-12-22 (the operator; FINDINGS A-517,
[registration-by-capability-v1](../registration-by-capability-v1.md) §5.3):** the frontdesk, known by its
fixed name `SY.frontdesk.gov@motherbee`, makes an IO send an answer in a conversation to a person
identity reads `registering`, and nothing else. Opening a conversation stays the `io.dst_node`'s. The
row's full rule is in [io-skeleton-v1](io-skeleton-v1.md), row 8.
  One without would never match the stamped name, and the IO would send for no one without saying
  so. SY.deploy already writes it in full (`AI.ed4qm7k2xa@worker1`).

**Control 2, the seal: dropped (the operator, 2026-12-05).** The IO would have signed each
`reply_target` it makes with a key of its own (an HMAC) and sent only to signed ones. It guards only
against our own code making a destination, and it costs a key per IO, a recreated IO's earlier
conversations, and a part more to keep. The operator: *"el costo beneficio es importante SIEMPRE en
la vida"*. A circle of trust kept in SY.vault was weighed too and closes no more: it trusts every
member the same, and the relations it would hold already live in identity and in the IO's config,
which SY.admin alone writes.

**The rule in its place: a destination is made by its IO alone, and everyone else carries it
untouched.**

- The IO makes the three it takes an answer by (`channel`, `entrypoint`, `reply_target`) at each
  arrival and at each conversation it opens (§4).
- The AI SDK copies them from the turn, never from the model (§7). A capability's door gives them
  back as received. The model never writes an address.
- Writing first names a person's ILK, and the IO looks the address up in identity (§4).

## 6. A credential not there yet (Cloud's B)

**Decided (the operator, 2026-12-03,** [Cloud's asks §2](../digital-executive-v1-cloud-asks.md)**):**
a connection may be ordered before its credential, and a connection that does not connect stays,
with its state.

- **Found:** the skeleton contradicts itself.
  - At boot, a credential SY.vault does not hold waits for SY.vault's notice
    (`start_with_retries`).
  - `CONFIG_SET` refuses the same config with `missing_secret`, since it starts the new instance
    before it takes the config (`try_config_set`).
- **`CONFIG_SET` takes it and waits, as at boot.**
  1. The config passes the contract's checks and the channel's.
  2. It is written, and becomes the effective one.
  3. The channel stays stopped until SY.vault's notice of the key starts it
     (`refresh_credentials`).
- **A key reserved for the node with no value yet**
  ([Cloud's asks §2.3](../digital-executive-v1-cloud-asks.md)), or one not assigned to it yet, also
  reads as `missing_secret`. The node waits the same way, until SY.vault's notice of the key's value
  or of its assignment starts it.
- **The status says so.** `extensions.connection.state` is `waiting_credential`
  whenever the node waits for a credential SY.vault does not hold: at boot, after a `CONFIG_SET`,
  or after its credential was deleted.
  - Today the status carries no `connection` while the channel does not run.
  - SY.deploy and Cloud read this state ([Cloud's asks §2.4](../digital-executive-v1-cloud-asks.md)).
- **What does not change:**
  - A config whose channel does not start with the credentials it has, such as a wrong password, is
    refused, and the running config stays (the operator, 2026-12-01).
  - When SY.vault does not answer (`vault_unavailable`), the config is refused too.

**Built (2026-12-03),** with the details agreed before the code:

- What waits is what SY.vault's answer already made `missing_secret`: a key that does not exist,
  one not assigned to the node, one with no value yet, and one of another type. The last waits too,
  so a boot and a `CONFIG_SET` do the same; its reason stays in `last_error`, and SY.vault's notice
  of the corrected key starts the channel.
- A `CONFIG_SET` taken this way stops the instance of the config before it: the new one is in force.
- `waiting_credential` is the connection's state of a channel that waits for its credential. Every
  channel reports a connection: since 0.1.241 one that is called in does too
  ([v1](io-skeleton-v1.md) row 11). The health is `DEGRADED` while it waits.
- Found while building: SY.vault's notice is matched against the config in force, so one that came
  while a `CONFIG_SET` was applied would be dropped, and the channel would wait for the 15-minute
  check. A notice that comes while a config is applied now counts, and is read after it.
- SY.deploy's side, not to retire an IO that waits, ships with B in io.imap's first release.

## 7. Found on the way, and the AI SDK's part

- **A-422: the AI's later answers would be refused.** A task's answer and the answer to a
  capability's late result go by `address_to_conversation`, which wrote `meta.context.io` as
  `{reply_target}` alone. Row 8 also wants the channel and the address, so the skeleton answered
  `NOT_TAKEN` `no_reply_target`. An answer in the same turn passes, since it carries back the whole
  context. The fix: the conversation a task or a request keeps holds `channel` and `entrypoint` with
  its `reply_target`, from the turn and never from the model, and `address_to_conversation` writes
  the three back. `CONVERSATION_OPEN`'s answer gives the same three.
- **Tasks stop writing `from`** (decided, §1):
  - the payload's field, the template's `· from: …` and `TASK_SUBJECT_MAX_CHARS`;
  - `task_add`'s writing of it, and their tests;
  - docs/digital-executive-v1-tasks.md §3.1, §3.2, §3.4 and §3.7.

  The conversation stays. A pending task's old `from` is ignored, since a payload is read field by
  field.

**Built (2026-12-05),** both, in the AI SDK (`CapabilityConversation`'s `channel` and `entrypoint`,
`TaskPayload`, `TaskOrigin`), with ai.generic's tests:

- The two fields are copied from the turn's `meta.context.io` exactly as the IO wrote them: the
  channel as a string, the address as its object.
- A conversation kept before them (a pending task, a door's open request) reads with neither, and
  its answer carries its `reply_target` alone, as before: the skeleton does not take it.
- A door needs no change: wf-generic gives the conversation back as received.

## 8. How it ships

**Decided (the operator, 2026-12-05).**

- **The skeleton (§2 to §6):** CI, as stage 1. The crate ships in no binary until its first channel
  IO.
- **The AI SDK (§7):** in ai.generic, with io.imap's first release. That release's gate on 8.x is
  the real proof: whole messages, a notice, an answer, a task's answer, and a send refused to another
  node. Alone, the release would prove nothing new, since no skeleton IO runs.
- **Then io.imap,** with its own talk first. Its name is the old one (*"el nombre del nodo ponelo
  como estaba antes"*): IMAP to read, SMTP to send.

## 9. Later

- The ED's side of writing first: a task for a person (§4).
- Groups in a channel: the ED decides; with the IO that brings them.
- A WF that writes first, with the first WF-driven IO.
- From the spec's §10: an endpoint of the node's own, and `NODE_HELP`.

## 10. Forwards (2026-12-11)

**Decided (the operator, 2026-12-11)** in [the ED's forwards](../digital-executive-v1-forwards.md) §0:
the ED forwards the message it is answering, to someone new (`case_write`) or to someone of a case
(`case_tell`), and across channels too (*"si, va (ii), entre canales también"*). The skeleton carries
the message; each IO makes its channel's forward.

- **What the ED's message carries:** `meta.context.io.forward`, beside the conversation's three
  (§5):
  - `channel` and `entrypoint`: the conversation the forwarded message came in, as its IO wrote them;
  - `sender` and `message` (`id`, `timestamp`): as that IO wrote them at its arrival (§3);
  - `payload`: its `text/v1`, as the ED got it. Its files are blobs already; a text past 16 KiB goes
    by its blob, as a turn's long text does.

  The AI SDK copies them from the turn, never from the model, only from a person's message an IO
  wrote that takes an answer and is no notice (§5's rule: a destination and what it carries are made
  by the IOs alone).
- **What the channel is given:** `Outbound.forward`, a `Forward`: its writer (address and name),
  time, channel, the address of the node it came by, its id, its text and its files read from their
  blobs as the message's own are, and `own`: it came by this very node (the same channel and
  address), so the channel may take the original from its own source.
- **A channel that makes its own** says so (`Channel::forwards`). One that does not gets the
  skeleton's plain forward, folded into the message: after its text, `Forwarded from <writer>
  (<channel>), <time>:` and the forwarded text; its files after the message's.
- **One that cannot be read** (no writer, no id, a message that is not `text/v1`, a text's blob not
  read) is refused, `NOT_TAKEN` `not_forwardable`, and nothing goes. A file that cannot be read is
  named in a line, as a message's own (the operator, 2026-12-01).
- **Not proven live but by mail:** io.email.imap is the one channel IO on the skeleton, and it makes
  its own forwards. The plain one is proven by the skeleton's tests until a channel without its own
  ships.

## 11. Copies (2026-12-13)

**Decided (the operator, 2026-12-13)** in [the ED's layer 3](../digital-executive-v1-layer-3.md),
step 3's contract, point 8: an ED that passes a case introduces the new owner to the contact, with
the new owner in copy. The agent asks for the copies; each IO makes them in its channel.

- **What the ED's message carries:** `meta.context.io.cc`: a list of people, each by ILK
  (`ilk:<uuid>`), normally one. Until 0.1.222 it was a list of addresses in the channel
  ([the ICH and a person's identifiers](../ich-and-identifiers-v1.md) §7.2, §11.4).
- **What the channel is given:** `Outbound.cc`, the address of each person in the channel, which the
  skeleton finds in identity's shared memory by the rule of a person's identifiers (§3.5 there), each
  once in any case, 5 people at most (`CC_MAX`). Absent or `null`, none.
- **One that cannot be read** (not a list of ILKs, more than 5 people, a person with no address in
  the channel) is refused, `NOT_TAKEN` `invalid_cc`, with the reason, and nothing goes. Whether an
  address is one the channel can write to is the channel's to say: io.email.imap leaves out one that
  is not a mail address, with a WARN.
- **A channel with copies of its own** writes them, as a mail's `Cc`
  ([io.email.imap](io-email-imap-v1.md) §9, §11); one without ignores them.
- **`cc` joins the skeleton's names (§3):** an answer carries back the context of the message it
  answers, so an arrival's own data under `cc` would be read as copies. An IO that uses it has a bug
  (`invalid_arrival`).
