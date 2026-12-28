# The Digital Executive v1: layer 3, the legal entity's structure

> **Replaced in part (the operator's decisions of 2026-12-19; built in 0.1.220 to 0.1.223):** step 2's phones as channels,
> and step 3's contact named by name and ICH (A-497) and its copy as an address (`context.io.cc`). Declared
> phones are the person's identifiers; a pass's contact is an ILK and a name, and the copies name ILKs. See
> [the ICH and a person's identifiers](ich-and-identifiers-v1.md) §4, §7.2, §10 and §11.4.

**Status:** designed in the talk of 2026-12-12 (§0), reviewed by the operator the same day; built in the four steps
of §14, each on their OK, all live: step 1 in 0.1.211, step 2 in 0.1.212, step 3 in 0.1.213 and step 4 in 0.1.215
(2026-12-13). It rebuilds November's draft of the profile ([the ED's design](digital-executive-v1-design.md) §10;
notes §22–§24 of [the talk](digital-executive-v1.md)), which it replaces.

**How to read it:**

- **Decided:** the operator decided it in the talk. Each such point quotes them.
- **Proposed:** it follows from what was decided, and it waits for the operator's review.
- **Open:** to settle in the build.

**What it builds:** the order an ED works in. A legal entity (a company, in Cloud's words) states its positions, the
general responsibilities of each one, and who answers to whom. People and EDs fill those positions. Every ED knows
what it is responsible for, who handles everything else and who its boss is. So it can pass a problem to whoever
owns it, ask a colleague, or take a decision to its boss.

**Why:** the ED's tools were built one scenario at a time: write to someone new, write to someone of a case,
forward, attach. With no structure behind them they became side paths, and the order of a company could not hold.
The operator, 2026-12-12: *"estas herramientas que estamos armando atomicas terminan siendo caminos alternativos que
rompen esos esquemas"*. The structure comes before more tools between EDs and IOs.

---

## 0. Decided (the operator, 2026-12-12)

**The direction**, after A-489:

- An ED is responsible for a problem and for communicating it, with its capabilities behind it. Between well-run
  EDs nobody says "send the PDF": *"va a ser mas bien, 'resolve esta consulta, te derivo el problema'"*, and the
  responsible ED decides whether a PDF goes.
- *"el orden va a restringir opciones"*: rules of the order, not more options in the tools.
- *"todos tienen que saber quien es responsable de que y quien es mi jefe para saber a quien derivar el problema si
  no lo puedo resolver"*.
- *"no quiero hacer esto en etapas que no sirven. si el esquema requiere mas complejidad hablemos ya.. esta es la
  capa 3 del ED"*: the whole layer is designed now.

**The points**, each one decided in the talk:

1. **Only registered people belong:** *"Si los humanos no estan explicitamente registrados, no existen como
   responsables ni pertenecen a la empresa"*. A person who works there is registered with an email, and a mobile
   phone if they have one. An ED is there with its capabilities and its place.
2. **Every ED has a boss:** *"un ED sin jefe no existe, en el futuro sera OTRO ED.. ahora es humano"*.
3. **Deriving is lateral, by the matrix:** *"para derivar a un ED de ventas desde uno de soporte no se necesita hablar
   con el jefe… sino se rigidiza TODO"*. Only a decision with consequences goes to a boss.
4. **Each responsibility has an id, a text, one in charge and its limits** (what is decided alone, and who approves
   beyond). The general ones live in identity and everyone reads them. The particular ones are the capabilities',
   which only their ED reads.
5. **The company enters identity as a legal entity:** *"creo que esta entidad en identity nueva va a ser necesaria"*.
   Only its operational part: *"el master de la empresa es cloud, la info final la emite cloud y pone la parte
   operativa en fluxbee"*. Company and tenant are one to one. No relation between a person and the company exists
   outside the structure's document.
6. **Two ways to involve someone,** consulting and passing (§6).
7. **Between EDs of one legal entity, an internal path;** whatever touches people goes by IO; the model chooses the
   channel toward people. Members are EDs and humans, never agents: *"sin organigrama no hay porque ni como"*.
8. **The cut of a loop between EDs is a recipe for the model,** with a fuse: *"si al modelo se le da la receta del
   corte no veo porque no lo haga"*, then *"si, con fusible"*. (The fuse stopped cutting with FINDINGS A-550,
   2026-12-24: its count is a fact the model reads, §7.)
9. **Identity is the law of the structure:** *"identity es la fuente de verdad de este esquema rigido, la fuerza de
   esto vive en su estructura que debe estar bien armada y ser ley, no discutible"*. Whoever builds it builds it well.
10. **Now governs:** *"el ahora gobierna la desicion"*. No versions; old ones are only a log.
11. **An ED with no place** is like a mailbox that is degraded: *"podria crearse pero no se puede usar"*.
12. **The structure is public:** *"si alguien pregunta por esta info, esto es publico asi que el agente debe
    responder"*.
13. **The needs are the company's, before anyone fills them:** *"la necesidad es de la empresa, ahi se crean las
    reposabilidades, que haya alguien o no no cambia eso"*. Positions and the relations between them are formalized
    first: *"los porque surjen de la emprsa no del ED, humano, y se formalizan primero"*.
14. **The rules of relation are born with layer 2:** *"las reglas nacen con su capa2, ahi esta casi su personalidad de
    interrelacion"*. The fixed rules of detail of this design go there, and into identity's fixed rules.

---

## 1. The layers

| Layer | What it is | Where it lives today |
| --- | --- | --- |
| 1 | What the ED shows on the internet | the person document's `public` key, reserved and empty ([cloud asks](digital-executive-v1-cloud-asks.md) §4) |
| 2 | Who it is: its names, personality, settings, and how it relates: whether it answers, how it reacts to whom | identity's person document, and its conscious's definition from the native ED's package (`packaging/solutions/plain-ed/6.json`: role, handbooks, personality). Born with it; a version does not rewrite its personality (FINDINGS A-431) |
| 3 | What it does in a legal entity: its position, its responsibilities, its capabilities, whom it answers to | this design |
| 4 | The legal entity's operational practices | not designed (§13) |

Layer 3 is the only one with many sources and editors. §2 names each piece's.

---

## 2. Every piece: where it comes from, who writes it, where it lives

| Piece | Comes from | Written by | Lives in | Read by |
| --- | --- | --- | --- | --- |
| The legal entity (its operational part) | the company | a human, in Cloud | identity: an ILK of type `legal_entity` (§3) | everyone |
| Positions and whom each answers to | the company's needs | a human, in Cloud | identity: the legal entity's document | its member EDs; humans in Cloud |
| A position's general responsibilities, their limits and approvers | the company's needs | a human, in Cloud | the same document | its member EDs: the responsibilities of all; the limits only of its own (§8) |
| Who fills each position | the company hires | a human, in Cloud | the same document | everyone |
| A person who works there | their registration | a human, in Cloud (`register_human`, `update_person`) | identity: the person's ILK, a human | as today |
| An ED | Cloud's order | Cloud (`cd_deploy`), SY.deploy | identity: a person marked virtual; SY.deploy's record | as today |
| A capability's particular responsibilities: atomic, about a task's detail | the human who defines the capability | Archi, in the capability's package; at deploy, SY.deploy fills their limits from blanks | the package; deployed, the document of the capability's ILK | its ED only |
| The ED's tools | Fluxbee | developers, in code | the AI SDK and ai.generic | the model, which uses them as each case needs |
| The ED's rules of relation | Fluxbee | developers | layer 2: the native ED's package (§7) | the model |
| The structure's fixed rules | Fluxbee | developers | identity's checks on every write (§5) | identity |
| What the writer of a message is to the ED | computed | the software, each turn | nowhere: read from identity and the structure | the model |
| Cases, passes, consults, each matter's count of messages between EDs | the ED's work | the ED and its node | the ED's `cases.db` | the ED |

---

## 3. The legal entity

**Decided** (§0, points 5, 9, 10, 12):

- **A new type of ILK, `legal_entity`.** Identity's types are `human`, `agent` and `system` (`src/bin/sy_identity.rs`).
  An ILK is the actor, and a legal entity is one.
- **One per tenant.** Company and tenant are one to one, and the tenant stays what it is: who pays, a cost center
  (the decision of 2026-10-14). A node finds its legal entity from its own tenant.
- **Its operational part only:** its name, and the structure in its document. Contracts, billing and everything
  legal stay in Cloud, which is the company's master and writes the operational part into Fluxbee.
- **No relation between a person and the legal entity outside its document.** Who works there, and in what, is in
  the structure and nowhere else.
- **Now governs.** Each write changes one position, and identity keeps the whole. The SHM names the one in force;
  old files stay as a log.
- **Public:** an ED answers anyone who asks who handles what.

**Decided** in the review (the operator, 2026-12-12: *"si, coincido"*):

