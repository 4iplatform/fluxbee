# The ICH and a person's identifiers (v1)

**Status:** DECIDED, 2026-12-19. The record of the ICH talk of 2026-12-18 and 19 (FINDINGS A-515), written as
the system it leaves and not as the talk went: nine points, each closed by the operator, whose words are quoted
where a point was decided. Read against the code of 0.1.219. **Built in four stages** (§11), all of them
before the Slack IO goes on: stages 1 and 2 are live since 0.1.220, stage 3 since 0.1.222, and stage 4
since 0.1.223 (§11.4). What each one settled as it was built is under its stage.

**What it decides:**

- An **ICH** is only a channel that a node connects. A person has none.
- What a person writes from is the person's **identifier** on a medium: a datum of the person, kept in
  SY.identity in a table of its own, used to communicate by IO nodes alone.
- A message names the connection's ICH and the writer's ILK. No address travels in a message's fields, and the
  way back to a person lives in the IO node alone.
- The ED names a person, and its IO node finds where to write.
- One person, one ILK, which does not change when they become known.

**What it replaces:** §10.

---

## 1. Where it comes from

- **Found while building the Slack IO** (FINDINGS A-513, 2026-12-18): the IO skeleton carried a channel's raw
  addresses into Fluxbee. `meta.ich` was `<channel>://<address>`, the writer's address went in `sender.id`, and
  every message carried the way back to its writer.
- **The operator, 2026-12-18:** *"el ICH es el canal, la conexión que se arma cuando un IO establece una
  comunicación interna.. no sé por qué derivó en mil cosas más.. el ICH es un canal, la persona es un ILK"*.
- **The operator, 2026-12-19,** asking for the review: *"hay que verlo como sistema.. ahora aparece como un segundo
  nivel de canales que no sé si está bien estructurado en el sistema.. revisa esto con el código y los docs y
  hablemos.. para no empezar a divergir con el skeleton y el nodo slack"*. And then, making it a revamp of the
  whole topic: *"planteemos esto como un revamping del tema completo para tocar todas sus partes ahora, un impás
  para ordenar esto antes de continuar con el io.slack"*, with its rule: *"no nos perdamos en los dogmas, hay que
  pensar en esto para que sirva más allá de lo que está o lo que pensemos"*.
- **What the review found** (read in the docs and the code; FINDINGS A-515 holds each reading):
  - "ICH" was defined three times. In March 2026 it was an interlocutor's channel: an IO made an ICH at a first
    contact, and identity kept ICH ↔ ILK with the address. In May a correction said an ICH is the system's own
    channel that an IO operates, and that an end user's phone, email or Slack id is not one; it was done in the
    docs and in the old IOs, never in identity or the SDK. In October the ILK and tenant model built on the
    first meaning again: a channel's key became its type, its address and a scope, and a Fluxbee Cloud login
    became a `cloud` channel.
  - One table holds all of it (`identity_ichs`). On 8.x, 6 of its rows were channels a node operates and 25 were
    people's addresses.
  - SY.edge and Fluxbee Cloud's door follow the correction. Everything that touches a person follows the first
    meaning.
  - Nobody looks a person's row up by its `ich:` id. Every lookup by id is for a channel a node operates; of a
    person's row, only the address is read.
- **The rule for the build** (the operator, the same day): *"[incluí en todo este reordenamiento del código
  arreglar la documentación]"*.

## 2. The model

### 2.1 Two things, where there was one

| | An ICH | A person's identifier |
|---|---|---|
| What it is | A physical channel that a node connects: an ED's Slack app, its mailbox, a URL of the edge, Fluxbee Cloud's door | What a person writes from on a medium: a mail address, a Slack user in a workspace, a phone number |
| Whose it is | The ILK that speaks through it: the ED its IO works for, or the node itself (§5) | The person's |
| When it is born | When the node connects it | With the person's first communication, or when they declare it at a registration |
| Who writes it | The node that connects it | The IO that receives the person, the registration, or the operator's edit (§4) |
| How it is named | `ich:<uuid>` | Its type and the identifier itself |
| Who uses it | Everyone: a message names it | IO nodes alone, to communicate (§3.4) |

- An ILK may have several ICHs, and a person several identifiers.
- A login makes no channel. It makes a person and their verified data.

Decided 2026-12-19, point 1 (*"sí, cerramos el punto 1 así, vamos al identificador"*). Before it the operator
weighed an ICH for each person and set it aside: *"pareciera que el ICH lo estamos tomando como un cable que tiene
que existir a pesar de que haya o no mensajes.. y la idea inicial era que el ICH existía por el canal físico"*.

### 2.2 An interlocutor's channel is a pair

The channel between an ED and a person is named by two fields: the connection's ICH and the person's ILK. It
has no record of its own. A conversation on it is the IO node's own datum (§6.2).

The operator, 2026-12-19: *"la idea es identificar el canal de comunicación de cualquier agente en el sistema como
único, pero puede que ese hash sea ICH<->ILK si es más conveniente"*.

### 2.3 An example

Laura and Marcos are EDs of tenant A, and Sofía is an ED of tenant B. Laura has a Slack app and a mailbox, each
connected by its own IO node. Pedro writes to Laura by Slack. Ana, who has a Fluxbee Cloud account, writes by
mail.

The channels:

| ICH | Whose | Type | Node that operates it |
|---|---|---|---|
| `ich:d06e…` | Laura | `slack` | Laura's Slack node |
| `ich:7a1c…` | Laura | `email` | Laura's mail node |

The identifiers:

| Type | Identifier | Scope | ILK | Written by |
|---|---|---|---|---|
| `email` | Laura's address | the installation | Laura | SY.identity, at her birth |
| `slack` | Laura's app user in the workspace | the installation | Laura | her Slack node, when it connects |
| `slack` | Pedro's user in the workspace | tenant A | Pedro (temporary) | Laura's Slack node, at his first message |
| `email` | Ana's address | the installation | Ana | Fluxbee Cloud's signup, verified |

What happens:

- **Pedro's first message to Laura.** Laura's node composes his identifier and asks who writes from it. Nobody
  yet: a temporary ILK is born in tenant A with that identifier.
- **Pedro writes to Marcos,** whose app is in the same workspace. Marcos's node composes the same identifier and
  finds the same ILK. This is why the identifier lives in identity and not in each node.
- **Pedro writes to Sofía.** Tenant B does not know him: another temporary ILK is born, in B.
- **Ana writes to Laura and to Sofía.** The installation answers for her verified email: one ILK in both tenants.
- **Laura writes to Sofía's mailbox.** Sofía's node recognises the ED Laura.
- **Marcos writes first to Ana,** who never wrote to him. He names Ana, and his mail node finds her `email`
  identifier (§7).

## 3. A person's identifier

### 3.1 How it is looked up

By three things: its **type**, the **identifier**, and its **scope**.

- **The type** is the kind of identifier, the medium's and never the node's: `email`, `slack`, `phone`. Two nodes
  of one medium use one type.
- **The identifier** is composed by the IO so that it is unique in its type: a mail address, a workspace and a
  user in Slack, a whole phone number. Each type's rule is written once, in the SDK. SY.identity compares it as
  it comes and knows no medium.
- **The scope** is the installation or a tenant. The installation's is a value of its own, no longer the root
  tenant's id.

This is not a third concept beside the ICH and the identifier: it is the identifier of §2, written so that it
can be looked up. The lookup has been in SY.identity since its first commit (2026-03-10), where it found an ICH
and the ICH gave the ILK. Now the identifier gives the ILK.

### 3.2 Who writes: one rule for every IO

An IO of tenant A asks who writes from an identifier:

1. **The ILK the installation answers for.** Only two cases: an ED's own identifier, and the verified email of a
   Fluxbee Cloud account.
2. **Else the ILK tenant A knows it as.**
3. **Else a temporary ILK is born in tenant A** with that identifier.

- The operator's decisions of 2026-10-14 and 15 stand: who writes is of the tenant that received them (*"si hay
  alguien que se comunica es asociado a un evento sobre ese TNT"*), and across tenants only an email that Fluxbee
  Cloud authenticated joins (*"el email solamente es el que une"*).
- What goes: the four-step order with its two steps for mail alone, and its copies in the skeleton, the AI SDK
  and SY.identity. The `cloud` type is no longer a person's: an account's email is an `email` identifier the
  installation answers for, and a tenant's person's vouched email is an `email` identifier of that tenant.

Decided 2026-12-19, point 2's first part (*"sí, cerramos así, vamos a dónde se guarda y quién lo lee"*).

### 3.3 Where it is kept

- In SY.identity, in a table of its own, in the database and in every hive's shared memory, apart from the ICHs.
- A row: type, identifier, scope, ILK, who wrote it, and when. It has nothing of a channel: no `ich:` id, no
  owner node, no `enabled`, no `primary`.
- It is read both ways: from an identifier to its ILK (who writes), and from an ILK to its identifiers (where to
  write).
- It is the one place in Fluxbee where an outside identifier is written: the dictionary between outside and
  inside. A message's fields, a status, a case and WF carry none (§6, §7).

### 3.4 Who reads it

| Who | What for | |
|---|---|---|
| IO nodes | To recognise who writes, and to know where to write to someone | The only ones that use an identifier to communicate |
| SY.cloud | To look an account up by its email | It is the one that writes that email |
| The ED's org chart | A colleague's declared email and phones, when the structure allows it | Person data, as the ED's layer 3 decided |
| SY.admin, for the operator | All of a person's identifiers, the ones an IO wrote too | To support someone: which Slack user a person is (§9) |
| The ED's cases | Nothing | A case names a person by name (§6.3) |
| The ED's writing first | Nothing | It names the person, and the IO node finds the identifier (§7.1) |
| SY.deploy | Nothing | §5 |

- **The rule:** only an IO node uses an identifier to communicate. The email and the phones a person declared at
  a registration are also the person's data, and are shown where a person's data is shown.
