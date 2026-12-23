# Registration asked by a capability (v1)

> **Status:** decided 2026-12-22 in one talk, point by point; stage 1 (§7) has the operator's go since that
> day and its four details decided (§5.1 to §5.3). Stage 1 is live since 0.1.227 (2026-12-22): SY.identity, the
> policy, the router (§5.1, §5.2) and the IO skeleton (§5.3). Nothing of it shows yet: nothing sends its two
> messages before stage 2. Stage 2's details were decided on 2026-12-22, one at a time (§6), and its code
> has the operator's go since that day, in two parts (§7): both are written (§5.4 to §5.6, "As built").
> **Stage 2 is live since 0.1.228 (2026-12-23):** its gate on 8.x read §2 end to end by mail, both endings and a
> mail to another ED meanwhile (§7). The talk, with the operator's words at each point and what was read in the code for it, is in [FINDINGS](../lab/logbook/FINDINGS.md),
> A-517. It settles the open point of [ich-and-identifiers-v1](ich-and-identifiers-v1.md) §12 (the frontdesk's
> circuit). It changes three things that stand today: the door of a capability gains one check at admission
> ([stage 3](digital-executive-v1-stage-3.md) §5); an ED's IO sends for one more node, bounded
> ([io-skeleton-v1](io/io-skeleton-v1.md), stage 2 §5, FINDINGS A-421); the system policy's rule for the
> frontdesk gains one case ([system.rego](../policy/system.rego)). R7 stands: an ED's IO names its ED.

## 1. What it settles

A stranger who writes to a Digital Executive (ED) is attended by the ED, as a temporary ILK, for as long as
what they ask needs nobody identified. When they ask for something that does (the operator's example: a print
shop gives a price to anybody, and issues an order to a person it knows), the capability says so, and the
person passes to the frontdesk, which registers them and gives the conversation back to the ED.

The decisions, in the order they were taken, each with the operator's words:

1. **A stranger is always answered, by the ED.** *"cualquier comunicacion tiene que ser respondida sea ilk
   temporal o no"*. The operator withdrew their own phrase of 2026-12-19 (*"si es temporal no debería entrar
   al ED"*): *"lo que te propuse antes no funciona para la realidad que conozco hoy de una plataforma como
   esta"*.
2. **A capability says when its person must be registered.** *"en algun momento el ilk tiene que pasar a
   frontdesk para que deje de ser temporal. Creo que eso lo define la capacidad"*. Asking a prospect for
   their data at the first message loses them: *"si en ese momento le pedis los datos, no responde mas"*.
3. **The requirement is declared on the capability's action, and its door checks it before the WF runs.**
   The WF's states do not change. What needs a registered person is an action of its own: *"para el caso
   del registro seran separadas, porque el registro no queda otra que pedirlo al inicio del workflow"*.
4. **Registered is the name the person confirms and the contact they write from, with no new proof.** *"la
   idea es ir juntando informacion y el unico dato seguro es el punto de contacto, email, telefono.. lo que
   de la persona despues nombre, apellido completa los datos"*. A sale's own data (a tax id, an address) is
   the order's input, not identity's.
5. **An ED never asks a registration's data.** *"no, el ED no puede andar pidiendo datos, sino tenemos que
   propagar las reglas de este registro en todos los EDs. revisa OPA para el routing porque es asi como se
   hace"*. The registration's rules live in one place, the frontdesk; the person goes there by the router's
   policy.
6. **What the policy reads is the ILK's status in identity, with one more status: `registering`.** *"este
   mecanismo existia en identity ... seria ver lo que esta y extenderlo, permitir un estado mas.. para que lo
   maneje OPA (agregando o cambiando la regla que tiene hoy)"*. No mark apart from the status.
7. **The door sends a message; the frontdesk writes `registering` when it takes it.** *"si, la puerta manda
   el mensaje y el frontdesk escribe registering"*. A WF writes nothing in identity.
8. **A `registering` writer's message always goes to the frontdesk; everything else stays as today** (§3).
   *"si, vamos con esa regla, registering va siempre al frontdesk"*.
9. **An ED's IO sends for the frontdesk too,** only in a conversation of its own and only to a person in
   `registering`. *"si, el IO envía también para el frontdesk, sigamos"*.