- **Its document's bound: 1 MiB,** thousands of positions. A person's document is at most 64 KiB
  (`PERSON_DOCUMENT_MAX_BYTES`). The hives receive it as a file, and the SHM holds only its hash (`document_hash`, the
  8 bytes each `IlkEntry` has).
- **Written position by position** (the operator, after reading the code: *"Ok B"*). A whole 1 MiB document fits no
  path a write takes today: Cloud's envelope stops at 64 KiB at the edge (`HTTP_ENVELOPE_INLINE_LIMIT_BYTES`,
  `src/bin/sy_edge.rs`), and a router frame at 128 KiB (`MAX_FRAME_SIZE`). So Cloud writes one position at a time,
  identity applies each change to the whole and checks the whole, and Cloud reads it back in pages. Assigning or
  removing an ED is one small write.
- **Identity checks one legal entity per tenant,** and refuses a second.

---

## 4. Positions, responsibilities and who fills them

**Decided** (§0, points 4, 13): the needs are the company's. Positions and their responsibilities exist whether
anyone fills them or not, and are formalized first.

**Decided** (the operator, 2026-12-12: *"si, los cinco puntos me cierran"*, with point 3 corrected), the structure's
shape:

- **A position:** an id, a name (*"Gerente comercial"*), the position it answers to, its general responsibilities,
  and who fills it, or nobody.
- **A general responsibility:** an id, a text, its limits (a text: what is decided alone) and the position that
  approves beyond them, by default the one above.
- **Who fills a position:** a registered person, a human with an email or an ED, never an agent; and which of their
  channels may be given to a contact (the work email, never a personal phone).
- **A person's boss:** whoever fills the nearest filled position above theirs.
- **A position with nobody:** its responsibilities stay. A problem passed to it goes to whoever fills the nearest
  filled position above.
- **One person in two positions,** a human or an ED: allowed, as in a small company. For an ED, that is the
  responsibility of whoever builds it and the legal entity: *"si no es capaz ira a su jefe asi hasta llegar al
  humano"*.
- **The particular responsibilities are not in it:** they are the capabilities' (§2), atomic and about a task's
  detail. The general ones are what a member needs to know what they own and where everything else goes.

**The example:**

| Position | Answers to | General responsibilities | Filled by |
| --- | --- | --- | --- |
| P1 General manager | nobody | R3 Direction | Marta (human) |
| P2 Sales manager | P1 | R4 Prices and discounts | Juan (human) |
| P3 Sales assistant | P2 | R1 Sales: clients, quotes, orders | Laura (ED) |
| P4 Logistics | P1 | R2 Deliveries and delivery notes | Carlos (human) |

Laura's capabilities `quotes` and `oeeasy-support` bring their particular responsibilities, read by her alone.
Laura's boss is Juan. A discount beyond R1's limits goes to P2, which approves.

---

## 5. The rules identity keeps

**Decided** (§0, point 9): the structure is law. Identity refuses a write whole when any rule fails, and says which.

**Decided** in the review (*"si, identity es la fuente de verdad de este esquema rigido"*), the rules:

- whoever fills a position is a registered person of the legal entity's tenant (a human with an email, or an ED),
  never an agent. This keeps the data consistent; a tenant still grants no permission;
- every ED's position has a filled position above it;
- the positions' relations hold no cycle;
- every responsibility and position has an id of its own, and every approver is a position of the structure.

