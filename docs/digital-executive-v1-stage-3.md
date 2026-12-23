# The Digital Executive v1, stage 3: solutions from Archi's CI, and capabilities

**Status:** the build design, 2026-11-28, consolidated from the talk of the same day
([notes](digital-executive-v1.md) §33–§40), reviewed and decided by the operator. **Built and live:**
3A in 0.1.162, 3B in 0.1.163, 3C in 0.1.164; each release's gate passed (lab/DEPLOYMENTS.md). Stage 3
is complete. Since 0.1.199 the conscious reads its capabilities in each turn (§6; FINDINGS A-479),
live and validated on 8.x on 2026-12-10: the four questions the capability's guide answers went to it.

**What it builds:**

- **One kind of thing, the solution,** in three kinds: `executive`, `capability`, `infrastructure`.
- **Archi's CI holds the deployable packages,** the ones Fluxbee ships (`system`, locked) and the
  ones Archi makes; Archi publishes them to SY.deploy; Cloud reads the catalog from SY.deploy.
  (Since 0.1.185 nothing is published: SY.deploy reads Archi's stores, §3.)
- **SY.deploy only deploys solutions:** the plain ED leaves its binary and becomes a system package.
- **Capabilities:** a set of agents behind the ED, with IOs only to external systems, and a WF at
  its door. The conscious finds its capabilities in identity, reads each door's help, and asks it
  within its turn.

**What it leaves out** (§10): the profile (stage 4), layer 1, SY.deploy's bounds, loops between
capabilities, upgrades and waves, an AI check of packages.

**What it leaves working:** every node and path of today, and stage 2's EDs. An ED with no
capability works as now.

---

## 0. What the code says (read on 2026-11-28)

- **Archi's manifests** (`SolutionManifestV2`, `src/bin/sy_architect/pipeline_types.rs`), saved per
  version at `state/manifests/<solution>/v<ms>.json`, have no blanks, no person they found, no node
  roles and no released mark. Archi keeps the last three and the newest executed one (0.1.160).
- **SY.deploy** (0.1.160) keeps its sources as copies under `state/sy-deploy/sources/<id>/
  <version>.json` and reads them through one reader. `plain-ed` 1 is built into its binary
  (`src/bin/sy_deploy/sources/plain-ed-1.json`, since removed). A deployment into an existing
  grouping is its model; its groupings are of kind `ed` only.
- **The package format** is SY.deploy's, read by Archi and SY.deploy alike (`src/solution_package.rs`; the
  2026-11-28 reading named `src/bin/sy_deploy/source.rs`, since moved): blanks with types, `founds`, nodes with
  their roles, configs and assets, vault mappings, templates `$blank`/`$ref`.
- **Identity's relation** (0.1.157): `work_role` 0 none, 1 conscious, 2 channel, 3 agent.
- **A WF** (`go/nodes/wf/wf-generic`, `go/sy-wf-rules`):
  - `start_from` never names `SY.*`, `RT.*` or `AI.*` (docs/wf-orchestration-v1.md §5.2): an agent's
    late answer would start a new instance (A-118);
  - a WF only sends `user` messages, and a message to an agent starts a turn of that agent;
  - it answers `HELP` with its `description`, states and `input_schema` (`handleWFHelp`);
  - its name is `[a-z][a-z0-9]*(\.[a-z0-9]+)*`, installation-wide; SY.admin deploys one with
    `wf_rules_compile_apply` and removes it with `wf_rules_delete`.
- **The AI agent's tools** are declared once in code, each a card in the model's tools, the catalog
  and `HELP` (docs/agent-tools-v1.md). Agents answer; they send nothing on their own (0.1.89).

---

## 1. Kinds and attributes

| Kind | What it is | Deployed into |
| --- | --- | --- |
| `executive` | the base of an ED: it founds the ED, its conscious and its channels | a new ED grouping |
| `capability` | an extension of an ED: agents behind it, IOs to external systems, a WF at its door | an ED's grouping |
| `infrastructure` | general for all of a tenant's EDs | the tenant's infra grouping (one per tenant) |

Two attributes, so that the kinds stay three:

- **origin:** `system` (ships with Fluxbee; Archi can read and derive it, never edit it),
  `catalog` (Archi's standard, for every tenant), `custom` (made by Archi for one tenant);
- **offered to:** every tenant (`system`, `catalog`) or one tenant (`custom`); and, for a
  capability, an optional flag that narrows it to all the tenant's EDs or to named EDs.

## 2. The package and its blanks

A package is a released version of a solution, in SY.deploy's format (§0), with:

- **`kind`, `origin`, `offered_to`,** and a `description` for Cloud's catalog;
- **templates of two classes** (as the code names them):
  - **`{"$blank": "<name>"}`, a blank the user fills** in Cloud's form, declared in `blanks` with its type: names,
    keys in SY.vault, values;
  - **`{"$ref": "grouping.…"}` (and `nodes.<role>.node_name`), SY.deploy's own values,** never a blank: the ED's
    ILK, its tenant, its short id, its hive, its conscious's node name; for infrastructure, the tenant;
- **nodes:** each with its kind (`AI`, `IO`, `WF`), its middle name, its runtime, its config with
  the blanks in place, its `work_role`, and for an agent its definition's assets;
- **`founds`** (an executive only): the person and its document;
- **vault mappings.**

**Roles in identity, two more** (the same byte, no layout change): `connector` (4), an IO to an
external system; `capability` (5), a capability's entry WF.

## 3. Archi's CI and its publish

> **Superseded (0.1.185, the operator's decision of 2026-12-04)** by
> [the package catalog from one store](package-catalog-one-store-v1.md) (FINDINGS A-427): Archi
> and SY.deploy read the same files, and nothing is published. `cd_publish`, `cd_unpublish`,
> `cd_delete_source` and `CATALOG_NOT_READY` are gone; a withdrawal and a deletion are Archi's own
> SCMDs, and Archi's store keeps three versions. What follows is the design as it was.

- **Packages apart from the design:** Archi keeps designing in its manifests, and its model writes a package
  whole in SY.deploy's format (`release_package`, handbook §4.4.7): nothing compiles a manifest into a package.
  It is checked as SY.deploy reads it and kept at `state/packages/<id>/<version>.json`, written once.
- **System packages ship with Fluxbee** in the .deb, read-only (`/usr/share/fluxbee/solutions/`).
  Archi lists them as `system`; it may derive a `custom` copy, never edit one. `plain-ed` 1 moves
  there from SY.deploy's binary.
- **The publish** (`cd_publish`, through SY.admin, an event): Archi sends a released package;
  SY.deploy checks it (its format, its blanks, sections it can build) and keeps its copy, answering
  accepted or refused with the reason. A withdraw (`cd_unpublish`) stops offering it; running
  deployments keep their version.
- **Archi publishes its whole CI at its start** (decided, §11): every released package it has,
  shipped or its own, by the normal path; the shipped ones are only read-only for Archi. SY.deploy
  answers "already kept" for a version it has, and takes deployments once it has a catalog: from its
  own copies after a restart, or after Archi's first publish on a new installation. Until then an
  order answers `CATALOG_NOT_READY`, retryable. It is fast: the CI is ready.
- **Versions kept:** three of each package in SY.deploy, never one a deployment runs (stage 2).

## 4. SY.deploy

- **Its catalog is what Archi published,** with its kinds and attributes; `cd_catalog` filters by
  kind and by what the caller's tenant (and ED) is offered. (Since 0.1.185 its catalog is the
  stores, read when asked: §3's note.)
- **The infra grouping:** one per tenant, made by its first infrastructure deployment.
- **A capability's deployment:** into an ED's grouping, its blanks from the grouping filled first;
  each node `works_for` the ED with its role; never `speaks_as`.
- **WF nodes in the step builder:** a WF is deployed with `wf_rules_compile_apply` (its
  definition with the blanks in place) and removed with `wf_rules_delete`; its name is
  `<middle>.<short_id>`, so it is unique per ED (`WF.collections.ed4qm7k2xa@worker1`). SY.deploy's
  row in SY.admin takes those two actions and `wf_rules_get_workflow`.
- **The removal of an ED** removes its capabilities first, then its executive (stage 2).

## 5. The capability's door: a WF

- **By convention, every capability's entry is a WF** (the operator, 2026-11-28). Depending on the
  request, it talks to the capability's agents and connectors and routes; no AI at the door.
- **A normal WF** (the operator): its events are a message or a timer, as any WF's. Its messages
  come from the ED's conscious, and its own timers wake it, for a request that takes long.
- **The conscious in `start_from`:** exactly the conscious's node name, written by SY.deploy. A WF
  may name an `AI.*` in `start_from` only when it never sends to that node except through `reply`,
  which the compiler checks (A-118's loop cannot happen).
- **`reply`, a new action:** the instance answers the request that started it, as the response to
  that request (its trace), never as a new message. The conscious gets it as its tool's result.
- **For every ED or for one:** a capability for all of a tenant's EDs is deployed into the tenant's
  grouping; its door's ILK has the role `capability` and works for no one person. Its WF's
  `start_from` then takes the consciouses of its tenant's EDs: the WF checks the sender in identity's
  SHM (its ILK works for a person of the WF's tenant, as its `conscious`), so no list of names is
  rewritten as EDs come and go. A capability for one ED names that ED's conscious, as above.
- **Its interface is its help:** the definition's `description`, its `input_schema`, and each
  action's description, which `HELP` already answers. A change of the WF's program changes nothing
  else.
- **An action for a registered person only** ([registration-by-capability-v1](registration-by-capability-v1.md)
  §5.4; written, installed nowhere yet): an action of `request_actions` may say
  `requires_registration: true`. The door then reads, at admission, the status of the conversation's
  person in identity. A person not registered yet is refused: `REGISTRATION_REQUIRED` where they can
  be asked, with a `registration_request` to the frontdesk, which registers them; `PERSON_REQUIRED`
  where there is no person to ask.

## 6. The conscious's tool

- **One base tool, `ask_capability`,** in ai.generic's catalog:
  - it lists the capabilities of the ED the node speaks as: the ILKs in the SHM whose `works_for`
    is that ED and whose role is `capability`, with their node names;
  - it reads each one's `HELP` (cached until the SHM moves) and gives the model their names,
    descriptions and input schemas;
  - it sends the request to the chosen door and waits for the `reply`, bounded (proposed 60 s,
    §11); a timeout or an error comes back as the tool's error, and the conscious answers the
    person with what it can.
- **Only for its own ED's capabilities,** and only while `speaks_as` is confirmed.
- **A door's `REGISTRATION_REQUIRED` holds the turn's answer**
  ([registration-by-capability-v1](registration-by-capability-v1.md) §5.5; written, installed nowhere
  yet): the frontdesk alone writes to the person then, and the conscious asks the action again in the
  turn of the registration's result. On `PERSON_REQUIRED` the answer goes out as always.
- **Each turn lists them** (since 0.1.199; FINDINGS A-479, the operator's OK of 2026-12-10): the
  turn of a message and the turn of a task carry a block, after MEMORY.md's, with the list the tool
  gives, one JSON line each. So the model knows what each capability covers without asking for the
  list, and its door's description reaches it in every turn. 0.1.198's gate showed why: the model
  listed them only for what looked like a system's data, so it answered a question about OEEasy by
  itself with `oeeasy-support` behind it.
  - The block's head says when to ask one: when a message asks for what it holds, does or answers.
  - The help is the list's, kept until the SHM moves; a turn waits for a door's help 2 s at most,
    and a door that has not answered goes by its name, asked again in the next turn.
  - Past 8 KiB, each capability goes with its description alone, and the tool's list has the rest.
  - An ED with no capability, or not confirmed, gets no block.

## 6.1 A result that comes later

Decided (the operator, 2026-11-28): a request that takes long reaches the person.

- **The request carries its conversation:** `ask_capability` adds, from the conscious's turn and
  never from the model, the person's thread, the person's ILK, the IO node it came through and the
  three that IO takes an answer by: its `channel`, its own address the person wrote to
  (`entrypoint`) and its `reply_target`, as the IO wrote them (the first two since 2026-12-05,
  FINDINGS A-422). The WF keeps it in its instance and gives it back as received.
- **Beside it, the name the medium showed** for the turn's writer, `sender_name`, when there is one
  ([registration-by-capability-v1](registration-by-capability-v1.md) §5.5; written, installed nowhere
  yet). It is a field of the request and never of its conversation: the door keeps it for that request
  alone, in no instance, and gives it only to the frontdesk with a `registration_request`.
- **The door answers at once that it is under way:** `reply` with `status: pending` and the
  request's reference. The tool's result says so, and the conscious tells the person it will let
  them know.
- **The WF's timer wakes the instance** (the operator: the WF programs it). The data is the
  instance's own; the timer only wakes it.
- **`notify`, a new WF action:** the instance sends the result to the conscious that asked, as a
  new message carrying the request's reference, the result and the conversation. Only to that
  conscious; never to a person (a capability never talks with people).
- **The conscious's turn on a result:** the AI SDK takes it as a turn in the person's conversation
  (the person's thread, so cognition keeps one memory), and sends the conscious's answer to the IO it
  names, with the person as `dst_ilk` and its `reply_target`, never back to the WF. So the WF never
  gets an answer from the conscious, and A-118's loop cannot happen.
- **A result the conscious is not there for is not lost** (since 0.1.192, FINDINGS A-454). The WF keeps
  it in its store until it arrives. The router says the agent is down; an agent that does not run it now
  (its queue full, stopping, or its ED not confirmed yet) gives it back with `NOT_TAKEN` (`node_busy`,
  retryable). The WF sends it again after 5, 10, 20 and 40 s, then each minute, for an hour.
- **The boundary:** the ED speaks to a person without being written to only to answer its own
  earlier request, in that person's conversation. WhatsApp allows it within 24 hours of the
  person's last message; past that, a template would be needed (left for later, §10).

## 7. Cloud

- **The screen** (the operator): the tenant's EDs (`cd_tree`); "create an ED" from an executive of
  the catalog, its form from its blanks, a timer on `cd_get`; then, on an ED, "add a capability"
  from the capabilities offered to it, each its own deployment and timer; infrastructure for the
  tenant the same way; `cd_remove` for one part or the whole ED.
- **No new op:** the six of stage 2 cover it; `cd_catalog` gains its filters.

## 8. What a request looks like

A person asks the ED for an invoice's state. The conscious, in its turn:

1. reads its capabilities in the turn's block (since 0.1.199; before, it listed them first), with
   `WF.billing.ed4qm7k2xa@worker1`'s help: "invoices: state of an invoice, by number";
2. calls `ask_capability` with `{capability: billing, input: {action: "invoice_state", number:
   "A-1032"}}`;
3. the WF starts an instance, asks its agent `AI.billing.ed4qm7k2xa@worker1`, which reads the CRM
   through `IO.crm.ed4qm7k2xa@worker1` (a `connector`), and `reply`s `{state: "paid", date: …}`;
4. the conscious answers the person, as the ED.

If the CRM is slow, the WF answers `pending` at once, and the conscious says "lo reviso y te aviso".
The WF's timer wakes it; when the CRM answers, it `notify`s the conscious with the result and the
conversation; the conscious tells the person "la factura A-1032 está paga desde el 12", through
the ED's WhatsApp, in the same conversation.

## 9. How it ships (METHOD §9)

- **3A, shared:** identity's two roles in the SHM's copies and the SDKs (no layout change); the AI
  SDK's `ask_capability` card and its call with the conversation it carries, and its turn on a
  result, answered to the IO; the Go SDK's response to a request (for `reply`) and its check of a
  conscious in identity's SHM.
- **3B, the WF:** `start_from` with the ED's conscious or the tenant's consciouses, the `reply` and
  `notify` actions, the instance keeping the request's conversation, the compiler's check, each
  action's description in `HELP` (wf-generic, SY.wf-rules).
- **3C, the packages:** Archi's release and CI, the system packages in the .deb, `cd_publish`
  and `cd_unpublish` (SY.admin, Archi); SY.deploy's catalog from publishes, kinds and attributes,
  the infra grouping, WF nodes in its step builder and their actions in its row; ai.generic's tool;
  `plain-ed` out of SY.deploy's binary.
- **Its gate:** an ED born from the published system package; a test capability (a WF door, one
  agent, a fake connector) built by Archi, released and published, added to the ED through Cloud;
  a person's question that the conscious answers through it; the capability removed; the ED
  removed.

## 10. Left for later

| What | Where it goes |
| --- | --- |
| The profile (position, boss, responsibilities) and the people tool | Stage 5 (stage 4 became the ED's email) |
| Layer 1: the DID document and the card | The internet identity's stage |
| SY.deploy's bounds (a reserved namespace, its own nodes only) | After the flow |
| Loops between capabilities, a capability that asks another | When one needs it |
| Upgrades of packages, waves, rollback | With the first new version |
| An AI check of packages before a release | Design §5.5 |
| A result past WhatsApp's 24-hour window (a template) | When a capability needs it |

## 11. The operator's review (2026-11-28)

**Decided:**

1. **Archi publishes its whole CI at its start,** by the normal path; the .deb's solutions are
   only read-only for Archi (§3). *Superseded in 0.1.185 by
   [one store](package-catalog-one-store-v1.md): nothing is published.*
2. **`ask_capability`'s bound is 60 s.** Cloud's list never goes through an AI: SY.deploy answers
   it.
3. **A release comes only through Archi's chat,** with the operator's CONFIRM, or ready in the .deb.

4. **For one ED or for all of a tenant's EDs** (§5).
5. **A result that comes later reaches the person** (§6.1), the WF's timer waking its instance,
   whose state holds the request's conversation.