10. **In the turn where the door refuses, the frontdesk alone writes to the person.** The ED's answer of
    that turn is not sent. *"si, escribe solo el frontdesk, sigamos"*. (This line said "kept in its
    history" until 2026-12-23. The code says otherwise, and the build follows the code: an answer that is
    not sent is recorded nowhere, as a notice's is not; §5.5.)
11. **The way back is by the ED.** The frontdesk, when it ends, tells the ED that asked, which runs a turn
    in the person's conversation and asks the action again. *"si, la vuelta es por el ED, sigamos"*.
12. **Two endings, each on a message of the person, and no time limit:** registered, or not registered.
    *"si, dos finales por mensaje y sin límite de tiempo, sigamos"*.
13. **After the frontdesk the person is `complete`.** `partial` keeps its place and is defined with the
    first capability that asks more than the minimum. *"si, queda completo después del frontdesk"*.

Proposed in the talk and refused: an ED that gathers the data and hands it to the frontdesk by command
(decision 5); a mark on the ILK apart from its status (decision 6).

## 2. The circuit, with the print shop

A print shop's capability has two actions: a price, which asks nobody identified, and the issue of an order,
which asks a registered person. Bruno, whom nobody registered, writes by mail to the ED Laura.

| # | What happens | Built? |
|---|---|---|
| 1 | Bruno asks for a price. Laura's IO gives him a temporary ILK and names Laura. Laura asks the price action; its door admits it; Laura answers. | Today |
| 2 | Bruno accepts. Laura asks the order action. Its door reads that the action asks a registered person and that Bruno is `temporary`: it refuses, with a code of its own. | New (the door) |
| 3 | The door sends a message with no destination and Bruno's ILK, carrying the conversation and what was asked. The policy's rule for a `temporary` takes it to the frontdesk. | New message, today's rule |
| 4 | Laura's runtime holds that turn's answer: it is not sent, and nothing records it as said. | New (the ED's runtime) |
| 5 | The frontdesk takes the door's message, writes `registering` on Bruno's ILK and writes to him through Laura's IO. It is the one message Bruno gets at that moment, and it goes out from Laura's address. | New (the frontdesk, the IO) |
| 6 | Bruno answers. The IO names Laura, as always; the router reads `registering` and delivers to the frontdesk. | New (the router) |
| 7a | Bruno gives his name. The frontdesk registers him (`complete`) and tells Laura. Laura runs a turn in Bruno's conversation, asks the order action again, the door admits it, and she answers Bruno. | New (the frontdesk, the ED's runtime) |
| 7b | Bruno says no, or writes something that is not for the registration. The frontdesk writes the status back to `temporary` and tells Laura with that message, which she answers. | New |
| 8 | From then on what Bruno writes is delivered to Laura as addressed. | Today |

A person who never answers stays `registering`, and nothing runs until they write; then 7a or 7b follows. A
person who said no and later accepts again begins at step 2.

## 3. The rule

What goes to the frontdesk, by who writes and by whether the message names its node:

| The writer | A message with no destination | A message that names its node |
|---|---|---|
| No ILK | The frontdesk (today) | Delivered (today) |
| `temporary` | The frontdesk (today; the way the door's message arrives) | Delivered (today; the ED attends a stranger) |
| `registering` | The frontdesk (new) | **The frontdesk (new)**, when a channel's node (an IO) sends it and it is no notice; else delivered |
| `partial`, `complete` | The operator's policy (today) | Delivered (today) |

One behavior is new: the router asks the system rule for a message that names its node too, and a
`registering` writer overrides the destination. The status is the person's, not a conversation's: while it
lasts, everything they write goes to the frontdesk, by any channel and to any ED.

**What a person writes is what their channel's node delivers.** A person's ILK also rides, as `meta.src_ilk`,
on messages other nodes send about them: SY.cognition's and SY.storage's answers copy it from the message they
answer, and so do a node's config answers. A rule on the status alone would take those to the frontdesk too.
So the new case holds only for a message an IO node sends (the name the router stamps, which no node writes)
and that is no notice (§5.2): the reading of decision 8's *"lo que escribe alguien"*, found while writing
stage 1. A message with no destination is asked as today, whoever sends it.

## 4. What the code says today (read on 2026-12-22, 0.1.226)

- **The status is identity's, kept and shared.** A column of the ILK's row and a byte of its record in the
  shared memory: 0 `temporary`, 1 `partial`, 2 `complete`. Two writers: `ILK_PROVISION` makes a `temporary`
  (an IO, SY.cloud), `ILK_REGISTER` makes a `complete` (the frontdesk, SY.orchestrator). Nothing writes
  `partial`. Nine rules of identity name `temporary` (a registration's merge, a contact, a signup pending, a
  restore, a move of tenant, the fast provision).
- **The status routes, since 0.1.20.** For a message it resolves (`Destination::Resolve`), the router reads
  the status by the message's `src_ilk` and asks the system policy (`frontdesk_route`: no ILK, or
  `temporary`), before the operator's policy. It copies identity's whole region for each such message. A
  message that names its node (`Destination::Unicast`) is delivered with no reading of identity.
- **The circuit is cut in two places.** Every IO that runs names its node: an ED's IO is given its ED's
  conscious at its birth (R7), so no person's message reaches the rule. And an IO sends only what that node
  sends it (`may_make_it_send`, A-421), so the frontdesk's answer would be refused (`not_allowed`).
- **One frontdesk, on the motherbee** (`SY.frontdesk.gov@motherbee`), named in each hive's config. It has two
  inputs: a command (`frontdesk_handoff`, taken from an IO or SY.cloud, asking a name and an email) and a
  chat (its prompt asks a name and an email, shows a summary and registers on a yes). It keeps a case by the
  message's `src_ilk`. Its case has no ending without a registration, and nothing ends by time.
- **A capability's door** declares its actions (`request_actions`: a name and a description, up to 16), which
  the conscious reads in every turn. A request names its action in its input and carries its conversation,
  with the person's ILK, written by the runtime from the turn and never by the model. The door admits a
  request before any state runs and reads identity's shared memory there; its reader carries no status yet.
  A capability never talks with people.
- **A result that comes later is built** ([stage 3](digital-executive-v1-stage-3.md) §6.1): the conscious
  takes it as a turn in the person's conversation, and its answer goes to the person. A person's turn always
  sends its answer; only a notice's does not.
- **A mail goes out as the ED,** whoever made the IO send: its `From` is the ED's name and the mailbox.
- **Volume:** identity's shared memory holds 1,000,000 ILKs by default; 8.x holds 54. No temporary ILK
  expires, and nothing deletes one by itself (the rule of 2026-11-11).

## 5. What changes, piece by piece

### 5.1 SY.identity

- One more status, `registering`: a value of the column and code 3 of the shared memory's byte.
- Two more messages, one transition each (the operator, 2026-12-22: *"si, vamos con los dos mensajes"*),
  taken from the frontdesk alone, as its `ILK_REGISTER` is:
  - `ILK_BEGIN_REGISTRATION`: `temporary` to `registering`, for a human that is not virtual nor marked
    deleted. On an ILK already `registering` it answers ok and changes nothing: a second door may ask.
  - `ILK_CANCEL_REGISTRATION`: `registering` to `temporary`. Refused on any other status.
- `ILK_REGISTER` takes a `registering` ILK to `complete` as it takes a `temporary`.
- Each rule that names `temporary` reads a `registering` ILK as not registered yet.
- Both refuse an ILK that is not a person's (`INVALID_ILK_TYPE`), a virtual person (`ILK_VIRTUAL`), a
  marked or unknown one (`ILK_NOT_FOUND`) and any other status (`INVALID_REGISTRATION_STATUS`), and answer
  `{status, ilk_id, changed, registration_status}`. Each runs on the primary and travels to the other hives
  as any write of an ILK does.
- The readers follow: the Rust SDK's name for the code, the router's two readings, and SY.cloud's own
  reading of a signup pending (a `registering` person is still one), so Fluxbee Cloud's lists can show
  `registration_status: "registering"`. The Go SDK's facts of an ILK gain the status with the door that
  reads it (stage 2, §5.4), not before its use.

### 5.2 The system policy and the router

- `frontdesk_route` takes three more inputs: whether the message names its node (`dst_present`), whether a
  channel's node sends it (`from_channel`: the router-stamped sender is an IO node) and whether it is a
  notice (`notice`). Its rules become §3's table. Both baked wasm are compiled again; CI compares them with
  the Rego.
- **A notice is delivered as addressed** (the operator, 2026-12-22: *"si, el aviso se entrega al ED como
  hoy"*): the rule for `registering` is for what a person writes. A copy, a machine's mail or a bounce
  (`meta.context.io.notice`) whose writer is `registering` reaches the ED, which notes it as today, and the
  frontdesk never takes an automatic reply for the person's answer.
- The router asks the rule for a message an IO node sends that names its node and carries an ILK, and for
  no other message that names its node. When the rule says so, the message goes to the hive's frontdesk in
  place of the node it names, and the trace says so (the router's entry, `act: ["registering"]`,
  [message-trace-v1](message-trace-v1.md) §5).
- **The rule is asked once, by the router that takes the message from its node** (the operator, 2026-12-22:
  *"si, una sola vez en el router que recibe ... de hecho las reglas OPA son globales"*), with its own
  hive's copy of identity. A router that gets the message from another router delivers it as addressed.
- That read is of one ILK, not a copy of the region, and logs no line for each message: one line every ten
  minutes, while there are reads, says how many and their mean and longest time. The region's table of ILKs
  has no index by id, so the read walks its live entries (FINDINGS A-546). When the region cannot be read,
  the message is delivered as addressed.

### 5.3 The IO skeleton

- An IO sends for its `io.dst_node`, as today, and for the hive's frontdesk when the conversation is the
  node's own and identity says its person is `registering`. Anybody else is refused as today.
- **The IO waits for its copy** (the operator, 2026-12-22: *"si, el IO espera a su copia"*). The frontdesk
  writes the status on the motherbee and the IO reads its own hive's shared memory, so the frontdesk's
  first message can arrive before the status does. The IO holds it and reads again, up to 10 s (the
  skeleton's wait for identity), then sends it; past that, it refuses it.
- **Two points were put to the operator before any code** (an IO's rule is never settled alone). Read in
  the skeleton (0.1.226): it knew no frontdesk (`may_make_it_send` compares the sender with `io.dst_node`
  and nothing else), and its index of conversations keeps thread ids, message ids and each message's way
  back, with no ILK of who wrote. So: (1) how the IO knows the frontdesk, and (2) how it knows the person
  a frontdesk's message is for.
- **Who asks it to send: the frontdesk by its fixed name** (the operator, 2026-12-22: *"si, vamos así, el
  nombre fijo solo para dejar salir"*). The skeleton holds `SY.frontdesk.gov@motherbee` as a constant, as
  it holds identity's name, and reads it in no file and no config. It compares it with the name the router
  stamps on a message that asks the IO to send (`routing.src_l2_name`), which no node writes. A frontdesk
  of another hive, or any other node, is refused as before.
- **The person is the one the message names** (the operator: *"si, vamos con a)"*): `meta.dst_ilk`, which
  the frontdesk's runtime copies from the message it answers. The IO reads that person's status in its
  hive's copy of identity:
  - `registering`: the message goes, as any message for the channel;
  - `temporary`, or a person the copy does not hold: the copy may be behind, so the IO waits (next point);
  - any other status, or a message that names no person: `NOT_TAKEN` `not_allowed`, not retryable.
- **Accepted with it:** the IO does not check that the named person is that conversation's, since its
  index keeps no writer. That the conversation is the node's own is checked as for any message.
- **Only an answer in a conversation.** A frontdesk's message that asks for a copy (`io.cc`) or carries a
  forward (`io.forward`) would write to somebody else: `not_allowed`. A `CONVERSATION_OPEN` stays the
  `io.dst_node`'s alone.
- **The wait, as built.** The message waits on a task of its own, so it holds none of the IO's other
  sends; the copy is read every 250 ms for up to 10 s. At most 64 messages wait at once: one more is
  answered `node_busy`, retryable, as is one that waits when the node stops. When the message's turn to be
  sent comes, the status is read once more, with no wait (a registration can end while it is queued).
- **In the IO's log:** INFO when a message starts to wait and when it goes on (with the milliseconds it
  waited), WARN when one is refused, with the trace and never the text.
- **An IO without `io.dst_node`** sends for the frontdesk under the same bound, and for no other node.
- **The IO never addresses the frontdesk** (the operator, 2026-12-22: *"el routing lo hace el router"*).
  It sends every arrival to its `io.dst_node` as today; the router alone takes a `registering` writer's
  message to the frontdesk (§5.2). The frontdesk's name serves the IO for one thing: to compare it with the
  router-stamped sender of a message that asks it to send. And the frontdesk is one node, the
  `SY.frontdesk.gov` of the motherbee (*"tiene un solo destino"*).

### 5.4 The capability's door (the WF engine)

- An action of `request_actions` can say it asks a registered person. The definition's validation takes the
  field, and `WF_HELP` gives it, so the conscious reads beforehand which actions ask it.
- At admission, for an action that asks it, the door reads the status of the conversation's person:
  `complete` and `partial` are admitted; otherwise the request is refused with a code of its own.
- On that refusal the door sends the message of §2's step 3: no destination, the person's ILK as its writer,
  and in its payload the conversation as received, the capability and its action, the request's reference,
  and the ED and conscious that asked.

**As built (stage 2, part 2).** The door is `go/nodes/wf/wf-generic/node/capability.go`; its field is
`RequestAction.RequiresRegistration` of `go/pkg/wfcel`.

- **The field.** `requires_registration: true` on an action of `request_actions`; `WF_HELP` shows it on
  the action.
- **A request names its action** by its input's `action`. On a door with any action that asks a
  registered person, an input that names none of its declared actions is refused `INVALID_INPUT`: the
  door cannot tell what it is asked, so it cannot tell whether a registered person is asked for.
- **The check runs at admission,** after the caller's own, before an instance is made:

  | The request's person, as the door's copy of identity reads it | The door |
  |---|---|
  | `complete` or `partial` | Admits |
  | `temporary` or `registering`, in a conversation where they can be asked (it takes an answer, names its thread and an `IO.*` node) | Sends `registration_request`, then refuses `REGISTRATION_REQUIRED` (detail 5: the same for both) |
  | `temporary` or `registering`, in a conversation where they cannot be asked | Refuses `PERSON_REQUIRED` (detail 7) |
  | No person, one identity does not hold, one that is not a human, a virtual one | Refuses `PERSON_REQUIRED` (detail 4) |
  | Identity cannot be read | Refuses `UNAUTHORIZED`, as the caller's check does |

  The refusal's text says which case it is. Nothing is sent to the frontdesk on `PERSON_REQUIRED`.
- **`registration_request`** is a `user` message with no destination and the person as `meta.src_ilk`,
  so the system policy's rule takes it to the frontdesk (§3). Its payload: `request_id`, `ed_ilk`,
  `ed_node`, `action`, and the `conversation` as the request brought it. It goes out before the refusal;
  when it cannot be sent the door answers nothing, and the request ends as a capability that did not
  answer.
- **The name the medium shows.** A request may bring `sender_name` beside its conversation (§5.5). The
  door keeps it in memory for that request alone, never in an instance, and puts it in the conversation
  of the `registration_request`, which is where the frontdesk reads it (§5.6). Its log lines never carry
  it.
- **The Go SDK** reads an ILK's registration status from identity's shared memory
  (`IlkFacts.RegistrationStatus`); the layout both languages read is checked by one shared file,
  `go/fluxbee-go-sdk/testdata/identity_layout/ilk_entry.json`.

### 5.5 The ED's runtime (the AI SDK)

- `ask_capability` gives the model the new code, with its line in the tool's card. On it the runtime holds
  the turn's answer: it is not sent.
- The frontdesk's word at the end is taken as a result that comes later is: a turn in the person's
  conversation, told whether the person is registered and, when not, their last message; its answer goes to
  the IO the conversation names.

**As built (stage 2, part 2).** `fluxbee_ai_sdk::registration`, `capabilities` and `no_answer`; the
node is ai-generic.

- **What the model reads of it,** in three places:
  - the turn's block of its capabilities says what an action marked `requires_registration` is, only
    when one is listed: ask it as any other, and never ask a person for registration data;
  - the tool's result carries a `note` on each refusal: on `REGISTRATION_REQUIRED`, that the frontdesk
    asks the person now, that nothing written in this turn is sent, and to ask the action again when
    the registration's result comes; on `PERSON_REQUIRED`, to ask it in the conversation of the person
    it is for;
  - the card of `ask_capability` lists both codes among its errors (the catalog, `NODE_HELP`). The
    card's description has no line on it: a provider takes 1,024 characters of it at most, and it had
    36 left.
- **The held answer.** On `REGISTRATION_REQUIRED` the tool marks the turn (`TurnAnswer`): the turn ends
  with no answer, whatever the model writes before or after the call, and a model that ends with no text
  is not asked once more. Nothing records the held text as said: cognition keeps what the router
  delivers, and this was delivered to nobody ([memory](digital-executive-v1-memory.md) §7, as a
  notice's answer). The model reads in the tool's result that it was held, and in the turn of the
  registration's result that its earlier answer was not sent.
- **What the hold does not cover:** in that same turn the model can still write to the person with a
  case tool (`case_tell`, `case_write`). The card says not to; nothing refuses it. The gate reads it.
- **The request carries `sender_name`,** the name the medium showed for the turn's writer (one line, at
  most 120 characters), beside its conversation and never inside it: a result's conversation has the
  field taken out, so no case and no task keeps a name.
- **`registration_result`** is screened before any turn:

  | The message | What the runtime does |
  |---|---|
  | Not from `SY.frontdesk.gov@motherbee` (the sender the router stamps) | Its key and its name are taken out; it runs as any other message |
  | The frontdesk's, and identity does not yet confirm this agent's ED | `NOT_TAKEN`, for the moment: the frontdesk sends it again |
  | The frontdesk's, for another ED, unreadable, with no thread or no `IO.*` node, or to an agent of no ED | Dropped, with a log line |
  | `not_registered`, reason `wrote_elsewhere`, in the conversation the person was asked in | Kept, no turn (detail 2): it is in the conversation's history as the router delivered it |
  | Any other | A turn in the conversation it names |

- **That turn** runs as a capability's later result does: in the person's conversation, with the person
  as its writer, its answer to the IO node the conversation names and never to the frontdesk. The model
  reads a block of its own: what was asked, that the earlier answer was not sent, how the registration
  ended, whether the message above is the person's own, and what is its to do (`registered`: ask the
  action again and answer the person).
- **When the agent has no room for the turn** the frontdesk gets `NOT_TAKEN` and sends the result again,
  within the hour the runtime tries (§5.6).

Known and left as they are:

- **The frontdesk cannot be reached when the door refuses:** the door answers nothing, the request times
  out as a capability that did not answer, and the turn's answer is not held.
- **A copy of identity behind.** A door that still reads `temporary` right after a registration asks the
  frontdesk again, which answers `registered` at once (§5.6); the ED asks once more.
- **In the ED's history** a result that carries the person's last message shows as written by the
  frontdesk, which sent it.
- **A task's fire whose turn is held** ends with the WARN of a promise not kept, though it acted (FINDINGS
  A-545).

Built as the least surprising and put to the operator with part 2 (the ten decisions do not say them):
the `INVALID_INPUT` for an input that names no declared action, on a door with a registered action;
`sender_name` as a field of the request beside its conversation.

### 5.6 SY.frontdesk.gov

- A third input, the door's message, taken only from a capability's door as identity names it.
- Its case, by the person's ILK, keeps who asked: the conscious, the conversation, the capability and action.
- It writes `registering`, then writes to the person through the IO the conversation names, as a message
  that IO sends.
- Its conversation asks the minimum: the name, confirmed. The contact is the one the person writes from.
- Its two endings (§2, steps 7a and 7b), each with its write in identity and its word to the conscious.
  It says no last word to the person: after its write, the next message to them is the ED's.
- Its command (`frontdesk_handoff`), which Fluxbee Cloud's signup uses, is not touched.

**As built (stage 2, part 1).** The messages' types are `fluxbee_ai_sdk::registration`; the node's own
page is [sy-frontdesk-gov](nodes/sy-frontdesk-gov.md).

- **Who may ask.** A `registration_request` is taken only when identity names its sender (the name the
  router stamps) a capability of the ED the request names: an ILK with `work_role` `capability` whose
  node it is, working for that ED or for every ED of its tenant. Its person must be the message's writer
  (`meta.src_ilk`), in a conversation of an IO node that takes an answer. Any other is logged and gets no
  answer: its door already refused its request.
- **One registration per person,** kept under `registration:<person ilk>`: the conversation, the question
  asked, and every request that asked (its ED, its node, its conversation, the capability and action).
  One message of a person is worked at a time.
- **The steps of a request,** in this order: the model writes the question (one call, no tool); identity
  takes the person to `registering`; the registration is kept; the question goes to the IO the
  conversation names. A step that fails means nobody was asked (detail 3). A person identity already
  holds past `registering` (the door's copy was behind) is told to its ED as `registered` at once.
- **What the question's call is given:** the channel, a language, and the name the medium shows when the
  request's conversation carries one (`sender_name`, a field the door adds to the conversation of its
  `registration_request` from the name the ED's request brought beside its own, §5.4; a turn's
  conversation has none, so no case and no task keeps a name).
- **Every message of the person in the registration's conversation ends it** (decision 12). One model
  call with one tool, `ilk_register`, whose only required datum is the name: it registers, or it does
  not. The frontdesk answers that message nothing.
- **The reason of a `not_registered`** goes with it:

  | Reason | When | What the ED that asked does (part 2) |
  |---|---|---|
  | `not_given` | The person answered and gave no name (a no, a question, anything else) | A turn on that message (decision 12) |
  | `wrote_elsewhere` | The person wrote in another conversation (detail 2) | Kept in the history, no turn; another asker runs a turn in its own conversation (detail 5) |
  | `never_asked` | The question could not be written, kept or sent, or was lost on its way (detail 3) | A turn: the person's message is still unanswered |
  | `failed` | The person answered and the model or the registration failed | A turn on that message |

- **`registration_result`** carries the request's reference, the ED, the capability and its action, the
  status and its reason, the asker's own conversation, `asked_here` (the person was asked in that
  conversation) and `carries_message` (its payload is the person's last message; otherwise a fixed line in
  English). It goes to the ED's node with the ED's ILK as `meta.dst_ilk`.
- **A message with no registration here** is answered `NOT_TAKEN` `no_registration` (detail 2):
  - retryable, so its IO sends it again, when the router brought it (its entry in the message's trace says
    `registering`), after the cancel when identity still says `registering`, and when the frontdesk cannot
    read its registrations for the moment;
  - not retryable when a node addressed it to the frontdesk itself: the frontdesk talks to nobody it was
    not asked to register.
- **A lost question** reaches the node through `AiNode::on_lost`, which the AI runtime calls for a message
  it sent that was refused for good or not taken within its hour.
- **A `frontdesk_handoff` that registers a person with an open registration** ends it as `registered`.
- **Gone with it:** the chat that asked a name and an email over several turns, its state tools and its
  confirmation step. A message of a person nobody asked the frontdesk to register is refused.

Put to the operator with part 1 (the ten decisions do not say them; built as the least surprising, to be
changed on their word): the reason `failed` and the four reasons' names; `no_registration`; the
question's language, which is the asking ED's default language (`personality.primary_language` of its
person's document, read on the motherbee) and English when it is not known; `sender_name` in the
conversation of a door's request; the refusal of a person nobody asked to register.

## 6. Details the build settles

Each was put to the operator at its stage, never decided here.

Stage 1's four were decided on 2026-12-22 and are written in §5.1 to §5.3: identity's two messages, a
notice by a `registering` writer, the IO's wait for its copy, and the rule asked once across hives. Stage
2's nine, and one found beside the second, were decided on 2026-12-22 too:

1. **Names. Decided 2026-12-22:** the action's field is `requires_registration: true` (in the
   capability's `request_actions`, beside `name` and `description`); the door's refusal is
   `REGISTRATION_REQUIRED`; the door's message to the frontdesk is one of its own,
   `registration_request` (the conversation as the door keeps it, the ED that asked, the capability and
   its action, no data of the person; the existing `frontdesk_handoff`, which registers vouched data
   with no model, is not touched); the frontdesk's word to the ED is `registration_result` (`meta.msg`
   and the key in `meta.context`, as `capability_result`), its status `registered` or `not_registered`,
   which the ED's runtime takes only from the frontdesk by its fixed name.
2. **A message that reaches the frontdesk for a person it has no open case for. Decided 2026-12-22:** the
   frontdesk gives it back, not taken for the moment, and the IO sends it again as it does for its ED (a
   mail goes back to its mailbox and is read again at the next round, a chat's message goes again after
   5 s): the router then reads the new status and delivers it as addressed. It happens at a
   registration's end, when the ED's hive reads `registering` a moment more, and when the frontdesk lost
   its case while identity still says `registering`: there the frontdesk cancels the registration first,
   so nobody stays shut in. For it the IO hears the frontdesk's word too, by its fixed name (detail 9).

   **A `registering` person who writes in another conversation** (another ED's mailbox, or a new mail to
   the same ED; found beside this detail, decided 2026-12-22). The frontdesk's case is the person's and
   names the conversation the registration was asked in. A message outside it is "something else" by
   code, with no model call: the not-registered ending. The frontdesk cancels, gives that message back so
   it reaches the node it named, and tells the ED that asked `not_registered` with no message of the
   person: that ED's runtime keeps it in the conversation's history and runs no turn. If the person later
   answers the old question, the answer reaches the ED, which asks the action again.
3. **The frontdesk wrote the status and could not send its message** (the IO refused it after its wait, or
   cannot be reached): the person is `registering` with no question asked, and has heard from nobody,
   the ED's answer of that turn being held. **Decided 2026-12-22:** when its question is lost, the
   frontdesk, in this order, cancels the registration in identity (back to `temporary`), closes its case,
   and tells the ED that asked `not_registered` with a reason of its own (the person was never asked),
   on which the ED runs a turn in the person's conversation. Lost is refused for good, at once, or not
   taken for the hour an AI node's runtime already tries what does not go for the moment (after 5, 10,
   20 and 40 s, then each minute); no time of the frontdesk's own. The same ending when it could not
   write `registering` or its model could not write the question. A cancel that fails does not stop the
   other two steps: the person's next message cancels by detail 2's rule.