**Decided** (§0, points 10, 11, and the operator after the review, 2026-12-12: *"poder borrar un ED de un cargo,
creo que es mas simple asi"*), and how:

- **A position whose holder is gone reads as vacant.** An ED removed (to stop its cost, for one), or a person
  deleted, leaves their position with nobody: its responsibilities stay, and a problem for it goes to the nearest
  filled position above (§4). Nothing refuses the removal, and nothing writes the structure for Cloud: identity reads
  a holder that no longer exists as nobody, and Cloud names a new one, or leaves it vacant, when it writes the
  structure again. The turn and `org_chart` show the position vacant.
- **An ED left with no filled position above** (its boss deleted, and nobody up the chain) reads as having no place
  until Cloud writes the structure again.
- **An ED with no position** exists and answers, but cannot pass or consult another ED: the internal path is for
  members only. Cloud places it right after its birth. Until then a decision beyond its limits goes to whoever is
  at the top of the structure, by mail (`case_write` by their name): a last resort, not the normal way (decided
  2026-12-27, FINDINGS A-551; §7).

---

## 6. How people and EDs relate

**Decided** (§0, points 3, 6, 7): what the ED does depends on who asks.

| Who asks | What the request is | Example |
| --- | --- | --- |
| A contact (a client, a supplier) | A service. The ED serves it if it is its own, and passes it if not. | *"decile a Carlos que me haga un descuento"* is no order: it is a request for a discount, which goes to whoever owns prices. |
| A colleague (a member, human or ED) | A problem passed, or a consult. If it is the ED's, it takes it. | The support ED: *"este cliente quiere comprar"*. |
| Its boss (the chain above) | Work assigned, and the decisions. | Juan: *"ocupate de este cliente"*. |
| A decision with consequences | Taken only by whoever owns that responsibility, within its limits; beyond them, the approver. | A 15% discount, a refund, a date promised. |

**Two ways to involve someone:**

- **Consult:** the problem stays the ED's, and so does the contact. It is private between two: *"yo te pido resolve
  esto, si ese problema require que vos hables con un tercero.. problema tuyo… no me hables de un tercero"*. Today's
  cases already work so.
- **Pass:** the problem goes to its owner, by the matrix, and the contact talks with the new owner from then on. *"el
  que derivo sale, solo si laura le vuelve con el tema o el interlocutor le vuelve con un comentario de laura"*. No
  intermediaries.
- **Escalating** is consulting the approver or the boss, who decides, and the ED tells it; it is a pass when the boss
  takes the problem.

**A pass:**

- **The contact is introduced, never switched in silence.** On mail, the ED answers in the contact's thread with the
  new owner in copy: *"lo del email para poner en CC es necesario"*. On messages, never a group: *"mandarle un mensaje
  a uno, y a otro y que el responsable se contacte directo con el cliente explicando el caso"*.
- **The history goes with it:** whoever answers the contact must know what was said. An ED's memory is per
  conversation, so the pass carries the conversation's history, the contact, the first message with its files and
  the case's references ([the cases](digital-executive-v1-cases.md) §4).
- **Only to whoever owns that responsibility** in the structure.

**Channels:** toward people, the model chooses: *"una comunicacion casual puede ir por chat Slack, algo mas formal pro
email, eso lo sabe solo el modelo"*, one or more (a quote may go by two).

**Between EDs:**

- **Of one legal entity:** by Fluxbee's internal path, where the conscious's request to a capability already goes.
  Only members use it, checked against the structure.
- **Of another legal entity:** strangers, contacts and nothing more, by their channels.

---

## 7. The ED's rules of relation (layer 2)

**Decided** (§0, points 8, 14):

- **The recipe, for a message from another ED:**
  - focus on its role and its capability;
  - no formalities, no social talk;
  - explain only its own part, and write nothing more once that part is done;
  - leave another ED's thank-you unanswered;
  - never send a problem back to whoever passed it: look up the owner in the structure, and if it is the ED's, solve
    it or escalate to its boss.
- **It lives in layer 2:** the native ED's package, its conscious's role and handbook
  (`packaging/solutions/plain-ed/6.json`, whose first handbook holds *"never pass on what one person told you
  to another"*). It is the same for every ED, and a new version of the package brings it to all.
- **Why it can work:** on 0.1.198 two EDs thanked each other three times each in 27 s; from 0.1.199, with
  `no_answer`'s card, one thanked once and the other left it unanswered (FINDINGS A-477, A-457).
- **The fuse** is the software's: each ED counts the messages between EDs of each root in its `cases.db`. Past a
  bound that never trips in normal work (20, decided with §4's points), a send is refused with *"escalate to your
  boss"*, and the log keeps it. The internal path has no mail bound (5 answers in 10 minutes,
  `nodes/io/email/src/notice.rs`), and two models with no brake spend hundreds of turns in minutes.
  (That mail bound is gone since 0.1.229, FINDINGS A-549.)
- **The fuse stopped cutting (FINDINGS A-550, talked 2026-12-24).** The operator: *"funcionaría mejor algo así que
  estamos haciendo ahora"*, then *"Si, vamos con a escalando si es necesario"*. Read in the code that day, it cut
  on three paths and told the model on one alone: an answer run and not sent, and a message taken and never run,
  left only a WARN. What it is now:
  - **The count stays each ED's own,** per matter (a root), sent and taken together, with the time of the matter's
    first message (`between_eds_count` in its `cases.db`, shape 4; the old `case_fuse` is dropped, nothing
    migrated). It lives while the matter moves: 30 days with no message between EDs on it delete it. It bounds
    nothing.
  - **The model reads it as a fact,** from the matter's 6th message (`MATTER_COUNT_SHOWN_FROM`): *"8 messages
    between EDs on this matter since 2026-12-22 14:05 UTC"*. In a turn born of another ED's message it is in ONE
    paragraph with the conversation's pace and who writes, after the recent turns (`exchange_prompt_block`); in a
    turn where the ED writes on its own (an alarm's, a person's), in the result of the cases tool that sent. *"no
    quiero duplicar datos y tampoco complicar la lectura de los mensajes, tantas secciones en un mensaje pueden
    complicar al agente"*.
  - **The fact alone, no word of what to do:** *"una capa no se mete con la otra... nada de opiniones ni
    comentarios en el mensaje"*. Stopping is `no_answer`'s card's; going on needs no text.
  - **Someone in the structure closes every decision:** *"en una empresa no existe el, no resuelvo y tampoco
    existe el no tengo a quien derivar... siempre hay un jefe, a no ser que llegues al maximo de la estructura y
    el deberia tomar la desicion"*. Stopping an exchange does not close its matter: a matter still open that the
    ED cannot move goes up to its boss, who decides, and an alarm to try again is no decision. The block of the
    ED's place says it next to its boss's name; an ED with nobody filled above reads that it decides (it read
    *"tell the person you cannot decide it"* before).
  - **What stays as it was:** identity's `ED_WITHOUT_BOSS` (§5), so an ED never holds the top when the structure
    is written (a human at the top is Cloud's to validate; lifting the rule waits for the operator's word);
    vacant positions, walked past since step 2 (the boss is the nearest filled position above); the ED's package.
- **What the gate of A-550 brought (decided 2026-12-27; FINDINGS A-554, A-551).** The ED's place and its
  capabilities' block say who decides, and none of their texts ends in *"you cannot decide it"*:
  - **What is its own, the ED decides (A-554):** *"la ED decide lo suyo dentro de sus límites"*. An ED with a boss
    reads, next to its boss's name, that what falls in its responsibilities and within their limits it decides
    alone, with what it has. Only what passes its limits, or what it cannot move, goes up. In the gate every ED
    took a clash between two responsibilities to its boss at once, with the facts and options, and decided
    nothing.
  - **Three states of an ED with nobody to take a decision to (A-551):**

    | The ED | What passes its limits |
    |---|---|
    | In the structure, nobody filled above it | it decides (0.1.230) |
    | No position, in a tenant with a legal entity | whoever is at the top of the structure, by mail; with nobody filling the top, it decides. *"coincido con esta salida de maxima pero no deberia ser lo normal"* |
    | In a tenant with no legal entity | it decides. Cloud also validates that an ED's tenant has one: this is what the ED reads if it has none |

    While the structure is not read in a turn (it has not reached the hive, or identity cannot be read) a boss
    exists and is not named: the capabilities' block keeps *"your boss approves: ask them"*.
  - **Where the line is drawn:** a fixed text of the ED says only what any person would do. A company's way of
    operating is layer 4's (§13), not opened.

---

## 8. What the ED sees and does

**Decided** (point 8 of the talk), each piece's place proposed:

**In each turn,** written by the software:

1. **Its place:** its legal entity, its position, its boss, its general responsibilities with their limits and
   approvers, and its capabilities' particular responsibilities, beside the capabilities' block it sees today.
2. **What the writer is to it:** a contact, a member with their position, its boss, someone it is the boss of, an ED
   of its legal entity, or someone of another. The software knows it from the structure; the model decides with §6.
3. **The recipe,** when the writer is an ED.

**Its tools:**

| Tool | New or changed | What it does |
| --- | --- | --- |
| `org_chart` | new, reads | Who handles what, by a text about the matter or by a name: the responsibilities that match, with their id, text, owner, whether an ED or a human, the position, and the channels that may be given to a contact. Never another's limits. |
| `case_pass` | new | Passes a case's problem: whom (a responsibility or a member), what they need, the contact's introduction, the channels. To an ED by the internal path, to a human by the channel chosen, both with the history; the introduction to the contact, on mail with the new owner in copy; the case closes as passed, and a contact who writes again is sent on to the new owner. Refused when the target is not in the structure, does not own that responsibility, or the ED has no place. |
| `case_write`, `case_tell` | changed | Consult and escalate: `to` takes a member or a responsibility's id; to an ED it goes by the internal path; to a person the model names one or more of their channels. |
| `ask_capability` | changed | Its result may bring files, which join the turn's files ([files](digital-executive-v1-files.md) §2), and the ED decides whether they go. |
| `no_answer` | changed | Also for another ED's message. Today only a person's message through an IO (`crates/fluxbee_ai_sdk/src/no_answer.rs`). |

**The receiving ED:** a pass or a consult from another ED is a turn: what it is, who sends it and their position, the
problem, the history for a pass, and the case's references. It opens its case with `case_open`, which takes its parent
from them ([the cases](digital-executive-v1-cases.md) §4.3).

**Open:** the tool catalog's bound (A-404, 78,643 bytes) has some 5 KB left. Two tools and their inputs need more:
part of the cards' text moves to the turn's recipe, and the bound is Fluxbee's own, to review in the build.

---

## 9. Cloud's contract

**Decided** (§0, point 5): Cloud is the only writer of the legal entity.

**Decided** in the review (*"lo demas concuerdo, nuevas funciones"*), three new operations through SY.cloud and
SY.admin, as `set_ed_settings` goes today:

| Operation | What it does |
| --- | --- |
| `set_legal_entity` | Its name. The first one creates the tenant's `legal_entity` ILK. |
| `set_position` | One position, whole: created or replaced. Identity applies it to the whole and refuses it, with each failed rule, when §5 fails. |
| `remove_position` | One position. |
| `get_legal_entity` | The one in force: its name and its positions, in pages. |
| `update_person` | Changes a registered person's informative data: name and phone. Never the email: it is the key of the person's account (the operator: *"nunca podes cambiar el email principal… todo es info editable menos el key email"*). A second email and several phones are for later. Today `register_human` stores a person once and nothing changes it after. Several phones came in step 2 (`phones`), other emails in 0.1.217 (`emails`, FINDINGS A-503). |

**The order of a company's set-up:** register its people (`register_human`); name the legal entity; write its
positions, from the top down; deploy an ED (`cd_deploy`); write its position again with the ED in it. The operator
and Archi read the legal entity; they never write it, or Fluxbee's copy would say something else than Cloud.

---

## 10. What it changes

| Where | What |
| --- | --- |
| identity | the `legal_entity` type, in the SHM's three copies (`src/shm/mod.rs`, the Rust SDK's `identity.rs`, the Go SDK's `identity_shm.go`), with no change of layout; a document for a legal entity (1 MiB) and for a capability's ILK, where today only a person has one; the rules of §5; a holder that no longer exists, read as nobody |
| SY.cloud, SY.admin | `set_legal_entity`, `set_position`, `remove_position`, `get_legal_entity`, `update_person` |
| SY.deploy | a capability's particular responsibilities written at deploy |
| Archi | a capability's package declares its particular responsibilities, their limits as blanks |
| the AI SDK, ai.generic | the turn's blocks (§8); `org_chart` and `case_pass`; `case_write` and `case_tell` with members and channels; the internal path between EDs; `no_answer` for EDs; the fuse; a capability's files |
| the native ED's package | the recipe, in its conscious's role and handbook (§7) |
| io.email.imap | a mail with copies (`case_write` has no copy today) |
| the ED's design §10 | replaced by this design; the 8 bytes it reserved now hold the person document's hash |

---

## 11. The gaps it closes

Listed in the talk, so the north is not lost:

1. **A tool to read people:** `org_chart` and the turn's place (§8).
2. **A person's data, changed after the registration:** `update_person` (§9).
3. **Passing between EDs:** the internal path, the cases' references, the recipe and the fuse (§6, §7).
4. **A capability that returns a file:** `ask_capability`'s files (§8).
5. **Introducing someone, with a copy:** `case_pass` and mail's copies (§6, §8).

---

## 12. Open, for the build

- The tool catalog's bound (§8).
- The recipe's exact words, and the turn blocks' size.
- What the receiving ED sees, in detail, once it runs: *"esto no es simple y no quiero entrar en casos"*.

---

## 13. Not now

**Layer 4, the operational practices** (the operator, 2026-12-12, not opened). An ED's capability creates them
through a circuit with a human; they close the company's rules, and the rules adapt as the company lives and its
members decide. They are kept on the legal entity. Every legal entity would have an ED for continuous improvement
and operational practices. The details for resolving a task also live there, beside the capabilities.

**2026-12-27, still not opened** (the operator, in the talk of FINDINGS A-553, where an ED's native rules came
near it): *"no se si centralizarlo o no"*. What they see coming: each capability with its fixed, known rules and
a mechanism to ask a human referent, the one who knows how the company operates; what that person answers,
whether it is a must or a casual word, is kept in that capability's operational practices, so the EDs get their
rules made to measure as each company makes its way of operating explicit. *"todo un tema que no pense ni
hablamos todavia, y no quiero levantarlo ahora."* Until then, the limit for the native ED: its fixed texts reach
*"lo operativo logico que cuaquier humano haria"* and impose no rule that may be a company's operational
practice.

**2026-12-28, named as a review** (the operator, after the gates of 0.1.230 to 0.1.232): how an ED decides,
escalates and hands a matter on takes fixed rules and general mechanisms, a general review of hierarchies,
responsibilities and capabilities with the operating practices in it, and not one more test or sentence. What
it starts from is in lab/logbook/FINDINGS.md, A-557. Not opened; nothing of it is built until the operator
opens it.

---

## 14. How it is built

**The method,** as every change: each step on its own branch, compiled and tested by GitHub's CI, never on the Mac;
one release; its gate on 8.x, with its times measured, the standing ED before, during and after the deploy, and the
smoke. Each step leaves something working that the next one uses; none is thrown away. The steps go in order, each
on the operator's OK.

**Why this order:** the structure is law (§0, point 9), so it comes first; an ED reads the structure before it acts
on it; the capabilities' particular responsibilities come last, because the general level is enough to know where a
problem goes, and the cards refine the ED's own limits.

**Cloud's screen** is the Cloud team's: the contract is written in step 1 so they can build it meanwhile. The gates
use Cloud's door, as the gates of `cd_*` did.

### Step 1: the law, in identity and Cloud's contract (A-490)

- **identity:** the `legal_entity` type (code 3 of the SHM's `ilk_type`, beside human 0, agent 1 and system 2, in the
  three copies, with no change of layout); its document, the structure, with its 1 MiB bound, changed one position
  at a time and checked whole against §5's rules on every change; one per tenant; the one in force governs; a holder
  that no longer exists, read as nobody; `update_person`, name and phone only. Reading an ILK no longer carries a
  legal entity's document inline, and the full sync's chunks are bounded by bytes, not only by items, so a 1 MiB
  document never makes a line too large.
- **SY.admin and SY.cloud:** the five operations of the contract below, in the list of Cloud's actions;
  their contract in [the Cloud API](io-cloud-api.md).
- **Its gate:** through Cloud's door, a legal entity for the test tenant, with the lab's people and the test EDs:
  written position by position and read back in pages; each refusal below provoked once and refused with its
  reason; a person's phone changed, and its email refused; a throwaway ED placed, then removed, and its position
  read as vacant; the document on worker1, and how long it takes to get there; a structure near 1 MiB written and
  read, to measure it.
- **It leaves:** the structure in identity, written by Cloud. No ED uses it yet.
- **Live in 0.1.211** (2026-12-12), its gate passed in the test tenant (lab/DEPLOYMENTS.md 0.1.211). Measured: a
  position's write takes 0.6 s through Cloud's door, 1.0-1.3 s near the 1 MiB bound; worker1 holds a write's file
  12.4 s after it; the whole structure near the bound is read in 21 pages, about 21 s.

### Step 1's contract

**Decided** (the operator, 2026-12-12: *"1. SI, 2. si, concuerdo. 3. ok, nombre, apellido, email, nace una vez. lo
demas me cierra"*): one holder per position; a position others answer to is not removed until they are moved; an
ED's name, surname and email are born once.

Every operation goes through Cloud's door with the claimed tenant, as every Cloud operation does; no operation names
a tenant of its own.

**`set_legal_entity`:** `{"name": "Papeles del Sur S.A."}`. The legal entity's ILK is fixed by its tenant, so a second
call renames it and never makes a second one. Answers `{"legal_entity": "ilk:…", "name": …, "created": true|false}`.

**`set_position`:** one position, whole:

```json
{
  "position": {
    "id": "sales-assistant",
    "name": "Sales assistant",
    "reports_to": "sales-manager",
    "holder": {"ilk": "ilk:2b7c…", "contact_channels": ["email"]},
    "responsibilities": [
      {
        "id": "sales",
        "text": "Sales: clients, quotes and orders",
        "limits": "Discounts up to 5%; delivery dates within the stock",
        "approver": null
      }
    ]
  }
}
```

- `id`: Cloud's own, lower case letters, digits and hyphens, at most 64; it names the position in every other write.
- `reports_to`: a position's id, or `null` for a top.
- `holder`: one person or `null`. A person may hold several positions; a position has one holder at most, so every
  responsibility has one owner. `contact_channels`: which of the holder's channels may be given to a contact, of
  `email` and `phone`.
- `responsibilities`: each with an id unique in the legal entity, a text, its limits, and its approver: a position's
  id, or `null` for the position above.
- Answers `{"position": "sales-assistant", "created": true|false}`.

**`remove_position`:** `{"id": "sales-assistant"}`.

**`get_legal_entity`:** `{"cursor": …}`, optional. Answers the name and a page of positions, and the cursor of the
next page. A holder that no longer exists reads `"holder": null, "holder_gone": "ilk:…"`.

**`update_person`:** `{"ilk_id": "ilk:…", "display_name": …, "phone": …}`, either or both. A registered human of the
tenant; never an ED, whose name, surname and email are born once (layer 2); never the email. From step 2 it takes
`phones`, a list, in place of `phone`, and each phone is a channel of the person in identity's SHM (step 2's
contract, point 1).

**The refusals** (each with what failed):

| `error_code` | When |
| --- | --- |
| `LEGAL_ENTITY_NOT_FOUND` | a position written before the legal entity is named |
| `INVALID_POSITION` | a field missing or out of its form |
| `REPORTS_TO_UNKNOWN` | `reports_to` names no position |
| `REPORTS_IN_A_CYCLE` | the change would make a position answer to itself |
| `HOLDER_NOT_A_MEMBER` | the holder is no registered person of the tenant: unknown, deleted, an agent, another tenant's, or a human with no email |
| `ED_WITHOUT_BOSS` | an ED holder with no filled position above it: the written position's, or one the change leaves without the boss it had (one left so by a deletion does not stop other writes) |
| `RESPONSIBILITY_ID_TAKEN` | a responsibility's id another position has |
| `APPROVER_UNKNOWN` | the approver names no position |
| `POSITION_NOT_FOUND` | `remove_position` of a position that does not exist |
| `POSITION_HAS_REPORTS` | removing a position others answer to, or that approves for others: they are moved first |
| `LEGAL_ENTITY_TOO_LARGE` | the whole would pass 1 MiB |
| `PERSON_IS_AN_ED` | `update_person` of an ED |

**Where it lives:** the legal entity's ILK record in identity's database, its document the whole structure; the file
`legal-<uuid>_<hash16>.json` in the people folder, which identity writes on every change and the workers receive; its
hash in the SHM. Reading an ILK never carries the document inline.

### Step 2: the ED reads its place (A-491)

- **The AI SDK and ai.generic:** the turn's place (§8), read from its legal entity's document and kept until its hash
  moves; what the writer is to it; `org_chart`; an ED with no place, told so in its turn.
- **Its gate:** a placed ED tells a contact who handles what, never a limit; knows its boss; takes a decision beyond
  its limits to whoever approves, with the case tools it has; tells a contact who owns what is not its own; an ED
  with no place cannot act as a member.
- **It leaves:** EDs that know the structure and escalate to people.
- **Live in 0.1.212** (2026-12-13), its gate passed in the test tenant, but for one answer (lab/DEPLOYMENTS.md
  0.1.212). Measured: Laura Sur answered each contact in 13-18 s; the approver had her mail 3 s after the contact had
  her answer; a person's phones are written in 0.6-0.8 s through Cloud's door and held by worker1's identity 1.5 s
  later. The answer that failed: a registration with a phone another person holds is refused, but Cloud reads
  `register_failed`, a final code with no reason, where this contract says `ADDRESS_TAKEN` (FINDINGS A-495).

### Step 2's contract

**Decided** (the operator, 2026-12-12: *"si a todo"*). Point 1 was changed to their idea, *"los canales de
comunicacion no seran necesarios en la SHM de identity? … van a ser bastante consultados"*: the phone becomes a channel
in identity's SHM, and the legal entity's file stays as Cloud wrote it (point 1 below).

**Read in the code first**, the facts it stands on:

- **The conscious already polls its hive's identity SHM, every 10 s** (`refresh_cognitive_definition`,
  `nodes/ai/ai-generic/src/bin/ai_node_runner.rs`). It finds its own ILK and the person it speaks as, and reads that
  person's document from the people folder. It keeps the last document read while a new one has not reached the hive
  (A-338). The legal entity is read the same way:
  - its ILK is `legal_entity_ilk_id(<the node's tenant>)`;
  - its hash is in the SHM;
  - its file is `legal-<uuid>_<hash16>.json`, at most 1 MiB, parsed once for each hash.
- **Each turn already carries blocks ahead of the message.** In order: MEMORY.md with the cases, a notice, the
  capabilities (`capabilities_prompt_block`, bound 8 KiB), the memory package, the trace, the WF's block and a
  capability's result. Then the line *"Current user message, from …"*, with the writer's name and kind from the SHM
  (`current_message_label`).
- **The ED already writes to a registered person by name.** `case_write`'s `to` looks the name up among the people of
  its tenant, and the mail goes to their Cloud login (`crates/fluxbee_ai_sdk/src/write_first.rs`). So escalating to a
  boss needs no new tool in this step: the ED only needs to know who the boss is.
- **A member's mail reaches the ED as that member.** Identity finds the writer of an arrival from their login's address
  (`person_address`, `crates/fluxbee_sdk/src/identity.rs`).
- **A holder's phone is on no hive.** A person's email is in the SHM, as the address of their `cloud` channel. Their
  phone is only in identity's database (`identification.phone`, written by `update_person`). No file and no SHM entry
  carries it, so an ED on a worker cannot read it.
- **The tool catalog has about 5 KB left:** 73,465 bytes of the 78,643 that CI allows (80 % of 96 KiB, A-404).
  `org_chart` takes about 2 KB of it. Step 3's tools will need the bound reviewed (§8).

**The decisions:**

1. **A person's phones are channels, in identity's SHM, beside their email.** The SHM's channel entries already carry
   a type and an address (`IchEntry`, `src/shm/mod.rs`), so its layout does not change. Any node reads a person's
   emails and phones where it reads everything else of identity, and the legal entity's file stays the structure as
   Cloud wrote it: a phone changed does not rewrite a 1 MiB file and send it to every hive. A person may have more
   than one of each (the operator, 2026-12-12: *"considera que puede haber mas de 1 email y mas de 1 telefono"*), and
   channels hold that as they are: several of one type.
   - **A phone** is a channel `phone` of the person, in their tenant's scope. It is written as its digits, with the
     `+` when it starts with one, 6 to 15 digits; spaces, dots, hyphens and brackets are dropped, and anything else is
     refused. So one number is one key, and identity's channels are unique by type, address and scope: a number
     another person of the tenant holds is refused (`ADDRESS_TAKEN`), because one number names one person, as a
     WhatsApp IO will need.
   - **Who writes them,** the operator's choice (2026-12-12): every writer of a phone, so it lives in one place.
     - `update_person` takes `phones`, the person's whole list, at most 5; `[]` removes them all. It replaces step 1's
       `phone`.
     - The registration (`register_human`'s `phone`, the frontdesk's): its phone becomes a channel of the person when
       they do not hold it yet; a registration never removes one. A phone that is not a number, or another person's,
       refuses the registration with its reason.
   - **`identification.phone` goes:** no copy stays (pre-beta: no legacy). On 8.x only the gate's Carlos Medina has
     one; the gate writes it again.
   - **More emails:** the login (`cloud`) stays the key of the account and never changes. Another email will be a
     channel `email` of the tenant's scope, the kind an IO's arrival makes. It is not written in this step, because it
     meets the merge with contacts who wrote first.
     - **Written in 0.1.217** (FINDINGS A-503, the operator's OK of 2026-12-14): `update_person` takes `emails`, the
       person's other emails, the whole list, at most 5; `[]` removes them all. Each is a channel `email` in the
       tenant's scope, where identity's provision finds it (stage 4's §1.3, its third step), so a mail from it reaches
       the ED as the person. Never the account's email, the login or the vouched one (`INVALID_REQUEST`); never
       another person's login, a signup still pending included, another person's email of the tenant or an ED's
       address (`ADDRESS_TAKEN`). A contact who wrote first from it, a temporary person, merges into the person as a
       registration merges one, and the answer names it (`merged_from`). `org_chart` gives the other emails after
       the login when the position allows `email`; the ED still writes to a person by name at their login, and to
       another of their emails only when it names the address.
   - **`org_chart`** gives a holder's emails (the login) and phones from the SHM, as lists, each kind only when
     `contact_channels` allows it.
2. **The turn shows the ED's place, not the whole structure.** The place is:
   - the legal entity's name;
   - its positions, with their responsibilities, their limits, and who approves beyond them (a position, and who fills
     it);
   - its boss, and the chain above;
   - the people it is the boss of.

   The rest it reads with `org_chart`. The block always stays small: a structure of thousands of positions does not fit
   a turn.
3. **A tenant with no legal entity: no block.** Its EDs work as today. Where the legal entity exists and the ED holds
   no position, the block says so: the ED answers as always, has no boss and no responsibilities of its own, and tells
   who handles what with `org_chart`. It names who is at the top of the structure, who takes a decision beyond the
   ED's limits (§7, FINDINGS A-551).
4. **What the writer is,** in the *"Current user message, from …"* line, from the structure. One of:
   - *"your boss (Ventas)"*;
   - *"above you in your chain (Dirección)"*;
   - *"you are their boss (Asistente de ventas)"*;
   - *"a member of Papeles del Sur S.A. (Compras)"*;
   - *"an ED of Papeles del Sur S.A. (Asistente de compras)"*;
   - *"a contact: not in the structure"*.

   Someone in two positions is named with both. A node (a WF, a capability) is named as today.
5. **`org_chart`.**
   - Its input: `query`, optional. Words matched, case and accents aside, against positions' names, responsibilities'
     texts and holders' names; any word matches. With no `query`, every position. A `cursor` for the next page; a page
     is about 6 KB.
   - Each position it gives: its id, its name, the position above, its responsibilities (id and text), and its holder.
     The holder comes with their name, whether an ED or a person, and the channels allowed for a contact. A vacant
     position says whose holder its problems go to.
   - It never gives another position's limits or approvers. The ED's own are already in its turn.
   - Its refusals: `no_legal_entity`, and `not_on_this_hive_yet`, while the first file has not arrived.
6. **Freshness.** A change governs on the ED's hive from when its file arrives: on worker1, some 12 s after the write
   (0.1.211). Until then the ED keeps the last one read.

**Its gate,** in the test tenant, with the structure step 1 left there:

- Laura Sur fills `asistente-ventas`, under Diego Paz.
  - A contact asks who handles deliveries, and Laura answers with the owner and their allowed channels, never a limit.
  - A contact asks for a discount beyond her limits. Laura writes to whoever approves (`case_write` by name) and tells
    the contact.
  - Asked who her boss is, she names Diego. Marta's mail reaches her as from above her in her chain.
- Pedro, the standing ED, holds no position, and says so.
- A person's phones: two written by `update_person`, read in the SHM of worker1 as their channels, and given to a
  contact only where `contact_channels` allows it. A number another person holds is refused, and so is one that is no
  number. A registration with a phone leaves it as a channel.
- What the gate needs: the people's mailboxes on the lab's mail server, which stay.

### Step 3: the movements (A-492)

- **The AI SDK:** `case_pass`; `case_write` and `case_tell` with members, responsibilities and channels; the internal
  path between EDs, for a pass and a consult, with the history and the case's references; `no_answer` for an ED's
  message; the fuse.
- **The native ED's package,** its next version: the recipe (§7).
- **io.email.imap:** a mail with copies, for a pass's introduction.
- **Read in the code first:** how a message goes between two consciouses, through the router and the user policy, as
  the conscious's request to a capability goes.
- **One release, or two** when the IO's copies are ready first: different binaries, a gate each.
- **Its gate,** with two test EDs of one legal entity:
  - a client's mail to the support ED, passed to the sales ED: the introduction in copy, the client answers the
    sales ED, the support ED is out; the client writes to the old thread, and it reaches the new owner;
  - a consult between two EDs, private;
  - a pass to a person, by mail;
  - the recipe holding: no thanks back and forth, nothing sent back to who passed it;
  - the fuse, by tests, and the counts watched live.
- **It leaves:** problems that flow between EDs and people as the structure says.
- **Live in 0.1.213** (2026-12-13), its gate passed in the test tenant (lab/DEPLOYMENTS.md 0.1.213). Measured: the
  passing ED introduced the new owner in copy within 4-5 s of the contact's mail, and the new owner's conscious took
  the case 2 s later; the new owner answered the contact's reply to both in 5 s while the passing ED wrote nothing; a
  forged message was dropped at the screen; four minutes after it all, the fuse stood at 2 per matter. Found: a
  pass's mail to a person names its contact by ILK and carries the message twice (FINDINGS A-497). Built with it: an
  ED that holds no position writes by no internal path and passes nothing, since the other ED's screen takes only a
  member's messages.
- **A-497 fixed, live in 0.1.214** (2026-12-13; lab/DEPLOYMENTS.md 0.1.214): a pass names its contact by name and
  ICH, never by ILK, and carries the message answered once. Its gate found that a case passed already, passed again
  from a turn outside its contact's conversation, sends nothing of the new message, while the contact gets two mails
  (FINDINGS A-498, fixed with step 4 in 0.1.215).

### Step 3's contract

**Decided** (the operator, 2026-12-13: *"si a todo"*). §6 and §7 decided what a pass, a consult and the recipe are;
this says how they are built. The four questions it asked were answered as proposed (marked **Decided**).

**Read in the code first**, the facts it stands on:

- **A conscious already sends to another node and gets a later answer:** `ask_capability` sends a `system` request to
  the capability's door by name (`CapabilityDirectory`, crates/fluxbee_ai_sdk/src/capabilities.rs), and a `pending`
  result comes back later as a `user` message with `meta.context.capability_result`. The router lets any node send to
  another by name; the receiver checks who sent it (the WF door checks the sender is its ED's conscious).
- **An ED's conscious is found in identity's SHM** as its capabilities are (`capabilities_of`): the agent ILK whose
  `work_role` is `conscious` and whose `works_for` is the ED, with its node name in `handler_node`.
- **Nothing goes between two consciouses today.** `case_write` to an ED goes by mail (its address), and an answer to a
  node's message goes back to that node: two consciouses would answer each other forever, because `no_answer` takes
  every message not from an IO as one somebody waits on (`TurnAnswer::of_turn`, no_answer.rs).
- **A case holds only an IO's conversations** (`turn_case`), and no case reference travels yet: the cases plan's step 3
  (`meta.context.case`, the `X-Fluxbee-Case` header) was never built.
- **A mail the ED is only copied on runs, but its answer is never sent** (a `copy` notice, runtime.rs): the ED notes
  it and stays silent. io.email.imap writes no `Cc` of its own; an answer replays the copies the mail came with.
- **A message's writer is the node** (`stamp_reply`: the conscious's agent ILK), and its `src_ilk` the ED it speaks
  as. Over mail the receiving IO maps the address to the ED; over an internal message the writer reads as an agent.
- **plain-ed 5** held the conscious's role and handbook (packaging/solutions/plain-ed/5.json; 6.json from 0.1.213); a new version reaches
  running EDs by `cd_upgrade`.

**What it builds, point by point:**

1. **The internal path.** A message between two EDs of one legal entity goes from one conscious to the other's,
   unicast by node name, as a `user` message, so it is part of the conversation's memory. Its thread is the case's
   that started it (`thread:case:<that case's ref>`), and it carries `meta.context.case = {ref, root}` (the cases'
   §4.2) and `meta.context.between_eds = {kind: "consult" | "pass" | "answer"}`.
   - **The receiver checks the sender:** its node is the conscious of an ED who holds a position in the receiver's
     legal entity, read from the SHM and the structure the ED already holds. Anything else is dropped, with a WARN.
   - **Its writer is the ED,** not the node, so the relation line (step 2) reads it as a colleague.
   - **A case holds that conversation too,** as one of an ED, beside the IO's.
2. **A consult:** `case_write` to an ED of the legal entity goes by the internal path; to a person, by mail as today.
   The answer comes back in the same thread, into the asker's case. The consulted ED opens its own case with the
   asker's as its parent. The contact never hears of it.
3. **`no_answer` for an ED's message:** a message by the internal path may be left unanswered (a thank-you, a part
   already done), as a person's may.
4. **A pass, `case_pass {case, to, why}`:** `to` is a member, by name, who owns the problem by the structure.
   - **Refused:** to itself, to a non-member, to an agent, to whoever passed it this case (*"never send a problem back
     to whoever passed it"*), and on a case with no contact.
   - **To an ED:** a `pass` message by the internal path, with the case's `what`, its log, the conversation's history
     (its last 20 turns, as the memory package carries them), the contact (name, person ILK, channel, ICH), the
     first message's files, and the references. The new owner opens its own case for the contact, with this one as its
     parent.
   - **To a person:** a mail with the same history, and the conversation's first message forwarded with its files.
   - **The introduction,** by the conversation's channel: on mail, the ED answers the contact in their thread with the
     new owner in `Cc` (§6); on a channel of messages, one message to the contact and the new owner writes to them.
   - **The passing ED's case closes,** as passed to the new owner (`passed_to`, its log says so).
5. **The new owner answers the contact.** **Decided (1):** the contact answers the introduction to all, so the new
   owner, an ED, receives it in copy, and a copy's answer is never sent today. So: a copy from the person of an
   open case passed to this ED is answered as a mail to it, to all; the passing ED then gets the answer in copy, and its
   own answer goes nowhere: it is out, as §6 says. The case is found by the person identity knows, never by a header
   (the cases' §4.3). A person, the new owner, answers as anyone does.
6. **The contact writes to the old thread.** **Decided (2):** the passing ED's case is closed as passed. Its
   turn runs, shows *"passed to B"*, and `case_pass` on that case sends the new message on to B, unless it is about the
   passing ED's own part (§6: *"el que derivó sale, solo si … le vuelve con el tema"*): the model decides, the recipe
   says how. Not the other way (the runtime sending it on with no turn).
7. **The fuse:** each ED counts in its `cases.db` the internal messages of each root, sent and received. Past 20 a send
   is refused, the tool answers *"escalate to your boss"*, and a WARN names the root.
8. **Mail copies:** io.email.imap writes a `Cc` the conscious asks for (`context.io.cc`, through the skeleton's
   `Outbound`), on a new mail and on an answer, for the introduction.
9. **The recipe, plain-ed 6:** §7's five lines in the conscious's handbook, and when to pass, consult or escalate. Each
   test ED moves to it by `cd_upgrade`.
10. **References in mail.** **Decided (3):** none. EDs of one entity talk by the internal path, which
    carries the references; EDs of others are strangers. The `X-Fluxbee-Case` header of the cases' step 3 stays out.
11. **The release.** **Decided (4):** one release, 0.1.213, with A-495: io.email.imap, the skeleton, the AI
    SDK, ai.generic and plain-ed 6, one gate.

**Its gate,** in the test tenant, with Laura Gate (`asistente-compras`) and Laura Sur (`asistente-ventas`) of
"Papeles del Sur S.A.", both on plain-ed 6:

- A client asks Laura Gate for a quote to buy paper: she passes it to Laura Sur, whose position owns orders. The
  client gets the introduction with Laura Sur in copy; answers to all; Laura Sur answers, Laura Gate does not. The
  client writes to Laura Gate's old thread, and it reaches Laura Sur.
- Laura Sur consults Laura Gate on a supplier's delivery date: private, answered in the thread, no mail to the client.
- A pass to a person: a contact's complaint about a contract goes to Carlos Medina, by mail, with the history.
- The recipe: no thank-yous back and forth (`no_answer`), nothing sent back to whoever passed it.
- The fuse, by tests; the counts in each ED's `cases.db`, watched live.
- A message to a conscious from a node outside the entity, dropped.

### Step 3's build

How the contract is built, settled while reading the code (2026-12-13). Each point is the contract's, made concrete.

- **The message between EDs.** A `user` message, unicast to the other ED's conscious by its node name (its agent ILK
  in identity's SHM: `work_role` `conscious`, `works_for` the ED, `handler_node`). Its thread is
  `thread:case:<the case's reference>`; its `dst_ilk` the other ED. Its `meta.context`:
  - `case`: `{ref, root}` of the sender's case;
  - `between_eds`: `{kind}`, `consult`, `pass` or `answer`; a pass adds `pass`: the case's `what`, its log's last
    lines, the contact (`name`, `ilk`, `channel`, `ich`), and the conversation's last turns (the memory package's,
    and the message answered when the pass does not forward it), each turn `{from, text, at}`. The contact's `ich` is
    `<channel>://<address>` as identity holds it (`email://ana@acme.example`): on the conversation's channel, the
    address their message came from when the message answered is theirs, else identity's order; with no conversation,
    their first entry of any channel. People are named by name and ICH, never by ILK (FINDINGS A-497);
  - `writer`: the ED, not the node (`stamp_reply` writes the ED for a message that carries `between_eds`).

  Its payload is `text/v1`: the text, and the files named.
- **The receiver's screen** (the AI node's `screen`, before the turn): a message with `between_eds` is taken only from
  the conscious of an ED that holds a position in the receiver's legal entity, and whose `src_ilk` is that ED. Any
  other is dropped with a WARN. One taken has its `writer` written as that ED. The fuse counts it.
- **Its turn:** a block, *"A message from another ED of your legal entity"*: who, their position, what it is (a
  consult, a pass, an answer), and for a pass the problem, the contact and the conversation's history. Its answer
  goes back to the sender as an `answer`, in the same thread; `no_answer` may leave it unsent.
- **The conversation in a case:** a `CapabilityConversation` whose node is the other conscious and whose channel is
  `internal`; a case holds it as it holds an IO's.
- **`case_write` and `case_tell` to an ED of the legal entity** go by this path. To anyone else, as before.
- **The case's new facts** (`cases.db` shape 3): `passed_by`, the ED that passed it, and `passed_to`, whom it was
  passed to, closing it; and a table `case_fuse` of the internal messages of each root, sent and received.
- **`case_open` on a pass:** the case is for the contact (their ILK and label from the pass), its parent the pass's
  case, `passed_by` the ED that passed it.
- **`case_pass {case, to, why}`.** Its refusals, the contract's. To an ED, the internal `pass`; to a person, a mail
  with the history, forwarding the message answered when the turn has it. The introduction: the tool's answer says
  how. After it, what goes to the contact in that conversation in the same turn, the turn's answer or a
  `case_tell`, carries the new owner's mail in `Cc` (`meta.context.io.cc`), on mail only. The case closes as passed.
  On a case already passed, it sends the turn's message on, and the case stays closed.
- **A copy from a passed case's person** (decided 1): the screen finds an open case of the ED with `passed_by` whose
  person is the copy's sender; the copy then runs as their message, its conversation joins that case, and its answer
  goes.
- **The answer to a copy** (io.email): to the writer, with the mail's `To` and `Cc` in `Cc`, never the ED. So the ED
  that passed the case gets it in copy, and stays silent.
- **A copy of a mail another ED of the legal entity wrote** runs no turn (decided 2026-12-22, FINDINGS A-530; live in
  0.1.226): the screen drops a notice `copy`, wherever the ED is in the mail, whose writer is an ED that holds a
  position in this ED's legal entity, with an INFO line that names its thread and its writer. The router copied it to
  cognition as it delivered it, so it is in its conversation's history when someone writes there. Two EDs of one legal
  entity tell each other what they have to by the internal path: the introduction's copy at the new owner said what
  the pass had said, and its turn wrote to the contact a second time, 3.3 s after the pass's turn did. The same holds
  at the ED that passed the case, for each answer of the new owner it gets in copy. A copy a person wrote, or an ED
  with no position, runs a notice's turn as before (the memory's §7); so does every copy on a node that reads no
  structure now.
- **The new owner writes first in a mail of its own** (the operator, 2026-12-22: it stays): `case_write` to the
  contact opens a conversation, apart from the introduction's thread, as on a channel of messages. Once the case has
  a conversation with the contact by mail, `case_write` to them is refused and `case_tell` writes there (the cases'
  §3.2).
- **The fuse:** past 20 internal messages of a root, a send is refused (*"escalate to your boss"*), a message that
  comes is dropped, and a turn's answer is not sent; each a WARN that names the root.
- **The history** travels when the turn has it: a pass made in the contact's conversation carries its last turns; one
  made elsewhere carries the case's log alone, and says so.

### Step 4: the capabilities (A-493)

- **Archi:** a capability's package declares its particular responsibilities, their limits as blanks.
- **SY.deploy and identity:** at deploy, the responsibilities written as the document of the capability's ILK, which
  identity now allows.
- **The AI SDK:** the ED's turn shows them; `ask_capability`'s result may carry files, which join the turn's files.
- **wf-generic:** a capability's `reply` and `notify` may carry files.
- **Its gate:** a new version of `oeeasy-support` with its responsibilities, on the gate ED: they are in its turn and
  nobody else reads them; a test capability that returns a PDF, which the ED sends to a contact.
- **It leaves:** layer 3 whole.
- **Live in 0.1.215** (2026-12-13), with A-498's fix; its gate passed in the test tenant (lab/DEPLOYMENTS.md
  0.1.215). Measured: the upgrade of `oeeasy-support` from 2 to 3 wrote the door's document alone in 4.6 s, its
  agent untouched, and worker1 held it within 5 s. Asked for more than its limits, Laura Gate answered in 10 s that
  her boss decides it, and his mail came 7 s later; within them she decided alone, and nothing went to him.
  `pdf-maker`'s PDF joined her turn 3 s after she asked, and went in juan's answer. Laura Sur's turns carried no
  responsibilities. Found: A-499, A-500 and A-501, low, by reading the code in the build.

