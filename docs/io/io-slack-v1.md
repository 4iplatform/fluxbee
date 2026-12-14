# The Slack IO v1: the talk's notes

**Status:** the record of the Slack IO's talk, opened on 2026-12-14. Each decision is the operator's, dated.
Slack's facts were read on Slack's official pages on 2026-12-14; their quotes and links are in
[the logbook](../../lab/logbook/2026-12-14.md), "Slack's rules for an agent app" and "Slack's MCP, two forms".
Fluxbee's facts were read in the code the same day. Nothing is built from it yet.

---

## 1. Where it comes from

- **The direction** (the operator, 2026-12-14): the ED with every tool for a complex demo comes first; the Slack IO
  is the next big step for the demo's tests.
- **The ask** (2026-12-14): *"primero lo que pide slack bien (no el bot de slack como ahora), y luego a pensar."*
- **The old io.slack's lessons** (the node went to `TOMIGRATE/` at 0.1.178 and is never read):
  - FINDINGS A-129: two nodes on one Slack app split its events between them.
  - FINDINGS A-136: a conversation always has a thread, and placing a message in it is the IO's job.
  - FINDINGS A-148: the operator's definition of 2026-11-02, one channel = one ICH = one node over the edge's
    fan-out, or one node per workspace multiplexing its channels.
  - FINDINGS A-114 (writing first) and A-338.
- **The rules it is built on:** [io-skeleton-v1](io-skeleton-v1.md) (R1 to R8; row 10, an IO that works for an ED;
  row 11, endpoints) and [io-family-v1](io-family-v1.md).

## 2. What was decided

1. **Slack's agent app, not a classic bot** (2026-12-14, the ask above). The ED's Slack app is declared an agent.
2. **One IO per ED, each ED with its own Slack app** (2026-12-14: *"si, vamos con la idea 2, un IO por ED"*).
   - The ED's app in a workspace is the ED's address in Slack, as its mailbox is in mail.
   - Its node covers the whole workspace.
   - The channels where the ED is invited are registered on its node.
3. **MCP is not the ED's channel** (2026-12-14, the same answer).
   - Slack's MCP server acts as a signed-in person and pushes nothing.
   - Slackbot's MCP client hides the ED behind Slackbot.
   - Slack's MCP server stays noted as a possible ED tool, later.

## 3. Slack's facts that shape it

- **The agent app** is a Slack app with the agent feature on (`features.agent_view`, `agent_description`, the scope
  `assistant:write`); Slack gives the interface and the app brings its own model. "New apps can only use the Agent
  messaging experience" (2026-06-30).
  - Its surfaces: the top bar's entry with the agent label, the Messages tab (a DM, suggested prompts, its threads in
    a timeline), the split view, a status with a stop button, streamed text, feedback buttons, what the person is
    looking at (`app_context_changed`), and a Tasks tab that is on by default.
  - In channels it is a member like any bot: invited, mentioned, answering in threads.
  - Guests can't use agents; some AI features need a paid plan; Slack offers a free developer sandbox.
- **One app, one bot user, one identity.** `chat:write.customize` changes one message's name and icon only.
- **One door per app:** its one HTTPS Request URL (a 2xx within 3 s), or Socket Mode (up to 10 sockets, each event to
  any one of them; not allowed on the Marketplace). No subscription by channel: the app gets the conversations it is
  a member of.
- **Each request is signed** (`X-Slack-Signature`, `X-Slack-Request-Timestamp`, an HMAC-SHA256 of
  `v0:timestamp:body` with the app's signing secret). Setting a Request URL brings a `url_verification` whose
  `challenge` the answer must carry.
- **Slack Connect:** an app installed on our side only still gets the other company's messages in a shared channel,
  and each event names the writer's team. Its commands and actions serve the installing company only. Whether the
  other company's people can use the agent's surfaces is not documented.
- **Distribution and data:** an internal app has everything. An unlisted app's new installs read history at 1 call a
  minute and 15 messages. Commercial distribution, custom apps and templates included, needs the Marketplace or a
  partner agreement: HTTP only, at least 10 active workspaces, "don't store Slack data". Every app: no LLM training on
  Slack data, everything deleted within 14 business days of an uninstall.
- **Add to Slack** (2026-12-11): a manager app creates, installs and manages one Slack app per agent; on its own
  workspace without setup, for distributed apps by invitation.

## 4. Fluxbee's side, read in the code

- **The skeleton:**
  - one node per binding (an account, a number, a mailbox): here the ED's app in a workspace;
  - one process per node (R3), and a node never opens a listener of its own;
  - row 10, an IO that works for an ED: `io.person_ilk`; every message carries the ED as `dst_ilk`; the ED's
    `display_name`, read from identity at each check, goes in every `Outbound`, never in the node's config; the
    node's address is registered on the ED (`ILK_ADD_CHANNEL`);
  - row 11's endpoint of the node's own is "built with the first node that needs it".
- **SY.edge has two kinds of row:**
  - A fan-out row, built for io.wapp. It acks 200 at once and broadcasts the raw body with Meta's signature to an
    IO family, whose nodes each keep their own. It answers Meta's GET challenge and holds no secret.
  - An ICH row with one owner node. It forwards by name, waits for the node's reply by its trace, and passes the ICH,
    so one node can own several.
- **The ED:** its names are set at its birth (`set_ed_settings` changes only its zone, country, region and default
  language); identity keeps no photo; the AI runtime answers a whole turn at once, with no streaming.

## 5. Withdrawn ideas

- **One IO per Slack channel on one shared app** (the edge's fan-out): every event wakes every Slack node, the fan-out
  would need Slack's signature and challenge, it forces HTTP, DMs have no owner, and the ED is only a face.
- **One app shared by every ED** (a face per message by `chat:write.customize`): one bot, one DM and one mention for
  all of them.
- **One node for the whole workspace with every ED's app inside:** it breaks row 10, where an IO works for one ED.
- **MCP as the ED's channel** (§2, item 3).

## 6. To talk, from the outside in, one at a time

1. The ED's face in Slack: its name and photo, and which of the agent's surfaces v1 uses.
2. The conversations: a DM, a thread and a channel's mention as the ED's threads (A-136).
3. Who writes: a Slack member as a person in identity (their Slack id, their email, a stranger, another company's
   people).
4. The channels: the DM always open; a channel registered on the ED's node; when the ED answers there; two EDs in one
   channel.
5. The app's life: made by hand from a manifest for the demo, by Add to Slack later; installed; its secrets in
   SY.vault; uninstalled. The workspace for the demo.
6. The connection: HTTP through the edge (the node's own endpoint, the skeleton first) or Socket Mode.
7. The node's name and contract (R8): `io.<function>.slack`, and the address's type in identity.

**Later:** writing first (A-114), files, the Tasks tab, deleting Slack's data at an uninstall, customers' workspaces
(the Marketplace, Add to Slack's pilot).