- **A known limit:** there is no technical wall. Any node of a hive can open identity's shared memory. The rule
  holds because the ED's SDK no longer has the functions that read identifiers, and a guard in CI keeps it so
  (§11, stage 4).

Decided 2026-12-19, point 2's second part (*"concuerdo, seguimos"*).

### 3.5 Which one, when a person has several of one medium

One rule, with no `primary` and no `enabled`:

1. the one the installation answers for (an ED's own, or a Cloud account's verified email);
2. then the one the person declared when registering in the tenant;
3. then the oldest that an IO wrote.

An answer goes out by its conversation, so this rule is only for writing to someone first (§7.1).

## 4. Who writes what

Each datum has one writer.

| What | Who writes it | When |
|---|---|---|
| An ICH: the channel a node connects | The node itself | When it connects. It carries no address |
| A writer's identifier | The IO that receives them | At their first communication. It has no `ich:` id |
| The email and the phones a person declares | The registration (Fluxbee Cloud's signup, the frontdesk) and the edits through SY.admin | At the registration, or at the edit |
| An ED's email | SY.identity, on SY.admin's word | When the ED is born (§5) |
| An ED's other identifiers, such as its Slack user | Its IO node | When it connects |

**What goes:**

- The channels handed over when a node is launched: `add_channels` of Fluxbee Cloud's `provision_node`, which
  SY.orchestrator writes into identity. A change of Cloud's contract, told with its stage.
- The frontdesk's leave to add channels, which it never uses.
- The `cloud` row that an account's signup creates.

Decided 2026-12-19, point 3 (*"sí, cerramos así"*).

## 5. A node's own channel

1. **An ICH belongs to the ILK that speaks through it:** the ED an IO works for, or the node itself when it
   works for nobody. Its row says both: whose it is, and which node operates it.
2. **Every IO that connects has its ICH,** the one with no person too, as SY.cloud's door has today.
3. **One node connects one channel** (the operator's definition of 2026-11-02, and the Slack IO's one IO per ED,
   each with its own app).
4. **The node computes the ICH's id,** from its type and what names its channel outside. So one physical channel
   keeps its ICH when its node is made again, and SY.identity refuses a second node that is given the same
   channel: a node of another ILK always, and a node of the same ILK while the first one lives.
5. **An ICH's row:** its id, its ILK, its type and the node that operates it. No address, and no switch
   (point 7).
6. **SY.deploy reads no address in identity.** At an ED's birth SY.identity itself answers whether the email is
   taken. For a connection, the node's status says it when it connects: SY.deploy launches the node and follows
   none (the operator's call of 2026-12-03). It goes on checking its own records.

7. **A channel lives while its node connects it** (decided 2026-12-20, FINDINGS A-519 and A-520).
   - A node that connects another channel ends the one it held on that ILK, and the ED's own identifier it wrote
     for it: an app made again in Slack has another bot user, so another ICH, and the first one goes.
   - A node that is retired ends the channels it operated, when its ILK is marked. A node that is restored writes
     its channel again when it connects, under the same ICH id.
   - A node that is stopped keeps its channel: pausing a channel is stopping its node.
   - So a channel has no `enabled` flag, and nobody turns one on or off: it is written in one message. Fluxbee
     Cloud's door is closed by taking its outside address away. An operator's switch is left for the day a node
     connects several channels.

Decided 2026-12-19, point 4 (*"sí, cerramos así, vamos al punto 5"*); its point 7 on 2026-12-20, in a talk of two
points (*"si, cerramos así"*, *"si, sacamos la bandera"*), which changed point 5: the row said whether the
channel was enabled.

**An ED's email.** The operator, closing point 3: *"un ED no vive sin un email"*. Decided the same day (*"sí,
vamos con la casilla del sistema"*): every ED is born with a system mailbox at `@ed.fluxbee.ai`. It is a topic
of its own, designed after this build (FINDINGS A-516). The rule it leaves for an ED's identifiers: **each is
written when it is proven.** The system's address is proven at the birth, since the system makes it. Any other
(the customer's own mailbox, a Slack user) is proven by its node's login, and written when it connects. None
rests on Fluxbee Cloud's word alone. Until A-516 is built, the address goes on coming from Cloud as today.

**As built, the rule held from 0.1.225 on** (FINDINGS A-539, A-537; [io-skeleton-v1](io/io-skeleton-v1.md) row
10). Before it, a channel whose address came in its config (a mailbox) was written as soon as its node
started, so an order with a wrong password took the address, and whoever wrote from it to any ED was read as
that ED. The skeleton now keeps one order for every channel that logs in: `connecting` until its server took
the login; then the channel and its address written on the ED; `connected` only once SY.identity holds them,
and a refusal goes straight to `address_refused`. A refused login writes nothing. Its limit: a login proves a
mailbox on the server the order names, not that the address is the customer's; whoever runs a mail server of
their own can still name another's address. The whole proof is a code mailed to the address, not built.

**What a removed ED keeps** (0.1.225, FINDINGS A-535; [ed-system-mailbox-v1](ed-system-mailbox-v1.md) §9):
nothing it identified. Each address one of its IO nodes wrote goes with that node (point 7), and the email it
was born with goes at its removal: SY.deploy marks the ED's person with the reason `ed_removed`, and
SY.identity clears every identifier the record still holds. The person stays marked, with its history.

## 6. A message

### 6.1 Who wrote, and by where

A mail from Ana to Laura leaves the IO node like this:

```
meta.ich:       "ich:<Laura's mailbox>"
meta.src_ilk:   "ilk:<Ana>"
meta.dst_ilk:   "ilk:<Laura>"
meta.thread_id: "thread:…"
meta.context.io:
  channel:      "email"
  sender:       {kind: user, name: "Ana López"}
  conversation: {kind: thread}
  message:      {id, parts, timestamp}
```

A message from Pedro by Slack is the same, with Laura's Slack ICH, `channel: "slack"`, `sender.name: "Pedro"`
and `conversation.kind: pair`. No id of Slack's is in it.

1. **`meta.ich` is the connection's ICH, both ways.** On a message that comes in, it is the channel it came by.
   On a message to send, the ED gives it back to the same node, which takes it only when it is its own. With the
   person's ILK it is the pair of §2.2.
2. **Who wrote is `meta.src_ilk`.** `sender` keeps its `kind` (a person or an agent) and the `name` the medium
   shows, unverified. It loses its `id`.
3. **`entrypoint` goes,** for `meta.ich` says it. The ED keeps with a conversation its thread, the person's ILK,
   the node, the ICH and the medium's type.
4. **`conversation` keeps its `kind`** (a direct message, or a channel's thread, which the ED acts by) and loses
   its `id`. When others read the conversation (a Slack group DM), it says so: `others: {count, names}`, how
   many they are and up to 10 names as the medium shows them, never an address
   ([io-slack-v1](io/io-slack-v1.md) §12.17, detail 8; since 0.1.243).
5. **`channel` stays:** the medium's type, the same word as an identifier's type and an ICH's.

The readers: SY.storage, SY.cognition and Archi keep and show `ich:<uuid>`. The model that tags a conversation
no longer gets the ED's address. WF already gives the ICH back with the person as the destination (§9). The ED
uses `src_ilk` where it used `sender.id`.

Decided 2026-12-19, point 5's first part.

### 6.2 How an answer finds its way

The operator's principle of 2026-10-30: *"el que responde tiene que ser dueño o saber más que nadie del dato para
decidir.. en este caso parece ser el IO porque creó el evento de comunicación inicial"*.

1. **The route is the IO node's datum, and lives in its index alone,** by conversation. `reply_target` leaves
   the messages, the ED's conversations and cases, a task's payload in SY.timer, and WF.
2. **A message to send says** whom it is for (`meta.dst_ilk`), by which channel (`meta.ich`), in which
   conversation (`meta.thread_id`) and, when it answers a message, which one, by the id the node gave it.
3. **The node does one of two things.** The answer to a message answers that message. Anything else (a task that
   is due, a result that comes later, a reminder) continues the conversation from its last message.
4. **The index is the skeleton's,** the same for every IO. Each medium keeps its own data in it: the mail what
   its `threads.db` keeps today, Slack the channel and the thread's root.
5. **Whether a message takes an answer,** which the route's presence says today, becomes a datum the node writes.

**The mail.** A reply to all on the mail answered, with `Re:`, its chain and its quote, the first mail of a
conversation the ED opens, and the 400 days the index keeps a conversation: all stay. The node reads how to
answer from its index and from the mailbox, where it already looks the answered mail up to quote it. One it does
not find is answered from the conversation's last mail. There is one way to answer where there were two.

**The timer's tasks.** A task keeps the thread, the person's ILK, the node, the ICH and the medium's type, and
SY.timer holds no address. When it is due, the node continues the conversation from its last mail. A task is
due in 366 days at most and the index keeps a conversation 400. If the node does not find the conversation, it
tells the ED that the message did not go, as it does today with a route it cannot use.

**An example.** On Monday Ana writes to Laura, who answers and leaves a task for Friday. On Wednesday Juan, who
was in copy, answers all and adds Marta. Before this, Friday's reminder left as an answer to Monday's mail, to
Monday's people, without Marta. Now it leaves as an answer to Wednesday's mail, to everyone in the thread.

Decided 2026-12-19, point 5's second part. The operator's two worries there were the mail and the timer's tasks.

### 6.3 What the model reads

**The rule:** the model reads a message as its medium shows it to a person, and Fluxbee adds no identifier to it.

1. **A message's text stays as its medium shows it.** Slack shows names, so its node turns `<@U…>` into `@Name`
   and no id of Slack's reaches the model. A mail shows its header with addresses, and that stays as it is.
2. **What Fluxbee writes around it names by name alone:** a case's lines (`For: Juan Perez`), its stored log
   (`You wrote to Carlos Medina`), a pass's contact. The ILK is underneath, and the model does not see it.
3. **The name** is identity's when the person is registered, else the one the medium showed in their message.
   The node always gives a name: for a mail with none, the part before the `@`.
4. **A colleague's declared email and phones** in the org chart stay (§3.4).

**What reaches the model's provider:** the message's text as its medium shows it, names, and the org chart's
declared data. No longer: Slack's ids, the addresses in cases, logs and passes, and the ED's address in
SY.cognition's hints.

**A limit.** "No address" holds for a message's fields. A mail's text is content: its header and its signatures
hold addresses, which stay in SY.storage and reach the provider. Writing names alone in the mail's header was
weighed and not taken: the domain is often all that says which organisation someone writes from, a person in
`To` or `Cc` with no name could not be told apart, and the body and the signatures bring addresses all the same.

**Seen after, and kept (2026-12-22, FINDINGS A-529).** What the model writes itself may repeat an address it
read: a case's subject, a note, an alarm's text, a mail to the case's own people (the gates of 0.1.222 and
0.1.223). The operator confirmed the head as it is; the software reads none of those lines.

Decided 2026-12-19, point 5's third part.

## 7. Naming whom to write to

### 7.1 Writing first

It stays the ED's, not the IO's (the operator, 2026-12-03: *"esto es ED no IO… mantengamos ciertos órdenes de
ownership"*): the software finds the person, never the model.

1. **The model names whom to write to as today:** a name, or an address it read in the message.
2. **The ED's software reads no identifier.** It finds a person by name in identity (a name is person data) and
   takes their ILK. An address it hands on as text, never looked up.
3. **The IO node turns either into the identifier.** It takes the ILK or the address, recognises or registers
   the person as when someone writes (§3.2), and answers with the thread and the person's ILK. No route.
   Since 2026-12-29 a person with no identifier of the node's medium may be found by its channel, by their
   identifiers of one more type the channel declares: whom it finds enters as when someone writes, with what
   the channel proved ([the skeleton's stage 2](io/io-skeleton-v1-stage-2.md) §4).
4. **The rule of 2026-12-09 stays, in two halves.** The ED's software checks that the address is written in the
   message it answers. The node checks whether someone registered it.
5. **Which identifier,** when the person has several of one medium: §3.5. An address in `to` goes to that
   address.
6. **By which connection the ED writes:** one of its ICHs, read in identity by the medium's type. Mail alone
   today. With two media the tool takes the medium. With two mailboxes, the system's and the customer's, which
   one is A-516's design. Since 0.1.235 (2026-12-30): one connection per medium, named by the type
   identity gives its ICH, with no list of media in the ED's software; `case_write`'s `channel` names one, and
   with none the software tries the turn's conversation's medium, then mail, then the others, going on only
   where a node has no address of the person ([it writes first](digital-executive-v1-writes-first.md) §2.6).

Two people of one name are told apart to the model by what identity knows of each (organisation, position), or
by an address it read in a message. No longer by an address read in identity.

Decided 2026-12-19, point 6's first part.

### 7.2 Passes, copies and forwards

1. **In a pass between EDs the contact is their ILK and their name,** with the medium they talked by. The new
   owner writes to them by naming them: the software takes the ILK from its case, and its own node finds the
   identifier, as in §7.1.
2. **"The ICH as it is" of a person no longer exists** (FINDINGS A-497, 2026-12-13), for a person has no ICH.
   The name stays.
3. **A pass to a person who is no ED.** The ED names them by ILK and the node finds their declared email. The
   text names the contact by name. The contact's address reaches that person by the medium itself: the forwarded
   mail brings its header, and the introduction puts them in copy. The worst case is a pass with no message to
   forward and no introduction: only the contact's name reaches them, and they ask the ED for the address by
   answering that mail.
4. **The copies name ILKs,** 5 at most. The node finds each one's identifier by §3.5. One it does not find
   refuses the message with the reason, as an invalid copy does today.
5. **A forward follows a message's new shape:** the ICH it came by, its id, and its writer's ILK and name. The
   node tells by the ICH whether it came by itself. One of its own medium it forwards as the medium does (a
   mail, with its header). Any other it folds into the text with the name: `Forwarded from Juan Perez (email)`.

**An example.** Laura passes to Marcos the case of Pedro, who wrote to her by Slack. Marcos reads `The contact:
Pedro` and writes to him. His Slack node looks Pedro's identifier up by his ILK and opens its own direct message.

Decided 2026-12-19, point 6's second part.

## 8. One person, one ILK

Who writes for the first time is born as a temporary ILK, and the ED opens their cases under it. FINDINGS A-511:
a contact who registered could leave those cases behind.

1. **An ILK does not change when the person becomes known.** A registration recognises the person by the rule an
   IO uses (§3.2: the installation, then the tenant). An ILK that already holds that identifier is the one it
   completes. A new one is made only when there is none.
2. **When two ILKs of one person already exist, SY.identity joins them.** Three cases:
   - a temporary's registration declares an email that a registered person of the tenant has;
   - a Fluxbee Cloud account verifies an email that temporaries of other tenants hold (*"el email solamente es
     el que une"*);
   - the operator adds to a person an email or a phone that a temporary held.

   The registered person's ILK stays. The other becomes one more name of the same person, an alias.
3. **The alias does not end.** It lasts as long as the person. An hour, as it was, is enough for messages on
   their way, not for an ED that keeps cases for months. Identity's shared memory already holds room for one
   alias per ILK.
4. **Whoever keeps an ILK compares through identity,** by one function of the SDK that reads the shared memory:
   the ED's cases, the tasks, WF, the IO's index. Nobody rewrites what it kept.

**Examples.**

- Pedro writes to Laura by Slack. The temporary T is born and Laura opens a case for him. He is registered on
  T: it is the same ILK, and nothing moves.
- Pedro was already registered in the tenant as P, with his email, and had never written by Slack. Registering T
  with that email joins T to P. His next message comes as P, and the case kept under T is still his, for T is an
  alias of P.
- Ana wrote by mail to Laura (tenant A, temporary TA) and to Sofía (tenant B, temporary TB). Then she makes her
  Fluxbee Cloud account in tenant A. TA is completed and TB becomes its alias. Sofía's cases follow her.

Decided 2026-12-19, point 7.

## 9. The rest of the system

| Part | With the concept |
|---|---|
| SY.edge | Stays as it is. A public URL is `/e/<ich>`, its table goes by ICH, the request reaches the owner node with `meta.ich`, and SY.admin finds the owner by the ICH's id |
| Fluxbee Cloud's door | Stays: SY.cloud's own channel on its own ILK, compared with `meta.ich`. Its row loses the address, and it is written with the message every node writes its ICH with |
| Archi's impersonation chat | Chooses a person (an ILK) and, when needed, a connection (an ICH). It lists people and channels apart, never a person's address as a channel |
| WF | Its behaviour stays: the ICH the person's message came by, given back with the person as the destination, which is the pair of §2.2. Its name `person_ich` changes, for it is the connection's ICH |
| SY.admin | Shows the operator a person's identifiers, the ones an IO wrote too, and the channels apart. It asks SY.identity, the datum's owner |
| The router and the policies | They read no `ich`. Nothing changes |

On 2026-12-18 the wrong idea seemed to have spread to the edge and to Cloud. Read in the code, it is the other
way: they are the two that already use the ICH as the concept says.

Decided 2026-12-19, point 8.

## 10. What it replaces

Each of these is a dated decision in its own record, which is not rewritten. A note at the top of each record
points here.

| Where it was written | What it said | Now |
|---|---|---|
| [ilk-tenant-model-v1](ilk-tenant-model-v1.md) §2.1 | A person's address is a channel, keyed by type, address and scope; a Fluxbee Cloud login is a `cloud` channel | An identifier, looked up by type, identifier and scope; an account's email is an `email` identifier (§3) |
| [digital-executive-v1](digital-executive-v1.md) §42, §43 and [its stage 4](digital-executive-v1-stage-4.md) §1.2, §1.3 | An ED's addresses are channels of its ILK; an incoming address is looked up in four steps | An ED's identifiers and its ICHs are apart (§5); one rule of three steps (§3.2) |
| [digital-executive-v1](digital-executive-v1.md) §61 | An ED is born with a nominal email that Fluxbee Cloud proves with a code | Every ED is born with a system mailbox; an identifier is written when it is proven (§5, A-516) |
| [digital-executive-v1-stage-4](digital-executive-v1-stage-4.md) §3.4, §3.5 and [io-skeleton-v1](io/io-skeleton-v1.md) §3, rows 6 to 8 and 10 | `meta.ich` is `<channel>://<address>`; `sender.id` and `conversation.id` are addresses; a message carries its `entrypoint` and its `reply_target` | §6.1 and §6.2 |
| [io-skeleton-v1-stage-2](io/io-skeleton-v1-stage-2.md) §3, §4, §5 | The IO's own data rides in `meta.context.io`; the open answers with the route; an answer is the node's own by its `entrypoint` | The route stays in the node (§6.2); the open answers the thread and the ILK (§7.1); an answer is the node's own by `meta.ich` (§6.1) |
| [io-email-threads-v1](io/io-email-threads-v1.md) §4.1 and [io-email-imap-v1](io/io-email-imap-v1.md) §7, §9 | An answer finds its mail by the route in the message, or by the index when the ED opened the conversation | By the index and the mailbox alone (§6.2) |
| [digital-executive-v1-tasks](digital-executive-v1-tasks.md) §3.1, §3.4 | A task's payload holds the conversation with its `entrypoint` and its `reply_target` | The thread, the person's ILK, the node, the ICH and the medium's type (§6.2) |
| [digital-executive-v1-cases](digital-executive-v1-cases.md) §2.1 | A case's conversation keeps its `entrypoint` and its reply route, renewed by the person's messages; a person's label falls back to their address | The thread, the person's ILK, the node, the ICH and the medium's type, with no route (§6.2); the name alone (§6.3) |
| [digital-executive-v1-writes-first](digital-executive-v1-writes-first.md) §0, §2.1, §4 | The ED's software looks an address up in identity and hands it to the IO | It names the person; the IO node finds the identifier (§7.1) |
| [digital-executive-v1-layer-3](digital-executive-v1-layer-3.md), step 2 and step 3 | A person's phones are channels; a pass's contact is named by name and ICH (A-497); a copy the ED asks for is an address (`context.io.cc`); a registration's phone another person holds is refused | Declared phones are identifiers (§4); a contact is an ILK and a name, and the copies name ILKs (§7.2); a registration's phone another holds stays theirs and refuses nothing (§11.2.2) |
| [digital-executive-v1-memory](digital-executive-v1-memory.md) §7 | A mail the ED got in copy is a notice because it carries no `reply_target` | The node writes whether a message takes an answer (§6.2) |
| [digital-executive-v1-forwards](digital-executive-v1-forwards.md) §7 | A forward carries the turn's `channel`, `entrypoint` and `sender`, with the writer's address | The ICH it came by, its id, and its writer's ILK and name (§7.2) |
| [wf-orchestration-v1](wf-orchestration-v1.md) §5.4.10 | An instance keeps the `ich` of the message that started it as the person's (`person_ich`) | It is the connection's ICH, under its own name (§9). Its §5.3.4, the way back belongs to the IO node, stands and is §6.2 for every IO |
| [io-slack-v1](io/io-slack-v1.md) §2 item 8 and item 12, §7 | A writer's Slack id is one more ICH of their ILK, and the node keeps Slack id ↔ ICH; a message's ICH reads `slack://…` | A `slack` identifier in SY.identity (§3); `meta.ich` is `ich:<uuid>` (§6.1); its stage 4 is §8 |
| [future_implementations/10-identity-v3](future_implementations/10-identity-v3.md) §4.3 | A future design that keeps the ICH as an interlocutor's channel | To be read with §2 |

What stands and is only named here: the edge's spec ([edge-ingress-spec-v6](edge-ingress-spec-v6.md)), which is
the concept; the operator's rule that an IO with a fixed destination hands it every writer (io-skeleton-v1, R7),
until the frontdesk's circuit is talked (§12).

## 11. The build

Decided 2026-12-19, point 9: *"Si, terminar todo antes de volver a Slack y podemos dejar para último punto el tema
del frontdesk, porque el tema del shm considera que la versión del sistema no está en prod, así que borra y recrea
todo para que quede cien de una vez, nada back compatible, por lo demás avanza como quieras en los pasos y las
pruebas que tengas que hacer podés dejar los ED o los io instalados hasta el final sin limpiar el ambiente"*.

**Its rules:**

- **Nothing backward compatible, and no conversion.** The system is not in production. What is stored in the old
  shape is deleted and made again in the new one: identity's rows and its shared memory, an ED's stored
  conversations, a task's payload, WF's instances. No migration carries a row over, and a version that knows the
  new shape does not read the old one.
- **Four stages, all of them before the Slack IO goes on.** Each is a release with its gate on 8.x, built by
  parts on a branch with CI green at each part.
- **Each stage fixes the pages its code makes false,** in the same release: the reference, the nodes' pages, the
  specifications of what is built, the READMEs beside the code and Archi's handbook.
- **The test set on 8.x may stay installed between stages.** The environment is cleaned once, at the end.
- **Before a deploy that deletes on 8.x, the operator sees what goes,** for Fluxbee Cloud's developer works on
  that hive.

**The stages:**

1. **Identity's store** (§2 to §5, and of §9: SY.admin, Archi and Cloud's door).
   - SY.identity keeps two tables, channels and identifiers, in its database and in its shared memory. The
     installation is a scope of its own, the `cloud` type goes, and the rule of §3.2 is written once in the SDK,
     in Rust and in Go.
   - Each datum has its writer (§4): a node writes its ICH with one message and no address, an IO writes a
     writer's identifier, the registration and SY.admin write the declared ones. `add_channels` and the
     frontdesk's leave go. SY.deploy reads no address in identity.
   - SY.admin and Archi show people and channels apart.
   - The ED's software goes on reading identifiers where it reads addresses today (its cases, its writing first,
     its tasks) through the new table. Those reads leave in stages 3 and 4.
   - **On 8.x after it:** Ana writes by mail to Laura and everything works as before. In identity Laura's mailbox
     is a channel with no address, and Laura's email and Ana's are identifiers. A message still carries
     addresses.
   - **Fluxbee Cloud sees:** `add_channels` leaves `provision_node`.
2. **One person, one ILK** (§8; closes FINDINGS A-511).
   - A registration completes the ILK that holds the identifier. SY.identity joins two ILKs of one person, and
     the alias does not end.
   - One function of the SDK, in Rust and in Go, compares two ILKs through identity. The ED's cases and tasks,
     and WF, use it.
   - **On 8.x after it:** Ana registers and is the same ILK, and her case is still hers.
   - **Fluxbee Cloud sees:** `register_human` may answer with an ILK that already existed.
3. **The message** (§6; closes FINDINGS A-513; of §9: WF's name).
   - The skeleton writes `meta.ich` as the ICH, a `sender` with a name and no id, no `entrypoint`, no
     `conversation.id` and no `reply_target`. It keeps the index by conversation for every IO, and says whether a
     message takes an answer.
   - The mail node answers one way, from its index and its mailbox.
   - The ED's software keeps a conversation as its thread, the person's ILK, the node, the ICH and the medium's
     type: in a case, in a task's payload, and in what it hands to WF. What Fluxbee writes for the model names by
     name alone.
   - SY.storage, SY.cognition and Archi keep and show the ICH. WF's `person_ich` takes its right name.
   - **On 8.x after it:** Friday's reminder leaves as an answer to Wednesday's mail, with Marta. No field of a
     message, no case's line and no task's payload holds an address.
4. **Naming whom to write to** (§7; closes FINDINGS A-515).
   - Writing first, the passes, the copies and the forwards name ILKs. The IO node turns an ILK or an address
     into the identifier (§3.5).
   - The ED's software loses its last reads of identifiers; the org chart's declared data stays. A guard in CI
     keeps it so, as `scripts/check_io_skeleton.py` keeps the skeleton's rule.
   - **On 8.x after it:** "write to Juan" hands Juan's ILK to the node, and the ED's software reads no address.

**After the four stages,** in this order: the frontdesk's circuit (§12, FINDINGS A-517); the Slack IO's stage 2
(a conversation by direct message) and its stage 3 (channels and threads), as [io-slack-v1](io/io-slack-v1.md)
§7 lists them; and the system mailbox of every ED (FINDINGS A-516), whose place among them is the operator's.

What each stage settles as it is built (a table's name, a message's name, a layout) is written here, under its
stage.

### 11.1 Stage 1, identity's store: what it settles

Built on the branch `coa/ich-1-identity-store`. Written before the code as the build's reference, and corrected
to what the code does. §11.2.1 changes two of its shapes before the first release: a channel holds no `enabled`,
and `ICH_SET_ENABLED` goes.

**An ILK's record** holds two lists, where it held one:

| List | A row |
|---|---|
| `channels` | `ich_id`, `channel_type`, `node` (the node that operates it), `enabled` |
| `identifiers` | `type`, `identifier`, `scope`, `source`, `written_by`, `written_at_ms` |

- **`scope`** is the word `installation`, or a tenant's id (`tnt:<uuid>`).
- **`source`** says how the identifier came: `registration` (a person's registration, a Fluxbee Cloud signup, an
  ED's birth), `edit` (a later edit of the person's data: phones, other emails) or `io` (an IO wrote it: who
  wrote a message, or an ED's own identifier that its node's login proved).
- **The key** of an identifier is its type in lower case, the identifier trimmed with its ASCII letters in lower
  case, and its scope. One key names one ILK. The identifier is kept as it was written.
- **`identification` holds no `email` and no `phone`.** A registration carries them as its inputs; SY.identity
  takes them out and writes them as identifiers, as it already did with the phone. A `claimed_email` stays plain
  data and identifies nobody.
- **Which one (§3.5), written out:** the installation's; then `registration`; then `edit`; then `io`; inside
  each, the oldest first.
- **A registration vouches** an identifier that an IO or an edit wrote: the record becomes the registration's,
  with its source, who wrote it and when. The identifier stays as it was written.

**The messages** (their names stay; nothing reads the old payloads):

| Message | Payload | Who sends it |
|---|---|---|
| `ILK_PROVISION` | `{type, identifier, tenant_id, ilk_type?, scope?, phone?, name?, proven?}` | An IO, for who wrote. SY.cloud, for a signup: `type: email`, `scope: installation` |
| `ILK_ADD_CHANNEL` | `{ilk_id, ich_id, channel_type, identifier?}` | The node that connects the channel: an IO, or SY.cloud for its door |
| `ICH_SET_ENABLED` | `{ich_id, enabled}` | The channel's node alone |
| `ILK_REGISTER` | As before. Its `identification.email` and `.phone` become identifiers of the tenant, `source: registration` | The frontdesk, SY.orchestrator |
| `ILK_CREATE_VIRTUAL` | As before. Its `email` becomes the ED's identifier in the installation, and no channel is made | SY.admin |
| `ILK_UPDATE_PERSON` | As before. Its `phones` and `emails` become identifiers of the tenant, `source: edit` | SY.admin |

- **`ILK_PROVISION`** looks the identifier up by §3.2 (the installation, then the request's tenant) and, finding
  nobody, makes a temporary ILK that holds it in that tenant, `source: io`.
  - Since the Slack IO's stage 2 ([io-slack-v1](io/io-slack-v1.md) §9) the temporary ILK is born with the name
    its medium shows (`name`), which the registration replaces.
  - An email the medium proved (`proven`) counts as writing from it: when nobody holds the identifier, whoever
    a mail from that email would be, by §3.2, is who writes, and the identifier is written on their ILK in the
    request's tenant. Nobody holds the email: the temporary ILK is born with both. An ED's email joins nobody.
- **`ILK_ADD_CHANNEL`** writes a node's own channel, on one of two ILKs: the ED the node works for as its
  channel, or the node's own. Any other target is refused (`NOT_ITS_CHANNEL`).
  - `ich_id` is `stable_ich_id(channel_type, <what names the channel outside>)`: a mailbox's address, a Slack
    workspace and bot user, `door` for SY.cloud.
  - An ICH that another ILK holds, marked or not, is refused (`ICH_ID_CONFLICT`). One that the same ILK holds
    through another node is refused too while that node lives, the detail naming the node. Once that node is
    retired (its ILK marked or purged), the node that asks takes the channel, which keeps whether it is enabled.
  - A new channel is born disabled, and its node enables it (`ICH_SET_ENABLED`).
  - `identifier`, for an ED alone (`INVALID_REQUEST` on any other ILK): the ED's own identifier of that type,
    proven by the node's login, written in the installation's scope with `source: io`. Nobody else may hold it,
    in any scope (`ADDRESS_TAKEN`). One the ED already holds there, as the email it was born with, is kept as it
    is.
- **`ILK_UPDATE_PERSON`'s `phones` and `emails`** are each the person's whole list: it takes the place of the
  ones they hold. `emails` are the person's other emails: the ones their registration vouched are never among
  them, and are never touched.
- **`ILK_UPDATE` goes,** with `add_channels`: SY.orchestrator no longer sends it, and Fluxbee Cloud's
  `provision_node` no longer takes `add_channels`.
- **The frontdesk** sends neither `ILK_ADD_CHANNEL` nor `ICH_SET_ENABLED` any more; it never did.
- **SY.admin and Archi** may no longer send `ICH_SET_ENABLED`; neither ever did. A channel is switched by
  the node that operates it, and a request from anybody else is refused (`UNAUTHORIZED`).

**A registration with an email** (until stage 2 changes it, §8):

1. An ED's email is refused, as before (`ADDRESS_TAKEN`).
2. An ILK that already holds the email in the installation (a Fluxbee Cloud signup) writes nothing more.
3. Else the email is written in the tenant's scope. If a registered person of the tenant holds it, the
   registering ILK merges into them, as before. If a temporary person of the tenant holds it (they wrote by mail
   before), that temporary merges into the registering ILK: one key cannot name two ILKs. Any other holder (a
   node's ILK, a Fluxbee Cloud signup nobody finished) answers `DUPLICATE_EMAIL`.

**The database** is a new baseline, made whole by a new SY.identity on an empty database:

- `identity_channels (ich_id, ilk_id, channel_type, node, enabled, added_at)`.
- `identity_identifiers (id_type, identifier_key, scope, identifier, ilk_id, source, written_by, written_at_ms,
  position)`, its key the first three.
- `identity_ilks` loses its `email` column and its index; `identity_ichs` is gone.
- **Its schema is version 9.** A database of another version, or with no versions' table, is refused at the
  start, with a message that says so and names the step: the operator's reset (stop SY.identity, drop the
  database `fluxbee_identity`, start it). Nothing is converted and nothing is dropped by the program on its own.
- **A test writes the store and reads it back** against a real Postgres
  (`the_database_gives_back_the_store_written_to_it`): the schema, every write, a mark, a restore, a purge and
  the refusal of another version. A plain `cargo test` has no database and skips it; CI runs it in a step of its
  own.

**The shared memory** is version 8 (`IDENTITY_VERSION`), its three copies changed together (`src/shm`, the Rust
SDK, the Go SDK):

- **The channels' table** is a short list: `ich_id`, `ilk_id`, `channel_type`, `node`, `enabled` (208 bytes a
  row).
- **The identifiers' table** is the lookup table: a row is found by its key's hash, and holds the type, the
  identifier, the scope, the ILK, `written_at` and its source (344 bytes a row). The rows of one ILK are chained
  (`next`), from the ILK's entry (`first_identifier`, `identifier_count`, which take the place of two fields no
  reader used), so reading a person's identifiers or removing them costs their number, not the table's size.
- A region of another version is made again, never reused.

**The SDK,** in Rust (`fluxbee_sdk::identity`):

- `canonical_identifier(type, raw)`: each type's rule, once. A `phone` is kept as its digits (`phone_key`); any
  other type is trimmed. The letters' case is kept, and a lookup ignores it.
- `who_writes_from_hive_id(hive, type, identifier, tenant)`: §3.2's first two steps, in the shared memory.
- `identifier_holder_from_hive_id(hive, type, identifier, scope)`: who holds an identifier in one scope.
- `identifiers_of_from_hive_id(hive, ilk)`, and `identifier_to_write_to(identifiers, type, tenant)`: §3.5, for
  an IO that writes to someone.
- `read_identity_directory_from_hive_id(hive)`: the ILKs, the channels with their nodes and each ILK's
  identifiers, read at once, for a reader that lists them or looks several things up in one go.
- `stable_ich_id(channel_type, outside_name)`.
- **In Go** nothing reads an identifier, so the Go SDK gets no such function, and its channel lookup, which no
  code called, is deleted.

**What goes with the old shape:** the `cloud` type and its guards (`CLOUD_CHANNEL_RESERVED`, `INVALID_SCOPE`);
`ACCOUNT_AMBIGUOUS`, `ACCOUNT_IN_ROOT_TENANT` and the move of an account to the installation's scope at a
restore, which only data from before 0.1.65 needed; a channel's `address`, `scope` and `primary`; the four-step
lookup and its copies.

**The IO skeleton** (§5.2):

- A node writes the channel it connects with `ILK_ADD_CHANNEL`, then enables it: on the ED it works for, with the
  ED's own identifier on that medium, or on its own ILK when it works for nobody, with none.
- Its status names its ICH in `extensions.ich`, for every IO, once identity holds its channel.
  `extensions.person_ilk` says only whom the node works for: `{ilk, confirmed, reason}`.
- A channel that identity refuses stops the instance, with or without a person, as FINDINGS A-512 settled.

**What Fluxbee Cloud sees** (its notice goes on the operator's word):

- `provision_node` takes no `add_channels` (and answers no `IDENTITY_UPDATE_FAILED`).
- `get_ilk_details`: the record's `channels` are the channels a node connects, with no address; the person's
  email and phones are in `identifiers`, no longer in `identification` nor as a `cloud` channel.
- `register_human` no longer answers `ACCOUNT_AMBIGUOUS`, `CLOUD_CHANNEL_RESERVED`, `INVALID_SCOPE` or
  `ACCOUNT_IN_ROOT_TENANT`. An email that is not one address answers `INVALID_REQUEST`.
- `cd_deploy` of an executive refuses at once only an email that another deployment holds. One that another
  identity holds fails the accepted deployment at the step that makes its person, with SY.identity's code.
- The door's ICH, and so its `/e/<ich>` URL, change once: its id now comes from its type and its outside name.
  `publish_cloud_endpoint` gives the new URL.
- An IO's status names its ICH in `extensions.ich`; `extensions.person_ilk` holds no `ich`.

### 11.2 Stage 2, one person, one ILK: what it settles

Built on the branch `coa/ich-2-one-person-one-ilk`, on top of stage 1; the two go out in one release. Written
2026-12-20 before the code, from §8 and the code as stage 1 left it, and corrected to what the code does.

**What the code did before it:**

- **A merge leaves an alias for an hour.** `merge_temporary_ilk` (src/bin/sy_identity.rs) moves a temporary's
  identifiers to the ILK that stays and writes an alias `{old_ilk_id → canonical_ilk_id, expires_at_ms}`, for
  `identity.merge_alias_ttl_secs`. Every 30 s a collector drops the expired aliases and marks their temporaries
  deleted (`gc_expired_aliases`, `gc_aliases_in_db`).
- **A merge joins two ILKs of one tenant** (`check_merge_source`: `ILK_TENANT_MISMATCH`).
- **Three paths merge:** a registration whose email a registered person of the tenant has (the ILK being
  registered merges into that person); a registration whose email a contact of the tenant wrote from (the contact
  merges into the ILK being registered); and `ILK_UPDATE_PERSON` with an email a contact wrote from. A phone
  never merges: one a contact holds answers `ADDRESS_TAKEN`.
- **A Fluxbee Cloud signup looks in the installation's scope alone** (`provision_signup`): it answers the email's
  holder there, or makes a new temporary. A contact who wrote first holds the email in the tenant's scope, so the
  signup is a second ILK, and the contact merges into it at the registration.
- **The router follows an alias** for a message's `src_ilk` while it has not expired, and hands the aliases to
  the policy (src/router/mod.rs).
- **Who keeps an ILK compares it as text:** the ED's cases (`case_people.ilk` and
  `case_conversations.person_ilk` in crates/fluxbee_ai_sdk/src/cases.rs, and the comparisons of
  cases_tools.rs), and WF (`notePerson`, go/nodes/wf/wf-generic/node/instance.go). A task's payload and a WF
  instance write to the ILK they kept. The mail IO's index keeps no ILK yet.

**What the stage settles:**

1. **An alias has no end.** Its record is `{canonical_ilk_id, merged_at_ms}`. `identity.merge_alias_ttl_secs`,
   the collector and its interval go. An alias goes only with its person: purging the ILK it points to removes
   it, as today.
2. **A merged ILK leaves no record** (the build's choice). The merge moves its identifiers, gives the ILK that
   stays the identification fields it lacked, and removes the merged record in the same write. The alias is what
   is left of it: nothing is born with its id (`ILK_ID_TAKEN`), and `ILK_GET` of it answers the ILK that stays.
3. **An alias points at an ILK that stays, in one step** (the build's choice). When the ILK an alias points to
   merges into another, the alias is written again to point there.
4. **The room** (the build's choice). The shared memory holds `max_ilk_aliases` aliases, the ILK limit unless
   `identity.max_ilk_aliases` says otherwise. A merge that would pass it is refused before anything changes.
5. **A registration completes the ILK that holds the identifier** (§8.1). A Fluxbee Cloud signup answers, in
   this order: the email's holder in the installation's scope; else the contact of the requesting tenant who
   holds it in the tenant's scope, who becomes the signup, with the email written on them in the installation's
   scope; else someone new. `ILK_REGISTER` goes on as in stage 1.
6. **A Fluxbee Cloud account's email joins across tenants** (§8.2, *"el email solamente es el que une"*). When
   an account is registered, every contact who holds its email in another tenant's scope merges into the
   account's ILK: a temporary person, neither virtual nor a pending signup. It is the one merge between tenants.
7. **A phone the operator adds merges its contact** (§8.2). `ILK_UPDATE_PERSON` with a phone a contact of the
   tenant wrote from merges the contact into the person, as an email does.
8. **The shapes.** The database's `identity_ilk_aliases` is `(old_ilk_id, canonical_ilk_id, merged_at)`, at
   schema version 10. The shared memory's `IlkAliasEntry` keeps its 64 bytes, with `merged_at` where
   `expires_at` was, at region version 9. The sync's alias record carries `merged_at_ms`, at version 3. Nothing
   converts, as in stage 1: a database of another version is refused at start.
9. **One function compares** (§8.4), reading the shared memory. In `fluxbee_sdk`: the ILK an alias points to,
   else the ILK itself; whether two ILKs are one person; and a person's names, the ILK that stays with every
   alias of it, for a query over what was kept. The Go SDK gets the first two.
10. **Who uses it:**
    - the ED's cases: every query by a person's ILK takes the person's names, and every comparison asks whether
      the two are one person;
    - the ED's tasks and WF: a message to the person they kept goes to the ILK that stays, and WF's `notePerson`
      compares through identity;
    - the IO skeleton: a lookup by ILK follows the alias first;
    - the router: follows an alias with no expiry;
    - SY.cloud: `register_human` answers the ILK that was completed.
11. **Nobody rewrites what it kept** (§8.4): a case keeps the ILK it was opened under.

**As it was built:**

- **SY.identity** (src/bin/sy_identity.rs). `merge_temporary_ilk` removes the merged record and re-points the
  aliases that named it; `check_merge` and `check_alias_room` run for every merge of a request before its first
  change, and a merge past the room answers `ALIAS_TABLE_FULL`. A merge source that holds a channel is refused
  (`INVALID_MERGE_SOURCE`): nothing of a merged record is kept. A registration answers `merged_from` with every
  contact it took in, the other tenants' included. A merge is persisted in one transaction (the staying ILK's
  rows, its aliases, then the merged row's removal) and reaches a replica as the merged ILK's delete, the
  staying ILK's record and its aliases.
- **The SDK** (crates/fluxbee_sdk/src/identity.rs): `canonical_ilk_from_*`, `same_person_from_*`,
  `person_names_from_*`, and `IlkAliases` (`read_ilk_aliases_from_*`, and the directory's `aliases`) for several
  comparisons in one read. Every read by ILK follows the alias: `find_ilk_by_id_from_*`,
  `identifiers_of_from_*`, `ilk_exists_in_*` and the directory's `ilk`, `identifiers_of` and `identifier_of`.
  That is how the IO skeleton's lookups by ILK follow it. The Go SDK has `CanonicalIlk` and `SamePerson`, and
  `LookupIlk` follows the alias. The alias table's layout is in
  go/fluxbee-go-sdk/testdata/identity_layout/alias_entry.json, read by the tests of its three copies.
- **An ED's cases** (crates/fluxbee_ai_sdk/src/cases.rs, cases_tools.rs). The store reads who is who from the
  shared memory of its node's hive (`CasePeople`): `of_person`, `closed_of`, `passed_cases_of` and `arrived`
  take the person's names, and a person joining a case that holds them under another name adds nobody. The
  tools compare a case's person with a message's by `same_person`. When the shared memory cannot be read, an
  ILK is itself alone, with a WARN. A case keeps the name it was opened with too, so the turn's block says when
  that name is the turn's person under an ILK merged into theirs: *"Your other cases with this conversation's
  person, the same person as Sofia (sofia@client.example) (identity joined them; a case keeps the name it was
  opened with):"*. Without it the ED read a case of somebody else and told the person it held none of theirs
  (FINDINGS A-527, seen live on 0.1.220 and fixed in 0.1.221).
- **WF** (go/nodes/wf/wf-generic/node): `notePerson` compares through identity, and what the WF writes names the
  ILK that stays, while the instance keeps the ILK it started with.
- **The router** follows an alias whenever it was written, and hands every alias to the policy.
- **SY.cloud:** `register_human` answers the ILK the provision gave, which is the contact's when one wrote
  first; `get_ilk` by a merged id answers the ILK that stays; `list_ilks` needs no alias filter.
- **A message an ED sends into a conversation it kept** (an answer, a task's fire) still names the ILK the
  conversation was kept under, in `dst_ilk`. Point 10 asks for the ILK that stays there; WF does it, the ED's
  runtime does not yet. Nothing delivers by that field today: the IO answers by the conversation's reply route,
  and where it looks a person up by ILK, to write to them first, the alias is followed. SY.storage records the
  field as it comes. What a message to send names is stage 3's, which rewrites this path.
- **Left as it was, a finding of its own (FINDINGS A-523):** a registration whose *phone* a contact of the
  tenant wrote from still answered `ADDRESS_TAKEN`; §8.2 gives the phone's merge to the operator's edit alone.
  Settled after it, in §11.2.2.

**On 8.x after it:** Ana writes by mail to Laura, who opens a case for her temporary ILK. Fluxbee Cloud registers
Ana with that email: `register_human` answers that same ILK, and her next mail finds the case. A contact with the
same email in another tenant becomes its alias, and that tenant's ED still finds its case.

### 11.2.1 The end of a channel, before the first release: what it settles

Written 2026-12-20, before its code, from §5's point 7 and the code as stage 2 left it. Built on the branch
`coa/ich-2b-end-of-a-channel`, on top of stage 2's. It goes out with stages 1 and 2, in their one release: it
changes what stage 1 stores.

**What the code did before it:**

- **Nothing takes a channel off an ILK** but the ILK's own purge. `add_channel` (src/bin/sy_identity.rs) adds
  one, or gives one the ILK holds to the node that asks once its first node is gone. A node that connects another
  channel leaves its old one, with the ED's own identifier it wrote; a retired node's channel stays on its ED,
  naming a node that is gone.
- **A channel is written in two messages.** `ILK_ADD_CHANNEL` makes it with `enabled: false`, and its node sends
  `ICH_SET_ENABLED {enabled: true}` at once: the IO skeleton's `register_channel` and SY.cloud's door
  (`ensure_own_ich`, nodes/sy/common). Nothing sends `false`, and only the channel's node may send it.
- **Three readers take an enabled channel alone:** the ED's mailbox when it writes first (`mailbox_of`,
  crates/fluxbee_ai_sdk/src/write_first.rs), and SY.admin's `externalize` and `publish_cloud_endpoint`, whose
  refusals tell the operator to enable a channel that no operator can enable.

**What it settles:**

1. **A channel's record is `{ich_id, channel_type, node}`.** `enabled` goes from the record, from
   `ILK_ADD_CHANNEL`'s answer, from the database, from the shared memory, from the sync and from the SDK's
   `IdentityChannel`. `ICH_SET_ENABLED`, its answer and its permission go.
2. **A node holds one channel on an ILK.** `ILK_ADD_CHANNEL`, once it passed every check, writes the channel
   and ends every other channel of that ILK that names the calling node. With each goes the ED's own identifier
   that node wrote (`source: io`, written by that node, in the installation's scope), but the one this request
   carries. The answer names what ended, `ended: [{ilk_id, ich_id, channel_type}]`, and SY.identity logs it.
3. **A node's channels end when its ILK is marked,** whatever marks it: `ILK_DELETE` (a retire's
   `node_retired`, or a direct one), a hive's retire, a system node dropped from its hive's release. Every channel
   that names the node goes, on the ED it works for and on its own ILK, with the ED's identifier that node wrote,
   as in point 2. The ILKs it changes are persisted and replicated with the mark, the answer names what ended
   (`ended_channels: [{ilk_id, ich_id, channel_type}]`), and SY.identity logs it. A purge reaches a marked ILK
   alone (`ILK_NOT_DELETED` otherwise), so a purged node's channels have ended already.
4. **A restore brings no channel back.** The node writes it again when it connects, under the same ICH id
   (`stable_ich_id`), and its identifier with it.
5. **A stopped node keeps its channel.** Stopping a node marks nothing. The channel's record does not say
   whether its node runs: a message to a node that is stopped is the router's to refuse, as today.
6. **The readers take a channel that exists.** The ED's mailbox is a channel of type `email` whose node is an
   IO's. `externalize` and `publish_cloud_endpoint` ask for a channel with its node.
7. **The shapes.** The database's `identity_channels` is `(ich_id, ilk_id, channel_type, node, added_at)`, at
   schema version 11. The shared memory's `IchEntry` keeps its 208 bytes, with the byte that held `enabled`
   reserved, at region version 10. The sync's ILK record carries a channel without `enabled`, at version 4.
   Nothing converts.

**As it was built:**

- **SY.identity** (src/bin/sy_identity.rs). `end_channels_on` ends a node's channels on one ILK, with the ED's
  identifier that node wrote; `add_channel` calls it for every channel of the caller but the one it writes, and
  `end_node_channels` for every ILK that holds a channel of a node. `mark_ilk_into` is the one place an ILK is
  marked (`delete_ilk`, `retire_hive_system_ilks`, `retire_dropped_system_ilks`): it ends the node's channels,
  then marks. The ILKs that lost a channel travel with the mark (`LifecycleChanges.unchanneled_ilks`): written in
  the mark's transaction, and sent to a replica as their whole records. The schema is version 11,
  `a_channel_has_no_switch`.
- **The answers.** `ILK_ADD_CHANNEL` answers `{ilk_id, ich_id, node}`, and `ended` only when a channel ended. A
  mark's answer carries `ended_channels` only when one did.
- **The senders.** The IO skeleton's `register_channel` and SY.cloud's `ensure_own_ich` send `ILK_ADD_CHANNEL`
  alone; the skeleton logs what identity says ended.
- **The readers.** `mailbox_of` takes a channel of type `email` whose node is an IO's. SY.admin's `externalize`
  and `publish_cloud_endpoint` ask for the channel with its node; their two refusals that told the operator to
  enable a channel are gone. Archi's impersonation list no longer shows a channel as enabled or disabled.
- **The layouts.** `IchEntry` keeps its 208 bytes in the three copies, the byte at 194 reserved; the fixtures
  under go/fluxbee-go-sdk/testdata/identity_layout say version 10.
- **`ICH_NOT_FOUND` goes** with `ICH_SET_ENABLED`, the one request that answered it.

#### 11.2.2 A phone typed at a registration (A-523)

Decided 2026-12-20, before the release of stages 1 and 2 (*"igual que el email; al unir se junta toda la
info"*). It changes no stored shape: the database, the shared memory and the sync keep their versions.

**What the code did before it.** A registration's phone that another ILK of the tenant held refused the
registration with `ADDRESS_TAKEN`: in Fluxbee Cloud's signup at its provision (`provision_signup`), and in
`ILK_REGISTER` (`register_ilk`, `merge_registration`). The operator's edit with that same phone merged the
contact who wrote from it (§11.2, point 7). So a customer who wrote by phone first could not register with their
own number, and the refusal told whoever typed a number that the tenant knew it.

**The rule: a typed phone does as a typed email.** Nobody proves a phone typed in a form. An email the person
only typed (`claimed_email`) is stored and shown, and never keyed on or merged, so the answer is the same whether
or not the email is known. A registration's phone follows it:

1. **Nobody else holds it:** it is written as the person's `phone` identifier in the tenant's scope
   (`source: registration`), as before.
2. **Another ILK of the tenant holds it,** a contact who wrote from it, a registered person, or a marked ILK that
   keeps it: the registration goes through and the phone stays theirs. The person keeps the number as what they
   typed, in `identification.claimed_phone` (the phone as it is keyed): plain data, never indexed, looked up or
   merged on. Nothing merges, and nothing is refused.
3. **The answer is the same either way.** `ILK_REGISTER` and the signup's provision answer what they answered;
   SY.identity logs the ILK whose phone it did not take. The operator sees `claimed_phone` with the person.
4. **The operator's edit is what joins.** `ILK_UPDATE_PERSON` with that phone merges the contact who wrote from
   it into the person (§11.2, point 7): the contact's identifiers move, the person takes the identification
   fields they lacked, the contact's id stays as an alias, and whoever kept that id (the ED's cases, the tasks,
   WF, the IO's index) reads the person through it. A phone a registered person holds still refuses the edit
   (`ADDRESS_TAKEN`): the operator is told, and decides.
5. **`claimed_phone` is SY.identity's to write.** One a registration carries is dropped. A registration of the
   ILK itself replaces its identification whole, so the field goes when the next registration's phone is free or
   absent. The edit that makes the phone the person's takes the field away.
6. **A phone that is no phone is still refused** (`INVALID_IDENTIFICATION` at the registration,
   `INVALID_REQUEST` at the signup's provision), before anything changes.

**As it was built** (one commit on `coa/a-523-typed-phone`, on top of §11.2.1's): `registration_phone` in
SY.identity is the one place that decides, called by `register_ilk` and `merge_registration`; `provision_signup`
only asks that the phone is a phone. SY.cloud passes on identity's refusals as before: the phone's
`ADDRESS_TAKEN` no longer comes.

**On 8.x after it:** no IO writes a `phone` identifier yet (mail and Slack alone), so no contact holds one. It is
checked with two registered people: the second registers with the first's phone, is registered, holds no `phone`
identifier, and shows `claimed_phone`.

### 11.3 Stage 3, the message: what it settles

Written 2026-12-20 with its code, from §6 and the code as 0.1.221 left it. Built by parts on the branch
`coa/ich-3-the-message`: the IO skeleton and the mail node; the ED's software; WF's name.

**What the code did before it:**

- **The skeleton wrote addresses in every message.** `meta.ich` was `<channel>://<address>`, and
  `meta.context.io` held the node's own address (`entrypoint`), the writer's (`sender.id`), the conversation's
  (`conversation.id`) and the way back (`reply_target`).
- **The way back travelled with the message.** The ED's software copied the context into its answer, and kept
  `entrypoint` and `reply_target` with a conversation: in a case, in a task's payload in SY.timer, in a door's
  request. The node read the route in the message it was asked to send, and told a message was its own by its
  `entrypoint`.
- **The mail node answered two ways:** by the route in the message, or by its index when the ED had opened the
  conversation.
- **A case named a person with their address,** `Juan Perez (juan@acme.example)`, read in identity.

**What it settles:**

1. **A message that comes in.** `meta.ich` is the node's own ICH, `ich:<uuid>`, made of the medium's type and
   the node's own name outside (`stable_ich_id`), the id identity holds for its channel. `meta.context.io` is
   `{channel, conversation: {kind}, sender: {kind, name}, message: {id, parts, timestamp, takes_answer}}`, with
   the IO's own data beside them (the mail's `notice`). The skeleton's names in `io` are `channel`, `sender`,
   `conversation`, `message`, `in_reply_to`, `cc` and `forward`; an IO's own datum takes none of them.
2. **`sender.name`** is the name the medium showed; for a writer with none, the part of their address before
   its `@`; for an address with no `@` and no name it is left out. It is never an address.
3. **`message.takes_answer`** is true when the arrival gave a way to answer: not a bounce, a machine's mail, or
   a mail that loops. A copy takes one, and its `notice` says the ED was only copied.
4. **A message to send says four things:** `meta.dst_ilk`, `meta.ich`, `meta.thread_id` and, when it answers a
   message, `meta.context.io.in_reply_to`, the id the node gave that message. With them go what the ED asks of
   the node: `cc` (addresses until stage 4) and `forward`. The node reads nothing else of `io`.
5. **The node's index** is the skeleton's: `conversations.db`, SQLite, in the node's own directory, mode 0600.
   `conversations(thread_id, last_reply, last_at_ms)` keeps how each conversation goes on, and
   `messages(thread_id, id, reply)` how each message is answered. A reply's `params` are the medium's own data,
   kept as the channel gave them. A message that takes no answer does not move a conversation's way. A
   conversation is kept 400 days after its last message, coming or going. A node that cannot open the file keeps
   the index in memory and says so in its log.
6. **How the node routes** (`own_route`): a message whose `meta.ich` is not its own ICH is not its own. With
   `in_reply_to` it answers that message; without it, or when the index no longer has that message, it goes on
   from the conversation's last message. The channel is told which (`Outbound.answers`).
7. **One refusal, `no_conversation`,** replaces `no_reply_target`: the ICH is another connection's, the message
   names no thread, the node has no such conversation, none of its messages takes an answer, or the index was
   not read. The ED is told the message did not go, as before.
8. **The open** (`CONVERSATION_OPEN`) answers `{ok, thread_id, person_ilk, ich, channel}` and no context. The
   node keeps the opening's way in its index, so the first message goes by the thread.
9. **The mail node answers one way** (`answered`): the answer to a mail answers that mail, by what the skeleton
   kept of it; any other message goes on from the conversation's last mail.
10. **The mail keeps its own index too.** `threads.db` stays as it is: which conversation each mail of the
    mailbox is in, and each conversation's last mail by time. It is the mailbox's reading, not a way back: it
    places a mail that names any part of its thread, it knows the mails the skeleton never took and the ones the
    ED sent, and it is read again from the mailbox when it is lost. So "the conversation's last mail" is read
    there, and the skeleton's index is asked only which message is answered. §6.2's point 4 said the mail would
    keep in the skeleton's index what `threads.db` keeps; as built there are two files, each with its own datum.
11. **The ED's conversation** (`CapabilityConversation`) is `{thread_id, person_ilk, io_node, ich, channel,
    takes_answer}`: in a case, in a task's payload, in a door's request. Its answer to a message keeps
    `meta.ich`, `meta.thread_id` and the person, and of `io` gives back `in_reply_to` alone. An answer that
    comes later (a task that is due, a door's result) takes the ICH from the conversation and names no message.
12. **A case names a person by name alone** (`person_label`): identity's name; else the name the medium showed
    in their message; else the part of their address before its `@`, the node's own rule; their ILK only when
    identity holds nothing a name can be made of. An address the model names (`case_tell`) is looked up in
    identity, as a mail's writer is, never read in a label.
13. **A forward takes its new shape here,** for it copies an arrival's: `{ich, src_ilk, channel, sender,
    message: {id, timestamp}, payload}`. The node tells by `ich` whether the message came by itself. Any other it
    folds into the text as `Forwarded from <name> (<channel>), <time>:`, with `someone` for no name. A mail the
    mailbox no longer has takes its `From` line from the mail's own header in its text.
14. **WF** keeps the connection's ICH under its name, `ich` (store's schema 10). One kept before that named an
    address is dropped. A definition writes nothing of the person's `context.io` in what it sends: the engine
    already names the person (`dst_ilk`), the connection (`ich`) and the thread toward the person's IO node,
    and an agent's answer names the message it answers. The example `wf.sales.invoice` (0.0.4) and the
    handbook's WFs no longer carry `meta.context.io` from `state.io`; one that still does is delivered the same,
    for the node reads only `in_reply_to`, `cc` and `forward` of it. What the example shows the team of the
    person is the medium and their name.
15. **SY.storage, SY.cognition and Archi** needed no change: they keep and show `meta.ich` as it comes, which
    is now `ich:<uuid>`, and the model that tags a conversation gets no address.

**What is stored in the shape before:**

- **A case's conversation and a task's payload** of the shape before read as a conversation that takes no
  answer and came by no ICH: nothing is sent by them, and a due task says so in the log. `cases.db` keeps its
  columns. On 8.x the EDs' cases and tasks are deleted with the release.
- **The node's index starts empty.** A conversation from before the release is unknown to it until its person
  writes again; an answer or a task for it meanwhile is refused with `no_conversation`.

**What stays for stage 4:** the copies are addresses; a pass's contact still carries `<channel>://<address>`
and shows it; writing first still looks an address up in identity, and tells several people of one name apart
by their addresses. The pass names the identifier identity has for the contact on the medium, no longer the
one their last message came from.

**Limits:** a node whose `conversations.db` is lost cannot go on in its old conversations until each person
writes again. Two people of one case whose names are equal are told apart only by what the model read. A WF's
message to an IO node that is not the person's (a team's channel: a consult, a handover) names no ICH and is
on a thread that node never saw, so an IO built on the skeleton refuses it; the skeleton takes no WF post
(`subject`, a menu) yet, before this stage either (FINDINGS A-528).

**On 8.x, checked at 0.1.222 (2026-12-20, lab/DEPLOYMENTS.md):** Ana writes to Laura Gate with Juan in copy
and asks for a reminder; Laura answers Ana's mail, with Juan, opens a case and sets an alarm; Juan answers all
and adds Carlos; at its time the reminder leaves as an answer to Juan's mail, the conversation's last, to Juan,
Ana and Carlos. Of the four messages SY.storage kept, none holds an address in its meta and each says the
connection's ICH; an arrival's `context.io` is the medium, the conversation's kind, the sender's kind and
name and the message. The case's conversation is kept with the ICH and no route, and its person by name. A
case of the shape before (a route, no ICH) was renewed by its person's next mail in its thread, and no second
case was opened.

**What it showed that is not settled:** the mail node writes the mail's `From`, `To` and `Cc` lines, with their
addresses, at the head of the message's text (nodes/io/email/src/text.rs), so the model reads them and writes
them in what it writes itself: a case's subject, a line of its log, an alarm's text. What Fluxbee writes names
by name alone; what the model writes does not, until the text's own lines change (FINDINGS A-529, with stage
4's copies).

### 11.4 Stage 4, naming whom to write to: what it settles

Written on 0.1.222, live in 0.1.223. §7 decided it; this is what its code fixed.

1. **`CONVERSATION_OPEN` names a person or an address, and an address says whether it may be registered.** Its
   payload is `{person_ilk}` or `{address, register}`. The node looks an address up as it looks a writer up
   (§3.2). One nobody holds is registered as a new writer only with `register: true`, else the open is refused
   with `not_registered`. `register` is the ED's software's half of the rule of 2026-12-09: true only for an
   address written in the message of the turn. The node's half is the lookup.
2. **Nobody writes to a node's own address.** An open that ends at it, named by address or found for a person,
   is refused with `own_address`. Two addresses are compared as identity writes an identifier of that type,
   letter case aside. The ED's software still leaves the ED itself out of the people a name finds, by ILK.
3. **The ED's software reads no identifier.** In `write_first`:
   - the ED's mailbox is its node and the ED's tenant, with no address;
   - a name finds the people of the ED's tenant by name, no longer "the people the mailbox reaches". Whether
     the mailbox has an address of theirs is the node's answer: its `no_address` reaches the model as
     `not_registered`;
   - an address goes on as text, with whether it is written in the message of the turn. Who holds it is the
     node's answer.
4. **Several people of one name** are listed by name, each with their place in the legal entity when they hold
   one: `Ana Perez (Compras)`. The model names the one it means by their whole name, or by an address it read in
   a message.
5. **Who an address is, the open's answer says** (`person_ilk`). The case names them by identity's name, else by
   the address's part before the `@`, as an IO node names a writer whose medium shows no name. Whether the case
   has room for one more person is asked once the conversation is open and before anything is sent: a mail's
   open sends nothing.
6. **`case_write` with a case: a name finds the case's people first,** and takes the ILK the case holds
   (§7.2.1). It is how the new owner of a passed case writes to its contact. A name that finds nobody of the
   case, or several, is looked up in the tenant as before.
7. **`case_tell`'s `whom` is a name.** An address names nobody of a case: the software looks no address up, and
   a case's block names its people by name alone (§6.3).
8. **A pass's contact is `{ilk, name, channel}`,** and reads `Pedro Ruiz (email)`: the name and the medium they
   talked by. The case a pass opens names the contact by name alone.
9. **A pass to a person who is no ED** opens the conversation by their ILK. The node finds their declared mail
   (§3.5), or answers `no_address`.
10. **The copies name people.** `meta.context.io.cc` is a list of ILKs, 5 people at most once the repeats are
    out. The skeleton finds each one's address of the channel's type as the IO's tenant sees it (§3.5), and
    gives the channel the addresses as before (`Outbound.cc`): the mail node did not change. A person with no
    address there refuses the message, `invalid_cc`, with who and why. The ED's software copies a passed
    case's new owner only when the org chart shows a declared mail of theirs, so no introduction is refused for
    an owner with none.
11. **A case's name for a person** is identity's name, else the name their medium showed, else their ILK. No
    part of an address identity holds makes a name any more.
12. **The guard** is `scripts/check_ed_reads_no_identifier.py`, run with its self-test by the posture guards
    in CI. In the AI SDK and the AI nodes no source calls one of the SDK's readers of identifiers
    (`who_writes`, `holder`, `identifier_of`, `identifiers_of`, `identifier_to_write_to` and their forms). It
    does not read the org chart's file, nor a file's tests, where a fake of an IO node looks an address up as
    the node does.

**What the ED's software still reads, as §3.4 decided:** a colleague's declared emails and phones, in the org
chart. They are shown where the structure allows it, tell whether a contact's new mail already copies the new
owner (read in the mail's own head), and tell whether to ask for the copy of point 10.

**The forward** (§7.2.5) was built with the message, in stage 3 (§11.3).

**The mail's text keeps its head (FINDINGS A-529, open: the operator's to decide).** The mail node writes the
mail's `From`, `To` and `Cc` lines ahead of its body, and this stage left them. §7.1.1 and §7.2.3 count on the
model reading an address in a message, and the ED's software reads those lines to tell whether a contact's new
mail already copies the new owner. So a line the model writes may hold an address it read there. What Fluxbee
writes holds none.

**Nothing stored changes shape,** so this stage deletes nothing on 8.x. A pass written before it carries the
contact's address under `ich`, which is no longer read.

**Limits:**

- A name may find someone the mailbox cannot write to, a person known by Slack alone: the node refuses, and
  the model is told the mailbox has no address of theirs. Before, such a person was left out without a word,
  so two people of one name, one of them without mail, now have to be told apart.
- Two people of one name with no place in the legal entity are told apart only by an address read in a
  message.
- Mail alone writes first, as before (§7.1.6).

**On 8.x, checked at 0.1.223 (2026-12-21, lab/DEPLOYMENTS.md):** Ana asks Laura Gate to write to Raul Rumbo, a
registered person: the software hands his ILK to the mail node, which finds his address, and the case holds him
by name. She asks her to write to an address written in her mail that nobody held: the node registers it on a
temporary ILK and the case names him by the address's part before the `@`. She asks her to write to Leo Lab, a
name two people hold: nothing is sent and Laura asks which one. An order from someone nobody knew is passed to
Laura Sur: the introduction goes with her in copy, named by ILK in the message SY.storage kept and written to
the address her node found; her case names the contact with no address, and she writes to him by the case's
person. The refusals `own_address`, `not_registered` and `invalid_cc`, and a pass to a person who is no ED, ran
in tests alone.

**What the gate showed that the stage does not settle:** the model still writes an address it read in a
message's text (FINDINGS A-529), and a pass's new owner wrote to its contact twice, once from the turn of the
introduction's copy (FINDINGS A-530, of the pass's own build).

## 12. Open

- **The frontdesk's circuit (FINDINGS A-517).** Its two ends are built: the policy sends a message whose ILK is
  temporary to SY.frontdesk.gov, and the frontdesk registers by command and by chat. But an ED's IO sends
  straight to its ED, so nothing that runs brings a person to that chat, and a stranger who writes to an ED stays
  temporary until Fluxbee Cloud or an operator registers them. The operator, 2026-12-19: *"otra cosa que queda
  para restituir, si es temporal no debería entrar al ED, para verlo"*. It is the last point, talked after the
  four stages. §8's rules stand either way; if a temporary never reaches an ED, an ED seldom keeps a temporary
  ILK, and §8's comparison is asked of it less often. **Talked and decided 2026-12-22**
  ([registration-by-capability-v1](registration-by-capability-v1.md)): the operator withdrew that phrase; a
  stranger is always attended by the ED, and passes to the frontdesk when a capability's action asks a
  registered person. So an ED does keep temporary ILKs, and §8's comparison is asked of it as often as before.
- **The system mailbox of every ED (FINDINGS A-516):** who makes the mailbox, its key straight into the vault,
  the address's form, an installation with no such server, and which mailbox writes first when an ED has two.
  The operator's idea to start from: made in `cd_deploy`, with the package.
- **A temporary ILK's name in identity.** §6.3 takes a writer's name from the message when identity has none.
  Whether identity keeps it is for the Slack IO's stage 2, which listed it. **Decided 2026-12-29**
  ([io-slack-v1](io/io-slack-v1.md) §9, point 3): identity keeps it. A temporary ILK is born with the name its
  medium shows, written once, for every IO; the registration replaces it. In writing first, a registered
  person's name wins over a contact's of the same name.

## 13. The record

The talk, point by point, with what was read in the code for each and the operator's words, is in
[FINDINGS](../lab/logbook/FINDINGS.md), A-515. The findings it holds or touches: A-511 (a contact who registers
leaves their cases behind), A-512 (an address that identity refuses, fixed in 0.1.219), A-513 (the skeleton
carries raw addresses), A-516, A-517 and A-518 (the docs' index).