### Step 4's contract

**Proposed** (2026-12-13), for the operator's call before any code; **decided** the same day, its point 2 after a
talk with both blocks shown. §2 and §10 decided where a capability's particular
responsibilities live (the package; deployed, the document of the capability's ILK; read by its ED only), and §8 and
§11 that `ask_capability`'s result may bring files; this says how. Five questions close it (**To decide**, each with
what is proposed).

**Read in the code first**, the facts it stands on:

- **A package is SY.deploy's format, parsed in one place** (`src/solution_package.rs`): a closed list of sections,
  each `deny_unknown_fields`, at most 128 KiB. A user's blank is a whole value, `{"$blank": "<name>"}`, declared in
  `blanks` and filled in Cloud's form at deploy; SY.deploy's own values are `{"$ref": "grouping.…"}`. Only an
  executive has a document, its `founds`. Archi's model writes the whole package and releases it with
  `release_package`, which the same parser checks. No section can carry responsibilities today.
- **A capability's door is a WF, and its ILK is minted after it starts:** SY.deploy compiles the door
  (`wf_rules_compile_apply`), SY.orchestrator mints its ILK as an `agent` when the WF runs, and SY.deploy learns it
  from the node's status; only then does it set `works_for` and `work_role: capability` (`AwaitIlk`,
  src/bin/sy_deploy/steps.rs).