4. **A request with no person. Decided 2026-12-22:** for an action with `requires_registration`, when the
   request names no person, or one that is not a human person (another ED on the internal channel, an
   agent) or that identity does not know, the door refuses with a code of its own, `PERSON_REQUIRED`,
   and sends nothing to the frontdesk; the ED's answer of that turn goes out as always. A task's fire
   carries the conversation the task was made in, with its person, so it goes the common way; a task
   with no conversation asks nothing today (`no_conversation`).
5. **A person already `registering` asked for again. Decided 2026-12-22:** the door does the same for
   `temporary` and for `registering` (`REGISTRATION_REQUIRED`, the ED's answer held, a
   `registration_request`). The frontdesk keeps its one case of the person, asks the person nothing more,
   and adds who asked, the ED and its conversation; the same ED in the same conversation changes
   nothing. At the end every ED of the case is told: on `registered` each runs a turn in its own
   conversation and asks its action again; on `not_registered` the ED of the registration's conversation
   as decided, and each other one runs a turn in its own conversation, where the person's message is
   still unanswered. A known edge, left: a person who ends the registration by writing in a second
   asker's conversation gives that ED the word and the message sent again, two turns in a row.
6. **The person checked is who writes in the conversation. Decided 2026-12-22:** who is held to the
   requirement, and whom the frontdesk registers, is the person of the conversation, put by the runtime
   and never by the model. A third person an order is for is the order's datum, in the capability's own
   `input`. The limit: a registered person can have an order made out to someone nobody registered; a
   capability that needs that person identified is asked in that person's own conversation.
