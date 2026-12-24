# The Digital Executive v1, and the operator's large topics of 2026-11-20

> **Replaced in part (the operator's decisions of 2026-12-19; not built yet):** §42 and §43 (an ED's addresses
> as channels of its ILK, and an incoming address looked up in four steps) and §61 (an ED born with a nominal
> email that Fluxbee Cloud proves). An ED's identifiers and its ICHs are apart, the lookup is one rule of
> three steps, and every ED is born with a system mailbox. See [the ICH and a person's
> identifiers](ich-and-identifiers-v1.md) §3.2, §5 and §10.
> How that mailbox is made (decided 2026-12-21, built for 0.1.224): [every ED's own mailbox](ed-system-mailbox-v1.md):
> `plain-ed` 7 takes the mailbox's name (Cloud's) in place of the email, and nobody proves it with a code.

**The design:** [digital-executive-v1-design](digital-executive-v1-design.md) puts these notes
together (2026-11-25, for the panel review). These notes stay as the record of each decision.

**Status:** talk notes, kept as the talk goes. The operator, 2026-11-24: the
design will not come out at once, the ideas come as everything connects; the details are recorded as
they are talked, then all reviewed together, and only then a solution is documented. This is the single place for the
Digital Executive. §1 also keeps the other three large topics the operator raised the same day,
until each gets a talk and a document of its own.

---

## 1. The operator's large topics (2026-11-20)

io.web's track closed the same day. The operator: the IO family's revamp is not next; these are.

1. **IO nodes from a package.** Fluxbee should one day add IO nodes from a kind of package: a
   toolkit or skeleton, beyond today's SDK, where every tool the nodes use is solved inside and only
   the outward interface changes. To check first whether it is easy or possible, before a large
   revamp of the IO nodes.
2. **Tasks on timers.** A timer could carry a task area in its JSON. With a description, a timer is
   a task: almost a TODO with a calendar included, which wakes its owner or its assignees. Something
   atomic, a task with a description, to integrate actions between agents, or for one agent, without
   a WF. The operator thinks it is easy to build.
3. **A conversation viewer in Archi.** Conversations in sequence, ordered by interlocutor and time,
   organized by thread, with cognition's results too: an upgrade of what Archi shows today. The
   starting point is a tool Fluxbee Cloud's team wrote, which the operator liked
   (`4iplatform/WhatsappAutomation`, branch `261023-DataVisualization`, `tools/visor-casos`); the
   operator copies it to the Mac.
4. **The Digital Executive** (§2 on), where everything starts. The operator: a complete and complex
   topic, and long.

---

## 2. The Digital Executive, from outside (the operator's words)

- Fluxbee does not solve "agents". It groups varied tools to solve complex tasks, imitating humans
  in their work. Hence a new kind of ILK, the **Digital Executive** (its sales name; a simpler one
  may come).
- A Digital Executive has a set of roles or capabilities beyond one agent: several of Archi's
  solutions grouped under the concept.
- It has an identity recognized on the internet. A possible way: `did:web` or `did:webvh` with an
  `agent-card.json`, and `did:key` with Verifiable Credentials.
- It is an entity with a phone, an email, a first name and a last name: a virtual human that solves
  problems with several Fluxbee solutions and is responsible for some things, its capabilities or
  roles.
- In Fluxbee Cloud, an admin creates a Digital Executive and assigns it a role or capability, maybe
  with template solutions. The admin can then create solutions of their own, which add to it, to
  adapt its behaviour or give it new capabilities, so that it fits the problem.
- The legacy website already sold the idea (`docs/website/legacy/preview-3.html`): *"Digital
  Workforce, with Digital Executives for concrete jobs"*, one booking meetings from LinkedIn, another
  selling and supporting customers through WhatsApp and Instagram.

---

## 3. What exists (read in the code, 2026-11-20)

- **ILK types:** `human`, `agent` and `system` (`src/bin/sy_identity.rs`). An ILK is the actor,
  unique, never duplicated per tenant; its tenant is the cost center it is charged to, and grants
  nothing ([ilk-tenant-model-v1](ilk-tenant-model-v1.md)).
- **Every managed node is an actor of its own.** The orchestrator gives each AI, IO, WF and managed
  RT instance its own ILK of type `agent` at spawn (`derive_ilk_type_for_node`,
  `src/bin/sy_orchestrator.rs`). `system` is only for SY's own.
- **An agent's definition lives on its ILK** ([identity-v2.1-agent-definition-addendum](identity-v2.1-agent-definition-addendum.md)):
  hashes of a role (what it does, one), skills (several), handbooks (several) and a personality (who
  it is as a person: nationality, languages, timezone, background; at most one). `ai.generic`
  composes its prompt from them; Archi builds the assets.
- **Memory follows the agent's ILK.** Cognition's unit is a communication `(thread_id, agent ILK)`
  ([cognition-hands-v1](cognition-hands-v1.md)): what one agent lived with a person is its own; a
  WF or another agent in the same conversation is another hand, named as such.
- **Channels belong to ILKs** (email, phone, a Cloud account), each key in a scope
  ([ilk-tenant-model-v1](ilk-tenant-model-v1.md)). Today a person holds them; the number or address
  an agent writes from is the IO node's configuration, not an ILK's channel.
- **Solutions:** the solution manifest ([solution-manifest-spec_1](solution-manifest-spec_1.md), one
  per tenant-solution, partly built) and Archi's solutions chapter, open
  ([wf-orchestration-v1](wf-orchestration-v1.md) §5.5.3; the operator, 2026-11-11: a repository
  that keeps solutions as sources with their versions).
- **Nothing** in the code or docs holds a DID, an agent card or a Verifiable Credential.

---

## 4. Notes, 2026-11-20: one person, born and then hired

The question: what a Digital Executive is in Fluxbee's identity, and how it relates to the nodes
that do its work. The example asked: "Laura" answers Ana on WhatsApp as sales, and a week later
writes to her by email as collections; with today's model those are two agents, two memories, two
names.

**The operator's answer:** the focus is to imitate a person. *"Una persona no tiene un wapp por cada
rol (ventas, cobranzas), es una sola que responde según el caso."* Hence:

- **One person, one set of channels.** The executive's channels in and out, at least those that
  reach humans, are unique: one WhatsApp, one email, one Instagram, one LinkedIn profile. Whoever
  creates it sees what it can do; the channels do not multiply with its roles.
- **Born: the basics, the same for everyone.** Creating an executive creates its email, its face,
  its WhatsApp, its first and last name, its LinkedIn profile and so on, and its human capabilities:
  an AI agent that holds its "soul" and answers as a human, able to write an email or chat on
  Instagram. **The core is created the same for all: IO + AI + something more Fluxbee builds that is
  useful.**
- **Hired: responsibilities.** When a company hires it, it gets responsibilities, with the
  capabilities and the roles inside that company. The operator sees roles and capabilities as
  responsibilities, the word that holds everything: *"si es responsable es porque tiene la
  capacidad"*.
- **A solution gives a responsibility; it does not define the executive.** An Archi solution, with
  its deploy plan and the rest, separates one responsibility from another.
- **It grows with its responsibilities.** The executive that was one agent becomes more complex
  with internal agents that handle each task with flows: multi-agent for sure, more responsibility,
  more agents, always atomized and relative to the problem the company must solve. So Archi must be
  able to make a custom solution for each responsibility.
- **The company's people are in Fluxbee, with their roles,** so that the executive knows where to
  pass a problem: to its supervisor, for one.

**What this is in the model:** option (a) of the question: one actor, many hands. The executive
is one ILK of its own kind, the one that speaks outward and holds the channels; its memory with each
person is the executive's; the nodes of its responsibilities keep their own ILKs and work for it.
Options (b), a label over several agents, and (c), one node that does everything, were not taken.

---

## 5. Notes, 2026-11-24: one conscious agent, and many channels

- **Asked:** who speaks to the humans, the soul alone, with the responsibilities working behind it,
  or each responsibility's agents through the executive's channels as the executive.
- **The operator:** better that the conscious one is always the same agent. The executive's manager,
  its conscious, needs an agent dedicated to the interaction. The concern: whether the number of IO
  channels causes a problem with this. The structure may be more complex for that reason, because
  communications can fire WFs, and what comes first and what after is important.
- **Facts read for it (2026-11-24):**
  - `ai.generic` runs at most 4 model turns at once (`worker_pool_size`, default 4) and queues up to
    128 more in the order they came; the next is refused `ai_runtime_busy`
    (`crates/fluxbee_ai_sdk/src/runtime.rs`).
  - Nothing keeps one conversation's turns in order: two messages of the same person can run at once
    on two workers, and their answers can cross.
  - Each IO node relays what comes in to one node, its `io.dst_node` (usually a WF), or lets the
    router resolve it.
  - Each node instance gets its own ILK at spawn, so a conscious that had to run as several processes
    would be several actors today.

- **The operator, on the order (2026-11-24):** one line per person is right, by ILK. The thread id is
  per channel and interlocutor, so the line needs another id if it is not the thread id. Time orders
  everything inside a line. The line should be ordered naturally by the system, with a tool of its
  own: not a WF doing that work (*"no me gusta el WF haciendo ese trabajo"*); to think about. On the
  volume: *"sería por IO, según entiendo"* (asked back what it means, see the chat).