- **Identity keeps a document for a person only:** `ILK_SET_DOCUMENT` refuses an ILK that is not `human` (*"only a
  person (human), real or virtual, has a document"*, src/bin/sy_identity.rs), with a person's keys and 64 KiB, and
  takes it only from SY.admin@motherbee (SY.deploy calls `set_person_document`). Its file is
  `person-<uuid>_<hash16>.json` in the people folder (`legal-` for a legal entity). Every ILK's SHM entry already
  has its `document_hash`, written for any type: **no SHM change**.
- **The ED finds its capabilities in the SHM** (`capabilities_of`: the `capability` ILKs that work for it, or for
  every ED of its tenant), with each door's ILK, and shows them each turn: one JSON line each from the door's
  `HELP`, 8 KiB at most (`capabilities_prompt_block`).
- **Nothing on a capability's path carries a file:** wf-generic's `reply` and `notify` take `status`, `result`,
  `error_code` and `message` (`payload` refused), `notify`'s text is the engine's, and the AI SDK hands a door's
  answer to the model as JSON. A blob ref inside `result` reaches the model as text, and no case tool can send it.
- **The turn's files are fixed when it starts** (`TurnFiles`: made, received, held; [files](digital-executive-v1-files.md)
  §2); `ask_capability` has no handle on them. A message's `text/v1` attachments are its turn's received files, so a
  later result (`notify`) that carried them needs nothing new to be sent on.
