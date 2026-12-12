# The Digital Executive v1: layer 3, the legal entity's structure

**Status:** designed in the talk of 2026-12-12 (§0), written for the operator's review. Nothing is built. It
rebuilds November's draft of the profile ([the ED's design](digital-executive-v1-design.md) §10; notes §22–§24 of
[the talk](digital-executive-v1.md)), which it replaces.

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
   corte no veo porque no lo haga"*, then *"si, con fusible"*.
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
| 2 | Who it is: its names, personality, settings, and how it relates: whether it answers, how it reacts to whom | identity's person document, and its conscious's definition from the native ED's package (`packaging/solutions/plain-ed/5.json`: role, handbook, personality). Born with it; a version does not rewrite its personality (FINDINGS A-431) |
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
| Cases, passes, consults, the fuse's count | the ED's work | the ED and its node | the ED's `cases.db` | the ED |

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
- **Now governs.** Each write replaces the structure whole. The SHM names the one in force; old files stay as a log.
- **Public:** an ED answers anyone who asks who handles what.

**Proposed:**

- **Its document's bound: 1 MiB.** A person's document is at most 64 KiB (`PERSON_DOCUMENT_MAX_BYTES`), enough for
  some 200 members. 1 MiB holds thousands without splitting. It is a file the hives receive; the SHM holds only its
  hash (`document_hash`, the 8 bytes each `IlkEntry` has), and each ED reads it once per change.
- **Identity checks one legal entity per tenant,** and refuses a second.

---

## 4. Positions, responsibilities and who fills them

**Decided** (§0, points 4, 13): the needs are the company's. Positions and their responsibilities exist whether
anyone fills them or not, and are formalized first.

**Proposed**, the structure's shape:

- **A position:** an id, a name (*"Gerente comercial"*), the position it answers to, its general responsibilities,
  and who fills it, or nobody.
- **A general responsibility:** an id, a text, its limits (a text: what is decided alone) and the position that
  approves beyond them, by default the one above.
- **Who fills a position:** a registered person, a human with an email or an ED, never an agent; and which of their
  channels may be given to a contact (the work email, never a personal phone).
- **A person's boss:** whoever fills the nearest filled position above theirs.
- **A position with nobody:** its responsibilities stay. A problem passed to it goes to whoever fills the nearest
  filled position above.
- **One person in two positions:** allowed, as in a small company. An ED fills one position.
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

**Proposed**, the rules:

- whoever fills a position is a registered person of the legal entity's tenant (a human with an email, or an ED),
  never an agent. This keeps the data consistent; a tenant still grants no permission;
- every ED's position has a filled position above it;
- the positions' relations hold no cycle;
- every responsibility and position has an id of its own, and every approver is a position of the structure.

**Decided** (§0, points 10, 11), and how:

- **Nobody leaves holding a position.** Identity does not delete a person, and SY.deploy does not remove an ED, while
  they fill a position. Cloud writes the structure without them first, then removes them: explicit, and seen.
- **An ED with no position** exists and answers, but cannot pass, consult another ED or escalate: the internal path
  is for members only. Cloud places it right after its birth.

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
  (`packaging/solutions/plain-ed/5.json`, which already holds *"never pass on what one person told you to
  another"*). It is the same for every ED, and a new version of the package brings it to all.
- **Why it can work:** on 0.1.198 two EDs thanked each other three times each in 27 s; from 0.1.199, with
  `no_answer`'s card, one thanked once and the other left it unanswered (FINDINGS A-477, A-457).
- **The fuse** is the software's: each ED counts the messages between EDs of each root in its `cases.db`. Past a
  bound that never trips in normal work (proposed: 20), a send is refused with *"escalate to your boss"*, and the log
  keeps it. The internal path has no mail bound (5 answers in 10 minutes, `nodes/io/email/src/notice.rs`), and two
  models with no brake spend hundreds of turns in minutes.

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

**Proposed**, three new operations through SY.cloud and SY.admin, as `set_ed_settings` goes today:

| Operation | What it does |
| --- | --- |
| `set_legal_entity` | The legal entity's operational part, whole: its name and its structure. The first one creates the tenant's `legal_entity` ILK. Refused whole, with each failed rule, when §5 fails. |
| `get_legal_entity` | The one in force. |
| `update_person` | Changes a registered person's name, email or phone. Today `register_human` stores a person once and nothing changes it after. |

**The order of a company's set-up:** register its people (`register_human`); write the structure with its positions;
deploy an ED (`cd_deploy`); write the structure again with the ED in its position. The operator and Archi read the
legal entity; they never write it, or Fluxbee's copy would say something else than Cloud.

---

## 10. What it changes

| Where | What |
| --- | --- |
| identity | the `legal_entity` type, in the SHM's three copies (`src/shm/mod.rs`, the Rust SDK's `identity.rs`, the Go SDK's `identity_shm.go`), with no change of layout; a document for a legal entity (1 MiB) and for a capability's ILK, where today only a person has one; the rules of §5; the refusal to delete a person who fills a position |
| SY.cloud, SY.admin | `set_legal_entity`, `get_legal_entity`, `update_person` |
| SY.deploy | a capability's particular responsibilities written at deploy; the refusal to remove an ED that fills a position |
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

- The fuse's bound (proposed 20 messages between EDs per root).
- The tool catalog's bound (§8).
- The recipe's exact words, and the turn blocks' size.
- What the receiving ED sees, in detail, once it runs: *"esto no es simple y no quiero entrar en casos"*.

---

## 13. Not now

**Layer 4, the operational practices** (the operator, 2026-12-12, not opened). An ED's capability creates them
through a circuit with a human; they close the company's rules, and the rules adapt as the company lives and its
members decide. They are kept on the legal entity. Every legal entity would have an ED for continuous improvement
and operational practices. The details for resolving a task also live there, beside the capabilities.