7. **A conversation that takes no answer. Decided 2026-12-22:** a request can come from a notice's turn (a
   mail the ED was only copied on, a machine's mail, a bounce), whose conversation takes no answer, so
   the frontdesk could not ask its person there. For an action with `requires_registration` and a
   person not registered the door refuses with `PERSON_REQUIRED`, the code of detail 4, its text
   saying which case it is, and sends nothing to the frontdesk. A registered person passes: nobody has
   to be asked.
8. **The registration's minimum for a person with no email. Decided 2026-12-22:** the frontdesk's chat
   registers with the name the person confirms, and asks no email. The contact is the identifier
   identity already holds for that person, whatever its type (a mail address, a Slack user, a phone), so
   one who writes by Slack registers as one who writes by mail. One question: the name, or a yes to the
   name the medium gave when it gave one; the answer is the confirmation, with no summary step. An
   email or a phone the person gives unasked is kept as claimed, as today. The chat has one minimum
   whatever started it (a capability's request, or an IO with no fixed destination the day one runs).
   The handoff command (`complete_registration`, Fluxbee Cloud's `register_human`) is not touched: its
   email is vouched by who sends it.
9. **Word that comes back to the IO for a message the router took to the frontdesk.** The IO keeps what it
   sent to hear of it from the node it sent it to (`SentMemory::may_hear`): the frontdesk's word that it
   did not run it, or its error, is from another node and is not heard today, so nothing is sent again and
   the writer is told nothing. Found reading the skeleton for stage 1; nobody is `registering` before stage
   2, so nothing meets it yet. **Settled with detail 2 (2026-12-22):** the IO hears word of a message it
   sent from the frontdesk too, by its fixed name, and does with it what it does with its ED's.

## 7. How it ships

Two stages, each a release with its gate on 8.x (METHOD §9). The sizes are estimates from reading the code,
not from writing it.

| | Stage 1: the status and the rule | Stage 2: the circuit |
|---|---|---|
| What | §5.1, §5.2, §5.3 | §5.4, §5.5, §5.6 |
| Binaries | SY.identity, the router, the IO skeleton's nodes, both SDKs' readers | The WF engine, the AI runtime, SY.frontdesk.gov |
| Size | About 800 to 1,100 lines with tests; as 0.1.225 | About 1,600 to 2,100 lines with tests (read again once its details were decided: the case's list of who asked, the runtime's word of a lost message, the chat's one question); the largest since 0.1.224 |
| What a person sees | Nothing: no capability declares the field, nobody is `registering` | The whole of §2 |
| Proven by tests | §3's table against the baked wasm; identity's rules with the new status; the IO's rule | The door's check; the held answer; the frontdesk's endings |
| Its gate on 8.x | Nothing broke (the smoke, the standing EDs), and the router's new read measured on every message: it is on the path of all of them | §2 end to end by mail with a new contact and a capability of two actions made for the gate: the price, the refusal and its one message, both endings, a message to another ED meanwhile, the status in identity at each step, the times |
| Model calls | The standing EDs' only | Several turns for each path |

Stage 1 goes alone because it touches the router's path of every message. Stage 2 is written in two
parts, each on its branch with its CI, and installed once, with both (the operator, 2026-12-22): first the
frontdesk, the AI runtime's word of a lost message and the IO hearing the frontdesk, which alone shows
nothing since no door sends a `registration_request`; then the door with the ED's runtime, which turns
the circuit on.

**Stage 2's gate, 0.1.228 on 8.x (2026-12-23, [DEPLOYMENTS](../lab/DEPLOYMENTS.md)).** A test ED with a
capability of two actions, `price` and `issue_order` (the second with `requires_registration`), three
contacts nobody had seen, all by mail:

| Step | What was read | Time |
|---|---|---|
| The price asked by a stranger | Answered by the ED; the person `temporary` | 15 s |
| The order asked | The door refuses, the ED's turn sends nothing, ONE mail: the frontdesk's question, by the ED's mailbox, with the name the mail showed; the person `registering` | 15 s |
| The name answered | The router takes it to the frontdesk; `complete`, named; the ED's turn asks again and its mail carries the order's number | 15 s |
| "No", and another question | `not registered`, `temporary` again; the ED answers that message, no order | 13 s |
| A new mail to another ED meanwhile | The registration ends by code, the mail is given back and brought again; the other ED answers; the first ED is told and runs no turn | 15 s |

The IO's wait for identity's copy (§5.3) was needed twice, about 250 ms each, and not at all once. Covered by
tests alone: `PERSON_REQUIRED`, a lost question, the frontdesk with no case, two EDs asking for one person.

## 8. Left for later

- **A level between:** `partial`, and an action that says which level it asks, with the first capability
  that needs more than the minimum.
- **Proof of a declared contact** (a code sent to it): noted as the reinforcement, not for now.
- **A time limit** on a registration: not wanted (decision 12).
- **An IO with no fixed destination,** the other half of R7, and the frontdesk's chat for it: no such IO
  runs.
- **Cleaning temporary ILKs:** nothing deletes one by itself; more strangers than registered people is
  expected (the operator, 2026-12-22).
- **Fluxbee Cloud's page:** changed only on the operator's word, after a stage is live.

## 9. Documents that change with the build

[reference/identity](reference/identity.md) (the status and its writers), [system.rego](../policy/system.rego)'s
header, [io-skeleton-v1](io/io-skeleton-v1.md) (who makes an IO send), [stage 3](digital-executive-v1-stage-3.md)
§5 and §6 (the door's check, the tool's code), [ai-frontdesk-gov-spec](ai-frontdesk-gov-spec.md) and the node's
README, [ich-and-identifiers-v1](ich-and-identifiers-v1.md) §12, [io-cloud-api](io-cloud-api.md) (a status more
in what Cloud reads of an ILK), and Archi's handbook.