- **A WF never reads or writes a blob,** but passes blob refs on as data: an agent answers its WF with its made files
  as `text/v1` attachments, promoted in its hive's blob, which the WF reads as `event.payload.attachments`.
- **The blob reaches every hive by Syncthing,** in 11-14 s (files §6). A capability of one ED runs on its ED's hive;
  one of every ED, on its tenant's grouping's, which may be another. `TurnFiles::named` does not wait for a file.
- **The tool catalog** is 78,434 bytes; CI fails at 78,643, 80% of the 96 KiB `get_runtime` carries in one message
  (A-404): some 200 bytes of room.

**The contract:**

1. **The package: `responsibilities`, a capability's section.** A list of at most 16, each `{id, text, limits}`:
   - `id`: unique in the package, of the structure's form (64 bytes at most); the ED reads it as `<capability>/<id>`;
   - `text`: what it is about, written by whoever designs the capability (2048 bytes at most);
   - `limits`: what the ED decides alone (2048 bytes at most): a text, or a user's blank of type `value`
     (`{"$blank": "oe_limits"}`), which Cloud's form asks for at deploy as it asks for any blank.

   Only a capability has it (*"only a capability brings particular responsibilities"*); an executive's are the
   structure's. Archi writes it as any section: its guide (docs/archi/handbook_fluxbee.md §4.4.7) and
   `release_package`'s text say so, and the parser checks it at release.
