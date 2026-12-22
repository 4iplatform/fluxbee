# SY.frontdesk.gov

The identity frontdesk: it registers in SY.identity (`ILK_REGISTER`) a person who arrived with a temporary
ILK, when a capability asks for it or when a producer hands over data it vouches for. It is one node, on
the motherbee, and it talks to nobody it was not asked to register.

## What it is

- A core **system node**, on the motherbee: `sy-frontdesk-gov.service`, binary
  `/usr/bin/sy-frontdesk-gov`, started with no arguments. It is **not** a runtime or an instance of
  `ai.generic`, and it is updated with the `.deb`.
- **Autonomous:**
  - it carries its prompt embedded;
  - the provider and the model come from the installation file once its hive holds one, and from
    the `ai` section of `hive.yaml` while it holds none
    ([hive-config-update-v1](../../../docs/hive-config-update-v1.md) §4); they are read at the
    start, which logs which, and settings it cannot use boot it `FAILED_CONFIG` with the reason;
  - the key comes from SY.vault by `resource_type` (root tenant).
  - `CONFIG_SET` accepts no config fields: it only re-reads the key from the vault.
- **Three inputs:**
  - `frontdesk_handoff`: data that is already structured, for example `register_human` from Fluxbee Cloud.
    It works without an LLM, even when the key is missing. It is a message its producer marks with
    `meta.msg = "frontdesk_handoff"`, never a payload shape alone, and it is taken only from an IO node (the
    sender the router stamps must start with `IO.`) or from Fluxbee Cloud's door (`SY.cloud@motherbee`); any
    other sender gets `INVALID_REQUEST`.
  - `registration_request`: a capability's door refused a request because its person is not registered
    ([registration-by-capability-v1](../../../docs/registration-by-capability-v1.md) §5.6). It is taken
    only from a capability of the ED it names, as identity says. The frontdesk writes one question into
    the person's conversation (the model writes it), takes the person to `registering`
    (`ILK_BEGIN_REGISTRATION`) and keeps the registration, one per person, with every ED that asked.
  - a message of a person it is registering, which the router brings (the system policy's rule for a
    `registering` writer). In the registration's conversation it ends the registration: the model reads it
    with the one tool `ilk_register`, and the person is registered with the name they give or is not
    registered (`ILK_CANCEL_REGISTRATION`). In another conversation it ends it as not registered, with no
    model call. Each ED that asked is told with a `registration_result`.
  - Anything else is refused: `NOT_TAKEN` `no_registration`. A message the router brought for a
    registration that is over is given back (retryable), so its IO sends it again and it reaches the node
    it named.
- **One question, no chat:** the frontdesk asks the name once and reads one answer. It asks no email. What
  the person adds unasked (an email, a phone, a company) is kept as claimed.
- **A question that never reached the person** (its IO refused it for good, or did not take it within the
  hour the AI runtime tries): the registration ends as `never_asked` (`AiNode::on_lost`).
- **Its tool is its own** (agent-tools-v1 T10), outside the base-tool catalog: `ilk_register`, given to the
  model only on the turn that reads a person's answer. No tool takes an ILK from the model.
- **Its control plane:** `CONFIG_GET` and `CONFIG_SET` run only from SY.admin@motherbee,
  `NODE_STATUS_GET` only from the orchestrator of its hive, and `PING` and `STATUS` from either,
  each as a `system` message with the verb in its own case. Anything else that names one of them
  (an `admin` message, the verb in another case, another sender) is refused with a WARN and an
  `unauthorized` answer. A notice or a reply is never answered, only logged, as in ai.generic: a
  message the router made (`UNREACHABLE`, `TTL_EXCEEDED`) or one named as a notice or a reply (any
  `*_RESPONSE`, `NOT_TAKEN`, an error answer `<msg>.error`). An answer to the router's notice would
  bounce between the two forever (FINDINGS A-112). A `NOT_TAKEN` (a node took nowhere a message the
  frontdesk sent) is a WARN that names that node, the reason and `retryable`. What the AI runtime does
  with the message it is word of is the runtime's (it sends a retryable one again for an hour, FINDINGS
  A-454).
- **Tenant:** the registration goes to the tenant of the case, the one SY.identity holds for the temporary ILK (the
  frontdesk reads it from the identity SHM). The `tenant_id` of a handoff only has to match. The
  frontdesk never creates tenants, and never takes one from the person or from the LLM; with no tenant a
  handoff is answered `TENANT_UNRESOLVED` and nothing is registered (a registration a capability asked for
  ends as `failed`). An identity SHM it cannot read, or that SY.identity has not written
  yet, is no answer: a registration reads it again after 50 ms, 200 ms and 500 ms, and then answers
  `IDENTITY_UNAVAILABLE` (`identity_shm_unreadable`, retryable), never `TENANT_UNRESOLVED` (FINDINGS A-303).
- **Root tenant:** nobody registers there. A handoff of a root-tenant case is answered
  `TENANT_NOT_REGISTRABLE` (`error_code` `TENANT_ROOT_NOT_REGISTRABLE`) without calling SY.identity, and
  `ilk_register` refuses the same; the person stays temporary. SY.identity rejects the same for any caller.
  Only io.cloud, io.blob and io.web run in the root tenant, and none of them provisions people there (operator
  decision 2026-10-02): this answer stays as defense in depth.
- **Vouched and claimed emails** (`docs/control-path-hardening-v1.md` §7): only a handoff's own
  `subject.email` is vouched, and it goes in `identification.email`; the case keeps it, out of the LLM's reach,
  until it registers. If it already belongs to another person of
  the tenant, SY.identity does the merge (the channel moves to that ILK and only the data it was missing is
  filled in) and the frontdesk answers `MERGED`. An email the person adds to their answer, or one a handoff without an
  email takes from the case's state, goes in `identification.claimed_email`: SY.identity stores it but never
  merges on it, so the registration completes with the same answer whether or not the email is known.
- **A failure that may pass** (SY.identity does not answer, is not the primary, or cannot write yet,
  as while a deploy restarts it, or the identity SHM cannot be read for the moment): `ilk_register`
  sends it again for a few seconds, or reads the SHM again. If it still
  fails, a handoff's case stays `awaiting_confirmation`, so the handoff sent again retries it, and any
  other failure is final (`completed_error`). A registration a capability asked for ends as `failed`
  either way: the person goes back to `temporary`, and the ED answers them.
- **Texts:** its fixed texts are English. The question is the model's, in the default language of the ED
  that asked (its person's `personality.primary_language`, read in the motherbee's `people` folder by the
  hash identity gives), and in English when that is not known.
- What is shared with other `.gov` components lives in `nodes/gov/common` (`gov-common`).
- The logs carry no personal data: from a registration it logs `ilk_id`, `tenant_id` and which fields
  came in, never their values. It keeps no counters: the journal logs each outcome.

## Build and test

From the repo root:

```bash
cargo test -p sy-frontdesk-gov -p gov-common
cargo build --release -p sy-frontdesk-gov --bin sy-frontdesk-gov
```

To run it you need a router and a `hive.yaml` (it takes its name from there,
`SY.frontdesk.gov@<hive>`).

## Pending

- A way to turn a claimed email into a vouched one (for example a one-time code). Until then a typed email
  never merges, and joining a claimant to the person who holds the email is the operator's explicit step,
  which SY.admin does not offer yet.
- Its immediate memory (a summary and the last turns of a thread) is off in the baked config and nothing
  can turn it on: it is code no path runs (FINDINGS A-548).

The full contract is in `docs/ai-frontdesk-gov-spec.md`.