- **Ids that exist, read for it (2026-11-24):**
  - **The old CTX** ([history/11-context](history/11-context.md), v1.16 of 2026-02-04): "keep
    conversations with history between interlocutors across different channels", but built as
    `ctx = hash(ilk + ich)`, one per interlocutor **and** channel. It left the protocol in 0.1.79
    (commit `41decbd`, the cleanup of 2026-10-17): nothing read it. The thread id took its place, and
    the IO owns it (the operator, 2026-10-30).
  - **Cognition's `context_id` and `scope_id`** (`src/bin/sy_cognition.rs`,
    [scope-binding-energy-spec](scope-binding-energy-spec.md)): a context is a topic ("billing
    dispute"), a scope a set of contexts that hold together. Cognition's scene, not a conversation's
    key.
  - **What crosses channels today is the person's ILK:** one person, one ILK with several channels.
    A Cloud account is one per email; a contact is charged to the company it wrote to, and the same
    person from a phone and from an email can be two ILKs until an explicit proof joins them (D13,
    open since 2026-10-15, [ilk-tenant-model-v1](ilk-tenant-model-v1.md)).
  - So the line's natural key is the pair (the person's ILK, the executive's ILK), and time orders
    it; the person who is two ILKs is D13's question.
- **Where a tool that orders the lines could live** (noted, nothing chosen): the router, which sees
  every message (the operator, 2026-10-16: *"si hay algo global que resolver en los hives que sea el
  router"*); the AI runtime of the conscious, which today starts turns in arrival order on 4 workers
  with no line per person; or a node of its own.

## 6. Notes, 2026-11-25: a type of its own, the list of its agents, and who keeps it

- **Its name:** from here on the operator calls it the **ED** (its Spanish initials, *Ejecutivo
  Digital*); so does this doc.
- **The ids:** the old CTX is deprecated, and cognition's scope will not serve either (the operator).
  The relation between a person and the ED across channels needs new infrastructure of relations.
- **Its identity: an ILK, of a type of its own.** It interacts like every other actor, so it is an
  ILK; it is not a normal agent, so it needs an extra type that tells it apart.
- **It is a set of agents,** so it holds the list of the ILKs that make it up. That is the new data
  structure the operator meant on 2026-11-24.
- **The question to review: who keeps it.** Either a node of its own that manages EDs, where they
  are created and their solutions, skills, responsibilities and capabilities are associated; or all
  of it stays in what exists (identity, Archi with its solutions, roles, skills and so on). The
  operator leans to a node of its own, *"aunque me duele"*.
- **The conscious's AI node:** either part of a template solution that starts the ED, launched by
  Archi; or that part is the manager node's, *"casi que mejor"*: the node raises the skeleton empty,
  and Archi assigns it the infra's tools.
- **The channels, the problem of 2026-11-24 said plainly:** an ED can handle several channels; the
  healthier shape is either one agent per IO channel, or everything into the conscious.
- **Facts and earlier decisions that bear on it (read 2026-11-25):**
  - The ILK types are a closed set of three, checked by name across `src/bin/sy_identity.rs` and
    written to identity's SHM as a code each (`SHM_ILK_TYPE_HUMAN`, `_AGENT`, `_SYSTEM`). A fourth
    type touches identity's rules, its SHM and the nodes that read it.
  - Identity holds no relation from one ILK to others today. The one ILK-to-ILK link is an alias (a
    merged temporary pointing at its `canonical_ilk_id`); a tenant's sponsor links tenants. The agent
    definition's hashes point at assets, not at ILKs.
  - A list of the nodes that make a whole exists on paper: the solution manifest's `nodes.instances`
    ([solution-manifest-spec_1](solution-manifest-spec_1.md), partly built). It lists one
    solution's nodes, not an actor's.
  - Every user action goes through SY.admin; a node never acts on another node outside the listed
    exceptions (the operator, 2026-10-15). A manager node would create and change through SY.admin,
    as Archi does; and whatever it does must be reachable by Archi, the operator's interface, and by
    Cloud through IO.cloud.
  - State that every node reads stays in shared memory (the operator, 2026-11-10), as identity's
    does.
  - Cognition keys a memory by the ILK of the agent that answered (`CommunicationKey { thread_id,
    agent_ilk }`, `src/bin/sy_cognition.rs`). A conscious that ran as several instances would split
    a person's memory by instance today.
  - In both channel shapes, a person's WhatsApp and email are two threads, so the memory is split
    by thread even with everything into the conscious; the person's line is what joins them, and two
    messages of the same line can run at once in either shape.

## 7. Notes, 2026-11-25 (later): the operator's calls

- **A new ILK type for the ED:** yes.
- **A node of its own gives birth to EDs and manages them.** It groups all of an ED's secondary
  identity, everything except what identity keeps.
- **Cognition:** if it has to be touched for this, it is reviewed then. An ED may need one more id
  in cognition, to group cognition's threads with the same interlocutor and evaluate them together.
- **Instances:** the conscious runs as several instances of the same agent, each its own ILK in the
  ED's list (agreed).
- **Facts read for it (2026-11-25):**
  - What identity keeps of an ILK (`IlkRecord`, `src/bin/sy_identity.rs`): its id, type,
    registration status, tenant, identification, definition (the hashes of its role, skills,
    handbooks and personality), its channels (each with its scope and owner node), and its mark.
    That is the line between identity and the manager node's secondary identity.
  - Cognition keys a communication by `(thread_id, agent_ilk)`. It already weighs both
    interlocutors of a turn, the sender's ILK and the receiver's, for its scope binding
    (`current_turn_ilk_weights`), but nothing groups communications by person.
  - The router delivers a resolved message to one node by name (`resolve_by_name`; a name ending
    in `@*` tries the sender's hive first, then any hive). Nothing picks among several instances, by
    load or by person.

## 8. Notes, 2026-11-25 (later): solutions and the ED

- **The instances wait for the end** (the operator): how a message reaches one of the conscious's
  instances is left for last. Picking by person in the router could be, but the operator dislikes the
  router deciding anything about load.
- **What a solution is to an ED:** Archi's solutions give an ED its tools. An ED may have general
  solutions and particular ones.
- **The relation is the ED node's** (the operator's lean, not yet clear to the operator which is
  better): there is no place for solutions tied to a project; the relation is between solutions and
  EDs. A particular solution's skills, when needed, are associated with one ED; a standard one would
  be native to the ED.
- **Facts read for it (2026-11-25):**
  - Archi's solution today is a versioned manifest (`SolutionManifestV2`,
    `src/bin/sy_architect/pipeline_types.rs`), kept per `solution_id`, one file per version
    (`manifests/<solution_id>/<version>.json`). Its desired state holds topology, runtimes, nodes,
    routing, WF deployments, the OPA policy and ownership; an `identity` section is refused.
  - The tenant is not a field of the solution: each node's config names its own. The spec's "one
    manifest per tenant-solution" ([solution-manifest-spec_1](solution-manifest-spec_1.md) §3) is
    the design, not the key the code uses.
  - A solution runs on one hive (the operator, 2026-11-06).
  - Where solutions live as sources with their versions (the solutions chapter, the operator
    2026-11-11) is still open.
  - The operator, 2026-11-20 (§2): an admin creates an ED and assigns it a role, maybe with template
    solutions, then adds solutions of their own.

## 9. Notes, 2026-11-25 (later): source and deployment

- **Two things called "solution":** the source (the manifest with its versions, what Archi writes)
  and the deployment (the nodes that run it, with their ILKs, on a hive and charged to a tenant).
  For an ED the operator means the deployment.
- **Three layers, right** (the operator): native (what every ED has at birth, the core IO + AI +
  something more, raised by the ED node: not a solution that is associated); standard (a template
  from Archi's catalog, given to an ED when it is hired, and to others); particular (made to measure
  by Archi for one ED).
- **One deployment per ED,** agreed: a standard solution two EDs use is deployed twice. So an agent
  works for one ED only, and the ED's list of ILKs follows from its core and its deployments.
- **CI stays with Archi** (the sources, their versions, the catalog); each version is there to be
  deployed into each executive.
- **The CD's events need records,** a whole topic, the ED node's as the operator sees it.
- **Facts read for it (2026-11-25):**
  - Archi deploys today: its reconciler (`src/bin/sy_architect/reconciler.rs`, pure deterministic
    functions, no AI and no network) diffs a manifest against the actual state, and SY.admin's
    executor runs the plan after the operator's CONFIRM.
  - What is recorded today: SY.admin's command log (each command and its outcome, an executor
    plan's steps), Archi's tracked operations, and the orchestrator's deployment history, which is a
    hive's software (core, runtime and vendor updates), not solutions. Nothing records "this
    version of this solution, deployed for this ED, on these nodes".

## 10. Notes, 2026-11-25 (later): growing by parts, and CD without an ED

- **Not one deployment per ED: incremental** (the operator). Several solutions can be deployed into
  one ED, so it grows by parts without touching what is already deployed; the ED node manages the
  versions running. (What §9 meant by "one deployment per ED" was only that two EDs never share one
  deployment; it stands as one deployment per ED and solution.)
- **The whole CD by the ED node, and its cost** (the operator): then there can be no CD without an
  existing ED. The operator sees no problem, but it makes the platform rigid; its other side effects
  are not clear yet.
- **Facts read for it (2026-11-25), Archi's reconciler today:**
  - Deploying one solution leaves another's alone: a WF or the user OPA policy is removed only by
    the solution that declared it (`declared_by == solution_id`), and the reconciler never kills a
    node that is not in the manifest (a node dropped from a solution keeps running).
  - The user OPA policy is one for the whole installation: a solution that declares one replaces the
    one another solution declared, *"the last one applied wins"* (`reconcile_opa`). Two parts of the
    same ED, each with its own policy, would overwrite each other.
  - Node names are unique per hive, so a standard solution deployed for two EDs needs its names made
    per ED.

## 11. Notes, 2026-11-25 (later): a CD node, and the ED as a deployment

- **Pending, for later:** the user OPA policy that is one for the whole installation (§10).
- **Node names:** distinct per ED, yes.
- **One responsible for the CD** (the operator). Each deployment carries its tenant (that exists)
  and a *why*, what it is for, which groups deployments: an ED, or infra, maybe others. The other
  groupings sit at the same level as an ED.
- **So the node is not the ED's but the CD's, and the ED becomes a deployment** (the operator: *"eso
  me cierra más"*). The node of §6 and §7, which gives birth to EDs, is the CD node; an ED is one
  kind of what deployments are grouped by.
- **Facts read for it (2026-11-25), what is deployed today outside Archi's solutions:**
  - The platform's own software: the package installs the core (SY.*, RT.*) and boots `io.cloud` and
    `io.blob` (`packaging/base-nodes.json`); runtimes grow by publish plus `SYSTEM_UPDATE`
    (category runtime), and the orchestrator keeps that history per hive.
  - `io.web` runs only where the operator starts it, by one `run_node` in the root tenant.
  - Fluxbee Cloud launches a tenant's IO nodes through IO.cloud's `provision_node`.
  - The operator launches any node with `run_node` (SY.admin's HTTP API or Archi's SCMD).

## 12. Notes, 2026-11-25 (later): the record's why, templates, and what infra is

- **All of this is the user's, not the system's** (the operator): the solutions talked about are user
  solutions. In passing: io.web is system and should be `SY.web` (FINDINGS A-363).
- **A name of its own per ED,** as in every CD.
- **The CD's record needs an owner,** not as the tenant but as the grouping of the why: to understand
  why something is running, at a glance, e.g. "ED such, capability such", something that says what
  it is, to list it fast and see what each deployed thing does.
- **Solutions made ahead for EDs:** defaults already built for EDs, and a deployment only assigns
  them things: the assignment of general solutions to many deployments.
- **No deployments "a lo loco":** ordering what each solution is for, everything runs as a solution;
  loose launches are only for debugging, maintenance and the like. Those are Archi's, and Archi
  removes them after (the operator imagines so).
- **Removing a whole grouping** (a test's, for one): yes, and the CD node does it.
- **Infra is everything a user needs to run an ED with its own solutions.**
- **Each ED needs its own CRM connector:** nothing is shared between EDs.
- **Facts read for it (2026-11-25):**
  - Nothing running records who deployed it. SY.wf-rules keeps no owner for a WF; Archi infers which
    solution a WF or the user policy is by matching its saved manifests against what runs
    (`wf_declared_by`, `opa_policy_declared_by`, `src/bin/sy_architect.rs`); a node carries no owner
    at all.
  - A solution's manifest has no parameters: node names and configs are written out. The only
    template today is a runtime's: a node's config is written at its launch from the template of its
    runtime's version.
  - Removing what a grouping deployed kills nodes; an ILK with history is disabled, never deleted
    (the operator, 2026-11-11).

## 13. Notes, 2026-11-25 (later): a deployment fills the blanks its solution declares

- **The idea, agreed:** a solution made ahead declares what each deployment must give it (the ED it
  serves, from which its names come; its connector's credential; whom it escalates to; a business
  value), and a deployment fills those blanks and nothing more. A different flow is a particular
  solution: a new source in Archi (CI), deployed the same way. The CD never changes what a solution
  is; it completes it.
- **It leaves the operator thinking:** whether a deployment needs a manifest of its own, and maybe a
  verification by AI.
- **Facts read for it (2026-11-25), the AI checks that exist:**
  - Archi's design auditor: an AI that audits a solution's manifest before it is applied and
    submits a verdict (`run_design_auditor_with_context`, `src/bin/sy_architect.rs`). It looks at
    the source.
  - SY.admin's executor reviews each step of a plan with AI before running it
    (`semantic_review_executor_plan`, `src/bin/sy_admin.rs`): the step's fields and their shape
    against the action's help, never a secret's value (A-337).

## 14. Notes, 2026-11-25 (later): the ED is born from Cloud

- **Checks and manifest, as proposed:** a deployment has a small manifest of its own, which is also
  its record (its owner, the source and its version, the blanks' values, the nodes it made, its
  history); the concrete desired state is source plus values, computed. Fixed checks first; an AI
  only where judgment is needed (open).
- **The ED is born from Fluxbee Cloud.** There its identity data is added, and there the EDs are
  listed: born, killed, edited and so on, through Cloud's normal path.
- **Its birth is a fixed CI, a plain ED: the first layer.** Assigning it solutions comes after.
- **The operator's doubt:** whether to bring everything under capabilities, skills and roles, which
  were half built in Archi.
- **Facts read for it (2026-11-25):**
  - Built: an agent's cognitive definition
    ([identity-v2.1-agent-definition-addendum](identity-v2.1-agent-definition-addendum.md)). Archi
    creates role, skill, handbook and personality assets, immutable and named by their hash
    (`blob://agent-assets/<hash>.json`), and lists, reads and deletes them; SY.admin's
    `set_ilk_definition` puts the hashes on an agent's ILK; `ai.generic` composes its prompt from
    them and recomposes it when identity's SHM changes.
  - A role is what one agent does (one per agent), and Archi's handbook keeps roles reusable: a role
    names no channel and no tool. "Role" in a company (sales, collections) is another thing with the
    same word.
  - "Capability" is no concept in the code.
  - A solution's manifest refuses an `identity` section, so a solution cannot carry its agents'
    definitions today: they are set apart, with `set_ilk_definition`.
  - Cloud's normal path is Cloud → the edge → IO.cloud → SY.admin, over the list of exposed actions
    ([io-cloud-api](io-cloud-api.md)).

## 15. Notes, 2026-11-25 (later): the list is the CD node's

- **Cloud does not keep the list of EDs.** SY.admin must be able to create everything and see what
  exists. The keeper is the CD node: a list of the deployments in the infra, where an ED is one of
  them, and the capabilities attached to an ED are listed there too, as deployments.
- **Roles, capabilities and the rest are messy,** to review better; a priori the operator likes the
  two levels: at the ED's level, a responsibility, a capability and a company role are one thing, a
  solution deployed in the ED; at an agent's level, the role, skills, handbooks and personality
  already built, which each solution would declare for its agents (the manifest refuses them today).
  The ED's personality is its conscious's, in the first layer.
- **Facts read for it (2026-11-25), an ED against identity's rules today:**
  - Only a person may hold an email: identity refuses one in a non-human ILK's identification
    (`src/bin/sy_identity.rs`, "Only a person has an email").
  - `set_ilk_definition` takes only an ILK of type `agent` (`INVALID_ILK_TYPE` otherwise).
  - The number or address an agent writes from today is its IO node's configuration (§3), not a
    channel of any ILK.

## 16. Notes, 2026-11-25 (later): the order's path, and the ED is a person

- **The CD node's name:** `SY.cd`, or `SY.cdeploy` (open).
- **The operator's picture of the path:** SY.cd takes orders from Cloud, and from there runs in the
  infra what it knows a deploy needs, using SY.admin and reading Archi's CI; SY.admin runs the
  commands SY.cd asks, in the order and the way the deploy needs. The operator finds Cloud → SY.admin
  → SY.cd → SY.admin "medio complicado".
- **The ED is a virtual person** (the operator: the ED's first difference). It has all a person can
  have: email, phone, Slack, a LinkedIn identity and so on; for every purpose but the legal ones, it
  is a person.
- **Still pending:** the mixing of channels, and the full analysis of the conversations beyond
  cognition's analysis of today.
- **No two EDs share a number,** but they may use a common one, such as the company's phone: an IO
  of its own, special for that, a common resource.
- **The ED's ILK type:** maybe only a flag that says virtual or real, and nothing more; touch little.
- **Facts read for it (2026-11-25):**
  - The same path exists today for WFs: SY.admin hands a deploy to SY.wf-rules, and SY.wf-rules
    launches, rebinds, restarts and deletes its WF nodes through SY.admin with the node actions
    every launcher uses; the admin lets it act only on its own hive's `WF.*` nodes
    (`go/sy-wf-rules/node/node_lifecycle.go`, [wf-standard-path-v1](wf-standard-path-v1.md)).
  - Archi's plans run the same way: Archi builds a plan, and SY.admin's executor runs it step by
    step, in order.
  - Every user action goes through SY.admin (the operator, 2026-10-15), and IO.cloud relays only to
    SY.admin: Cloud reaches what SY.admin exposes to it.
  - Identity's shared memory gives each ILK a 16-bit `flags` field (`IlkEntry`, `src/shm/mod.rs`),
    of which four bits are in use (`FLAG_ACTIVE`, `FLAG_DELETED`, `FLAG_STALE`, `FLAG_FROZEN`). A
    "virtual" bit fits there with no change to the layout, and a reader that does not know it
    ignores it. A person's rules (an email, channels, a complete registration) would then hold for an
    ED as they are.
  - A new type value would read as `unknown` to a router or an SDK that does not know it (the fail-safe
    against a byte up-converted to `system`, `src/router/mod.rs`); a flag bit does not have that cost.
  - Each ILK in the SHM carries a `handler_node` (its identification's `node_name`), and the router
    gives it to OPA with the ILK's type and definition. A node that answers for an ILK has a place
    there already (for the instances, at the end).

## 17. Notes, 2026-11-25 (later): closed points, and an id across channels

- **Closed:** the CD node is **`SY.deploy`**; Cloud's order goes through SY.admin, as WFs do; the ED
  is a virtual person, a person's ILK with a flag.
- **IO.cloud is system** (the operator): Cloud does not work without it, so `SY.cloud`, the same
  naming slip as io.web (FINDINGS A-363, with the open-source install's question).
- **The large topic: the mixing of channels,** and the concepts that cross channels, or news. The
  operator: messages will need another id that joins that, to analyze it as a subdomain of the
  others.
- **Facts read for it (2026-11-25):**
  - A message's meta carries `src_ilk`, `dst_ilk`, `ich`, `thread_id`, the memory package and a
    `context` (where the trace rides), among others (`Meta`, `crates/fluxbee_sdk/src/protocol.rs`).
    Its `scope` is the delivery's (`global` for a broadcast), not cognition's.
  - **The news already crosses channels, by person.** Cognition's news are the episodes of a
    conversation's people: public gossip, not memories or feelings, kept for the whole
    installation, fading with time (halved every 7 days), each belonging to its protagonist. An
    agent gets up to 5 of its conversation's people, by weight, in its memory package, and never
    passes them on ([cognition-hands-v1](cognition-hands-v1.md) §12.3 and §12.4; package version 5).
  - What does not cross channels is the rest of the package: memories, feelings and the last turns
    are per communication `(thread_id, agent ILK)`.

## 18. Notes, 2026-11-25 (later): the pair, and two EDs

- **Start with the pair** (the operator), but not only ED and person: **ED and ED** too. The
  example: two EDs of one company, one in sales and one in project development, talk to learn
  whether a billing is approved. They need a chat, and maybe an email after: they talk through
  channels, as people do.
- **Facts read for it (2026-11-25):**
  - An inbound message from an IO carries the person's ILK as `src_ilk` and no `dst_ilk`
    (`build_inbound_user_message_to_router`, `nodes/io/common/src/router_message.rs`).
  - An agent's reply carries the person as `dst_ilk` and the agent node's own ILK as `src_ilk`,
    stamped by the runtime (`build_reply_meta`, `crates/fluxbee_ai_sdk/src/message.rs`). So today
    the other end of a conversation is the agent node, not a person it speaks for.
  - Cognition analyzes the turns of people with no agent at either end; between agents it keeps only
    the immediate memory ([cognition-hands-v1](cognition-hands-v1.md) §12.3, 2).

## 19. Notes, 2026-11-25 (later): the IO is assigned by configuration

- **Agreed:** in the messages the ED is the person (its IO marks it on the way in, the reply goes out
  as the ED) and the conscious is the hand that wrote.
- **By configuration** (the operator): expand the configuration that exists. Assigning an IO to an
  agent or to an ED is the config's; it is not restricted to an ED: the config assigns the IO to a
  person's ILK in general, virtual or real.
- **Facts read for it (2026-11-25):**
  - The IO family shares one inbound configuration (`InboundConfig`,
    `nodes/io/common/src/inbound.rs`): its TTL and dedup, `dst_node` (from `io.dst_node`, the node
    every inbound message goes to), `provision_on_miss`, the blob runtime and the tenant the node
    runs as. The assigned ILK would sit next to `io.dst_node`.
  - The same person on two channels of one tenant can already be one ILK: an `ILK_REGISTER` with an
    email a person of that tenant has merges the temporary ILK into that person (`merge_registration`,
    `src/bin/sy_identity.rs`; also `ILK_ADD_CHANNEL` with `merge_from_ilk_id`). Only a temporary
    person of the same tenant merges. D13's open part is across tenants.
  - Only the frontdesk and the orchestrator may register. A stranger reaches the frontdesk through
    the router's force rule (a temporary sender goes to the frontdesk), which applies only to a
    message the router resolves; an IO with `io.dst_node` sends straight to that node, and its own
    frontdesk gate is off by default (`nodes/io/common/src/frontdesk_gate.rs`). So today a stranger
    who writes to an agent's IO reaches the agent and stays temporary.

## 20. Notes, 2026-11-25 (later): the frontdesk stays the one registrar

- **The ED does the human part** (the operator: *"sí, es el humano"*), but the idea was that the
  frontdesk is the only interlocutor for registering, and it has two ways: by command, and by a chat
  with the human.
- **Facts read for it (2026-11-25), SY.frontdesk.gov** (`nodes/gov/ai-frontdesk-gov/README.md`):
  - A core system node on the motherbee, autonomous, with two inputs. The command,
    `frontdesk_handoff`: already structured data (`register_human` from IO.cloud, for one), with no
    LLM, taken **only from an IO node** (the sender the router stamps starts with `IO.`; any other
    gets `INVALID_REQUEST`). The chat: its LLM gathers the data and calls its own `ilk_register`.
  - **Vouched and claimed:** only a handoff's own `subject.email` is vouched, and a vouched email a
    person of the tenant already has merges the temporary ILK into that person (`MERGED`). An email
    typed in a conversation is `claimed_email`: stored, never merged on.
  - So what an agent learns in a chat ("soy Ana, mi mail es `ana@acme.com`") is a claim and joins
    nothing; a join needs what a channel vouches.

## 21. Notes, 2026-11-25 (later): the general circuit, kept simple

- **The frontdesk will get complicated** (the operator): until now it is lax, for testing. The
  channels are there; the process needs reinforcing. Ana would become a "user" of the system, which
  at first will need a mechanism and maybe an approval. For now, simple: close the general circuit,
  which the operator believes is built.
- **It is built (read 2026-11-25):**
  1. A stranger writes: the IO provisions a temporary ILK for them in its own tenant
     (`provision_on_miss`).
  2. The IO's frontdesk gate (io.slack and io.wapp, `nodes/io/common/src/frontdesk_gate.rs`): for a
     sender not `complete`, it sends the frontdesk a structured handoff with the channel and the
     address, then delivers the message anyway (a gate that does not hold). Off by default, on with
     `io.frontdesk.enabled`; its handoff goes as a `user` message since the fix of 2026-10-02.
  3. A message the router resolves: a temporary sender is forced to the frontdesk.
  4. The frontdesk registers by command or by chat, merges on a vouched email, never on a claimed one.
  5. IO.cloud's `register_human` hands a vouched email: Cloud accounts register that way.
- **What the circuit does not give an ED yet:** the IO's assignment to a person (§19, new config);
  a join across channels, since the gate's handoff carries no email (fine for now); and **an email
  IO, which does not exist**: the IO nodes are io.api, io.blob, io.cloud, io.linkedhelper, io.slack,
  io.wapp and io.web (`nodes/io`).

## 22. Notes, 2026-11-25 (later): the company's people and their roles, what exists

- **An ED has an email, no matter what** (the operator: inevitable). So an email IO is part of what
  the ED needs (§21: none exists).
- **The company's people and their roles:** to order it if needed, reviewing well what exists first
  (the operator: there is something).
- **What exists (read 2026-11-25):**
  - **Identity v2's roles and capabilities, retired.** Tags from a controlled vocabulary (roles such
    as `operator` or `supervisor`, capabilities such as `billing` or `escalation`)
    ([history/10-identity-v2](history/10-identity-v2.md)). Never built: `ILK_REGISTER` and
    `ILK_UPDATE` reject `roles` and `capabilities`, and identity keeps no vocabulary.
  - **Identity v2.1's agent definition, built** (§14): role, skills, handbooks and personality by
    hash, for `agent` ILKs only.
  - **Identity v3's claims, drafted and not built**
    ([future_implementations/10-identity-v3](future_implementations/10-identity-v3.md), 2026-04-13;
    [the claims and normative model](future_implementations/fluxbee_identity_claims_normative_model.md)).
    A descriptive model: *"identity describes, the normative layer orients, enforcement acts"*.
    - A claim is a statement about one ILK, with exactly one facet: `domain` (what it may speak
      about: `billing`, `sales`), `function` (what it knows how to do: `can_invoice`, `can_refund`)
      or `responsibility` (what it is assigned to handle as a duty: `billing_intake`). Declared by
      the ILK itself, by an authority or by the system; a key in the code's canonical catalog is
      `canonical`, any other is emergent (not for hard authorization).
    - **Recognition:** another ILK recognizes a claim, explicitly and on record.
    - An institutional role (office, jurisdiction, a charter's reference) for gov and system nodes
      only. The normative layer (a constitution, charters) is documents.
    - Nothing of it is in the code.
  - **Companies and their members are Cloud's** ([io-cloud-api](io-cloud-api.md) §8; the operator,
    2026-10-14 and 10-15): Fluxbee keeps the infrastructure (identity, permissions, what is spent),
    Cloud keeps companies, members, billing and the law.
  - **A relation between two people** (one's supervisor, who reports to whom) is in no design and no
    code: v2's `supervisor` was a tag, v3's claims are about one ILK.

## 23. Notes, 2026-11-25 (later): people and roles, simple first

- **The operator:** simple, and without v3 for now, but with everything: the hierarchy,
  responsibilities, and capabilities made explicit by the solutions assigned. Long; start simple, to
  learn and tune it before solving it. Do not mix it with what exists for agents in Archi.
- **Facts read for it (2026-11-25):**
  - The words taken: an agent's *role* and *skills* are its cognitive definition (v2.1, Archi's
    assets), and identity rejects the fields `roles` and `capabilities` as v2's legacy.
  - Nothing changes a person's data after the registration: `ILK_UPDATE` only adds channels, and
    only SY.orchestrator may send it. Cloud's `register_human` stores `display_name`, `email`,
    `phone`, `company_name` and a free `attributes` object, once.
  - An agent cannot read identity: the base tools are the thread state, the artifact generators,
    `get_current_time`, `read_blob` and the HTML pages (`docs/reference/agent-tools.json`). What
    reaches it about people is the message, the turns and the news.
- **A first shape, proposed in the talk (for the review, not decided):**
  - **For people only** (a person's ILK, real or virtual), never an agent node's. Its own words, so
    it does not mix with Archi's agents: a **position** (free text, "sales manager"), **reports to**
    (another person's ILK: the hierarchy) and **responsibilities** (short free texts).
  - **A human's** position, boss and responsibilities are typed by the company's admin.
  - **An ED's** position and boss are typed when it is hired; its **capabilities are not typed:**
    they are its deployments in SY.deploy, each with its why.
  - **Its home: identity,** on the person, the one place for humans and EDs; outside the shared
    memory, since no node needs it at each message. Written through SY.admin (Cloud through
    IO.cloud, Archi, the HTTP API), by a new action.
  - **Read by** Archi and Cloud through SY.admin, and by the ED's conscious through a new tool:
    "my boss", "who in my tenant handles X" (it answers the tenant's people with their positions
    and responsibilities, and the model judges).
  - **Free text, no catalog:** learn first, tune later.
  - **Against the decision of 2026-10-14/15** (Cloud keeps companies and members): this is
    knowledge for the EDs, neither a membership nor a permission; Cloud stays where the admin edits
    it, and Fluxbee keeps it because the ED acts on it here (the operator, 2026-10-30: before moving
    data, ask what acts on it).

## 24. Notes, 2026-11-25 (later): born with its company, and identity kept small

- **An ED is born with its company** (the operator): Cloud's request that creates it carries the
  company. To ask of Cloud's contract when it is written.
- **The agents' tools are an unfinished topic:** an agent will need tools, mainly. Reading a blob is
  essential (it exists: `read_blob`); maybe access to the shared memory's data.
- **Identity owns the people's data, agreed; the question is how it arrives** (another command?).
  Nothing large in identity for this.
- **Facts read for it (2026-11-25):**
  - A person's `identification` is a free JSON object, already filled by Cloud's `register_human`
    (`phone`, `company_name`, `attributes`), kept in identity's database and its replication; of it,
    the shared memory holds only the display name and `node_name` (`handler_node`).
  - The one piece missing is changing it after the registration: `ILK_UPDATE` only adds channels,
    and only SY.orchestrator may send it.
  - An agent's tool already goes through SY.admin: `publish_html_page` publishes through SY.admin
    (`nodes/ai/ai-generic/README.md`).
  - Reading identity's shared memory is a node's everyday read (the SDK's `resolve_*` functions,
    `crates/fluxbee_sdk/src/identity.rs`; `ai_node_runner` reads its own definition's hashes), and
    one of the accepted exceptions to "everything through SY.admin" (the operator, 2026-10-15).

## 25. Notes, 2026-11-25 (later): the extra data in a blob, its name in the SHM

- **The operator's call:** the extra data (what does not fit in the shared memory) goes in a blob the
  agents read, and the shared memory keeps its place, its name. The same pattern as an agent's
  definition: assets in the blob, their references in the SHM.
- **Facts read for it (2026-11-25):**
  - Identity's shared memory is versioned (`IDENTITY_MAGIC` "JSID", `IDENTITY_VERSION` 6) with a
    fixed 1160-byte `IlkEntry`; a reader refuses another version, and the Go SDK mirrors the
    offsets (`go/fluxbee-go-sdk/identity_shm.go`). Version 6 came with the agent definition's
    hashes (`8f8e8a7c`): a new field means a new version, with every reader updated together.
  - Each `IlkEntry` ends in **8 reserved bytes**, written as zeros by identity and read by nobody
    (the Go SDK reads the id, type, flags, display name and handler node).
- **A shape for it (for the review):**
  - **The blob:** one JSON per person and version, `people/<ilk_id>/<version>.json` (company,
    position, reports to, responsibilities, and whatever extra comes later), written once; a change
    is a new version.
  - **The name in the SHM:** the 8 reserved bytes hold the profile's version as a number (0, none);
    the ILK id is already in the entry, so id and version name the file. No new field, no new SHM
    version, and a reader that does not know it ignores it.
  - **Written by identity,** the owner, on the update command of §24; **read locally** by an
    agent's tool: the SHM entry, then `read_blob`, with no request to anyone.
  - **Syncthing's lag** (A-338: on another hive a message can arrive before its blob): the SHM can
    name a version whose file has not arrived; the old versions stay, so a reader takes the newest
    one present.

## 26. Notes, 2026-11-25 (later): the design and its panel

- **The operator:** before any code, a complete document with everything talked, then a panel
  review to check it all, then choose what to touch. The design is
  [digital-executive-v1-design](digital-executive-v1-design.md); a panel of five reviewed it the
  same day (its §17). The operator: the panel's problems are talked all together.

## 27. Notes, 2026-11-25 (later): its identity on the internet

- **The operator's material:** two methods and their combination, taken as ideas to adapt
  (design §12.2): a domain and open standards (`did:web` or `did:webvh` plus `agent-card.json`);
  keys alone (`did:key` plus credentials); both combined. Also: the card is a passport, with no
  channel in the public card and the direct channels only in the extended card.
- **Why it goes in this design:** part of its data is shared with what identity keeps (the
  profile).
- **Private data stays private; take people as the standard.**
- **Everything through Fluxbee, with the edge.**
- **The A2A interface:** the first draft named a new IO for it; the operator asked to talk it, to
  simplify it.

## 28. Notes, 2026-11-25 (later): the easy part first

- **Stages, the easy part first** (the operator): first the DID document and the credential the
  company signs, which need no interface; the A2A card later, and only while it is free (*"mientras
  que sea gratis, sino no vamos por eso"*).
- **Not io.api:** it does not serve for this; better not to mix. How to expose identity, only for
  this, is seen in its moment.
- **The name:** no problem. The one problem, not one for now: names repeat (first and last name);
  later, see whether they repeat, or move to A2A.

## 29. Notes, 2026-11-25 (later): the calls on the panel's findings

- **The recommendations, one by one** (design §17.6): the operator, *"sí a todo"*, with two notes:
  - **The profiles' folder:** review the code and multi-node: *"sería como activar un área de system
    que syncthing, solo revisar"*. Reviewed (design §10.5): the sibling of Archi's agent-assets
    folder, a dist folder the motherbee sends and the workers receive.
  - **ED–ED talk out of the first stage:** *"ok por ahora pero veremos el tema seguro"*.
- **Capacity:** about 150 EDs is fine now.
- **8.x is not untouchable:** reinstall it if a change needs it.

## 30. Notes, 2026-11-25 (later): the order of the work

- **The order, agreed** (design §15): the base of identity and security; a minimal SY.deploy and a
  plain ED's birth; the profile; the identity on the internet's stage 1.
- **The email IO:** to see whether it is needed now, to test with; maybe it goes with the IO
  topics; talked about when needed.

## 31. Later questions (not yet)

- The ED's agents' tools: which ones, and what of the shared memory they read.

- The frontdesk's reinforced process: a contact who becomes a "user", its mechanism and approval.

- The common IO (a company's phone shared by its EDs): whose deployment it is, and which ED answers
  a message that comes in through it.

- The line between infra and an ED's deployments: a hive, a tenant's provider key in SY.vault, an
  edge exposure (a solution's manifest declares hives in its topology today).

- How a message reaches one of the conscious's instances, and the order within a person's line (left
  for the end).
- The person who is two ILKs (D13).
- What the manager node keeps, what identity keeps, and where the ED's list of ILKs lives (read by
  every node: shared memory?).
- The core: what "something more" holds besides IO and AI (an agenda: the tasks on timers of §1.2?).
- The company's people and their roles in Fluxbee. An earlier decision to weigh
  ([ilk-tenant-model-v1](ilk-tenant-model-v1.md), the operator 2026-10-14 and 10-15): companies,
  their members and billing live in Fluxbee Cloud; Fluxbee keeps flat relations with no rights, and
  a tenant is a cost center, never a company. Knowing one's supervisor is new: knowledge for the
  executive, not a permission.
- A responsibility against a solution: what a template holds, and what Archi makes to measure.
- Its definition: which part is the executive's (its personality, who it is) and which is each
  responsibility's (what it does).
- Its channels: owned by its ILK, and the IO nodes that carry them.
- Its identity on the internet: `did:web` / `did:webvh` + `agent-card.json`, `did:key` +
  Verifiable Credentials; who issues and who verifies.
- Fluxbee Cloud's flow: create one, assign a role, add solutions; what Cloud stores and what the hive
  does.
- Its costs (its tenant), its responsibilities, its permissions, its lifecycle (an executive that
  made history is disabled, never deleted).

## 32. Notes, 2026-11-27: the ED's identity lives in identity

- **The operator, after the cleanup (0.1.155, 0.1.156):** stage 2's four points are agreed as
  proposed (the conscious speaks as the ED from its config, SY.deploy's admin row by classes of
  actions now, no WhatsApp channel on the ED, the IO's person checked once at its config), but they
  are partial to the global design. On the global: where does the ED's real identity live, only in a
  flag that says the ILK is a virtual person? Data is missing in identity, and with it "who is the
  ED" is resolved. At least, as talked, the JSON's reference in identity, so that everyone can know
  it internally: the ED's layer 2 public inside Fluxbee, its layer 1 public on the internet. Easier
  than putting SY.deploy into this: SY.deploy needs the plan and the data to create the ED, but then
  it only creates, and does not keep the ED's data, as the orchestrator with the nodes.
- **Facts read for it (2026-11-27):**
  - **What identity keeps of an ED today:** its ILK, of type human, with the virtual flag; its
    display name and company in `identification`, in the database. Of it, the SHM holds only the
    display name, the flags and `handler_node`.
  - **Already decided** (design §10.4, notes §25): a person's extra data in one JSON file per
    version, in a folder of its own that the motherbee sends and the workers receive (design
    §10.5), with its 16-hex hash in the `IlkEntry`'s 8 reserved bytes, written by identity on a new
    command from SY.admin. It was made for the profile (position, boss, responsibilities), and for
    people only.
  - **The precedent the operator names:** the orchestrator registers each node's ILK in identity at
    spawn (`ensure_node_identity_registered`, `src/bin/sy_orchestrator.rs`) and keeps only the
    node's deployment history. From then on, identity keeps the node's identity.
  - **The question open since the start** (§31; design open question 16): where the ED's list of
    ILKs lives, and whether every node reads it.
  - **Nothing in the SHM says which person a node's ILK works for.** An IO's assigned person is its
    config (design §7.1), and so was the conscious's `speaks_as` in stage 2's draft.
- **Proposed in the talk (2026-11-27), for the operator's call:**
  - **The ED's document:** the profile's JSON grows into the ED's document, kept by identity.
    - **Layer 2, inside Fluxbee:** its names, company, personality and profile, and its parts: the
      conscious (node and ILK), each channel (type, address, its IO's node and ILK), and later each
      responsibility's agents.
    - **Layer 1, on the internet:** the part a person would expose, from which the DID document and
      the card are made (design §12.3).
  - **The relation, in the SHM:** each part's ILK names the person it works for and its role
    (conscious, channel, agent), so that "is there an ED behind this node, and is it its soul" is one
    read of memory, as `handler_node` is. A new field: `IDENTITY_VERSION` 7, with every reader at
    once (the router, the SY nodes, the Rust and Go SDKs and their nodes). The work done once.
  - **SY.deploy creates and records what it did.** At the birth it hands identity the ED's data and
    each part as it makes it, through SY.admin. After that, a change goes to identity through
    SY.admin.
  - **What it changes:**
    - SY.deploy's records keep only deployments. Cloud's tree comes from identity (the ED and its
      parts) and from SY.deploy (what was deployed, its version, its state).
    - The conscious and the IO would read their person from identity, not from their config. Today's
      assignment of an IO by its config (notes §19) would move to identity.

## 33. Notes, 2026-11-28: an ED is a solution, and SY.deploy only deploys solutions

- **The operator, after stage 2 (0.1.157–0.1.161):** SY.deploy is not the only one that knows how an
  ED is made. In general an ED is a solution generated by Archi and listed in its CI. Archi cannot
  change everything of that solution: there will be template or system solutions that come with the
  software. So SY.deploy, when it creates an ED, simply deploys a solution, as it deploys the others
  thought of as special functions associated to an ED to make a complete tool: not only the ED, also
  ad hoc functions, or functions that are extensions the ED uses. Archi holds the list of solutions
  ready in the CI and passes it to SY.deploy; Cloud reads that list, so that when a user creates an
  ED it assigns it the parts it needs from the list.
- **What it changes of the earlier calls:** stage 2's call 1 (2026-11-26) put the plain ED's source
  inside SY.deploy, built into its binary. Now the plain ED is a system solution of Archi's CI, which
  ships with the software and Archi cannot change at will; SY.deploy keeps only the copies Archi
  publishes to it (agreed on 2026-11-26: a publish is an event, SY.deploy copies and keeps it).
  *Revised on 2026-12-04 (FINDINGS A-427): one store, which Archi writes and SY.deploy reads;
  nothing is published, and SY.deploy copies a version only when an order takes it
  ([package-catalog-one-store-v1](package-catalog-one-store-v1.md)).*
- **Facts read for it (2026-11-28):**
  - SY.deploy already keeps its sources as copies (`state/sy-deploy/sources/<id>/<version>.json`)
    and reads them through one reader; the built-in `plain-ed` 1 is one of them.
  - A deployment into an existing grouping is already its model: a responsibility is another
    source deployed into the ED's grouping, each with its record.
  - Archi's saved manifest (`SolutionManifestV2`) has no blanks, no person it founds, no node roles,
    no released versions; `plain-ed`'s format has all of them.

## 34. Notes, 2026-11-28 (later): Cloud's screen, the kinds of solution, a deploy in pieces

- **The operator, Cloud's screen:** the user builds an ED from the solutions available, released in
  Archi's CI. The screen lists the EDs; a button starts "create an ED", where the user loads all its
  data; while it deploys, a timer waits for the confirmation. Afterwards the user can add to that ED
  other listed solutions.
- **Kinds of solution** (the operator, three for now, names left to me):
  - **`executive`:** the base of an ED; it founds the ED (the plain ED is the system one);
  - **`capability`:** an extension of an ED's capabilities, deployed into one ED;
  - **`infrastructure`:** general for all of a tenant's EDs, deployed into the tenant's infra
    grouping.
- **The deploy goes in pieces** (the operator: the most controlled, opinions accepted): the
  executive first, each capability after, each its own deployment with its own state and timer.
- **The points of §33 are right** (the operator): a deployable package format in Archi's CI, system
  solutions that ship with the software and Archi cannot edit, Archi's publish, an ED composed of
  parts.
- **Proposed in the talk:** two attributes besides the kind, so that the kinds stay three:
  - **origin:** `system` (ships with Fluxbee, locked), `catalog` (Archi's standard), `custom` (made
    by Archi for one tenant or one ED);
  - **offered to:** every tenant, one tenant, or one ED (a custom one).

## 35. Notes, 2026-11-28 (later): what a capability is

- **The operator:**
  - a capability always works behind the ED; it can be a set of agents associated to reach an
    objective. Loops are seen later; nothing restricts them now;
  - custom capabilities are made for the tenant, not restricted to one ED. If one is restricted, it
    is only a flag in the CI: all EDs, or ED xx;
  - no capability talks with people. It may have IOs to read external systems, never people.
- **So, for the package:**
  - a capability's nodes are agents, and IOs to external systems; none is a channel to people;
  - each works for the ED it is deployed into (`works_for`), never speaks as it (no `speaks_as`);
  - offered to: the tenant (custom) or every tenant (catalog), with an optional flag in the CI that
    narrows it to all EDs or to named EDs.

## 36. Notes, 2026-11-28 (later): how the conscious uses a capability

- **Agreed (the operator, "me cierra, es coherente… 1 a 1"):** one entry agent per capability; the
  conscious learns its capabilities from identity (the ILKs working for its ED as `agent`, marked as
  the entry, with their definitions' descriptions); a role `connector` for a capability's IO to an
  external system, next to `conscious`, `channel` and `agent`.
- **Found against an earlier decision, to talk before the build** (docs/wf-orchestration-v1.md §2,
  the operator, 2026-10-27): *AI agents are pure responders*; an agent answers a message, its timers
  live in a WF; no `send_message` in the AI node (removed in 0.1.89); whenever several agents take
  part, a WF sits at the IO node's exit and routes by node names written in its definition. The
  proposed tool "ask capability X" has the conscious send a request to another agent.
- **The two ways, for the operator's call:**
  - **a request inside the turn:** the tool is a request and its answer, within the conscious's
    turn, bounded in time, only to the entries of its own ED's capabilities. The conversation's
    destination does not change: the person talks to the conscious, which answers; the capability's
    answer comes back as the tool's result. Nothing starts an exchange outside a turn, and no timer
    lives in the agent;
  - **a WF in the ED's path:** the conscious answers with a structured intent, and a WF at the IO's
    exit sends it to the capability's entry and brings its answer back to the conscious (Case 3's
    consultation). SY.deploy would write and rewrite each ED's WF as capabilities come and go, and the
    conscious could not use a capability in the middle of a turn.

## 37. Notes, 2026-11-28 (later): a WF at each capability's door

- **The operator:** every capability's entry is a WF, by convention. Depending on what the
  capability does, the WF talks to different agents and routes; no AI stands in the middle, and
  different actions can be programmed.
- **Facts read for it (2026-11-28):**
  - A WF's `start_from` is never `SY.*`, `RT.*` or `AI.*` (docs/wf-orchestration-v1.md §5.2, Case 1):
    an agent only answers, so its message is never a request; an agent the WF also asks would have
    its late answer start a new instance, the WF↔AI loop of A-118.
  - A WF always sends `user` messages (Case 0); it has no answer to a request. A message from a WF
    to an agent starts a new turn of that agent.
  - The consultation pattern (Case 3) is a WF asking an agent and branching on its structured
    answer.
- **What it needs, proposed:**
  - **the conscious may start its capabilities' entry WFs:** `start_from` takes exactly the ED's
    conscious, its node name written into the WF by SY.deploy; the WF never sends to the conscious
    but its answer, so A-118's loop cannot happen;
  - **a WF answers the request that started it:** a `reply` action that sends the answer to the
    starter as the response to its request (its trace), never as a new message, so the conscious
    gets it as its tool's result within its turn;
  - **the conscious's tool** "ask capability X" sends the request to the entry WF and waits for the
    answer, bounded in time;
  - **discovery:** the entry WF's ILK works for the ED with a role of its own, `capability`; the
    agents behind it are `agent`, its IOs to external systems `connector`. The capability's name,
    description and the requests it takes go in the ED's document, written by SY.deploy at each
    deployment, which the conscious reads.

## 38. Notes, 2026-11-28 (later): the WF door agreed

- **The operator:**
  1. yes: the WF answers only the ED; that a WF receives messages is fine, it acts on events, a
     timer or a message;
  2. yes: the `reply` action is part of extending the WF as its uses need;
  3. yes: the ED must have the functions to know how to talk to a capability, read from the WF's
     help, so that changing the WF's program needs nothing but that, and the rest adapts.
- **Facts read for it (2026-11-28):** a WF node already answers `HELP` with its definition's
  `description`, its states and its `input_schema` (`handleWFHelp`, `go/nodes/wf/wf-generic/node/
  dispatch.go`). A WF's name is `[a-z][a-z0-9]*(\.[a-z0-9]+)*` (`go/sy-wf-rules/node/types.go`), so
  `collections.ed4qm7k2xa` is one.
- **So:** the capability's interface is its entry WF's definition, its `description` and
  `input_schema` (with each action's own description), read by the conscious through the WF's help.
  The ED's document need not list the requests.
- **Next:** stage 3's build design, consolidated: [digital-executive-v1-stage-3](digital-executive-v1-stage-3.md).

## 39. Notes, 2026-11-28 (later): the operator's review of stage 3

- **Behind the ED:** a capability is sometimes behind one ED and sometimes behind all of them, but
  always behind the ED type.
- **The door is a normal WF:** not only the conscious starts it; a timer can too. If an ED asks a
  capability for something that takes long, a timer wakes it. It is not a special WF: a normal one
  doing this function with an ED.
- **Call 1, the system packages:** yes, the system is autonomous. The .deb's solutions are not
  special, only read-only for Archi; the path is the normal one: Archi has a CI ready and publishes
  it to SY.deploy. When everything starts, Archi finds what it has and publishes its CI; until that
  ends nothing does anything, and it is fast, since the CI is ready (released, read-only).
  *Revised on 2026-12-04: SY.deploy reads the CI's stores itself, so nothing waits for Archi
  ([package-catalog-one-store-v1](package-catalog-one-store-v1.md)).*
- **Call 2, the bound:** yes. Cloud's list never goes through an AI: SY.deploy knows it.
- **Call 3, releasing:** yes, only through Archi's chat, or it comes ready in the .deb.

## 40. Notes, 2026-11-28 (later): a capability for every ED, and a result that comes later

- **The operator:**
  1. yes: a capability for all of a tenant's EDs goes into the tenant's grouping, and its WF takes
     a request from any conscious of the tenant's EDs, checked against identity;
  2. a request that takes long must reach the person: the WF programs a timer with the answer or the
     message, the timer holding all the data to send what the WF sends; the simplest, maybe, left to
     me to judge whether another way is better.
- **My judgment:** the data lives where it already lives, in the WF's instance (its variables, kept
  with the instance), and the timer only wakes it. A timer holding a message would be a second copy
  of the instance's state, and a new kind of timer for SY.timer. Agreed with the operator's idea in
  substance: the WF's program decides when, the data travels with the request.
- **Facts read for it (2026-11-28):** a WF instance keeps variables (`set_variable`, `vars`) and
  wakes on its own timers; io.wapp sends any message that carries `meta.context.io.reply_target`
  (kind `wapp_post`), not only a reply to a message it just took; WhatsApp lets a business answer
  freely within 24 hours of the person's last message.

## 41. Notes, 2026-11-28 (later): identity, what it has and what may be missing

- **The operator:** talk about identity, what it has and what could be missing. Of the candidates
  (the profile; the ED's capabilities as capabilities; its addresses as real channels; its email;
  layer 1; the small pending ones), start with the addresses and the email; the operator's doubts
  are more with the capabilities (how to build it complete), left for the end.
- **Facts read for it (2026-11-28):**
  - An ILK record holds its type, registration, tenant, `identification` (free JSON), definition,
    channels, its mark and reason, the virtual flag, `works_for`/`work_role`, and the document with
    its hash (`IlkRecord`, `src/bin/sy_identity.rs`).
  - A channel's key is its type, address and scope; the scope is the ILK's tenant, and only Fluxbee
    Cloud's relay may name the installation-wide scope, for a `cloud` account (`resolve_channel_scope`).
    So a channel is unique within a tenant.
  - `ILK_ADD_CHANNEL` is taken from `IO.*` and the frontdesk only; SY.admin sends none.
  - An ED holds no channel today: its WhatsApp number lives in its document, and SY.deploy keeps two
    EDs off one number by its own records (stage 2's call of 2026-11-26).
  - The design of 2026-11-25 (§3) had decided otherwise: an ED's channels are its ILK's, like a
    person's, and no two EDs hold the same address.

## 42. Notes, 2026-11-28 (later): an ED's address as a sender

- **The operator's model of an ED's addresses:** an ED is like anything else in Fluxbee: it needs IO
  nodes, and SY.deploy launches them. Fluxbee Cloud builds a tree of the solutions: ED and
  infrastructure solutions are its roots, and each ED is assigned connections, which carry the
  credentials. An ED is always created with an email: the user gives the email and its credentials,
  the only thing asked at first. More IOs are added later as connections in the ED's branch, and an
  infrastructure's IOs go in its own branch. Cloud builds the top-level project from the solutions
  in Archi's CI.
- **The problem, explained again** (the first explanation mixed it with a mechanism): receiving
  needs nothing in identity, since the IO knows its ED by config and identity confirms it. The
  problem is recognizing an ED when its address arrives as a *sender* at another IO. An IO asks
  identity who an address is: `ILK_PROVISION` finds the holder, or creates a temporary person that
  the frontdesk later registers. An ED holds no address today. So when a person writes to two EDs at
  once and one answers all, the other's IO creates a temporary person for it: a false person in
  identity, the conversation's memory kept with it, and two EDs that may keep answering each other
  as clients. No ED has to write on purpose: on email it happens all the time (copies, answer all,
  forwards), on WhatsApp hardly.
- **The operator:** the casual registration was meant for clients, not for active users with
  capabilities or responsibilities. Within one tenant it is easy, and identity holds every tenant;
  an ED of another system is the hard part, with no global registry yet. The rule: if an ED holds
  that email address, it is that ED; if not, assume a human. And the company's people must be
  registered in Cloud, as valid users to operate (humans).
- **Facts read for it (2026-11-28):**
  - No email IO exists: no IMAP or SMTP anywhere in the nodes.
  - An ED takes channels as a person does since 0.1.155; only a merge is refused (`add_channel`).
  - A Fluxbee Cloud account is a `cloud` channel in the installation-wide scope, which only Cloud's
    relay writes. So an employee who writes to an ED by email today would get a temporary person of
    their own: a search by `email` does not find the `cloud` channel.
- **Proposed** (for the talk):
  - **The IO registers its own address on its ED,** once identity confirms it, with
    `ILK_ADD_CHANNEL`, as IOs already add channels. SY.deploy stays out of identity: the earlier
    idea of SY.deploy writing it through SY.admin is withdrawn.
  - **Inside the installation, identity is the registry.** An ED's address and a registered
    person's email are unique installation-wide, and an incoming address is looked up in this
    order: an ED's address; a person registered in Cloud; a contact the tenant already knows;
    otherwise a new temporary person. The casual registration stays for outsiders.
  - **Outside, every sender is a contact,** whatever it is: an ED of another system is, for us, like
    a human employee of that company. What matters with a machine is not looping. The email IO
    reads the marks machines put on their mails (`Auto-Submitted` per RFC 3834, `Precedence`,
    `List-Id`, a bounce's empty sender) and tells the ED. For machines that mark nothing, a bound:
    an ED that answered the same address N times in one thread within a short time stops.
  - **Places to check, later:** layer 1 (§28: the DID document and the credential the company
    signs, served from the company's domain) lets anyone check an ED with no central registry;
    between Fluxbee installations, Cloud knows the EDs it created. Neither is needed for this stage.
- **For point 4 (the email):** an email IO enters this stage, for the tests and for real use (the
  operator, though they do not like it): one node, IMAP to read and SMTP to send, since one address
  is one connection. plain-ed is born with an email, and WhatsApp becomes one more connection in the
  ED's branch.
- **The operator, on Cloud's users:** when people sign up, Cloud always creates their ILKs; that
  is how they become users. Everything Fluxbee Cloud has is created in Fluxbee (identity, for
  identity); Cloud keeps the external identity credential and the login, linked one to one with
  the ILK. In the code the link is the ILK's `cloud` channel, whose address is the email
  (`register_human` provisions it, io.cloud). So the employee is never missing: the lookup's second
  step only has to search the `cloud` channels by the email. And since an address exists once, an
  ED's email can be no Cloud user's login, nor the other way round.
- **Waiting:** the operator's call on the proposal.

## 43. Notes, 2026-11-28 (later): point 3 closed, and point 4 opened (the ED's email)

- **Point 3, decided (the operator):** the ED's addresses are channels of its ILK, each registered
  by the IO that carries it once identity confirms that IO (`ILK_ADD_CHANNEL`); SY.deploy stays out
  of identity. An ED's address and a Cloud user's email are unique installation-wide, and an
  incoming address is looked up in this order: an ED's address; a person registered in Cloud (the
  `cloud` channels, by the email); a contact the tenant knows; otherwise a new temporary person.
  Outside, every sender is a contact; the email IO guards against loops (the machines' marks and a
  bound).
- **The world's EDs (the operator):** knowing whether a sender is an ED of another platform will
  surely be solved someday; for now it stays as above. A2A maybe, if it costs nothing and improves
  this identification; is it a standard?
- **On A2A (answered):** an open protocol, begun by Google in 2025 and now under the Linux
  Foundation (1.0.0, checked in the design on 2026-11-25); no IETF or W3C standard, but the closest
  to one for agents of different platforms. Its card says "I am an agent, and this is how to talk to
  me", but nothing ties a mail's sender to a card, so it identifies no email sender. What it gives
  is a channel of the agents' own, instead of email. Who an ED is, is layer 1's first step (§28: the
  DID document and the credential the company signs). It stays as §28 decided: later, and only while
  it costs nothing (the card is a file; the endpoint where other agents talk is a new IO).
- **Point 4's outline (outside in):** what the user gives in Cloud (the email, and which
  credentials); where the connection lives; the node; identity (point 3); the mail itself (threads,
  several people in one mail, quoted text and signatures, HTML, attachments, spam and the machines'
  marks); the tests.
- **Facts read for it (2026-11-28):**
  - Stage 2's credential pattern: Cloud's `put_token` writes a vault key in the tenant; the order
    carries only the key's name; SY.deploy assigns it to the IO (`vault_assign`), whose config names
    it (`{type: vault_ref, resource_type, key}`).
  - Google: Workspace accounts take no user and password for IMAP or SMTP since 2025-05-01 (the end
    of "less secure apps"); OAuth is the way, app passwords only for some devices. IMAP and SMTP
    through OAuth take the `https://mail.google.com/` scope, which is restricted: a public app needs
    Google's restricted-scope verification and an annual security assessment (CASA) by an outside
    lab. Whether a company's own internal app is exempt is not checked yet.
  - Microsoft 365: IMAP and POP take OAuth only since late 2022; SMTP AUTH's basic authentication
    is off by default from December 2026 (an admin may turn it on for a time; the final date is to
    be announced in the second half of 2027).
- **Proposed** (for the talk): this stage takes a plain IMAP/SMTP connection with a user and a
  password (any server that still takes one, and the gates' own mail server in the lab), with the
  vault key and the IO built around an `auth` kind so OAuth fits later. Then Microsoft's OAuth (no
  paid assessment: one app registered, each company approves it), then Google's once its cost is
  decided (the assessment, or each company's own app). The OAuth flow is Cloud's screen, so it is
  Cloud's work.
- **Waiting:** the operator's call on the providers for this stage.

## 44. Notes, 2026-11-28 (later): two mail nodes, and the order to build them

- **A2A (the operator):** the most standard there is, but as a channel it is no longer identity
  only, it is a whole tool: no. The DID: yes (layer 1's first step, §28).
- **Two mail nodes (the operator):** Google takes an IO node of its own (`io.google.email`; Google's
  calendar and the rest are other nodes). Many users, more in Latin America, run cPanel or plainer
  mail servers, which take IMAP and SMTP. When the user creates a connection, they choose the node
  that handles it. The "connect" is Cloud's and already built: Cloud gets the credentials and puts
  them in the vault for Fluxbee. If either costs the same to build, Google first, since Cloud has it
  easy. Google's credentials can be enabled only after the weekend: to think what is worth doing
  first, or to emulate the mail in the IO node for the tests and delete the emulation once the
  credentials come.
- **Facts read for it (2026-11-28):**
  - The runtime naming policy takes several dots (`^[a-z][a-z0-9]*(\.[a-z0-9]+)*$`), so
    `io.google.email` is a valid runtime name.
  - Google's restricted-scope FAQ: the `https://mail.google.com/` scope (IMAP and SMTP) is only for
    apps that must delete mail at once, bypassing the trash; others may have to move to the Gmail
    API. So `io.google.email` speaks the Gmail API.
  - Google's OAuth: an app in Testing with an External user type gets refresh tokens that lapse
    after 7 days, for at most 100 test users; in production they do not.
- **Proposed** (for the talk): one mail core shared by both nodes (the mail itself: parsing,
  threads, the people in a mail, quoted text, attachments, the machines' marks and the loop bound,
  the address registered on the ED), and two transports: IMAP and SMTP in `io.imap`, the Gmail API
  in `io.google.email`. The order: the core with `io.imap` first, gated this weekend against a mail
  server of the lab's own on 8.x (internal only, a `.test` domain, never a relay); `io.google.email`
  next on the same core, gated when the credentials come. No emulation: it would test only our own
  fake, while the lab's server tests the real protocol, and it would be code to delete (no throwaway
  scaffolding in the repo).
- **For the Google node, from Cloud:** which Gmail scopes Cloud's app asks for; whether it is
  verified or in Testing (7-day tokens); what lands in the vault (access token, refresh token, client
  id) and who refreshes it.
- **Waiting:** the operator's call on the order.

## 45. Notes, 2026-11-28 (later): the order agreed, the IO scheme, and point 4's connection and node

- **The order (the operator):** agreed. The mail core with `io.imap` first, gated against the lab's
  mail server; `io.google.email` next.
- **A caveat (the operator):** no node tied to another through shared code, unless it is laid out
  in order from now; the case will come back many times; maybe in common, inside io. It was part of
  a general scheme for the IO nodes left for later: review it and draft a preliminary.
- **The preliminary:** docs/io/io-node-scheme-v1.md: the layers (the SDK, `io-common`, family and
  provider crates, nodes), six rules, applied now to the mail nodes, the rest for the talk. Read for
  it: no node depends on another today, but `io-common` holds each node's adapter config (seven
  modules, each used by its own node), against its own spec's channel-agnostic rule.
- **Point 4, the connection (proposed):**
  - A connection is a package of a new kind, `connection`, in Archi's CI. The system ones ship in
    the .deb: email by IMAP, email by Google, WhatsApp. Each holds one IO node and its blanks. Its
    secret is a vault key that Cloud writes, as with WhatsApp today (the order carries only the
    key's name); the address, the servers and the ports go in the deployment's config. A connection
    deploys into an ED's grouping (or an infrastructure's), and its IO works for the ED as its
    channel (role 2).
  - Creating an ED takes the executive package and one email connection, in the same order; the ED
    is born with both.
  - Consequences: SY.deploy gets no second path (a connection is deployed and removed as a
    capability is). Cloud lists the connections from the catalog, so choosing a connection is
    choosing its node. A new IO type comes as a package, with no code in SY.deploy or
    Cloud. SY.deploy refuses to remove an ED's last email connection. plain-ed loses its `io.wapp`
    and its `whatsapp` blank (WhatsApp becomes the `whatsapp` connection, added later), and the
    gate tools r160/r161 change with it. Cloud's IMAP form (the address, the servers, the user and
    the password) is new; Google's connect exists.
  - Before deploying, SY.deploy checks that the address is free (no ED holds it, no Cloud login),
    so Cloud gets the refusal at once.
  - For later: whether a capability's connectors (stage 3, role 4) become connections too.
- **Point 4, the node `io.imap` (proposed):**
  - One node per address: IMAP is one session per mailbox, and a process each keeps a failure and a
    credential to one mailbox.
  - Reading: IMAP IDLE where the server has it, a poll otherwise. The node remembers the last mail
    it read, and marks what it read as seen.
  - Sending: SMTP (465, or 587 with STARTTLS), then a copy in the Sent folder through IMAP, since a
    plain server keeps none: whoever opens the mailbox sees what the ED wrote.
  - Certificates on shared hosting (cPanel): `mail.<domain>` often shows the hosting's
    certificate. The connection then names the server's real host, as cPanel's mail settings show
    it; a check is never turned off.
- **Waiting:** the operator's calls on the connection and the node.

## 46. Notes, 2026-11-28 (later): what a connection is, and the node's state

- **The IO scheme (the operator):** right for now. The nodes are to be normalized so that someone
  outside can develop one: reserved names, common communication libraries, packaging (added to
  docs/io/io-node-scheme-v1.md §5).
- **The connection (the operator):** not so bad, but why? An ED may have more than one email, and
  only one identifies it: why tie those IOs rigidly to an ED?
- **Answered:** the package is not what ties the IO to the ED. It describes a connection type:
  which node handles it, the fields the user fills (Cloud draws its form from them), and how they
  fill the node's config. Without it, each new IO type takes code in Cloud and in SY.deploy; with
  it, a type comes by publishing, even one an outside developer made. What I did tie, and need not:
  the connection deployed inside the ED's deployment, and an ED's last email that cannot be
  removed. Both withdrawn.
- **Proposed instead, three things apart:**
  - **The email that identifies the ED:** one, part of its identity, given at its creation (the one
    thing required), unique installation-wide (point 3). It lives in identity, not in the IO:
    SY.deploy sets it when it creates the ED, as Cloud's relay sets a person's email when they sign
    up. This refines point 3; the IOs still register the addresses they carry.
  - **A connection:** an instance per credential, with a deployment of its own, from a `connection`
    package of the catalog.
  - **The assignment:** a relation, the ED a connection serves (`works_for` in identity, as today;
    shown under that ED in Cloud's tree). It can change, and an ED may hold several. A connection
    that moves takes its address with it; the identifying email never moves, since it is the ED.
- **IMAP and SMTP** (the operator: why both, does IMAP not do everything?): IMAP only reads and
  keeps the mailbox, and sends nothing. Sending is SMTP, as in every mail client. JMAP does both in
  one protocol, but cPanel's servers do not speak it. With Google, the Gmail API does both.
- **The node's state** (the operator: if it keeps something, that is the node's problem, but no
  operational records in the node; the copies stay on the mail server; Fluxbee keeps no mail):
  agreed. The copy of what the ED sends goes to the server's Sent folder. The mark of what the node
  read goes on the server too (a keyword of its own where the server takes one, otherwise seen),
  and at start the node reads what has no mark. The node keeps nothing; the loop bound counts in
  memory only, so a restart starts it again.
- **Waiting:** the operator's call on the three things apart.

## 47. Notes, 2026-11-28 (later): a connection's sheet, and the ED's creation flow

- **The operator:** a sheet that tells Cloud what an IO node needs from the user besides its
  credentials; they had thought each new node would take something built in Cloud. Can Cloud solve
  everything from such a config? It must handle several credential kinds (not all are OAuth); the
  credentials are Cloud's, and Fluxbee gets only the token; messaging handshakes too. It seems a lot
  for a config: is it possible, or is Cloud's module programmed apart when an IO package is made?
  `io.imap`: agreed.
- **Answered: possible, in two parts.**
  - **The sheet,** per IO type, in its package: the fields the user fills (their type, checks and
    help), which of them are secret (to the vault), and how they fill the node's config.
  - **Cloud's credential kinds,** each built once: a user and a password; a pasted key or token;
    OAuth with a provider (one flow per provider). The sheet names its kind (for OAuth, the provider
    and its scopes). A new IO type costs Cloud nothing, unless it brings a new OAuth provider, built
    once for all that provider's nodes (Google's email and calendar).
  - **The handshakes** with the provider are the node's own once it holds its credential (a
    webhook's check, a watch, a subscription), as `io.wapp` answers Meta's today. Only what needs
    the user's browser (an OAuth consent) is Cloud's.
- **The token:** if Fluxbee gets only the access token, Cloud refreshes it before it expires (about
  an hour) and writes it to the vault, and the node takes it on `VAULT_SECRET_CHANGED`, as the
  vault_ref pattern already does. Consequence: Cloud unreachable for longer than a token's life
  stops that mail. The other way (the refresh token and the OAuth client in the vault) spreads
  Cloud's OAuth secret to every installation. To settle with Cloud.
- **The creation flow (the operator):** Cloud registers the user (`register_human`, their ILK). The
  ED's screen takes its data but no email, and its create button stays off. In the tree the ED is a
  root; the user adds a contact IO (email, always, for now), chooses the mail server's type and
  gives its credentials; for Google, Cloud runs OAuth and keeps the tokens. Cloud writes the
  credentials to the vault and enables the button. One order to SY.deploy creates the ED and its
  email IO: the IO first, then the ED.
- **Read the same, with notes:**
  - **The IO first is right:** the connection proves the email (its credentials show the user holds
    that mailbox), and it fails on the most fragile part (the password, the servers, a certificate)
    before any identity exists. An IO born before its ED only checks that it can enter its mailbox,
    and processes nothing until it is assigned. If it fails, no ED is born, and Cloud shows why.
  - **The ED's identifying email comes from that connection:** the address given for IMAP, proven
    by its login, or the account signed in with for Google (Cloud passes it, and the node checks
    with Gmail that it is the same).
  - **Before anything,** SY.deploy checks that the address is free (no ED's, no Cloud login's).
- **Waiting:** the operator's call on the token's refresh.

## 48. Notes, 2026-11-28 (later): the sheet's price, the token's renewal, and no registry

- **The operator:** if Cloud need not change for a new IO node, perfect, but what is the price? A
  token's renewal once the user logged in is possible, they think, in every system with the old
  credentials; if not, only the user can renew the connection, not Cloud. If the connection
  improves the process, follow it. Originally, the IO's owner is set in its config when Cloud
  creates it. Centralizing the IO list from the ED or its agents is easier to see, but it takes a
  central registry, its maintenance, changes and versions, which bothers the operator a great deal,
  unless it goes in the deploy package and the infrastructure is assumed to be as deployed. The
  vault renews nothing; Fluxbee must not do the user's first login, so Cloud does it.
- **The sheet's price (answered):**
  - Generic forms: Cloud draws every IO's form the same way; a tailored wizard is out.
  - Late checks: the sheet checks a value's shape, not whether it works. A wrong password or host
    shows when the IO tries (the IO first), seconds later, not as the user types.
  - Novel flows still take Cloud's code: a new credential kind or OAuth provider (once each), or a
    setup the sheet cannot say (a pairing by QR, a live list from the provider to choose from).
  - The sheet is a contract, versioned with its node in the package; a config's change is a new
    version.
- **The token's renewal (answered):** the operator's intuition holds. With OAuth, the refresh token
  renews the access token without the user for as long as it lives, together with the OAuth app's
  key (client id and secret). It dies when the user revokes the access, changes the password
  (Google, with Gmail scopes), leaves it unused (Google: six months; Microsoft: 90 days), or the
  company's policy says so; then only the user renews it, in Cloud (a reconnect). A password renews
  nothing; if it changes, the user gives the new one in Cloud.
- **Who renews (proposed, changed):** the IO itself, through the provider crate
  (docs/io/io-node-scheme-v1.md §3), with the refresh token and the app's key that Cloud left in the
  vault. The vault only keeps; Cloud logs in and reconnects; Fluxbee logs nobody in. Why: Cloud
  renewing every hour makes every installation's mail hang on Cloud, and the system is autonomous.
  The cost: Cloud's OAuth app key sits in each installation's vault. Alone it opens no mailbox (the
  refresh tokens stay in each installation), and it can be rotated. A renewal refused: the IO
  reports that its connection needs reconnecting, and Cloud asks the user. (Microsoft rotates its
  refresh tokens; its node, later, keeps the new one in the vault.)
- **No registry (proposed):** the sheet lives in the connection's package, versioned with its node.
  The owner is set at creation in the IO's config, as first meant, and identity confirms it
  (`works_for`, stage 2). The list of an ED's IOs needs nothing new: SY.deploy knows what it
  deployed (Cloud's tree reads it), and identity's shared memory says on each IO's ILK whom it works
  for and as what, so the ED's agents read it locally. Reassigning a connection is dropped: to move
  a mailbox to another ED, remove the connection and create another.
- **Waiting:** the operator's calls on who renews, and on the connection kept this simple.

## 49. Notes, 2026-11-28 (later): the sheet agreed, a Google token's renewal, and the mail itself

- **The sheet (the operator):** agreed. An IO carries what Cloud needs to ask the user for its data
  and to handle its security transparently; a whole doubt cleared.
- **The renewal (the operator):** the IO must know how to renew if it has to, but within the login
  Cloud accepted. Cloud has a vault of its own for its OAuth keys, and itself sends the tokens that
  connect the IO, outside the deploy. They live only seconds in the web page the user runs.
- **Facts read for it (2026-11-28):**
  - Renewing a Google token takes the OAuth app's key (client id and secret) besides the refresh
    token. With the key kept in Cloud's own vault, only Cloud can renew.
  - The installation has no way to call Cloud today: io.cloud only receives (Cloud, the edge,
    io.cloud, SY.admin). Cloud already writes the installation's vault (`put_token`).
- **Proposed, the renewal:** Cloud keeps the user's login (the refresh token) next to its keys,
  renews before the token expires (halfway through its life, about half an hour of margin), and
  writes the new access token with `put_token`. The IO takes it on `VAULT_SECRET_CHANGED`, as it
  already re-reads a vault key. A login Cloud finds dead (revoked, a password changed): Cloud marks
  the connection to reconnect and asks the user. A token expired with no new one: the IO reports
  that it waits, and processes nothing. Consequences: the installation only ever holds a token that
  lasts an hour; Google's mail hangs on Cloud's renewals (an outage longer than the margin stops it
  until Cloud is back); IMAP hangs on nothing of Cloud's. The other way, the IO asking Cloud when it
  needs one, takes a new path from the installation to Cloud.
- **Proposed, the mail itself (point 4):**
  - **Threads:** the thread comes from the mail's chain (the first of `References`, else
    `In-Reply-To`, else the mail's own `Message-ID`; Gmail's own thread id for Google); nothing is
    kept. The ED's reply carries `In-Reply-To` and `References`, so every client threads it. A new
    mail about the same matter is a new thread.
  - **The people in a mail:** whoever wrote it (`From`) is the interlocutor. `To` and `Cc` go along
    as addresses, with the names identity already knows; no temporary person is made for them. The
    ED answers to all, without itself. An ED only in `Cc` or `Bcc` reads for context and does not
    answer: a copy is information, as for a person, and it also cuts loops between EDs. A reply to
    all from a `Bcc` would reveal it: never.
  - **Quoted text and signatures:** the IO cuts the quoted history (the `>` lines, the "On … wrote:"
    blocks in the usual languages and clients) and a signature after `-- `; the history is already
    in the ED's memory. A cut that fails leaves the whole text, which is harmless. The ED's own reply
    quotes the previous mail below it, as a mail client does.
  - **HTML:** the text part when the mail has one, else its HTML turned into text. The ED's reply
    goes as text and as HTML made from its markdown.
  - **Attachments:** what comes in goes to blobs, referenced in the message (the ED reads them with
    `read_blob`); the inline images of signatures are skipped; a size bound per mail. Sending
    attachments comes later.
  - **Spam and machines:** the IO reads the inbox only, and the server's filter sends spam to Junk.
    A mail with a machine's mark (`Auto-Submitted`, `Precedence: bulk|junk|list`, `List-Id`, an
    empty sender) reaches the ED marked, and the ED never answers it; a bounce of the ED's own mail
    tells the ED that its mail did not arrive. The loop bound covers machines that mark nothing
    (until 0.1.228; it is gone since 0.1.229, FINDINGS A-549: the ED's model reads the conversation's
    pace and decides).
- **Waiting:** the operator's calls on the renewal and on a copy that does not answer.

## 50. Notes, 2026-11-28 (later): a copy gives context, the ED's own memory, and the OAuth login in the vault

- **The copy (the operator):** understood: with no action there is no context and nothing kept.
  Something every AI tool shows: the ED has to note whether that mail is relevant, a short-term and
  personal context. Maybe an element outside cognition that documents the ED as a process, in a
  personal blob area (a MEMORY.md, an EVENTS.md). It goes beyond email: information may arrive that
  needs no interaction and serves as context.
- **Read for it (2026-11-28):** the router copies to cognition every message delivered to an agent,
  answered or not (`append_cognition_turn` at delivery, src/router/mod.rs). So a copy delivered to
  the ED's conscious stays in that thread's memory. What is missing is a memory across
  conversations, since cognition's is per thread and agent.
- **Decided, the copy:** an ED only in `Cc` or `Bcc` does not answer. The copy reaches its conscious
  as context, marked, and the conscious runs no model for it (new in ai.generic); the router keeps
  it in the thread's memory, as today.
- **Proposed, the ED's own memory (a topic of its own):** a memory of the ED across its
  conversations, outside cognition, in a personal blob area, in markdown a person can read and
  correct (from Archi or Cloud).
  - **EVENTS.md:** a dated log of what reached the ED with no answer needed (copies, notices, a
    capability's notify, a bounce, a connection to reconnect), written with no model (who, when,
    what, a link to the whole item), kept for some days.
  - **MEMORY.md:** what the ED decided to keep (facts, commitments, people's preferences), written by
    the ED itself with tools (add, change, remove), bounded in size.
  - The conscious loads MEMORY.md and the recent events into every turn: an index loaded, the
    details on demand.
  - Consequences: judging relevance by the model costs tokens per item, so the log takes none and
    the ED curates when it acts, or in a daily review by a WF timer. What someone told the ED in one
    conversation may reach another, as with a human executive, so the ED's definition says what is
    confidential. The size is bounded, and the ED prunes.
- **The OAuth login in the vault (the operator):** if Cloud must leave the OAuth credentials in
  Fluxbee's vault, that can change; does it solve it?
- **Answered:** yes. With the refresh token and the app's key (client id and secret) in the
  installation's vault, the IO renews alone, with nothing of Cloud's in the way; Cloud still logs in
  and reconnects. What changes: the installation holds the login (a compromise lasts until someone
  revokes it, not an hour), the same as IMAP, whose password already lives there. Cloud's app key
  sits in each installation's vault; alone it opens no mailbox, and Google lets it rotate. Cloud
  writes the app key once per installation (and at a rotation), and the refresh token once per
  connection (and at each reconnect). A renewal refused: the IO reports its connection to
  reconnect, and Cloud asks the user. Recommended: change it.
- **Waiting:** the operator's calls on the ED's own memory as a topic, and on the login in the
  vault.

## 51. Notes, 2026-11-28 (later): the ED's memory agreed as a topic, the OAuth login decided, and the tests

- **The ED's own memory (the operator):** a topic of its own, after point 4. It must not repeat
  what cognition does: the ED has to understand well what to write and what not, so as not to
  repeat what cognition's message will bring. Cost aside, first it has to work; later we see.
- **Decided, the OAuth login:** the refresh token and the app's key go to the installation's vault
  (Cloud writes them); the IO renews alone; Cloud logs in and reconnects.
- **Proposed, the tests (point 4's last part):**
  - **A mail server of the lab's own:** a VM on 8.x with Postfix (SMTP submission with
    authentication) and Dovecot (IMAP with IDLE and keywords), close to a cPanel server, for a
    `lab.test` domain. Internal only: no MX, no way out, never a relay.
  - **Its certificate, pinned:** the lab's server has no public certificate. A connection may carry
    the fingerprint of the server's certificate, accepted by the user in Cloud when the IO reports
    it (the IO first); the IO then takes that certificate and no other. It also covers the plain
    servers with a self-signed certificate; a check is never turned off.
  - **The mailboxes:** the ED, a client, a second ED, a person registered in Cloud, and a robot that
    answers everything.
  - **The gate:** the ED created with its email (the IO first, the identifying email, the times
    measured); a wrong password refuses it with no ED born; a client's mail answered in its thread,
    the copy in Sent and the mark on the server; a mail to two EDs (one answers all, the other only
    in `Cc` reads, and each finds the other in identity); a person registered in Cloud found by the
    email, with no duplicate; a machine's mail not answered; the robot stopped by the loop bound; a
    bounce told to the ED; an attachment in a blob; an HTML-only mail; the IO restarted with no mail
    taken twice; an address taken (another ED's, a Cloud login) refused at once; the connection
    removed with the ED's email kept; a new throwaway node run after the deploy.
  - **WhatsApp:** its gate redone with WhatsApp as a connection added to an ED.
  - **Google:** its node gated once Cloud's credentials are in the vault.
- **Waiting:** the operator's call on the tests; then the stage's build design.

## 52. Notes, 2026-11-28 (later): the tests agreed, and stage 4's design

- **The operator:** the tests agreed, the pinned certificate included; go with the stage's design.
- **The design:** [docs/digital-executive-v1-stage-4.md](digital-executive-v1-stage-4.md), from the
  code read on 2026-11-28, in five releases (4A identity, 4B shared, 4C the mail, 4D the
  connections, 4E Google), with six points for the operator's review (its §12). The profile moves
  to stage 5.

## 53. Notes, 2026-11-29: the ED's own memory, agreed

- **What cognition brings today (read for it, 2026-11-29):** everything is tied to one
  conversation, a thread and an agent: its last 20 turns, the memories and feelings of the people
  in it, and the news, those people's episodes that still rank
  ([cognition-hands-v1.md](cognition-hands-v1.md) §12.4). What happens in another conversation does
  not reach it.
- **The gap, an example:** on Monday the ED is in `Cc` of a salesman's mail to a client (the price
  list changes on the 1st); on Tuesday its boss asks it on WhatsApp whether there is anything about
  prices, in another conversation, with no trace of the mail; on Wednesday it promises a client a
  quote for Friday, and on Friday nothing wakes it, and another conversation does not know it
  promised.
- **Decided (the operator):**
  - **Two files,** in the ED's own blob area: **EVENTS.md**, the short term (dated entries: what
    happened that matters, what it promised and by when, what it waits for from others, each with
    its origin and whether it is open or closed); **MEMORY.md**, the lasting (what it knows of its
    work: how the company works, who is who, its people's preferences). Never what cognition brings
    (turns, feelings, episodes), nor secrets.
  - **MEMORY.md goes into every turn;** EVENTS.md is read on demand, when the ED has to decide
    something (a tool), not in every turn.
  - **The ED reads everything that reaches it,** a copy (`Cc`, `Bcc`) or anything not addressed to
    it: in a company there may always be something to answer, so better proactive. Its model runs
    on a copy; it notes what matters and may act. How proactive it should be is seen in use. This
    replaces §50's decision (a copy runs no model and is never answered), built in 4B and 4C as a
    notice.
  - **The ED writes them itself,** with tools, in its personal blob area; it must know what to write
    and what not, so as not to repeat what cognition's message brings.
  - **Who reads them besides the ED:** its creator, from Archi, to consult them; process people or
    reviewers, not its boss. Not complicated in this step, but tools to keep these data will be
    needed: if something goes wrong, they must be reachable.
  - **A promise with a date** also needs a timer, a WF that wakes the ED that day: reminders live in
    WFs (2026-10-27).
- **Raised, later:**
  - **The ED's log (a bitácora):** what it did, date and time, described in full, so that one knows
    how it acted and what it resolved. It belongs to Fluxbee's general log of every node (a stream
    to storage, like the messages), a topic of its own.
  - **The company's structures:** responsibility matrices, as companies usually have them. Where do
    they live, in the ILK? Maybe to integrate. Left open, pending.
- **Next:** the stage's build design (the files' place and format, the tools, the bounds, the copy
  that runs the model, Archi's view), from the code, for the operator's review.

## 54. Notes, 2026-11-29 (later): the ED's memory, its build design

- **The design:** [docs/digital-executive-v1-memory.md](digital-executive-v1-memory.md), from the
  code read on 2026-11-29. Three releases: M1 the store, M2 the ED, M3 reminders. Seven points
  for the operator's review (its §13).
- **What the code changed in §53's words:** no "personal blob area" exists. Blobs are immutable,
  named by their content, and have no owner, so the two files are kept on the motherbee, in
  SY.storage, every version. The ED writes them through SY.admin and keeps its own working copy.
  A copy still runs no model in the code (stage 4's §4); the design replaces it for an ED's
  conscious.

## 55. Notes, 2026-11-30: the ED's memory, local and its own

- **The operator, on §54's design:** to be thought through again. The two files are each ED's own,
  and nothing distributes them. It is the ED's own tool, local, with nothing of cognition or of
  another node. A special function of the ED agent reads and writes them on its node's own disk:
  the agent names only the file, and the function decides where it goes. "Notes" was not a word
  of the talk: the files are `MEMORY.md` and `EVENTS.md`.
- **Read for it (2026-11-30):**
  - Each managed node has a directory of its own, where the orchestrator keeps its `config.json`.
    io.web keeps its `exposures.json` there, so a purge takes it too, and ai.generic keeps its
    thread state there.
  - A restart keeps that directory, and a purge or a retire removes it. Removing an ED retires its
    nodes, so its files go with it.
  - The conscious runs up to four turns at once.
- **Decided (the operator):**
  - **Every turn:** `MEMORY.md` is read in every turn, put there by the node itself. `EVENTS.md` is
    read when the ED doubts something, and the prompt says when.
  - **To see them, the node's config:** `CONFIG_GET` shows them, and `CONFIG_SET` may write them.
    They are shown with the config, but they are not config, and one message must hold them.
  - **Two turns at once:** the function writes changes (add, replace a text, remove a text), each
    applied to the current file, one at a time. The whole file is never written by a turn.
- **The design, rewritten:** [docs/digital-executive-v1-memory.md](digital-executive-v1-memory.md).
  It fixes these points:
  - two tools, `own_file_read` and `own_file_edit`;
  - one lock per node;
  - `CONFIG_GET`'s `own_files`, and `CONFIG_SET`'s `own_file` with the hash the person read;
  - bounds of 12 KiB and 48 KiB, within half a frame.

  §54's motherbee store is withdrawn (its §9).
- **Next, one at a time:** the copies that run the model, then reminders.

## 56. Notes, 2026-11-30 (later): a copy only notes, one release, a full file

- **The copies (the operator):** the ED only notes. A mail it was only copied on, a machine's mail
  and a bounce run its model, so it notes what matters, and what it writes as an answer goes to no
  one. A mail past the loop bound never runs it (until 0.1.228; the bound is gone, FINDINGS
  A-549), and answering a copy waits until it is seen in use.
  For a confirmed ED's conscious this replaces stage 4's §4, where a notice is neither run nor
  answered.
- **One release (the operator):** the memory and the copies, both in the AI SDK and ai.generic, with
  one CI, one deploy and one gate.
- **A full file (the operator):** the ED itself makes room, condensing or removing what it judges no
  longer needed. A ring that drops the oldest lines may not be the best.
- **The design takes it** ([docs/digital-executive-v1-memory.md](digital-executive-v1-memory.md) §6,
  §7):
  - **No ring:** it drops by age and not by worth, and with no one seeing it. The oldest line of
    `EVENTS.md` may be an open promise.
  - **From 80% of a bound,** the turn's block says so, with the size.
  - **A change past the bound** is refused with the sizes. The ED makes room and redoes the change,
    in the same turn, and the node removes nothing by itself.
- **Next:** the build, on `coa/ed-memory` (METHOD §9). Reminders after it.

## 57. Notes, 2026-11-30 (evening): after 0.1.174's gate, the software dates EVENTS.md

- **Found in gate0274:** an ED dated an `EVENTS.md` line with the card's example date (A-405); it
  has `get_current_time`, and copied the example instead.
- **The operator:** the model should not have to ask for the date each time. When an entry is
  written, the software writes it with the date, from SY.timer or the system, so the model does not
  think about it when it writes there.
- **Built for 0.1.175**
  ([docs/digital-executive-v1-memory.md](digital-executive-v1-memory.md) §2):
  - **The date:** the tool puts it at the start of each line the ED adds to `EVENTS.md`, and in a
    close written `[closed: sent]`. It comes from the node's own clock, in UTC, to the minute.
  - **Why UTC:** no zone is kept per installation or per ED. (Wrong: an ED has one, §58.)
  - **The card's example** names no date.
- **The tool catalog (A-404), the operator:** more room, or is it the message? It is the message:
  - The catalog travels in `get_runtime`'s answer (SY.orchestrator to SY.admin to Archi), one
    message of at most 128 KiB, and 96 KiB is what the rest of that answer leaves.
  - Written compact, it is 45 KiB of the 96: the room doubles.
  - The build stops on a catalog past 96 KiB, and CI fails at 80% of it, so its growth is decided
    before Archi loses it. Past that, Archi would read it in parts, which no one needs today.

## 58. Notes, 2026-11-30 (night): reminders as tasks, the ED's zone, a live ED

- **The operator, on UTC:** it will likely give trouble, since the agent has to process it; left for
  when it is used.
- **A correction (read for it):** an ED does keep a zone. `plain-ed` 2 takes
  `personality.timezone` at the birth (Cloud's form asks for it), and puts it in the ED's document
  (`document.personality.timezone`) and in its conscious's definition (the personality's
  `system_fields.timezone`). §57's "no zone is kept per ED" was wrong.
- **A live ED for Cloud's developers (the operator):** left on 8.x to see and use, "Pedro Live",
  tenant `pruebas`, with the lab's `pedro@lab.test` mailbox. The gates' purge skips its ILKs.
- **Reminders (the operator):** more a task than a reminder, and much simpler with timers. A task
  is a timer with information; a to-do with a due date is a timer thrown with the task.
- **Read for it (SY.timer, `docs/nodes/sy-timer.md`):**
  - **A timer already holds information:** its own `payload` (up to 32 KiB), the owner's name for
    it (`client_ref`) and its time.
  - **It survives a restart,** following its missed policy.
  - **When it fires,** `TIMER_FIRED` with that payload goes to the node that scheduled it. A node
    schedules only for itself (FINDINGS A-115).
  - **Its owner can list, cancel and move its pending timers.**
- **The earlier decision this touches (2026-10-27, docs/agent-tools-v1.md §6.2):** the AI node is a
  pure responder, and its timers live in a WF; the reminders left the AI node in 0.1.89.
- **Decided (the operator):**
  - **The zone:** the software dates `EVENTS.md` in the ED's own zone, by itself, and writes the
    zone beside the date, so the agent does not get confused.
  - **The owner of a task:** a task (a to-do with a due date) is the AI agent's own timer. It goes
    through no WF, so there are two kinds of timers: a WF's and an agent's tasks.
  - **Who reaches them:** an agent like the ED has functions to reach its list. Not every agent
    does, and those functions reach that kind of timer alone.
  - **Its form:** the ED writes a task in a template with a fixed format, as fixed as possible: a
    to-do or task template.
- **Read for it:** the Rust SDK's `TimerClient` (`crates/fluxbee_sdk/src/timer.rs`) can already
  schedule a timer with a payload, metadata and a `client_ref`, read it, list its owner's timers,
  cancel it and move it. ai.generic does nothing with a `TIMER_FIRED` today.
- **Agreed (the operator), on the proposal:**
  - **`EVENTS.md`'s date:** `- 2026-11-30 12:25 (America/Argentina/Buenos_Aires) · [open] …`, the
    date and the zone written by the software.
  - **The time in every turn:** the `MEMORY.md` block says the ED's date and time now, in its zone
    ("Now: Monday 2026-11-30 12:25 (America/Argentina/Buenos_Aires)"), so the ED sets a due date
    without asking.
  - **The task template:** the ED writes only when it is due (its zone), what to do (one line) and
    for whom. The software fills the rest: the task's id, when it was set, the zone, and the
    conversation it was set in. It always reads the same, listed or due:
    `Task t7k2 · due Fri 2026-12-04 09:00 (America/Argentina/Buenos_Aires) · set Mon 2026-11-30
    12:25`, then `What: …`, then `For: … · from: email, "Cotización"`.
  - **Four functions:** `task_add {due, what, for}`, `task_list {}`, `task_close {task, outcome}`
    (done or dropped; its timer canceled), `task_move {task, due}`.
  - **Underneath:** one SY.timer one-shot per task, the conscious its owner, marked as a task in its
    metadata, the task in its payload. SY.timer changes in nothing. The functions see only the
    marked timers. SY.timer's limits apply: due from 1 minute to 366 days ahead, at most 10,000
    pending.
- **The operator, next:** later, an ED that gives a task to someone else. An agent given a task due
  in an hour does it and sends the message; the ED forgets it, one step less.
- **The build design:** [docs/digital-executive-v1-tasks.md](digital-executive-v1-tasks.md), from the
  code read for it, with five points for the operator's review (its §9).
- **The operator's review:** A (a task's turn gets no conversation memory; the ED writes in `what`
  what it will need), and the rest as proposed. A task that cannot be done loses its promise, and
  that is logged: "después veremos". Build it.

## 59. Notes, 2026-11-30 (night): the ED sees its pending tasks

- **Found (A-408):** asked by a new mail to move a reminder, the ED set a second task. The new mail
  was a new thread, so its turn held no trace of the first. The cards of 0.1.177 alone did not make
  it list first.
- **Put to the operator:** the pending tasks in every turn, or `task_add` answering the same
  person's pending tasks. The operator: both
  ([docs/digital-executive-v1-tasks.md](digital-executive-v1-tasks.md) §3.7).
- **The lab's mail, for the operator's own ED:** `sofia@lab.test` and `carlos@lab.test`; the operator
  confirmed they work.

## 60. Notes, 2026-11-30 (close): the ED and its tasks are done; Cloud's screen

- **Asked whether anything is left,** the answer: everything agreed is live. Parked, each with its
  place: stage 5, the profile (position, boss, responsibilities) and the agents' tool to read
  people (design §15 item 4, stage 4 §11); the ED's identity on the internet (design §12, waiting
  for the operator's link); Google's mail (4E); the instances and the line; ED–ED talk; the ED's
  log; the company's structures; answering a copy; Microsoft's mail. About twenty low findings
  from the build, none blocking. A-409 rides with the next release.
- **Cloud's ED screen** (the operator): a first version is done, and Cloud's team extends it
  tomorrow; some topics will come back. The first: **an ED created without a connector**. It is
  registered with its email, always, but the connector is not required. That is the screen's next
  step, later. Today SY.deploy refuses such a birth with `EMAIL_CONNECTION_REQUIRED` (stage 4
  §2.3): the ED's identifying email is its email connection's address. The change will be on
  Fluxbee's side, in SY.deploy and Cloud's contract.
- **Google's OAuth is part of the IO topic** (the operator), not something waiting on Cloud. It goes
  to the IO talk's point 2 ([docs/io/io-family-v1.md](io/io-family-v1.md)). Stage 4 §2.2 had Cloud
  running the provider's login, with the refresh token in the vault.
- **Next: the IO talk,** [docs/io/io-family-v1.md](io/io-family-v1.md).

## 61. Notes, 2026-12-01: an ED born with its email and no connector

> **Replaced (0.1.224):** an ED is born with its system mailbox, its name Cloud's, and the IO that
> reads it ([ed-system-mailbox-v1](ed-system-mailbox-v1.md)); a connection added later is a
> customer's mailbox with its own address (`ADDRESS_NOT_THE_EDS` is gone). Kept as the record.

- **The order of work** (the operator): the ED's pending topics first, then io.cloud, io.web and
  io.blob become SY nodes, and only then channel IOs ([docs/io/io-skeleton-v1.md](io/io-skeleton-v1.md)).
  Since 0.1.179 the package brings no channel IO, so no ED can be born today: this topic unblocks
  Cloud with no IO at all.
- **What §47 decided (2026-11-28):** the ED's screen took no email; one order made the email IO
  first and then the ED, its identifying email the connection's address, proven by the mailbox's
  login. Today's code: SY.deploy refuses a birth without exactly one email connection
  (`EMAIL_CONNECTION_REQUIRED`, stage 4 §2.3). What already serves the new way: identity creates
  the ED with an email and no IO (`create_virtual_person`'s `email`, stage 4 §1.1); a connection
  added later carries the ED's email (`ADDRESS_NOT_THE_EDS`), and its IO takes the ED's email
  over in identity as its owner (§1.2); one that does not connect is sent again (A-393).
- **Decided (the operator):**
  1. **The email is nominal, and Cloud proves it.** Cloud runs its own proof with a code sent to
     that address before it orders the birth: *"problema de Cloud"*. Fluxbee trusts Cloud's order,
     as it does for tenants and people, and keeps the address unique in the installation
     (`ADDRESS_TAKEN`).
  2. **Always two orders.** The birth carries no connection: `cd_deploy` of the executive, with the
     ED's email among its blanks, makes the ED (its person, document and conscious). Every
     connection, the email's too, is added later into the ED's grouping, and carries the ED's
     email. A connection that does not connect no longer stops an ED.

## 62. Notes, 2026-12-03: Fluxbee Cloud's two asks

- **Cloud asked** to edit an ED's information, and to add a connection before its credential. Both
  are consolidated in [digital-executive-v1-cloud-asks](digital-executive-v1-cloud-asks.md).
- **Decided (the operator):**
  1. **Only what is not identity is edited:** the ED's settings (its zone, the country where it
     works, its region and its default language). Never its names, its email or its persona:
     *"no identidad"*.
  2. **The settings live in identity, in the person's document,** and the ED reads them from there:
     *"imaginaba info guardada del ED como parte de la info de identity, no algo nuevo"*. SY.deploy
     writes the document at the birth only. Its record keeps what the birth was ordered with.
  3. **A new field comes with the software change that needs it,** *"no en otro momento"*.
  4. **Languages: the default only** (*"dejá idioma por defecto"*). This closes A-423 for the ED.
  5. **The complex layers stay out of identity for now:** roles and structure. Whether some of it
     moves to layer 1, or the other way, comes later.
  6. **B:**
     - a connection may be ordered before its credential;
     - one that does not connect stays, with its state;
     - a connection is never edited: its password changes with `put_token` in place, and the rest by
       removing the connection and adding it again;
     - the key is a matter between the node and the vault (*"después es un tema entre el nodo y el
       vault"*): SY.deploy launches the node with its key and never follows it, and SY.vault takes
       an assignment before its value.
  7. **Layer 1 is published with no synchronization:** whoever writes the document writes its
     public JSON in the same step, and nothing watches for changes.
- **Next:**
  1. The operator reviews the *proposed* details of both docs.
  2. The skeleton's stage 2 is built, its §6 included.
  3. The ED's settings go out in a release of their own.
  4. Then io.imap's talk.

## 63. Notes, 2026-12-05: the mail nodes' names

- **An IO is named by what it does, then by its provider or technology** (the operator): *"que los
  nodos nombren la funcionalidad y proveedor o tecnología en el nombre"*, written as the IO spec's
  R8 ([io-skeleton-v1](io/io-skeleton-v1.md) §1). §44's two mail nodes stand, under new names:
  - `io.email.imap`: any server with IMAP and SMTP by password, cPanel and plainer ones, and Google
    or iCloud with an app password;
  - `io.email.gmail`: Google by OAuth, the Gmail API (§44's `io.google.email`);
  - `io.email.outlook`, later: Microsoft 365 by OAuth.
- **Why Google keeps a node of its own** (read in Google's help on 2026-12-05): no Google account
  opens IMAP or SMTP with its password since early 2025, only with an app password (2-Step
  Verification on) or OAuth. OAuth on IMAP and SMTP takes `https://mail.google.com/`, a restricted
  scope that a public app such as Cloud's must have verified and assessed every year: §44's reason
  for the Gmail API.
- **Next:** io.email.imap's talk, B1 to B8.

## 64. Notes, 2026-12-07: finish the ED; Google's mail waits

- **The order** (the operator): *"Lo más importar es terminar a ED. Deja el io de Google por ahora y
  fíjate si podes probar lo que falta de ed para terminarlo"*. The IMAP channel was built because an ED
  cannot be tested to the end without an IO. io.email.gmail is on hold, and the calendar waits.
- **The gate,** on 8.x with 0.1.191: an ED of its own with a mailbox, about 70 model turns
  ([the logbook](../lab/logbook/2026-12-07.md)).
  - **What works over the mail:** its capabilities, within the turn and later; its memory across people
    and threads, and from a mail it was copied on; its tasks, set, listed, moved and closed from any
    thread, one with a PDF; its language; what it keeps from a stranger; a burst; a very long mail; its
    package upgraded.
  - **What does not,** to talk with the operator before any code: a message lost while a node is down
    (FINDINGS A-454), a person registered after their first mail (A-455), two EDs in one mail (A-456),
    an ED that cannot leave a message unanswered (A-457), and what it already did, left open in its
    notes (A-458).
- **Decided the same day,** for 0.1.192 (the operator: *"okey con los puntos como comentas"*):
  - **A message is not lost while a node is down** (A-454): whoever sent it acts on the router's notice,
    and an agent ends its turns before it stops. The router does not change.
  - **An ED may leave a message unanswered** (A-457). *"el tema es como hacer para que no responda
    siempre"*.
  - **An ED knows what it deals with** (with A-456 and A-457). *"ED tiene que entender en que puede ayudar y
    en que no, si no puede ayudar que no responda"*. Its capabilities are declared (§6.2 of the design) and
    its job was nowhere: every ED has the same role. One short text goes in the person's document, beside
    its settings, not a profile nor a place in a structure (§62's decision stands). Written to alone about
    something that is not its own, it says so in one line; in a mail to several, it leaves it unanswered.
  - **Two EDs in one mail** do not answer each other (A-456).
  - **A person registered after their first mail** is known by their name from then on (A-455).
  - **What it did is closed in its notes** (A-458).
- **Live in 0.1.192 the same day,** with the gate run again, whole: 59 checks passed, where 0.1.191 had
  passed 32. All of the above works but the last: asked in words alone, the ED forgot to close one line of
  three. In 0.1.193 the turn that ends something shows it what it has open, and twelve results and six
  reminders left none.
- **In 0.1.194 a release no longer touches an ED:** its mailbox stays connected (A-465), its turn waits for its
  key (A-466), and it does not lose its person while identity's memory is rewritten (A-467).
- **Mailboxes for the EDs:** `ed.fluxbee.ai` on the server of 8.x, working both ways from outside since this
  day (what goes out can still land in Spam, FINDINGS B-19). A mailbox born with its ED, with no one typing a
  password, is a piece to design next.
- **Left to build:** the ED writing first (A-114). In the gate it offered a stranger to pass their offer
  on to Juan, which it has no way to do.
- **Still parked:** §60's list.

## 65. Notes, 2026-12-08: what an ED does while something around it is down

- **Live in 0.1.195** (the operator's OK to the three):
  - an answer its mail server does not take for the moment goes again for an hour (FINDINGS A-459);
  - with the motherbee down, an ED goes on with the AI key it last had (A-466), and so does SY.cognition with
    its analysis (A-468).
- **With the motherbee down, then, an ED:**
  - answers whoever it knows, in 1 to 7 s as always;
  - writes its reminders in time;
  - leaves waiting the mail of someone who never wrote to this installation, and answers it when the motherbee
    is back: registering a person is the motherbee's.
  - What it spends in that time is recorded only if the motherbee is back within 2 minutes (A-469).
- **An ED always writes when a task comes due,** even when what was asked may no longer be needed (the operator's
  OK): `no_answer` stays refused in that turn. A reminder left out by mistake is worse than one too many.
- **The EDs' mail leaves from our own server,** with no relay service (the operator's choice). The line's provider
  has to give its address a name of ours, and then it leaves Spamhaus's list (FINDINGS B-19).
- **The operator wrote to an ED on `ed.fluxbee.ai`** from their own mailbox: *"funciono perfecto"*. It was a test's,
  and was deleted with 0.1.195's gate, as they asked.
- **Next, a talk each:** the ED writing first (A-114), and a mailbox born with its ED.

## 66. Notes, 2026-12-10: the ED's cases

- **Writing first** is live since 0.1.198 ([its design](digital-executive-v1-writes-first.md)), with a
  task's `to`. Its two gates found the ED did not tell whoever asked (FINDINGS A-475): Juan was told
  in a new mail, then not at all.
- **The operator's way:** *"esto requiere un registro de relaciones nuevo … ED tiene que guardar
  interlocutores y relaciones … por 'caso'"*, not a task per message: *"peligroso por complicado y
  además lento"*.
- **Decided** ([the ED's cases](digital-executive-v1-cases.md) §0, §9): a case for each thing the ED
  deals with, kept in a SQLite file of its conscious's node, with tools of its own, for every IO and
  not only mail.
  - Between EDs, each keeps its own case, joined by a reference.
  - A case nothing moves in for 30 days is closed by the software; a closed case is deleted 30 days
    later, and opens again until then when the ED writes or sets an alarm in it (A-485).
- **Built for 0.1.200,** steps 1 and 2:
  - the registry, and six tools: `case_open`, `case_write`, `case_tell`, `case_note`, `case_read`,
    `case_close`;
  - each turn shows the cases of its conversation and of its person, whole, and a map of the rest;
  - a task is an alarm of a case, `task_add {due, what, case?}`;
  - `case_write` writes now, in the turn that holds the request: no task, and no 65 s for a first mail.
  - **What left:** `task_add`'s `to` and `for`, the block of pending tasks (A-408), EVENTS.md's
    `[open]` and `[closed]` lines with their block (A-458), and A-476's search for a note above a new
    mail's `Subject:`.
- **Next:** step 3, between EDs (0.1.201), on the operator's OK.