2. **SY.deploy: the document of the door's ILK.** Once the door's ILK is learned, after `set_ilk_works_for`, a new
   step through SY.admin, `set_capability_document {ilk_id, document}`, with the limits filled:
   `{"schema": 1, "capability": <the package's id>, "version": <its version>, "responsibilities": [{id, text, limits}]}`.
   An upgrade writes it again when it changed: a capability's responsibilities follow its version, where a person's
   document is never rewritten. The removal deletes the ILK, and the document with it.
3. **Identity: a capability's document.** `ILK_SET_DOCUMENT` takes, beside a person's, the document of an `agent`
   ILK whose `work_role` is `capability`: its own keys (`schema`, `capability`, `version`, `responsibilities`), each
   responsibility checked as the structure's (its bounds, ids unique), 64 KiB at most, no `settings`. Its file is
   `capability-<uuid>_<hash16>.json` in the people folder, three kept, as a person's. Still only from
   SY.admin@motherbee, where only SY.deploy calls `set_capability_document`.
4. **The ED's turn shows them.** The conscious reads its own doors' documents by their SHM hash (hash-checked, kept
   by hash, as the legal entity's), and each capability's line in the capabilities block carries its
   `responsibilities`. The block's head says what they mean: within a capability's limits the ED decides alone, and
   beyond them its boss approves. Past 8 KiB a line keeps its responsibilities and loses its input schema first.
   Nobody else reads them: another ED's turn, `org_chart` and Cloud never show them. Their file reaches every hive,
   as every document does; the software that shows them is their reader, as a general responsibility's limits are
   shown only to its member.
5. **`ask_capability`'s files.**
   - A door's answer may carry `files`, at most 8 blob refs, beside `result`.
   - The conscious checks each ref, waits for its file in its hive's blob (20 s at most, as `read_blob`; a
     capability on another hive takes 11-14 s), and adds those that arrived to the turn's files (`TurnFiles`, a
     fourth list, shared with `ask_capability`).
   - The model gets their names, never their refs: `files: [{name, mime, size}]`, with what it may do with them
     (*"your answer carries them unless case_write, case_tell or task_add sends them by name"*), and the ones that
     did not arrive, named.
   - A later result (`notify`) carries them as its message's attachments: they are its turn's returned files,
     waited for as these.
   - As a file the ED made, it goes in the ED's answer unless a message of the turn takes it (files §2): the answer
     is the only way back to whoever asked, whom `case_tell` never writes to. **Changed in the build** with the
     operator's word (*"En la respuesta"*): the contract had kept them out of the answer by itself.
6. **wf-generic: `reply` and `notify` take `files`.** A value resolved as `result` is (a `$ref` from `input.`,
   `state.` or `event.`), which at run time must be a list of at most 8 blob refs; anything else fails the action,
   loudly by default. `reply` puts it in its answer as `files`; `notify`, as its message's `attachments`, its text
   naming them. The WF still reads no blob: its files come in the messages it gets, `{"$ref":
   "event.payload.attachments"}` of its agent's answer.
7. **The catalog:** `ask_capability`'s card and the case tools' `files` text grow some 400 bytes (point 4 below).

**To decide:**

1. **Beyond a particular responsibility's limits, who approves?** Proposed: **the ED's boss**, as for a general
   responsibility with no approver; a capability's package knows no tenant's positions. **Decided:** *"SI, el jefe"*.
2. **Where does the turn show them?** Proposed: **in each capability's line** of the capabilities block, since they
   say what the capability covers and what the ED may do with it, rather than in its place's block. **Decided**
   after a talk with both blocks shown, the head naming the boss: *"Si, ahora veo, vayamos por A, esto es más prueba
   error cuando empiece a trabajar, puede que tengamos que cambiar pero avancemos así ahora"*.
3. **The limits:** proposed **a whole text or a whole user's blank**, what blanks are today, not a blank inside a
   text, which the package format does not have. **Decided:** *"si, texto no queda otra, definido en el organigrama
   de la empresa o en las capacidades, segun sea"*: a position's limits in the structure, a capability's in its
   package.
4. **The catalog's room:** proposed **CI's check at 90%** of `get_runtime`'s 96 KiB (88,473 bytes, 7.5 KiB still
   under the hard bound), rather than cutting the cards' texts now. **Decided** (*"ok"*).
5. **One release:** proposed **both parts in one**, on two branches, with one gate. Responsibilities: the package,
   Archi's texts, SY.deploy, SY.admin, identity, the AI SDK. Files: wf-generic, the AI SDK. The gate: a new
   `oeeasy-support` (3) with its responsibilities, upgraded on Laura Gate (Laura Sur does not see them, nor
   `org_chart`); a test capability whose agent makes a PDF and whose door replies with it, which the ED sends to juan.
   **Decided** (*"ok"*); A-498's fix rides in it.

**Also found:** docs/digital-executive-v1-stage-3.md disagrees with the code in three places: its "two classes of
blanks" are `$blank` and `$ref`; its `source.rs` is `src/solution_package.rs`; and its §3 compiles manifests into a
package, where Archi's model writes the package. They were fixed with this step's docs (`914f24d4`).

### Step 4's build

One release, 0.1.215, with A-498's fix: three branches from the same base, integrated before the build, and one
gate. The two parts proposed became three branches, so that the document's path and what the ED reads can be built
at once.

1. **`coa/a493-cap-document`: the responsibilities' path, package to identity** (built by an agent).
   - **The package** (src/solution_package.rs): `responsibilities`, a capability's section only (refused on any other
     kind). At most 16 `{id, text, limits}`, `deny_unknown_fields`:
     - `id`: the structure's form (1 to 64 of `[a-z0-9-]`), unique in the package;
     - `text`: 1 to 2048 bytes, trimmed, line breaks and tabs allowed, no other control character;
     - `limits`: such text or `""`, or exactly `{"$blank": "<name>"}` of a declared blank of type `value` that is not
       optional.
   - **SY.deploy** (src/bin/sy_deploy/):
     - The desired state holds the door's capability document, `{"schema": 1, "capability": <the package's id>,
       "version": <its version>, "responsibilities": [{id, text, limits}]}`, with the limits' blanks filled. A filled
       value that is not such text fails the run, naming the responsibility.
     - Every capability's door has one: `[]` for a package with none.
     - A new step, `SetCapabilityDocument {role}`, sends `set_capability_document` to the motherbee right after the
       door's `set_ilk_works_for`, in `push_nodes`' WF branch, where the door's ILK is known. It is skipped when the
       ILK's SHM `document_hash` (16 hex) is the first 16 hex of the SHA-256 of the desired document's
       `canonical_bytes`.
     - An upgrade and a going back write it when it changed.
   - **SY.admin** (src/bin/sy_admin.rs): `set_capability_document {ilk_id, document}`, target the motherbee, for
     SY.deploy alone.
     - It is in `DEPLOY_STEP_ACTIONS`, with an `InternalActionSpec`, routed to identity's `ILK_SET_DOCUMENT` as
       `{ilk_id, capability: <document>}`.
     - It is never in Archi's actions nor in Cloud's exposed ones.
     - Its help is in the admin catalog, as the others'.
   - **SY.identity** (src/bin/sy_identity.rs): `ILK_SET_DOCUMENT` takes a third mode, `{ilk_id, capability}`.
     - The ILK is an active `agent` whose `work_role` is `capability`; anything else is `INVALID_ILK_TYPE`.
     - The document's keys are exactly `schema` (1), `capability` and `version` (1 to 64 of `[a-z0-9._-]`), and
       `responsibilities`, as the package's with the limits filled (text or `""`), ids unique.
     - At most 64 KiB canonical. Its file is `capability-<uuid>_<hash16>.json` in the people folder, kept as a
       person's are; the record and the SHM take its hash as for any ILK.
     - A person's two modes refuse an agent, as today, and it is still only from SY.admin@motherbee.
   - **Archi:** docs/archi/handbook_fluxbee.md §4.4.7 and `release_package`'s text (src/bin/sy_architect.rs) say what
     `responsibilities` is, that only the capability's ED reads it, and that beyond its limits the ED's boss approves.
2. **`coa/a493-cap-files`: a capability's files, points 5 and 6** (built by an agent).
   - It covers go/nodes/wf/wf-generic and the AI SDK's `ask_capability`, with its card.
   - CI's catalog check goes to 90% (`the_packaged_tool_catalog_fits_get_runtime_with_room`, 88,473 bytes).
3. **`coa/a493-ed-reads`: what the ED reads, and A-498** (mine).
   - The conscious reads each door's document by its SHM hash (`capability-<uuid>_<hash16>.json`), its bytes checked
     against its name and kept by hash, as the legal entity's. One not on this hive yet leaves the last one read in
     force (none, the first time).
   - Each line of the capabilities block carries `responsibilities`, with each `id` as `<capability>/<id>`; past 8 KiB
     the short line keeps them.
   - When any line carries them, the block's head says that within a capability's limits the ED decides alone, and
     that beyond them its boss approves. The boss is named from its place; with no position, whoever is at the top
     of the structure approves, and in a tenant with no legal entity the ED decides (§7, FINDINGS A-551).
   - **A-498:** `case_pass` takes the turn's conversation as its contact's whenever its person is the contact, in any
     conversation. The message goes forwarded, with the conversation so far, and the copy and the introduction go on
     the answer. The conversation joins the case in the pass's own write (`CaseStore::pass`), so a passed case stays
     closed.

**The gate** (`caps_gate.py`, in tenant `pruebas`):
- **Responsibilities:** `oeeasy-support` 3 carries two responsibilities, one with its limits as a blank, and is
  upgraded on Laura Gate.
  - Her turn carries them; Laura Sur's does not, and `org_chart` never shows them.
  - Asked for something beyond a limit, she says her boss, Carlos Medina, decides it.
- **Files:** a test capability, `pdf-maker` 1, whose agent makes a PDF (`generate_pdf_artifact`) and whose door replies
  with it. Laura Gate asks it and sends the PDF to juan.
- **A-498:** Ana writes again in a new thread about her case passed to Carlos. Carlos gets her message forwarded, and
  Ana gets one answer, with Carlos in copy.

### The test data

The test tenant's legal entity stays while the test EDs stay (the operator's order to keep them). A legal entity
goes with its tenant's deletion, which only Fluxbee Cloud does.
