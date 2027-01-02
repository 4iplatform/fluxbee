# The Slack IO v1: the talk's notes

**Status:** the record of the Slack IO's talk, from 2026-12-14 to 2026-12-16. Each decision is the operator's, dated.
Its eight topics are closed (§2). What has to be built is in §7, and what to check live in §8.
Slack's facts were read on Slack's official pages on 2026-12-14; their quotes and links are in
[the logbook](../../lab/logbook/2026-12-14.md), "Slack's rules for an agent app" and "Slack's MCP, two forms".
Fluxbee's facts were read in the code the same day. The build's order was agreed on 2026-12-17 (§7): its stage 0,
the live checks, was done the same day (§3, "Checked live in stage 0"), and its stage 1 is live in 0.1.219
(2026-12-18). The talk was taken up again on 2026-12-29, for stage 2: §9. **Stage 2 (a conversation by DM) is
live in 0.1.234 (2026-12-29)**, its gate at §9's end. The DM is completed before stage 3: the ED writing first by
Slack is §10 (live in 0.1.235, 2026-12-30), and files by Slack are §11 (**live in 0.1.236, 2026-12-30**). Stage 3
(channels and threads) is §12: its talk, from 2026-12-30, changed the way in. **The ED is a member of its
workspace, one app serves the workspace, and SY.edge's shared door hands Slack's calls to one node for each ED**
(§12.7 to §12.12). The node's switch to it is built for 0.1.241 (§12.14); channels and threads are that build's
stage 6, not built, and the node is not complete before it.

> **Replaced (the operator's decisions of 2026-12-30 and 2026-12-31, built for 0.1.241):** §2's item 1 (the agent
> app) and what follows from an app of each ED's own in the items after it: the bot's token and the app-level
> token, Socket Mode, the bot's user as the ED's address in Slack, a program's message set aside. The ED's own
> Slack account is its address; the credential is that account's token and the app's signing secret; Slack calls
> the channel's shared door. §12.14 says the node as built, and its README item by item. §3's facts on agent apps
> and §7's stages stay as the talk's record.

> **Replaced in part (the operator's decisions of 2026-12-19):** item 8 (a writer's Slack id as one more ICH) and one
> line of item 12 (a message's ICH written as `slack://…`). A person has no ICH: their Slack id is an identifier of
> theirs in SY.identity, and a message's ICH is the connection's `ich:<uuid>`. Each item says so in its place, and §7's
> stages 2 to 4 are corrected. Stages 2 and 3 wait for the four stages of
> [the ICH and a person's identifiers](../ich-and-identifiers-v1.md) (its §11).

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
   **Reopened the same day:** the operator asks whether the ED can be in Slack as a member, as a person is (§3, "Other
   ways in"). My first reading, that every new app must be an agent, was wrong: the rule binds only an app that turns
   the Agents feature on. Both ways were checked live (§3).
   **Closed again 2026-12-15, the agent app** (*"sí, cerramos el tema 1 con la app de agente"*), on cost and benefit:
   - Inside Fluxbee both ways are almost the same: the node, the ED's address in identity, the thread ids and the ED.
     What changes stays in the IO's Slack layer: telling its own posts, finding its mentions, the working signal (the
     skeleton has none yet) and the agent's extras.
   - A member account gets past the agent's limit only if every ED shares one app. An app is one door, so a shared app
     needs something that hands each event to its ED's IO, and a way for each ED to authorize the app.
   - An agent app is one per ED, each with its own door: nothing new inside Fluxbee. Making, changing and deleting it
     go by API with a configuration token; installing it takes one click of a workspace admin, or Add to Slack's
     `apps.managedInstall` (§3).
   - Its cost is Slack's free plan: up to 10 apps per workspace, the company's other apps included. An 11th ED moves
     the company to a paid plan, which bills every active member; there bots stay free and apps are unlimited.
   - The operator, on the way: Slack's AI label is no reason (*"es obvio que una empresa que trabaje con EDs va a saber
     de antemano quien es IA y quien no"*), and on the free plan members cost nothing.
   - **Noted as the way past 10 EDs:** member accounts sharing one app per workspace, behind the edge's fan-out row
     adapted to Slack (its `url_verification` is a POST answered with the challenge; its signature rides in
     `X-Slack-Signature` and `X-Slack-Request-Timestamp`; each IO keeps its ED's DMs and its registered channels;
     HTTP only), plus the OAuth step that gives each ED its token.
2. **One IO per ED, each ED with its own Slack app** (2026-12-14: *"si, vamos con la idea 2, un IO por ED"*).
   - The ED's app in a workspace is the ED's address in Slack, as its mailbox is in mail.
   - Its node covers the whole workspace.
   - The channels where the ED is invited are registered on its node.
3. **MCP is not the ED's channel** (2026-12-14, the same answer).
   - Slack's MCP server acts as a signed-in person and pushes nothing.
   - Slackbot's MCP client hides the ED behind Slackbot.
   - Slack's MCP server stays noted as a possible ED tool, later.
4. **The ED's face in Slack, topic 1 closed** (2026-12-14: *"por lo demas ok"*).
   - The app is made with the ED's name in identity, which does not change after its birth.
   - Its photo and its agent description are set by hand for now.
   - v1 uses the DM (with the split view it brings), the @mentions in the channels where the ED is invited, answers
     in a channel's threads, and a signal while the ED works: the "processing" status in those threads, and a reaction
     in the DM (item 13 changed it on 2026-12-16; until then it was "processing" in both).
   - Out of v1: streamed text, suggested prompts, feedback buttons and `app_context_changed`.
   - The Tasks tab, on by default, is turned off in the manifest.
5. **No paid Slack plan** (2026-12-14: *"si esta forma requiere plan pago no es posible hacerla... no plan pago"*).
   v1 rests only on what works on Slack's free plan. Checked live on io-slack-test, a Free workspace, the same day
   (§3): the DM, a mention, replies in a thread and at the top level, both status methods and streamed text all work.
6. **A Slack workspace of the platform's own** (2026-12-15: *"abro una cuenta nueva para todo ed.fluxbee.ai y queda
   para uso de la plataforma.. no? me parece lo mejor y todos los EDs ahi van a poder hablar entre ellos gratis y
   probar nosotros tambien"*).
   - Fluxbee (fluxbee.slack.com), owned by slack-admin@ed.fluxbee.ai, a platform mailbox.
   - Every ED can be in it, and we test there. It does not replace a customer's own workspace.
   - Slack started it on a Pro trial, which needs no card and turns back to Free by itself when it ends. What depends
     on the plan is judged against Free.
7. **The conversations, topic 2 closed** (2026-12-15: *"sí, cerramos el tema 2 y casos al tema 4"*).
   - **A DM is one conversation per person** (`pair`): the same thread and the same ICH, whichever Slack thread the
     person writes in. The ED answers in the DM's main flow, under the person's message, not inside each message's
     replies. Slack's "processing" would open that message's thread, so a reaction takes its place there (item 13).
   - **In a channel, a Slack thread is one conversation** (`thread`). A mention outside a thread opens one, rooted at
     that message, and the ED answers inside it. Everyone who writes in the thread shares the conversation.
   - **People added to the channel do not change the conversation:** it is still the same thread. What changes is who
     takes part in it, which is cognition's matter. They can read the whole thread, from before they came too.
   - **The ED follows its threads without a mention.** The IO keeps which threads of which channel the ED takes part
     in (*"la relacion canal -hilo tiene que estar en el IO guardad como pasa con los emials"*), in its own node, as
     io.email.imap keeps its `threads.db` ([io-email-threads-v1](io-email-threads-v1.md) §2). So the app asks for
     `channels:history` (`groups:history` for private channels) and gets every message of its channels; the IO drops
     those that are neither a mention nor in one of the ED's threads.
   - **A mention in a thread that began without the ED** (2026-12-16: *"sí, que el nodo le pase lo anterior del hilo"*).
     The node dropped what was written there before, so with that first mention it reads the thread from Slack
     (`conversations.replies`) and gives the ED what came before, saying who wrote each thing. The mail does the same:
     its quoted history goes whole to an ED that was not in the thread ([io-email-imap-v1](io-email-imap-v1.md) §7). A
     very long thread gets a limit, set when it is built.
   - **A message outside a thread that goes back to an older talk of the channel** opens a new conversation. Placing it
     in the older one is cognition's, later (A-136), and what counts as old is settled there.
8. **Who writes, topic 3 closed** (2026-12-15: *"como lo describis esta bien, es un ICH mas que se crea relacionado al
   ID de slack.. lo demas ya existe. el ID SLACK<->ICH lo guarda el nodo IO. asi cerraria"*).
   > **Replaced 2026-12-19** ([the ICH and a person's identifiers](../ich-and-identifiers-v1.md) §2, §3, §8). A person has no ICH. Read
   > the item with it:
   > - a person's Slack id in that workspace is their identifier of type `slack`, kept in SY.identity and written by
   >   the IO at their first message;
   > - a registered person's first message from Slack: Slack gives their email, which identity holds as their `email`
   >   identifier; the IO finds the ILK by it, and the `slack` identifier is written on that same ILK;
   > - someone with no ILK gets a temporary one with both identifiers and the name Slack gives;
   > - the node keeps no map of Slack ids: identity holds the identifier, and the node keeps its conversations' index;
   > - a registration that completes the ILK of someone who wrote first is that doc's §8, for every IO.
   >
   > How far the email that Slack gives is trusted, since the person did not write from it, is agreed at stage 2,
   > before its code. Agreed 2026-12-29: §9, point 1.
   - **A writer is their ILK, read in identity's shared memory.** A person's Slack id in that workspace is one more ICH
     of their ILK, beside their login, their emails and their phones.
   - **A registered person's first message from Slack** finds no Slack ICH yet. Slack also gives their email, already an
     ICH of their ILK: the IO finds the ILK by it, and the Slack ICH is added to that same ILK. From the next message on
     the Slack ICH finds them by itself, with their position and their cases.
   - **Someone with no ILK** gets a temporary one from identity, as on any IO, with both ICHs and the name Slack gives,
     never their job title (2026-12-14: *"esto quedaria como registro temporal, camino frontdesk entonces.. para que se
     pueda registrar naturalmente si lo requiere, no el puesto pero si emial nombre"*). The IO hands nobody to the
     frontdesk (R7). A registration, the frontdesk's or Fluxbee Cloud's, completes that same ILK.
   - **Another ED** has its Slack ICH in the shared memory already, registered by its own IO (row 10). **Someone of
     another company** gets a temporary ILK with their Slack ICH, and their email only if Slack gives it.
   - **The IO's node keeps which ICH each Slack id is,** in its own store, where the index of its threads is (item 7).
   - **Used as it is:** the lookup by ICH, the temporary ILK, an ICH added to an ILK (`ILK_ADD_CHANNEL`).
   - **New:** in the skeleton, a writer with two ICHs (today a writer brings one address); in identity, a temporary ILK
     with a name (`ILK_PROVISION` takes none), and a registration that completes the ILK of someone who wrote first,
     where today it makes a second one (FINDINGS A-511).
9. **The channels, topic 4 closed** (2026-12-15: *"sí, cerramos el tema 4 con esos cuatro puntos"*).
   - **Where the ED is.** Its DM is always open. In a channel an invitation is enough: the node registers the channel by
     itself, and its status shows it.
   - **When it answers.** A mention, always. In its threads it reads each message and decides (stage 2 §1 left groups to
     this talk), with `no_answer` to leave one alone. Each message of its threads costs a model turn, answered or not.
   - **What it says in front of everyone,** those who join later too. The IO writes at the head of the text who reads
     it, as io.email.imap does with `From`, `To` and `Cc`: the channel, how many people are in it, and who writes. One
     new rule: in a channel the ED speaks only of that conversation's cases. Asked there about another case of the
     writer's, it says it goes on in private, and answers in the conversation where they asked for it: their mail, if it
     was by mail.
   - **Two EDs in one channel** (2026-12-14: *"lo unico que me preocupa ... es que se pueda tomar el workspace completo
     con dos EDs a la vez"*). Each reads what the other writes and notes it, and does not answer, like a copy in mail.
     A bot's messages, the same.
     - There is no talk to stop there: the EDs of one legal entity talk inside Fluxbee, where each ED's model reads
       the count of its matter's messages (§4; a fuse of 20 until FINDINGS A-550).
     - What it costs: two EDs never converse in Slack, the platform's workspace (item 6) included.
     - Both may answer a question that names neither, in a thread where both are, as they may today with a mail to both.
   - **Used as it is:** `no_answer`; the notices `copy` and `machine`; a case kept for whoever asked, whose reply route
     only its own person's messages renew.
   - **New:** in the skeleton, a place for a message's head where a window joins texts; in the AI SDK, the cases' rule
     for a conversation that others read, and `case_tell` for the writer's own other conversation (the code reaches it
     already, its card says not to); in ai.generic, the notices' words, which say "mail"; in the IO, telling an ED (by
     its Slack ICH) and a bot (by `bot_id`) from a person.
   - **To check live, with two apps:** whether an app gets what another one writes in a channel (§3).
10. **The app's life, topic 5 closed** (2026-12-15: *"sí, cerramos el tema 5, a mano con el link en v1 y ese link lo
    armar cloud completo"*; on its flow, *"que el script se lo pase el nodo por las dudas quiera cambiar algo, y que
    luego se lo pase a cloud para que cloud se lo de al humano o use la api"*).
    - **Made by hand in v1,** through a link that opens Slack with the app filled in: someone of the company creates it,
      installs it and copies its two keys. The operator, 2026-12-14: *"ese problema es inevitable, instalar y
      desintalar"*.
    - **The node gives the app's definition,** with the ED's name and the instructions for a person, since it knows what
      it needs from Slack: a version of the node that needs something else changes it there.
    - **The first connection and its keys are Cloud's** (*"la conexion inicial y secrets los maneja cloud"*). From the
      definition it makes the link, guides the person and writes the keys to the vault; later it may give the same
      definition to Slack's API (Add to Slack, §3), with no link and no clicks.
    - **The flow:**
      1. Cloud orders the connection, with no keys.
      2. The node starts, finds no keys, and says in its status what a person has to do: the app's definition and the
         instructions.
      3. Cloud reads it in `cd_get`, makes the link and guides: create, install, paste the two keys.
      4. Cloud's `put_token` gives the node's key its value.
      5. The node connects by itself, and says which workspace it is in. Identity holds the app as one more ICH of
         the ED, with no address in it, and the ED's address there as its own identifier; the status names that ICH.
    - **To repair it,** the same way: for an app uninstalled in Slack or a key refused, the node says again what to do,
      and Cloud guides with the same screen. Whoever leaves the guide half done finds the node still waiting.
    - **Its end:** `cd_remove` retires the node, and the app stays in Slack, answering nobody, until a person deletes
      it.
    - **Two cares.** The definition asks from the start for the permissions of what comes later (files, writing first),
      since a new one needs the app installed again. And the app is made by an account of the company, or has two
      collaborators, since Slack uninstalls it when the last one leaves. Token rotation stays off.
    - **The demo** goes in the platform's workspace (item 6), with the apps made by slack-admin.
    - **Used as it is:** the order before its key, the key reserved in the vault, the wait for it and the connection
      that follows by itself; and the node's status, which `cd_get` carries whole to Cloud, so SY.cloud does not change.
    - **New:** in the skeleton, for every IO, what a person has to do for its channel to connect, said while it waits
      for its credential, and an address that the channel tells once it is connected; in the package and in SY.deploy,
      a connection whose order names no address; in Cloud, the screen that guides.
    - **Checked live in stage 0:** an app installed again keeps the ED's address, its bot user (§3).
11. **The connection, topic 6 closed** (2026-12-15: *"sí, cerramos el tema 6 con el nodo llamando a slack"*).
    - **The node calls Slack** (Socket Mode), as io.email.imap calls its mail server. Nothing is published, and no ED
      has a public URL.
    - **Each time it connects it reads what was written while it was away,** from the last message it took: its DMs, its
      channels and the threads it follows (`conversations.history`, `conversations.replies`). So a restart, an update
      or an outage loses nothing that Slack still shows.
    - **Slack renews a connection every few hours:** the node opens the next one before the last one closes, and the
      skeleton drops a message that comes by both.
    - **v1 stays out of Slack's Marketplace.** The demo needs nothing from it; an ED in a customer's workspace does (§3,
      "In Slack's Marketplace and out of it"). What receives from Slack is a part of the node apart from the rest. If
      Slack ever asks for HTTP there, that part changes, with what SY.edge and the skeleton lack for it (§4).
    - **Recommended, the operator's to decide:** to ask Slack for Add to Slack's pilot once the demo can be shown,
      before the first customer.
    - **Used as it is:** a channel that dials out, its connection's states, its start again with a wait, and a repeated
      id dropped for 10 minutes.
    - **New,** in the IO alone: the mark of the last message it took in each conversation, kept in its node.
12. **Its name, its address and its contract, topic 7 closed** (2026-12-15: *"sí, cerramos el tema 7 con io.chat.slack y
    tipo slack"*).
    - **The node is `io.chat.slack`,** by R8: what it does, then its provider. An ED's is `IO.slack.<short id>@<hive>`.
      Its directory and crate are `io-chat-slack`, and its connection's package is `chat-slack`, of the family `chat`.
    - **Its address's type in identity is `slack`, not the function's word.** A chat's address reaches nobody outside
      its network, so each network has a type of its own, as `phone` is (§4). R8's line on it changed with this
      ([io-skeleton-v1](io-skeleton-v1.md) §1).
    - **An address is the workspace and the user,** a person's and the ED's own alike. As a message's ICH it reads
      `slack://T0123ABCD/U0456EFGH`.
      > **Replaced 2026-12-19** ([the ICH and a person's identifiers](../ich-and-identifiers-v1.md) §3.1, §6.1): the workspace and the
      > user are an identifier of type `slack`, and a message's ICH is the connection's `ich:<uuid>`, never
      > `slack://…`. `slack` stays the type, of the ED's ICH and of a Slack identifier alike.
    - **Its contract:** no field to fill in, and one credential of type `slack` with the app's two keys, the bot's token
      and the app's. It dials out (item 11), and its messages arrive in pieces.
    - **Its status says** what a person has to do to connect it (item 10) and, once it is connected, its workspace, the
      ICH of its channel on the ED, and the channels it is in (item 9). The status carries no Slack id (the operator,
      2026-12-17: *"hacia afuera queda el ICH contra ILK"*).
    - **Used as it is:** identity, which takes any type; the vault; the package's credential with several fields.
    - **New:** in the skeleton, an address that identity refuses is said in the status, and nothing is taken from the
      channel (FINDINGS A-512); in CI's guard, a channel may be its provider's word.
13. **How soon it answers, topic 8 closed** (2026-12-16: *"sí, cerramos el tema 8 con los 10 segundos de silencio"*).
    - **A message waits until its writer stops writing:** 10 s without another message of theirs in that conversation,
      and 60 s at most from the first. What they wrote goes as one message. It takes the place of the fixed window of
      2026-12-01 (§4). The 10 s can be changed in the node's config, and its status shows them.
    - **What it costs:** someone who stops for longer and then goes on gets two answers. The second one takes the first
      into account if it was already out.
    - **A signal as soon as a message arrives:**
      - in the DM, a reaction on the message (`eyes`), which opens nothing;
      - in a channel, when the ED is mentioned, "processing" in the thread, which the node turns off when it answers;
      - in its threads, without a mention, nothing: there the ED may leave a message alone.
    - **What was waiting when the node crashed is read again from Slack:** item 11's mark moves only once a message
      reached its ED.
    - **Used as it is:** the window that joins texts and files, and the word that a message did not reach its node,
      which whole messages have (FINDINGS A-454).
    - **New,** in the skeleton, for any chat: when the window ends, and telling the channel which of its messages
      reached their node. Reading the others again is each channel's, where its service allows it.

## 3. Slack's facts that shape it

- **The agent app** is a Slack app with the agent feature on (`features.agent_view`, `agent_description`, the scope
  `assistant:write`); Slack gives the interface and the app brings its own model. An app that turns the Agents
  feature on gets one of two messaging experiences, and "Newly created apps can only use the Agent messaging
  experience" (the App Home page); the older Assistant one ends with `assistant_view` in February 2027. An app without
  the feature is still a classic bot: a bot user with the Messages tab (`chat:write`, `im:history`, `message.im`).
  - Its surfaces: the top bar's entry with the agent label, the Messages tab (a DM, suggested prompts, its threads in
    a timeline), the split view, a status with a stop button, streamed text, feedback buttons, what the person is
    looking at (`app_context_changed`), and a Tasks tab that is on by default.
  - In channels it is a member like any bot: invited, mentioned, answering in threads.
  - Guests can't use agents; some AI features need a paid plan; Slack offers a free developer sandbox.
- **Other ways in** (docs.slack.dev and Slack's and Salesforce's policies, read 2026-12-14 for the reopened topic 1):
  - **A member account driven by its user token.** "User tokens represent workspace members"; "Write actions with
    user tokens are performed as if by the user themselves". An app installed by that member gets the user scopes it
    asks for, and the events of what that member can "see". Slack prefers bot tokens: "Unlike user tokens, they're not
    tied to a user's identity"; "using bot tokens is usually for the best". Not stated: user-token events over Socket
    Mode (they come: checked live, below). The agent features are set up as the bot's (`assistant:write` is a bot
    scope).
  - **Its costs:** Slack sets no limit of members; the app still counts among a free workspace's 10 (whether an app
    installed with a user token counts is not stated). On a paid plan every active member is billed; bots are free
    (the Fair Billing Policy).
  - **The Marketplace:** user token scopes "should only be used when your app is acting as your authenticating user";
    submissions that use them unnecessarily are returned; "DON'T impersonate a user on a workspace when sending
    messages".
  - **Not a way in for a conversational member:** incoming webhooks only post; the RTM API is closed to apps with
    granular permissions, and classic apps can no longer be made; Slack's MCP server acts as a person and pushes
    nothing.
- **The rules that bind any way in:**
  - Salesforce's Artificial Intelligence Acceptable Use Policy (updated 2025-12-11), part of the acceptable use policy
    that Slack's own points to, covers "third party products, applications or functionality that interoperate with
    services offered by Salesforce, that incorporate artificial intelligence". Its §6: "Customers must disclose to end
    users when they are interacting directly with automated systems ... unless there is a human in the loop", and
    "Customers may not deceive end users or consumers by misrepresenting content generated through automated means as
    human generated". A breach is "a material breach of the Main Services Agreement". The customer is the company
    whose workspace it is.
  - The acceptable use policy: no "Impersonate another person, entity, or Salesforce ... or otherwise misrepresent
    themselves or the source of any communication". Slack's developer policy: no "impersonation of Users or otherwise
    allowing for false representations within the Application"; no training an LLM on Slack's data "under any
    circumstances".
  - Not stated anywhere read: that a member account must belong to one person. The user terms speak of invited people
    "over the legal age".
  - So an ED in Slack has to say it is an AI. An agent app's label says it; a member account has to say it in its name
    or profile.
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
- **Distribution and data:** what changes in Slack's Marketplace and out of it was read again on 2026-12-15, at the end
  of this section. Every app: no LLM training on Slack data, everything deleted within 14 business days of an
  uninstall.
- **Slack's plans:**
  - the developer docs: "Developing and using some AI features require a paid plan, despite being visible in the app
    settings on any plan", naming none;
  - the help centre: AI agents are "Available on all plans", and guests can't use them;
  - the Marketplace's guidelines (read from a summary of the page): disclose that a paid plan is needed "to access the
    AI agent in the app container", and make the app work on free plans;
  - the App Home's Messages tab (a DM with the app, `message.im`) names no plan;
  - a free workspace holds "up to 10 third-party or custom apps" and shows the last 90 days of messages;
  - a basic developer sandbox is free, "intended to be used for development and application testing purposes", with
    at most eight full members, archived after a month unused.
- **Checked live on io-slack-test** (2026-12-14; a test app, "Fluxbee agent test", by Socket Mode; `team.billing.info`
  answered the plan as `''`, which Slack does not document; the operator confirmed in Slack that the workspace is
  on the Free plan, *"es Free"*):
  - the app shows the AGENT label; "Agents & tools" is in the rail; the DM has only Messages and About (the Tasks tab
    is off); "Agent sessions" appears in the sidebar once a status is set;
  - events: `app_home_opened` (tab `messages`) when the DM is opened, `message.im`, and `app_mention` once the app is
    invited and mentioned; nothing from a channel the app is not in;
  - accepted in a DM and in a channel's thread: `agents.sessions.setStatus` (`processing`, `active`),
    `assistant.threads.setStatus`, `chat.postMessage` in the thread and at the top level, and
    `chat.startStream`, `chat.appendStream`, `chat.stopStream`;
  - `users.info` gives the writer's name and email (`users:read.email`), whether they are a guest, and their team;
    the title came empty;
  - the app gets its own posts back as `message.im` with a `bot_id`, and a `message_changed` for each streamed edit;
  - one of its own posts came twice, likely Slack sending again events whose ack waited behind the test's answers
    (it answered in line, some 9 s each): the ack goes at once, the work after.
- **Checked live as a member** (2026-12-15, in the platform workspace: the member slack-test@ed.fluxbee.ai, and an
  app with user scopes only, "Fluxbee member test", made and installed by that member, by Socket Mode):
  - the member's events come over Socket Mode within a second: its DMs (`message.im`), every message of a channel it
    is in, mentioned or not (`message.channels`), and joins, someone else's too. Its own posts come back as its own
    events, with no `bot_id`;
  - accepted with its user token: `users.info` (name, email, guest or not, team), `reactions.add` and
    `reactions.remove`, and `chat.postMessage` in the thread and at the top level. Its posts show as the member's,
    with no APP or AGENT label;
  - refused: `agents.sessions.setStatus`, `not_allowed_token_type`. The "processing" status is a bot's; a reaction
    (eyes) stands in;
  - the setup took a mailbox, Slack's invitation, joining with a code Slack mailed, then making and installing the app
    while signed in as that member. An app made by someone else gives that person's token: the first try's was
    slack-admin's;
  - not tried: streamed text, and group DMs (they need a third person).
- **Checked live in stage 0** (2026-12-17, in the platform workspace: an agent app made from v1's manifest, "Fluxbee ED
  test", by Socket Mode; slack-test wrote through its own app's user token; the tool is outside the repo):
  - **Making it:** the link with the manifest (`new_app=1&manifest_json=`) took every scope and event of v1, files
    included, and creating and installing went as steps of one flow. The app-level token (`connections:write`) is made
    by hand in "Basic Information".
  - **Acknowledging:** Slack waits 3 s. An envelope not acknowledged comes again three times, about 3 s, 1 min and 6
    min after the message (`retry_attempt` 1 to 3, `retry_reason` `timeout`), then never: HTTP's schedule.
  - **With no connection:** a message written while none was open came 6 min later, as the third try, to the
    connection opened after 1 min. After an outage longer than about 6 min Slack never brings it, so the reading of what
    was missed (item 11) is what saves it; after a short one the same message comes twice, by the reading and by the
    try.
  - **Two connections:** each event went to one of them only (3 by one, 5 by the other), never to both.
  - **Renewal:** a connection lasts about 5 h (`hello`'s `approximate_connection_time`, 18,060 s). Forced with
    `debug_reconnects` on the socket's URL (360 s): a `disconnect` with `warning` comes 60 s before, then one with
    `refresh_requested`, and the socket closes 10 s after. The old connection delivers until it closes; with the next
    one opened at the warning, 47 messages over two renewals came once each.
  - **Channels:** an invitation brings `member_joined_channel`, with the bot as the member and the `inviter`; being
    taken out brings `channel_left`, and Slackbot writes the bot a DM about it. A mention brings two events with the
    same `ts`, `message` and `app_mention`. Any message of a channel the bot is in brings `message`, with `thread_ts`
    inside a thread. The bot's own posts come back as `message` with its user.
  - **Uninstalling:** `tokens_revoked` and `app_uninstalled` come by Socket Mode at once. Installed again: the same bot
    user and `bot_id`, so the ED's address stays; a new bot token; the app-level token still good (the connection
    opened before the uninstall delivered after the new install); the same DM. The app is out of every channel, and
    installing it again does not put it back. Whether the DM keeps its history was not seen: it was empty.
  - **Deleting the app** (by mistake, which showed it): no event. The bot token answers `account_inactive`, the
    app-level token `invalid_auth`, and the open connection stayed open and silent for the 8 minutes it was watched.
  - **The signals:** `reactions.add` and `reactions.remove` of `eyes` in the DM; in a channel's thread
    `assistant.threads.setStatus` and `agents.sessions.setStatus` were accepted. The status is a hidden message whose
    edits come as `message_changed`; one of those came twice with one event id, with no try marked.
  - **A person writing through an app** (slack-test, by its user token) carries a `bot_id`, so a `bot_id` does not
    tell a bot: the user's `is_bot` (`users.info`) or the subtype `bot_message` does.
  - **What it brings to the node,** each point agreed in its part's talk: it acknowledges each envelope at once; a
    message's id is its conversation and its `ts`, never the event's, so a mention's two events, a try after the
    reading and a repeat are one; it drops its own posts, Slackbot's and `message_changed`; it builds its channels again
    from `users.conversations` at each connection; a refused token, an uninstall and a deleted app all end in the
    status saying what a person has to do, and a deleted app is found only by a refused call; it opens the next
    connection at the warning.
- **Threads and sessions** (docs.slack.dev, read 2026-12-14 for topic 2):
  - In the agent's DM, Slack groups the app's conversations into threads, shown in a timeline above the composer. The
    app may answer at the top level or in the thread (`thread_ts`).
  - An agent session is "thread-based and scoped to a single thread in a conversation, like a channel or DM"; the
    status methods take that thread.
  - Slack's design guidance: "Agent responses should be made in threads"; "DMs can be more conversational, but
    responses in channels should be minimal and added as threads"; private information goes only through DMs,
    private channels or ephemeral messages; in channels, "act on `app_mention` events rather than on every message".
  - A thread's reply carries `thread_ts`, its root's ts (seen live too). A top-level message carries none, so nothing
    in it points to an earlier thread. A reply also sent to the channel comes as the subtype `thread_broadcast`.
  - Messages without a mention come only with `message.channels` (`channels:history`) or `message.groups`
    (`groups:history`). No page says whether an agent gets the replies in its thread without a mention.
  - `conversations.replies` reads a thread (the `*:history` scopes). An internal app keeps Tier 3 and up to 1,000
    messages a call; an unlisted app's installs since 2025-05-29 get 1 call a minute and 15.
  - Group DMs come as `message.mpim` (`mpim:history`); whether an agent can join one is not stated.
  - `assistant_thread_started` is for assistant apps; for an agent app it no longer means the DM was opened, which
    `app_home_opened` with the tab `messages` tells.
- **Who a member is** (docs.slack.dev and Slack's help, read 2026-12-15 for topic 3):
  - A user id "is unique to the workspace containing the user. Use this field together with `team_id` as a unique key".
  - `users.info` gives the name, `profile.email` (with the scope `users:read.email` beside `users:read`),
    `is_email_confirmed`, whether they are a guest (`is_restricted`, `is_ultra_restricted`), a bot or deactivated, and
    their `team_id`.
  - A member who changes their email confirms it from the new inbox. On paid plans the workspace's admins can change it.
  - Slack Connect: someone of another company comes with their own company's `team_id`. Whether their email is given is
    not stated.
  - `users.lookupByEmail` finds a member by their email (`users:read.email`, 50 or more a minute), for writing first
    later. `user_change` tells when a profile changes.
- **Channels** (docs.slack.dev, read 2026-12-15 for topic 4):
  - `users.conversations` with the bot's token lists the channels the app is in. `member_joined_channel` names who
    invited a member (`inviter`); whether an app gets it for its own invitation is not stated, nor what tells it that it
    was taken out. Checked live on 2026-12-17: it does, and `channel_left` tells it ("Checked live in stage 0").
  - `conversations.info` gives a channel's name, whether it is private, its `is_shared` and `is_ext_shared` flags and,
    when asked, how many members it has; `conversations.members`, who they are.
  - A bot's message carries `bot_id` and `bot_profile`. Whether `message.channels` brings other apps' messages, and
    whether a bot's mention fires `app_mention`, is not stated: for the next live test, with two apps.
  - `chat.postEphemeral` shows one member of a channel a message nobody else sees, but its delivery "is not guaranteed"
    and it does "not persist across reloads": no way to answer someone in private.
- **Making and removing an app by script** (read again 2026-12-15):
  - `apps.manifest.create` makes one from a manifest. It answers the `app_id`, the credentials (`client_id`,
    `client_secret`, `verification_token`, `signing_secret`) and an `oauth_authorize_url`; with `generate_app_token`
    (Socket Mode on) it also answers the app-level token Socket Mode needs. `apps.manifest.update` and
    `apps.manifest.delete` change and delete it.
  - They take an app configuration token: a person's for one workspace, made in the apps page ("Your App
    Configuration Tokens"), lasting 12 h, renewed by `tooling.tokens.rotate` (each renewal gives a new refresh token).
    With it, about one call a minute.
  - Making an app does not install it: an install needs a person's OAuth consent, or Add to Slack's
    `apps.managedInstall`. `apps.uninstall` (the app's `client_id` and `client_secret`) "revokes all tokens associated
    with a single installation".
- **Add to Slack** (2026-12-11): a manager app creates, installs and manages one Slack app per agent; on its own
  workspace without setup, for distributed apps by invitation. Read again 2026-12-15 for topic 5:
  - `apps.managedInstall` installs with nobody's click, the first time with a person's token of the manager app
    (`managed_apps:install`). It answers the app's bot token and, with Socket Mode on, its app-level token.
  - It "doesn't bypass admin approved apps". `apps.manifest.delete` deletes an app it manages.
  - No page names a plan. Past the workspace's limit of apps it answers `service_limits_exceeded`.
- **The app's life** (docs.slack.dev and Slack's help, read 2026-12-15 for topic 5):
  - A link opens Slack's creation screen with the manifest filled in:
    `https://api.slack.com/apps?new_app=1&manifest_json=<the manifest, URL encoded>` (or `manifest_yaml`).
  - The manifest's lengths: the app's name 35 characters, the bot's 80, the agent's description 300. The icon is not in
    it: it is set by hand, or by `apps.icon.set`.
  - Who may install with app approval off is not stated; a plain member made and installed one in the live check of
    2026-12-15. With it on, an owner or an app manager approves it, and only they can remove an app.
  - The bot token shows in "OAuth & Permissions" once the app is installed. The app-level token is generated in "Basic
    Information". Neither expires while token rotation is off, and rotation "may not be turned off once it's turned on".
  - A permission added to the manifest later takes effect only once the workspace installs the app again.
  - Uninstalling revokes all its tokens. `app_uninstalled` and `tokens_revoked` go to an app subscribed to them.
  - Slack uninstalls a bot's app by itself "when the last creator or collaborator leaves the workspace or becomes a
    guest user".
  - Not stated: whether an app installed again keeps its bot's id and its token, whether those two events come by
    Socket Mode, and what becomes of its DMs. Checked live on 2026-12-17 ("Checked live in stage 0", above).
- **How events are delivered** (docs.slack.dev, read 2026-12-15 for topic 6):
  - **By HTTP,** Slack calls the app's Request URL and waits 3 s for a 2xx. It tries again three times (at once, after
    1 and after 5 minutes) and, with Delayed Events on, every hour for 24 h. Setting the URL takes answering its
    challenge, and Slack checks its certificate.
  - **By Socket Mode,** the app asks for a WebSocket (`apps.connections.open`, with its app-level token) and
    acknowledges each envelope by its `envelope_id`. Slack renews a connection "once every few hours", with a
    `disconnect` (a `warning` comes some 10 s before), and suggests opening another one before the first closes.
  - Not stated for Socket Mode: how long an app has to acknowledge, how an event not acknowledged is sent again, and
    what becomes of the events while no connection is open. Checked live on 2026-12-17 ("Checked live in stage 0",
    above): as by HTTP; and the `warning` came 60 s before, not 10.
  - Slack's advice: "we recommend using HTTP for production applications", since short connections "are inherently more
    reliable than long-lived connections"; behind a firewall, "Socket Mode is there for you". The Marketplace takes HTTP
    alone. An app changes from one to the other "at any time in the app settings".
  - **To read what was missed:** `conversations.history` gives what came after a time (`oldest`) in any conversation the
    bot is in, 999 messages a call and 50 calls a minute or more for an internal app; `conversations.replies` does it
    for a thread, and `users.conversations` with `types=im` lists the bot's DMs (`im:read`).
  - A message's `ts` is unique in its conversation, and an event's `event_id` everywhere. At most 30,000 events an hour
    for an app in a workspace.
- **What a person sees while the ED works** (docs.slack.dev, read 2026-12-15 for §6's item 8):
  - An app does not know that someone is typing: `user_typing` comes by the RTM API alone, which our app cannot use.
  - `agents.sessions.setStatus` takes a thread (`thread_ts`), in a channel and in a DM. In a DM, `processing` on a
    message "opens the thread to keep the conversation going. Only do this if you intend to reply in thread". So it
    does not go with an answer in the DM's main flow (§2, item 7).
  - It "does not disappear automatically when your app posts a message": the app sets `active`, "or the session stays in
    processing until it times out after one hour". The older `assistant.threads.setStatus` ends at the answer, or after
    two minutes.
  - A reaction (`reactions.add`, the scope `reactions:write`) goes on any message and opens nothing. Checked live with a
    member's token, not with an app's yet.
- **In Slack's Marketplace and out of it** (Slack's API terms and docs.slack.dev, read 2026-12-15 for topic 6; the
  operator: *"desarrolla que no estemso en un marketplace o si, que cambia..."*):
  - **What needs it.** The terms forbid to "Commercially Distribute" an app without the Marketplace or a partner
    agreement. That is "any situation where your Application integrates with Slack APIs and users could pay fees for
    your product, service, or features", a free app "that connects to a paid product or service" among them, and also
    when "you provide customers with a custom Application or Application template". The one exception is when the app
    and what it connects to "were created for use only by a single third party". Slack's note on that change
    (2025-05-29) names topic 5's way: to "provide a customer instructions for a templated custom app that connects to
    your product".
  - **What does not:** the demo. An app in our own workspace (§2, item 6) is not distributed.
  - **On the way in, one may charge:** "If you intend to list your app in the Slack Marketplace, you may charge for it
    and offer paid plans before it's approved, including while you work toward the minimum installation requirement".
  - **To get in:** the app installed on "10 or more active workspaces" (used in the last 28 days, no sandboxes); public
    pages for the product, its support and its privacy policy; a first review of up to 10 business days, then one of
    up to 10 weeks. Once in, the listed app is "locked": a change of its configuration, features or scopes is reviewed
    again, up to 6 weeks. "Slack does not charge for Marketplace inclusion".
  - **What is listed is one app, with one bot.** One app per ED needs Add to Slack: the listed app is the manager, and
    it makes each ED's in the customer's workspace. For customers that is the pilot, by invitation, asked for with a
    form. The manager needs token rotation and a written plan for a leak of its tokens. An app made by hand is another
    app, so it would not count among the 10 workspaces (my reading; no page says it).
  - **HTTP** binds the app one submits ("if you intend to submit your app ... using HTTP is a requirement"). An app made
    by a manager may have Socket Mode on (`apps.managedInstall` then answers its app-level token); whether the review
    takes it is not stated. Out of the Marketplace, "Socket mode is fully supported for distributed apps".
  - **What may be kept.** In the Marketplace, for an app with the agent feature on: "DON'T store any Slack data you
    obtain. Store metadata instead and pull in data in real time if needed, i.e. zero-copy". Out of it, the terms let
    an app store what it gets, with "explicit authorization from the organization installing your Application" and kept
    "to the minimum necessary". Whether the first one reaches the apps that a manager makes is not stated.
  - **Permissions:** in the Marketplace only those in use ("DON'T include scopes in your submitted app intended for
    future functionality"), against topic 5's care of asking for the later ones from the start. An ED's app would not
    need that care there: its manager adds a permission at any time (`apps.manifest.update`) and installs it again with
    nobody's click, and no page speaks of a review for it. The `*:history` ones go through "an enhanced review".
  - **Reading what was said before:** by Slack's table, an app that lives only where it was made is "internal", with
    full limits. The note of 2025-05-29 lowers them to 1 call a minute and 15 messages for apps "commercially
    distributed outside of the Marketplace", and no page says how Slack tells one from the other. The events that
    arrive live are not touched.
  - **What Slack may do about it:** "token revocation, developer suspension", and "we may or may not provide notice
    before taking action" (the Developer Policy).
  - Its privacy model, to keep in mind with §2's item 9: an app must not show a private channel's name or messages to
    someone who is not in it.

## 4. Fluxbee's side, read in the code

- **The skeleton:**
  - one node per binding (an account, a number, a mailbox): here the ED's app in a workspace;
  - one process per node (R3), and a node never opens a listener of its own;
  - row 10, an IO that works for an ED: `io.person_ilk`; every message carries the ED as `dst_ilk`; the ED's
    `display_name`, read from identity at each check, goes in every `Outbound`, never in the node's config; the
    node's address is registered on the ED (`ILK_ADD_CHANNEL`);
  - row 11's endpoint of the node's own is "built with the first node that needs it".
- **A message's conversation** (nodes/io/skeleton/src/inbound.rs, `conversation_ids`): the IO names one of three kinds,
  and the skeleton makes the thread id from it, so the IO keeps nothing for the id (which threads are the ED's, it
  keeps: §2, item 7):
  - `thread`: a conversation and a thread inside it (`NativeThread`);
  - `channel`: one conversation that everyone who writes there shares (`PersistentChannel`);
  - `pair`: the IO's address and the other party (`DirectPair`). A conversation the ED opens to write first gets the
    same id, so the person's answers fall in it.
- **What hangs on the thread:** the ED's memory is per thread and agent (the last 20 turns travel with each message),
  and a case keeps its conversations by thread: a message from the case's person in one of them renews its reply
  route, so the ED answers the last message ([digital-executive-v1-cases](../digital-executive-v1-cases.md)).
- **Who a writer is** (read 2026-12-15 for topic 3; [identity](../reference/identity.md) §2.5, §2.6):
  - A person is their ILK, and each ICH (a type and an address) is a channel they are reached on. The skeleton looks the
    writer's address up in identity's shared memory: an ED's; for a mail address, a Fluxbee Cloud login; then the
    address in the tenant. Otherwise identity makes a temporary ILK.
  - A Slack address skips the mail's step, so a registered person who never wrote from Slack would reach the ED as a
    stranger, without their place in the legal entity (`writer_relation`, crates/fluxbee_ai_sdk/src/org_chart.rs) or
    their cases. §2's item 8 settles it.
  - An IO may add an ICH to a person (`ILK_ADD_CHANNEL`), merging into them the temporary ILK made before
    (`merge_from_ilk_id`, the same tenant). Nothing checks the caller's own tenant: the ED design's §9 decided it, and
    it is not built.
  - A contact who is registered later leaves their open cases behind, in mail too: FINDINGS A-511.
- **What a channel finds built, made for mail** (read 2026-12-15 for topic 4):
  - Who reads a mail is in its text: io.email.imap puts `From`, `To` and `Cc` at its head
    ([io-email-imap-v1](io-email-imap-v1.md) §7), since what the ED must see goes in the text (stage 2 §3). In a channel
    "in pieces" the skeleton joins the texts of a window, so a head would repeat in each piece.
  - The ED may leave a message unanswered (`no_answer`, crates/fluxbee_ai_sdk/src/no_answer.rs), one "that others got
    too and is theirs to deal with" among them. Stage 2 §1 left groups to their IO: "the ED reads and decides whether
    to answer".
  - A `copy`: the ED's turn runs and notes what matters, and nothing it writes is sent. Another ED's answer to someone
    else comes as one (`ed_answer`, nodes/io/email/src/notice.rs). A machine's mail is noted the same way (`machine`).
  - No bound by a count (FINDINGS A-549, since 0.1.229): the mail node's `loop_bound` (5 answers to one address in one
    thread within 10 minutes) is gone. SY.cognition counts each conversation's pace on every channel, Slack's too, and
    the ED's model reads it from its 5th answer in a run and decides ([cognition](../reference/cognition.md) §3.4).
  - The EDs of one legal entity talk inside Fluxbee, never through a channel; each ED counts the messages of each
    matter and its model reads the count, which bounds nothing (FINDINGS A-550; a fuse of 20 before it;
    [the ED's layer 3](../digital-executive-v1-layer-3.md), step 3). On channels of messages a problem passed goes one
    to one, "never a group" (its §6).
  - A chat's message waits in the skeleton's window before the ED gets it, per writer and conversation (stage 2 §2,
    which names Slack). Read on 2026-12-15 it was a fixed `io.consolidate_seconds`, 60 to 180 s; since stage 2's part 2
    it closes on its writer's silence (`io.silence_seconds`, 5 to 30 s, 10 by default; 60 s at most).
- **A connection's life, as mail has it** (read 2026-12-15 for topic 5; [sy-deploy](../nodes/sy-deploy.md),
  [io-cloud-api](../io-cloud-api.md)):
  - It is a package of kind `connection`, with a sheet (what Cloud asks for) and a credential with its fields, ordered
    into the ED's grouping. An ED runs one deployment of each package at a time, so one Slack.
  - The order may go before its credential: SY.vault reserves the key, the node waits (`waiting_credential`), and it
    connects once Cloud's `put_token` gives the key its value. The vault takes the type `slack` as it is.
  - A refused credential is `auth_failed`: the node waits until a new value comes, or its order is sent again with nothing
    changed (`cd_upgrade`, which gives the node its config again). The same value saved again does nothing.
  - `cd_remove` retires the node. The key stays, for Cloud to delete, and what is on the other side (the mailbox) is not
    touched.
  - Decided on 2026-11-28 ([the ED's notes](../digital-executive-v1.md) §47 to §51): Cloud builds each kind of
    credential once (a password, a pasted token, OAuth with a provider), what needs the user's browser is Cloud's, and
    Fluxbee logs nobody in.
  - **A gap for Slack: the address.** An order must fill it, SY.deploy compares it with its family's others, and the
    skeleton asks the channel for it before it logs in (`run_instance`, nodes/io/skeleton/src/control.rs). In Slack the
    ED's address, its bot's id in the workspace, is known only once its token answers `auth.test`.
- **What Cloud reads of an IO** (read 2026-12-15, the operator: *"revisa skeleton y sy.cloud para ver como armar el
  flujo"*):
  - **Before the order,** the sheet of its package (`cd_catalog`): which fields to ask the user for, with their help.
  - **After it,** the node's status, whole, in `cd_get` (`status_view`, src/bin/sy_deploy/service.rs). An untrusted
    certificate goes this way today: the node says its fingerprint, and Cloud shows it to the user.
  - **Not the node's contract** (`CONFIG_GET`: its fields, its credentials, how events reach it): Archi reads it through
    SY.admin, and SY.cloud has no operation for it.
  - While a node waits for its credential no code of its channel runs, so its status says only that the key has no value
    (`start_instance`, nodes/io/skeleton/src/control.rs).
- **The two ways to connect, here** (read 2026-12-15 for topic 6):
  - **Socket Mode** is a channel that dials out, as mail is: the skeleton has it already (`dials_out`, the connection's
    states, its start again with a wait).
  - **HTTP** takes what does not exist. SY.edge's row for one node passes the body read as JSON and five headers
    (`ALLOWED_REQUEST_HEADERS`, src/bin/sy_edge.rs), while Slack signs the raw body and sends its signature in two
    headers of its own. The skeleton's endpoint (row 11) is not built. And each ED would have a public URL that anyone
    may call, on an edge with a public name.
  - **After an outage,** mail's server still holds what arrived, and the node takes it once it is back
    ([io-email-imap-v1](io-email-imap-v1.md) §6). The old io.slack lost it: it acknowledged each event before handing it
    over, and held one connection (FINDINGS A-148).
  - The skeleton drops a message whose id it took in the last 10 minutes, so one that comes by two connections goes
    once.
- **What the Marketplace would touch here** (read 2026-12-15):
  - **What is kept of a message.** SY.storage's `turns` table keeps each one whole (src/bin/sy_storage.rs);
    SY.cognition, the last 20 of each conversation; the ED, its cases and its MEMORY.md and EVENTS.md, in its own
    words. Zero-copy would keep a message's ids and read its text from Slack at each turn: a change in the storage and
    in cognition, not in the IO.
  - **The manager app would be Cloud's,** with its HTTP address and its tokens. The node's part stays: it gives the
    app's definition (§2, item 10), so another way of receiving would travel with a version of the node.
- **Its name, its address and its contract** (read 2026-12-15 for topic 7; [io-skeleton-v1](io-skeleton-v1.md) §1, R8):
  - R8 names an IO by what it does, then by its provider. It also makes the function's word the contract's channel,
    which is the address's type in identity: "One function, one channel: a person's address is one, whichever node
    brought it". It was written for the mail, where any mailbox reaches any address.
  - A chat's address reaches nobody outside its network. Where Fluxbee needs a person's address in a channel, it takes
    the first one of that type (`person_address`, crates/fluxbee_sdk/src/identity.rs, which the skeleton's
    `open_request` and the ED's cases read). With one type for every chat, a Slack node could get a WhatsApp number.
  - Identity has a type by network already: `phone`, a person's number, "as a WhatsApp IO will need"
    ([layer 3](../digital-executive-v1-layer-3.md) §14, step 2). It takes any type of up to 31 characters, so `slack`
    changes nothing there.
  - The type is also what the ED reads of a message (`meta.context.io.channel`) and of its cases' conversations.
  - An ED's address lives in the installation's scope, where the ids of every workspace meet, and a Slack user id is
    unique in its workspace only (§3). So the address needs both: `slack://T0123ABCD/U0456EFGH` as a message's ICH. An
    `@` between them would read as a mail address (`resolve_to`, crates/fluxbee_ai_sdk/src/write_first.rs).
  - A connection's credential may hold several fields under one vault key (`CredentialSpec`, src/solution_package.rs),
    so Slack's two keys are one secret.
  - The guard, scripts/check_io_skeleton.py, refuses a contract whose channel is not its function.
  - **A gap: one app's keys given to two EDs** (FINDINGS A-512). Both nodes connect, and Slack splits the messages
    between them (A-129). Identity refuses the second one's address (`ADDRESS_TAKEN`), but the skeleton only logs it and
    goes on listening. In mail SY.deploy compares the address when it is ordered; Slack's is not known yet then.
- **The wait before the ED gets a chat's message** (read 2026-12-15 for §6's item 8):
  - Why it exists, the operator's, 2026-12-01: *"no podemos tirar los mensajes como llegan porque los humanos (mas en
    wapp), te tiran la comunicacion en pedazos y intermitente, el agente entra en loop"*. Its form, the same day: *"1-3
    min no mas.. por ahora. la ventana es fija desde el primer mensaje hasta que paso el tiempo, es unica"*, and *"puede
    que lo cambiemos cuando funcione esto"*. No channel has used it yet, since a mail arrives whole.
  - An ED answers a mail in 1 to 7 s (the gate of 0.1.194, 2026-12-07), so in Slack the wait would be nearly all window.
  - An ED runs up to four turns at once (`worker_pool_size`, crates/fluxbee_ai_sdk/src/runtime.rs). Two pieces sent
    apart within seconds run together, and neither sees the other's answer. A turn that starts after another ended does
    see it.
  - In a thread where two people write, a fixed window for each writer changes the order: what Ana wrote before and
    after Juan goes in one message, ahead of his.
  - When the ED leaves a message unanswered nothing goes back to the IO (crates/fluxbee_ai_sdk/src/no_answer.rs), so it
    cannot tell a turn that ended from one that goes on.
  - What waits in the window is lost if the node crashes ([io-skeleton-v1](io-skeleton-v1.md) §5; the operator, on it:
    *"por ahora dejalo asi ... despues vemos como mejorar esto"*). Slack still has those messages, but item 11's mark
    would count them as taken.
- **A-136, io.slack's lesson:** it took the thread from where the message was written, so one person's conversation
  split: a reply written in the channel and not in the thread was lost. The operator (2026-10-31): a conversation
  always has a thread; placing each message in its conversation is the IO's job; a future idea, for a message the IO
  cannot place, is to ask cognition, which reads the content.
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
- **The email as who a Slack writer is** (topic 3's first proposal): outside the identity scheme. The operator,
  2026-12-15: *"fluxbee reconoce a alguien por su ilk... y para eso esta la SHM donde leer quien es"*. The email is one
  of the ICHs that lead to an ILK.
- **The link in the connection's package** (topic 5's first proposal): a fixed text, the same for every ED and good for
  the first time only. The operator, 2026-12-15: *"esto no es como describis lo mejor"*.

## 6. To talk, from the outside in, one at a time

1. ~~The ED's way into Slack and its face~~: closed (§2, items 1 and 4): an agent app per ED.
2. ~~The conversations~~: closed (§2, item 7): a DM is one per person, a channel's thread is one, and the ED follows
   its threads.
3. ~~Who writes~~: closed (§2, item 8): a writer is their ILK, and their Slack id is one more ICH of it (replaced
   2026-12-19: an identifier of theirs, not an ICH).
4. ~~The channels~~: closed (§2, item 9): an invitation is enough, the ED decides when to answer in its threads, speaks
   there only of that conversation's cases, and reads another ED without answering it.
5. ~~The app's life~~: closed (§2, item 10): made by hand from the node's definition, with Cloud guiding the person and
   keeping the keys.
6. ~~The connection~~: closed (§2, item 11): the node calls Slack, and reads at each connection what was written while
   it was away.
7. ~~The node's name and contract~~: closed (§2, item 12): `io.chat.slack`, with addresses of type `slack`.
8. ~~How soon it answers~~: closed (§2, item 13): a message waits until its writer stops for 10 s, 60 s at most, and a
   signal goes at once.

Found on 2026-12-16 while making §7's list, and closed the same day (§2, item 7): a mention in a thread that began
without the ED.

**Later:** writing first (A-114), files, the Tasks tab, deleting Slack's data at an uninstall, customers' workspaces
(the Marketplace, Add to Slack's pilot).

## 7. What has to be built, piece by piece

Taken from §2: nothing new is decided here. Each part's details are agreed before its code.

**The order** (the operator, 2026-12-17: *"sí, arrancá con la etapa 0"*), a release and a gate on 8.x for each stage.
Stages 2 and 3 wait for the four stages of [the ICH and a person's identifiers](../ich-and-identifiers-v1.md) (the operator, 2026-12-19:
*"terminar todo antes de volver a Slack"*), and are built on its message: `meta.ich` is the connection's ICH, a writer
is an ILK with a name, and the way back lives in the skeleton's index.

0. The live checks that shape stage 1, with no code in the repo: done the same day (§3, §8).
1. The ED's app connects and says so in its status, with no messages yet: CI's guard; a connection ordered with no
   address; in the skeleton, what a person has to do while the credential is missing or refused, and the address the
   channel tells once connected (with A-512); the node with its definition, Socket Mode, its renewal, its address
   registered on the ED, its status, and its package. It fixes the status Cloud's screen reads.
   - **Its parts, as built:** part 1, the skeleton (2026-12-17, `4bb1b039`): the address told once connected, kept in
     the node, the status naming its ICH (the operator: *"hacia afuera queda el ICH contra ILK"*), what a person has to
     do in `extensions.connection.setup`, the guard that lets a contract's channel be its provider; part 2 (2026-12-17):
     a connection with no address in its package and in SY.deploy, and a refused address that stops `listen`
     (A-512), `dd930eae`; part 3 (2026-12-17), the node: its definition and steps, the tokens checked by `auth.test`,
     Socket Mode with every envelope acknowledged at once and set aside, the next connection opened at Slack's
     warning, an uninstall that stops `listen` until a new credential, `auth.test` again every 15 minutes for an app
     deleted (the operator: *"si oka cada 15 min"*), its status, its package `chat-slack` and its place in
     base-nodes.json ([its README](../../nodes/io/io-chat-slack/README.md)); part 4, the release: live in 0.1.219
     (2026-12-18), its gate on 8.x with the test app on the gate ED: the connection born waiting for its keys with the
     app's definition in its status, the two keys swapped refused in words and left alone, the right ones connected in
     2.6 s, one slack ICH on the ED, a DM set aside, the same ICH after a restart (lab/DEPLOYMENTS.md, 0.1.219). Left
     for the live checks of later stages: a natural renewal, an uninstall, and two EDs given one app's keys.
2. A conversation by DM: the skeleton's window that ends at 10 s of silence, the word to the channel of what reached
   its node, a writer who brings two identifiers (the Slack user, and the email Slack gives); identity's temporary ILK
   with a name; in the node, the email lookup, the reaction, the answer in the DM's main flow, and each conversation's
   mark with the reading of what was missed.
3. Channels and threads: the head's place in the skeleton; in the node, the invitation, the thread a mention opens and
   the ED follows, what came before at a first mention, "processing", who wrote; the AI SDK's cases in a shared
   conversation and `case_tell`; ai.generic's notices.
4. ~~A registration that completes the ILK of someone who wrote first (A-511), and the ED's cases that follow a
   merge.~~ Built for every IO as stage 2 of [the ICH and a person's identifiers](../ich-and-identifiers-v1.md) (its §8, §11).

- **The skeleton,** for every IO:
  - a chat's window that ends when its writer stops (item 13);
  - the word, to the channel, that a message which waited reached its node (item 13);
  - a place for a message's head, where a window joins texts (item 9);
  - a writer who brings two identifiers (item 8);
  - what a person has to do for the channel to connect, said in the status while its credential is missing or refused
    (item 10);
  - an address that the channel tells once it is connected (item 10). One that identity refuses is said in the status,
    and nothing is taken from the channel (item 12, FINDINGS A-512).
- **SY.identity:**
  - a temporary ILK with a name (item 8);
  - a registration that completes the ILK of someone who wrote first (item 8, FINDINGS A-511): the ICH revamp's
    stage 2.
- **The AI SDK:**
  - in a conversation that others read, only that conversation's cases (item 9);
  - `case_tell` for the writer's own other conversation (item 9);
  - the ED's cases follow two ILKs that became one (FINDINGS A-511): the ICH revamp's stage 2.
- **ai.generic:** the notices' words, which say "mail" (item 9).
- **The package format and SY.deploy:** a connection whose order names no address (item 10).
- **The node `io.chat.slack`** (item 12), with its package `chat-slack` and its place in `packaging/base-nodes.json`:
  - the connection by Socket Mode, its renewal, and reading what was missed (items 11 and 13);
  - what it keeps, in the skeleton's index: the threads the ED is in (item 7), and how far it took each
    conversation (items 11 and 13). What Slack can give again, it builds again when the node is made anew
    ([io-skeleton-v1](io-skeleton-v1.md) §4, row 3);
  - who wrote: a person, another ED, a bot, or the ED itself (items 8 and 9);
  - the head of a channel's message: the channel, how many are in it, and who writes (item 9); and, at the first mention
    in a thread that began without the ED, what came before in it (item 7);
  - the answer, in the DM's main flow or in the channel's thread (item 7), and the signal before it (item 13);
  - its status: the app's definition and the instructions, then the workspace, the ICH and the channels (items 10
    and 12).
- **Fluxbee Cloud:** the screen that makes the link, guides the person and keeps the keys (item 10).
- **CI's guard** (scripts/check_io_skeleton.py): a contract's channel may be its provider's word (item 12).
- **The docs:** the skeleton's spec and nodes/io's README, with what changes in the skeleton; the node's own README.

**Small things, for each part's talk:**

- ~~whether the reaction is taken off once the ED answers~~ (it is: §9, part 3, detail 3); whether the app takes
  Slack's stop button: stage 3;
- ~~Slack's codes for people, channels and links inside a text, its format, and its length for a message~~ (§9,
  part 3, details 4 and 8);
- ~~a message edited or deleted after it was sent, and a message with a file while files are for later~~ (§9, part 3,
  details 9 and 10);
- from when a channel is read, the first time the ED is in it: stage 3. A DM: §9, part 3, detail 7.

## 8. To check live

In a workspace of ours, and judged on Slack's free plan (§2, items 5 and 6).

**Checked in stage 0** (2026-12-17, §3, "Checked live in stage 0"): a channel's invitation and being taken out; an app
installed again, and one deleted; Socket Mode's acknowledgement, its tries, an outage and its renewal; the signals'
calls.

**Checked for stage 2's part 3** (2026-12-29, with the ED's test app in the platform's workspace, on the operator's
word: *"si, arrancá la parte 3 con los dos chequeos"*):

- **Read only:** `users.info` with the bot's token gives, for a member, `is_email_confirmed`, the two guest flags,
  `is_bot`, `deleted`, `team_id`, the email and the three names; `users.conversations` with `types=im` lists the app's
  DMs, Slackbot's among them, each with its user and `is_user_deleted`; `conversations.history` gives the newest
  first, and with `oldest` leaves out the message at that very `ts`; a person who writes through an app carries a
  `bot_id` beside their own user, so a bot is told by its user's `is_bot`, never by `bot_id`.
- **One message written:** `chat.postMessage` with `markdown_text` took bold, italic, a list, a link and code, and
  Slack kept it as one `rich_text` block. That test message stays in the test DM.

**Left, each for its stage:**

- **Two EDs in a channel,** with two apps: whether one gets what the other writes, and whether a bot's mention fires
  `app_mention` (item 9). Stage 3.
- **How "processing" shows** in a channel's thread and goes off once the ED answers (item 13). Stage 3.
- ~~**How long an answer takes,** from the person's last message to the ED's (item 13). Stage 2.~~ Measured in
  0.1.234's gate (§9, "Stage 2 live"): 12.4 s for three messages in a row, 10.2 s of them the window.
- **Whether a DM keeps its history** when the app is installed again (item 10). Stage 1's proof.

## 9. Stage 2's talk (from 2026-12-29)

Taken up again after what was built since stage 1: the four stages of the ICH revamp (0.1.220 to 0.1.223), the
ED's system mailbox (0.1.224, 0.1.225), the registration by capability (0.1.227, 0.1.228) and the pace's count
(0.1.229). Read again that day: this doc, [the ICH and a person's identifiers](../ich-and-identifiers-v1.md),
the skeleton and the node. Nothing ran on 8.x; the gate ED's Slack node passed that day's smoke connected.

**Where stage 2 stands, §7's pieces against the code:**

| Piece | On 2026-12-29 |
|---|---|
| The message's shape: the connection's ICH, the writer by ILK and name, no id of Slack's | Built (0.1.222) |
| The way back in the skeleton's index (`conversations.db`) | Built (0.1.222) |
| A registration that completes the ILK of someone who wrote first (the old stage 4) | Built (0.1.220) |
| A stranger whom a capability sends to register | Built for every IO (0.1.227, 0.1.228): the skeleton sends for the frontdesk too |
| A bound on answers by a count | Gone: SY.cognition counts the pace on every channel (0.1.229) |
| The window that ends at 10 s of silence, 60 s at most | Not built: a fixed window of 60 to 180 s (built in part 2, below) |
| The word to the channel of what reached its node | Built for whole messages (FINDINGS A-454), not for a window's (built in part 2, below) |
| A registered person recognised by the email Slack gives | Not built; point 1 below |
| A temporary ILK with a name in identity | Not built: `ILK_PROVISION` takes none, and the name travels in each message |
| In the node: a DM taken, the reaction, the answer, each conversation's mark, the reading of what was missed | Not built: every event is set aside |

**Found at the re-read, each for its own talk:**

- **Two media on one ED.** Every ED has a mailbox now, and Slack is its second medium. Writing first is mail's
  alone (`MAIL_CHANNEL`, crates/fluxbee_ai_sdk/src/write_first.rs). Stage 2 only answers, so it does not wait for
  this; it shows when an ED takes a case passed from someone who talked by Slack (the ICH doc's §7.2 example).
- **A WF's post to a team's channel** has no IO that takes it (FINDINGS A-528).
- **Stage 3 carries fixed texts of the ED** (which cases it speaks of in a channel, the notices' words). Whether
  they fall under the pause of 2026-12-28 (FINDINGS A-557) is asked when stage 3 is talked.
- **A piece for point 1:** identity has no message by which an IO writes an identifier on an ILK that already
  exists. `ILK_PROVISION` makes a temporary one, and `ILK_ADD_CHANNEL` writes an ED's own.

**Point 1, the email Slack gives. Decided 2026-12-29, its first half** (the operator: *"si esta en el mismo
tenant, y registrada en identity completa.. no hay porque desconfiar, mas si esta en el esquema de la legal
entity.. va derecho y confiamos en el email ... seria (a) con recaudos"*):

- A writer whose Slack user identity does not hold yet, and whose email, as Slack gives it, is the email of a
  person registered in the IO's tenant with a complete registration, is that person. Their Slack user is written
  on that same ILK, and they reach the ED with their place in the legal entity and their cases.
- (a), as it was put, had three conditions on Slack's side: Slack marks the email as confirmed, the writer is a
  full member and no guest, and they are of the workspace's own team. My reading: they stand beside the
  operator's.
- **Its second half, the operator's words, not closed:** *"si no es el mismo, ahi si tenemos un tema y tendria
  que terminar en frontdesk, segun entiendo ahi el frontdesk deberia poder preguntar por los canales que tiene
  (no solo email), sino tel, cel, slack, etc.. para que pueda registrar lo que falta y hacer un update de la
  identity particular.. o un merge"*.
  - What stands against it, read in the code: the frontdesk asks for one thing, the person's name
    ([registration-by-capability-v1](../registration-by-capability-v1.md) §6, detail 8, 2026-12-23); and an
    email or a phone a person only typed is kept as a note, never looked up and never merged on
    ([control-path-hardening-v1](../control-path-hardening-v1.md) §7, FINDINGS A-42 and A-523), since nobody
    proves it. What joins two ILKs is an email its channel vouches for.
  - **Closed 2026-12-29** (*"si, el frontdesk sigue pidiendo solo el nombre, sigamos"*): the frontdesk goes on
    asking for the name alone. A channel is proven by being written from: the Slack user is on the person's ILK
    already, and the email Slack gave counts as proven by its channel, so identity's join works on it at the
    registration with nothing typed. A phone, or anything else a person types, stays a note until they write
    from it or the operator edits it.
  - **How the email gets there, corrected the same day (mine, to agree with the piece):** I said the Slack node
    hands it to the frontdesk. No message may carry an address (FINDINGS A-513; the ICH doc's §3.3: identity
    is the one place where an outside identifier is written), so the node gives it to SY.identity, and the
    registration finds it there. The outcome is the same.

**Point 2, an email a temporary ILK of the tenant holds. Decided 2026-12-29** (*"si, el mismo Pedro desde el
primer mensaje, sigamos"*):

- Someone who wrote to an ED by mail and never registered is a temporary ILK with that email. When they write by
  Slack and Slack gives that same email, they are the same person from the first message: their Slack user is
  written on that temporary ILK, and the ED finds their cases.
- **So point 1's rule reads:** an email held by an ILK of the IO's tenant, registered or temporary, goes
  straight. One held outside the tenant (a Fluxbee Cloud account of another tenant, a full member of this
  workspace) enters as a stranger, and joins at the registration.
- Read in the code: the lookup of who writes answers the person's tenant and registration status
  (`IdentityIlkOption`, crates/fluxbee_sdk/src/identity.rs), so the rule needs nothing new to be read.

**Point 3, a temporary ILK's name. Decided 2026-12-29** (*"coincido"*):

- SY.identity keeps the name the channel shows, written once when the temporary ILK is born, for every IO, the
  mail's too. An IO never writes it again. The registration replaces it with the name the person confirms at the
  frontdesk. It is what the operator said on 2026-12-14 of the temporary record (*"no el puesto pero si emial
  nombre"*), and it closes the ICH doc's §12 on it.
- **The operator's reading, with it:** *"canal (ICH) y nombre quedan en identity.. si, y si quedan para
  siempre, es una forma de conectar canales probados al ilk, una vez conectado no se cambia.. o esa es la idea
  por ahora"*. In the model's words (2026-12-19) what stays on a person's ILK is their identifier, a Slack user
  or an email; the ICH is the ED's own connection.
- **Read in the code for it:** nothing takes off a person an identifier an IO wrote. It moves when two records
  of one person are joined, and goes with the person's tenant; the operator's edit changes a registered
  person's name, phones and other emails alone. So a Slack user written on the wrong person is mended only by
  deleting that person: FINDINGS A-561, left as it is for now on the operator's words above.
- **Slack's email is asked once:** at the first message of a Slack user identity does not hold. From then on
  the person is found by their Slack user, and a change of their email in Slack changes nothing here.
- What travels in a message does not change: `sender.name` stays the name the medium showed with that message
  (the ICH doc's §6.1). With the name in identity a temporary person is found by name, by an ED that writes
  first and by the operator.

With points 1 to 3, who writes is closed for stage 2.

**Point 4, the order of stage 2's build. Decided 2026-12-29** (*"si, vamos con ese orden, arrancá con la parte
1"*): three parts, each with its details agreed before its code, then one release and one gate on 8.x.

1. **Who writes** (SY.identity, the SDK, the skeleton): a temporary ILK born with its name, the email its
   channel proved, and the rule of the same tenant (points 1 to 3).
2. **The window** (the skeleton): it ends at 10 s of silence, 60 s at most, and the channel is told which of its
   messages reached their node (§2, item 13).
3. **The node:** a DM taken, the reaction, the answer, the reading of what was missed, with §7's small things.

The gate: a DM to the gate ED in the platform's workspace, answered, with the time from the person's last
message to the answer. Parts 1 and 2 cannot be proven on 8.x before the node takes a DM, so one release.

**Part 1's details, agreed 2026-12-29** (the operator: *"si, arrancá el código de la parte 1"*; put at 17:21Z). Read in the code for them:
`provision_temporary_ilk`, `insert_temporary_ilk` and the registration (src/bin/sy_identity.rs), the skeleton's
`writer_ilk` and `provision_payload` (nodes/io/skeleton/src/inbound.rs), `by_name`
(crates/fluxbee_ai_sdk/src/write_first.rs).

1. **A temporary ILK is born with its name.** `ILK_PROVISION` carries the name the channel shows; identity
   writes it once, at the birth, in `identification.display_name`. A hit touches nothing. The registration
   replaces the identification whole, so the confirmed name takes its place. For every IO, the mail's too.
2. **The email its channel proved.** A writer may bring one more identifier that its channel proved; the Slack
   node alone gives one, and identity takes an email alone there. Identity decides in the one provision:
   the Slack user is known, that person; else the email is held by a person of the request's tenant (registered
   or temporary, a human, no ED), the Slack user is written on that ILK; else nobody holds it, a temporary
   born with the name, the Slack user and the email, so a later mail of theirs finds the same person; else it
   is held outside the tenant, a temporary born with the name and the Slack user (detail 3).
3. **Held outside the tenant: the join at the registration.** Identity keeps the proven email on that temporary
   as a note (as `claimed_email` is kept: shown, never indexed), and the registration takes it as its vouched
   email when the registrar gives none, so the join that exists runs. Recommended now and not later: left out,
   the person registers as a second complete person, and joining two complete people has no design. Covered by
   its tests alone: 8.x has no Fluxbee Cloud account of another tenant in our workspace.
4. **Writing first by name.** `by_name` takes any human of the tenant with a name, and until now a temporary
   had none. A stranger who shows a registered person's name would make that name answer `SEVERAL_PEOPLE` for
   good. So: a registered person wins, and a contact is found by name only when no registered person has it.
5. **Who may ask for detail 2's join:** an IO of that same tenant. How identity knows the asking node's tenant
   is read when it is coded.
6. **What does not change:** a message (`sender.name`), the frontdesk, the mail's lookup, the shared memory's
   layout. Slack's own conditions (a confirmed email, a full member, the workspace's own team) are the node's,
   part 3: part 1 carries what the node gives.

Its size: SY.identity, the SDK, the skeleton and the AI SDK's `by_name`, with their tests and docs, on a branch
that GitHub's CI tests. Nothing on 8.x until the release.

**Detail 3 was wrong, found before any code (17:35Z, 2026-12-29; put back to the operator).** It said the
registration's join "that exists" would take a stranger whose proven email a Fluxbee Cloud account of another
tenant holds. Read in `register_ilk` and `merge_registration` (src/bin/sy_identity.rs):

- A registration merges into the email's person only when both are of the registration's tenant: *"a merge never
  joins people charged to two tenants"* (the code's own words). The one merge between tenants is the other way:
  when the account itself registers, the contacts who wrote from its email in other tenants merge into it
  (`contacts_in_other_tenants`).
- So that stranger, registered with the proven email, would become a second complete person, with the email
  written in the tenant's scope under the installation's, where a mail from it still finds the account
  (FINDINGS A-562).
- By mail the same person is recognised at once in any tenant: the installation answers for a Fluxbee Cloud
  account's verified email (`who_writes`; the operator, 2026-10-14 and 15: *"el email solamente es el que
  une"*).
- **What is put:** (A) the email Slack proved counts as writing from it, in every case: the writer is whoever a
  mail from that address would be, the account of another tenant too, with no note, no change of the
  registration and no new merge; or (C) another tenant's account is a stranger here, born with the name and the
  Slack user alone, who registers as a new person of this tenant and is never joined. A new merge between
  tenants at the registration (B) is not recommended: a new direction of merge for a narrow case that 8.x
  cannot show.
- Details 1, 2, 4, 5 and 6 stand. With either answer detail 3's note and the registration's change go.

**Decided 2026-12-29 (17:37Z), (A)** (the operator: *"si, el email de Slack vale igual que el mail, sigamos"*):
the email Slack proved counts as writing from it, in every case. A writer whose Slack user identity does not
hold is whoever a mail from that address would be (`who_writes`): the person the installation answers for, a
Fluxbee Cloud account of any tenant, else the one the tenant knows by it, registered or temporary; their Slack
user is written on that ILK. Nobody holds it: a temporary born with the name, the Slack user and the email.

- **It replaces** point 1's *"si no es el mismo ... tendria que terminar en frontdesk"* and point 2's "another
  tenant, a stranger who joins at the registration": nobody is held back for their tenant.
- **One case stays out, as detail 2 said:** an email an ED holds. An ED is in Slack by its own app, never as a
  member; a member who shows an ED's mailbox as their email is a stranger, born with the name and the Slack
  user alone (the same care as `check_email_not_an_eds`).
- **Part 1 as it is built:** details 1, 2 (with this rule), 4, 5 and 6. Detail 3 is gone: no note, and no change
  of the registration.

**Part 1 as built (branch `coa/slack2-who-writes`).** No message's shape changed, and nothing of
identity's shared memory.

- **SY.identity** (`provision_temporary_ilk`): `ILK_PROVISION` takes `name` and
  `proven: {type, identifier}` ([identity](../reference/identity.md) §2.6).
  - A temporary ILK is born with `name` as its `identification.display_name`, cleaned and never
    refused (`channel_shown_name`). A hit writes nothing.
  - `proven` is an `email`, read only when nobody holds the request's identifier. Who a mail from
    it would be (`who_writes`) is who writes, when that is a person: the request's identifier is
    written on their ILK in the request's tenant's scope. Nobody: the temporary ILK is born with
    both. An ED's or a program's: a stranger, born with the identifier alone. A marked ILK keeps
    it: `ILK_DELETED`.
  - Who gives it (`checked_proven_email`): an IO charged to the request's tenant, found by its
    router-stamped name, for a person who writes by a medium that is not mail. Before this, any
    IO could provision in any tenant; that stays for a plain provision, which only ever makes a
    stranger.
  - A change of an ILK that existed goes by the path a new temporary goes: persisted, replicated,
    and written in the shared memory by the incremental path.
- **The IO skeleton:** `Writer::proven(kind, identifier)` carries what the channel proved, and
  the provision carries it with the name the message shows (`shown_name`), the same for every IO.
  A mail with no name is born with the part of its address before the `@`, as its message shows.
- **The ED's software** (`write_first::by_name`): a registered person's name wins over a
  contact's. `case_write`'s card says "people known by one" where it said "people registered with
  one"; the catalog's two files follow.
- **Not in part 1:** Slack's three conditions on the email (confirmed, a full member, the
  workspace's own team) are the node's, part 3. Until the node gives `proven`, nothing reaches
  that path in a running hive.

**Part 2's five details** (put 2026-12-29; the operator, *"si, arrancá el código de la parte 2"*).
Read in the skeleton before: a window slept a fixed `io.consolidate_seconds` from its first piece,
kept its first message's id alone, and told its channel nothing of its message's fate.

1. **When it closes:** 10 s after its writer's last message in that conversation, and 60 s from the
   first at most. A writer who goes on writing gets what there is sent at 60 s, and what follows
   opens another window.
2. **The setting:** `io.silence_seconds`, 5 to 30, 10 by default, shown in the status. The old key
   `io.consolidate_seconds` (60 to 180) is gone. The 60 s are fixed in the code.
3. **The word to the channel, the new thing:** when a window's message went, the skeleton tells the
   channel which of its messages reached their node. "Reached" is the rule a mail has: it went,
   and the router did not say in 300 ms that it did not arrive. One that did not is forgotten by
   the memory of repeats, so reading it again is not dropped, and reading it again is the
   channel's (in Slack, by its mark, part 3). A later "it did not arrive" stays as it was: the
   skeleton sends it again or tells its writer.
4. **Unchanged:** a message is taken as soon as it waits in its window, so the node can react at
   once; a window per writer and conversation; a node that stops closes its windows and they go;
   mail has no window.
5. **The limit:** a node that crashes loses from memory what waited in a window. Part 3's reading
   by the mark covers it.

**Part 2 as built (branch `coa/slack2-window`, on top of part 1's).** The skeleton alone
(`nodes/io/skeleton`); no message's shape changed.

- **The window** (`inbound.rs`): each arrival starts its window's silence again (`Window::add`),
  and its task waits for the earlier of the silence's end and 60 s from the first (`quiet`,
  `closes_at`). A window keeps the id of every arrival it joined, the repeat it dropped too.
- **The setting** (`contract.rs`, `control.rs`): `io.silence_seconds` in the config's check, in
  `CONFIG_GET`'s `skeleton_keys` and in the status (`extensions.silence_seconds`).
  `io.consolidate_seconds` is an unknown key: a stored config that names it is refused, and is
  given again without it.
- **The word** (`listen.rs`, `message.rs`): `Listen::went()` gives a `Went {from, conversation,
  ids, reached}`. The words wait in the node, 4,096 at most, for whichever instance reads them:
  a window opened before a new config or credential is heard of by the instance that follows.
- **"Reached"** (`sent.rs`, `inbound.rs`): a window's message now hears its first word as a whole
  one did (300 ms). In that moment it goes back to its channel; past it, a chat's rule stands as
  before (sent again from memory, twice to a busy node, then its writer is told).
- **Not reached:** its ids are forgotten, its channel is told with how long to wait (5 s, then
  longer each time while nothing reaches its node), and the status's `extensions.arrivals.waiting`
  says that its messages wait. Before this a window's message that did not go was logged "lost".
- **A node that stops** holds on half a second after each word, as after an arrival, so its
  channel marks what reached its node; without that, what it read again after the restart would
  reach the ED twice.
- **Not in part 2:** the Slack node reads no word yet and sets every event aside (part 3). No chat
  IO runs a window in a hive but the gate ED's Slack node, which takes no message yet.

**Part 3's twelve details** (put 2026-12-29; the operator, *"si, arrancá la parte 3 con los dos chequeos"*).
The node, in a DM alone; nothing of the skeleton changes.

1. **What it takes:** a person's messages in a DM with the app. Its own, Slackbot's and other bots' are
   dropped; a channel's events stay set aside until stage 3.
2. **Who writes:** the first time it meets a user it asks Slack (`users.info`) for their name and email,
   kept an hour in memory. The email goes as proven only with the three conditions: Slack marks it
   confirmed, a full member (no guest), of the app's own workspace. Else the name and the Slack user
   alone.
3. **The reaction:** `eyes` on each message once the skeleton took it; taken off when the ED's answer
   goes in that DM. Left unanswered, it stays, as "seen".
4. **The answer:** in the DM's main flow, as Markdown (`markdown_text`), 12,000 a message; a longer
   text in several, cut where a paragraph ends.
5. **A mark per DM:** the last message that reached the ED, kept in the node's directory (SQLite, as
   the mail's index). Only part 2's word moves it.
6. **Reading what was missed:** at a start, or after a lost connection, the node reads each DM from
   its mark; the same when a window did not reach the ED, after the wait the skeleton names.
7. **The first time:** a node made anew reads nothing older than its first connection (the test DM
   of 2026-12-18 is not answered); a DM it never saw is read from when the node last was connected.
8. **Slack's codes** in a text become words (`@Name`, `#channel`, the address of a link): no Slack id
   reaches the ED.
9. **Edited and deleted messages** are not taken: the ED keeps what it read.
10. **Files:** the text goes with a fixed line that names the file and says files by Slack are not
    read yet. Files are a later stage.
11. **Slack's stop button:** stage 3. It is Slack's own, drawn beside "processing" in a channel's
    thread; a DM shows none, and an ED writes text alone.
12. **The status** adds how many DMs it knows and how many messages the reading brought, with no
    Slack id.

The limit told: the reading makes one call per DM, so hundreds of DMs take minutes.

**Part 3 as built (branch `coa/slack2-node`, on top of part 2's).** The node alone
(`nodes/io/io-chat-slack`, [its README](../../nodes/io/io-chat-slack/README.md)); no message's shape and
nothing of the skeleton changed.

- **One worker takes every message** (`dm.rs`, `intake`), one at a time, so a DM's messages keep
  their order. The socket's loop only acknowledges and hands a person's DM message over. Two more
  tasks live as long as a run of `listen`: the reader of the windows' words, and the reading of the
  DMs once connected.
- **A DM's progress is in the node's store** (`store.rs`, `mark.rs`: `slack.db` in its directory), not
  in memory: its mark, the messages owed (handed to the skeleton, their window's word to come) and
  those done beyond an owed one. A new credential starts a second instance of the channel while the
  one before still runs, and a window's word goes to whichever reads it; with the progress shared
  and each step one transaction, no message reaches the ED twice and the mark never passes one
  that is owed.
- **The messages the skeleton took are remembered** for 30 days, each with the window it went in and
  whether it still carries the reaction. That is how an answer finds the messages it answers
  (`Outbound::answers` is the id of its window's first message), and how a message Slack brings
  late is told from a repeat: one at or before the mark that the node never met, no older than 15
  minutes, is taken; one it met is dropped.
- **Decided while building, inside the details:**
  - an answer that carries files is refused to its sender with the reason, and nothing of it is
    sent: a file dropped in silence would leave the ED believing it went;
  - a message that goes on in its DM and answers none (`answers` empty: a task that is due, a later
    result) takes no reaction off;
  - one reading of a DM takes 1,000 messages at most, the newest; more is logged and the oldest
    are left;
  - while a DM waits to be read again, its new messages are not handed: they come with that
    reading, in their order;
  - a message owed for more than 10 minutes that its DM no longer holds was deleted there, and is
    left;
  - Slack's refusal to say who wrote a message (an error of `users.info`'s own) leaves that message
    alone, with a warning in the log; a failure for the moment has its DM read again later.
- **Its limits, found while building:** a reply written inside a thread of the DM is taken as it
  comes by the socket and answered in the DM's main flow, but one that was missed is not read again
  (`conversations.history` leaves a thread's replies out); a message with no text of its own and no
  file, as a message of another conversation shared alone, is left alone.
- **Not in part 3:** files in and out; writing first by Slack (`Channel::open`: §10); channels and
  threads, and Slack's stop button (stage 3).

**Stage 2 live: 0.1.234 (2026-12-29), its gate on 8.x** (lab/DEPLOYMENTS.md, 0.1.234; the lab's test member
writes to the gate ED by DM, `scratchpad/gate-tools/slack2_gate.py`, 20 PASS, 0 FAIL):

- **Three messages in a row, 3 s apart: one answer 12.4 s after the last.** The window went to the ED 10.2 s
  after the last message, as one message of three parts; the ED's turn and the send took 2.3 s.
- **The reaction** is on a message 0.8 s after Slack took it, off once the answer went, and stays on a message
  the ED leaves unanswered (seen with a closing "thanks").
- **A message written with the node stopped** got no reaction and no answer; at the node's start it was read
  from the DM's mark and answered 13.6 s later (0.8 s to connect, the window's 10 s, the turn).
- **Who writes:** one temporary person of the tenant, born with the name Slack shows, their Slack user and the
  email Slack proved; the node's status holds no Slack id. The ED itself holds its own app's Slack user as an
  identifier its IO wrote (since 0.1.220): two rows of kind `slack` in the tenant, one a writer.
- **The gate ED's node** kept its config (it never named the old window's key) and its first start on the new
  runtime answered nothing older than that start.
- **Not run live:** a window that does not reach the ED, two instances at a credential change, a refused or
  rate-limited call, several DMs, an answer over 12,000, a person with no confirmed email or with an email of
  another tenant's account, a file in a message. **Found:** no line in the node's log says an answer went
  (FINDINGS A-563).

## 10. Writing first by Slack (from 2026-12-29)

The operator, after stage 2's gate: *"si, completemos primero el DM, charlemos escribir primero por Slack"*. The
DM is completed first (writing first, then files); stage 3 (channels, threads) comes after.

**What the code had (read before the talk).** Writing first was the mail's alone: `case_write`, and a case passed
to a person who is no ED, opened through the ED's mailbox, the channel's type fixed in the AI SDK. The skeleton's
half already served any channel (`CONVERSATION_OPEN` by a person's ILK or by an address, `Channel::open`, and for
the pair's conversation the thread the person's answers will have). The Slack node had no `open`. One
conversation may belong to several cases, so a DM, one thread per person, joins a new case as a mail thread does.

**The four points, each the operator's.**

1. **Who picks the medium.** *"si, esto se combina, si recibe un mensaje por un medio, contesta por un medio y lo
   puede determinar el soft sin pensar, pero si tiene que mandarse un mensaje el modelo tiene que poder elegir un
   medio."* An answer goes by its conversation's medium, the software's, as today. When the ED writes first the
   model may always name the medium; with none named the software's rule holds: the medium the order came by,
   and when that node has no address of the person, the other one; the tool's result says which. An address
   written in `to` is a mail address and goes by mail. For the model to choose, it reads which media it has: one
   fact in a block it already reads.
2. **Whom Slack reaches.** *"si, vamos con la regla general en el esqueleto, sigamos"*. (A) Whoever already
   wrote by Slack to an ED of the tenant: identity holds their Slack user. (B) Someone identity knows by mail
   alone who is a member of the app's workspace: by one general rule of the skeleton, said with no channel's
   terms (a channel declares the identifier type it finds its people by; for a person with no address of its
   type the skeleton hands it the person's identifiers of that type, and writes the address the channel answers
   by the same door as a writer's), with the lookup by email and its three conditions in the Slack node.
3. **A case passed to a person who is no ED stays as it is, by mail.** Its mechanics are the mail's (a subject
   and the case's log, the forward's head, the new owner in copy), and it is how an ED hands a matter on, which
   waits for the general review (FINDINGS A-557). With Slack live, a contact who talked by Slack reaches the new
   owner by name, the message folded into the text, with no copy in the DM.
4. **The build's order.** *"si, vamos con ese orden, arrancá con la parte 1"*. Three parts, each with its details
   agreed before its code, one release and one gate: (1) the skeleton's general rule; (2) the Slack node; (3) the
   ED's software, the medium. Skeleton first, then the channel, never mixed.

**Where each piece goes** (the operator, 2026-12-29: *"siempre pensa en que el skeleton del IO es un parte del IO
que se comparte con todos … no particularidades de un canal solamente, eso iria del otro lado del codigo del
IO"*): the choice of the medium, the ED's software (the AI SDK); finding a person's address of the node's medium,
opening, and the rule that a channel may find its people by one more type of identifier, the skeleton
([io-skeleton-v1-stage-2](io-skeleton-v1-stage-2.md) §4); the calls to Slack and what Slack answers for, this node.

**Part 1, the skeleton's rule** (written 2026-12-29, branch `coa/slack-first-skeleton`): the contract's
`finds_people_by`, the channel's `find`, and the open's branch for a person the node has no address of. Its spec
and its limits are in [io-skeleton-v1-stage-2](io-skeleton-v1-stage-2.md) §4. The address the channel answers
stays on the person's ILK from the moment the ED writes to them.

**Part 2, the node** (the operator, 2026-12-29: *"si, hacé los dos chequeos y arrancá la parte 2"*; written the
same day, branch `coa/slack-first-node`; all of it this node's, the skeleton untouched):

1. **The contract** declares `finds_people_by("email")`.
2. **`open(address)`:** the address is the person's workspace and user, as identity keeps it. One of another
   workspace is refused; so is anything that is not one workspace and one user, letters and digits alone (a
   list of users would have Slack open a conversation of several). `conversations.open` with the user gives the
   DM, the one there is or a new one, and nothing is sent. The conversation is the pair's and the way back is
   the kind `dm` with the DM, as an arrival's: the person's answers fall in the same thread.
3. **`find(known)`:** for each email in order, `users.lookupByEmail`. Whom it gives is read as any writer is,
   with the same three conditions (Slack marks the email confirmed; a full member, no guest; of the app's own
   workspace), and counts only when the email Slack answers for is the one asked, case aside. A bot's user or a
   deactivated account is nobody. The first that passes is answered with their address, the name Slack shows
   and that email as proved, written as identity holds it. What Slack said of them is kept an hour, as of any
   user the node met.
4. **Slack's refusals become words,** with no address in them. `users_not_found` is "nobody"; a wait Slack asks
   for, an unreachable Slack, a refused token or any other answer is "could not look", never "nobody". An email
   that has not the shape of one is not asked of Slack: a malformed one would fail the whole look.
5. **The first message** goes by `send` as any answer (Markdown, the DM's main flow). No reaction and no mark
   for what the ED writes; the person's answer is an ordinary message of the DM.
6. **The DM the node opened** is kept in its store with its writer, as one a person wrote in: the word of a
   window finds it, and a reading after a reconnection covers it.
7. **An instance that has not reached Slack yet** (no `auth.test` answered in this process) opens nothing and
   finds nobody: it does not know its workspace.

**Checked live before the code (2026-12-29, the test ED app in the platform's workspace; reads, no message
written):**

- `users.lookupByEmail` of the test member's own email answers `user` with the key names `users.info` gives
  (`is_email_confirmed`, the guest flags, `is_bot`, `deleted`, `team_id`, `profile.email`, the names): no second
  call is needed. The same email in capitals finds the same user. An email nobody has: `users_not_found`.
- `conversations.open` with the test member's user answers the DM that `users.conversations` lists, with
  `no_op` and `already_open`, and `channel` holds its `id` alone unless `return_im` is asked; the count of DMs
  did not change. An unknown user: `user_not_found`.
- Slack's pages (read the same day): `conversations.open` needs `im:write` and `users.lookupByEmail`
  `users:read.email`, both in the app's definition since stage 1; both 50 or more calls a minute; a deactivated
  account answers `users_not_found`; `user_disabled`, `user_not_visible` and `invalid_user_combination` are
  `conversations.open`'s own refusals.

**Its limits.** Slack finds a member by the email of their profile alone. A guest is found by Slack and is
nobody here: Slack does not answer for a guest's email (§9, point 1). An app made by hand without the two
permissions has its token refused by Slack (`missing_scope`), said as the app's to be made again from its
definition. A person the ED wrote to first sees the DM appear with that message; nothing tells them before.

**Not in part 2:** files, channels, the ED's software (part 3). Its first live run is the release's gate, below.

**Part 3, the ED's software: the medium** (the operator, 2026-12-29: *"ok, sobre 2. pensa e que van a venir
muchos mas canales, tal vez hay que pensarlo mas estable o simplemente agregar a la lista.. solo comento para que
revises. OK, parte 3"*; written the same day, branch `coa/slack-first-medium`; all of it the AI SDK's and the AI
node's, the skeleton and this node untouched). Its spec is [it writes first](../digital-executive-v1-writes-first.md)
§2.6. The ten details as agreed, and what the review of detail 2 and the code settled:

1. **With no medium named,** the medium of the turn's conversation first, then the ED's others; the next is
   tried only on a node's `no_address`. Settled in code: the order after the turn's medium is mail, then the
   others by name; a due task's turn has the conversation its task was set in, so it starts there too.
2. **The model's `channel`.** Reviewed for many channels, as the operator asked: there is **no list of media in
   the code**. A medium is named by the type identity gives the ED's channel, `channel` is a text checked at
   each call against the ED's own connections, and the turn's line lists them. A new channel IO needs no change
   in the ED's software. A medium the ED has no connection of is `no_channel`, naming those it has; one with no
   address of the person is `not_registered`, naming the others.
3. **An address in `to`** is a mail address and goes by mail alone; with another `channel`, `no_such_person`.
4. **The text:** off mail the ED's software leaves a first `Subject:` line out. This node learns nothing of mail.
5. **The ED's connection of a medium** takes the place of "its mailbox" for `case_write`. `no_channel` takes
   `no_mailbox`'s place there; a pass keeps `no_mailbox`.
6. **A-530's rule by medium.** Settled in code: it is asked of every medium the message may go by before any
   conversation opens, the one named or with none named all of the ED's, so that with no medium named a
   conversation the case has with them by any of them is where to write. And a first message that a
   one-conversation medium would land in the very conversation the turn answers is refused
   (`this_conversation`), by comparing threads, with nothing of Slack in it.
7. **What the model reads:** one line with the hour, only for an ED with two connections or more.
8. **The answer** names the medium it went by and those that had no address; the case's line as before.
9. **The card and the catalog** of `case_write`: `channel` in, the card's text at 1020 of its 1024 characters.
   `case_pass`'s card is as it was.
10. **Not in part 3:** a case passed to a person (it stays by mail), files by Slack (this node refuses a message
    with files), anything on how an ED decides or escalates (FINDINGS A-557), stage 3.

**Live in 0.1.235 (2026-12-30, 00:20Z), the three parts.** Its gate (`scratchpad/gate-tools/slackfirst_gate.py`,
lab/logbook/2026-12-30.md), with an ED that holds a mailbox and this node:

- **The line a turn reads:** asked by DM, the ED names its two channels, email and Slack.
- **The fall from Slack to mail:** asked by DM to write to a person identity knows by a lab mail address, this
  node answers `no_address` ("the channel finds nobody by <the person>'s email") and the message goes by mail,
  a new thread; the ED says it went by email and that it had no Slack user of theirs.
- **A medium named, a DM this node opens:** asked by mail to tell a member by Slack, the ED's message is in the
  member's DM 8.2 s after the mail was sent, with no `Subject:` line; the member's answer there goes back to
  the asker by mail, in the asker's thread; one case holds both conversations.
- **A member found by their email:** a person identity knew by mail alone, a full member of the workspace with
  that email confirmed: asked to write to them by Slack, this node finds them, the DM opens, the ED's message
  is in it 14.1 s after it was asked, and identity's person holds their Slack user from then on.

**Two scenes ran twice, by the scene's text and not by the product:** a request that gave the ED something to
approve was held by its tenant's responsibilities (no tool called); a request that said the person "wrote by
mail" went by mail, most likely the model's own `channel` (not proven: FINDINGS A-564).

**Not proven live:** a first message with no medium named that finds its person by email;
`this_conversation`, `no_channel` and A-530's rule by medium (tests alone). **Proven after the gate
(2026-12-30 01:05Z):** the found person's answer in the new DM reached the ED and its case (a thank-you: the
ED left it unanswered and closed the case).

## 11. Files by Slack (from 2026-12-30)

The talk, one point at a time (what comes in, what goes out, failures and limits, the build's order and its
gate). The code is the Slack node's alone: the skeleton already carries files both ways (§4), and the ED's
side is the mail's (attachments read, files in an answer and in `case_write`).

**What was read first** (lab/logbook/2026-12-30.md): the node today names an arriving file in one fixed line
and refuses whole an answer with files; the app's definition asks `files:read` and `files:write`, and the gate
ED's app holds both (read live); Slack's pages: a file is read by GET of its `url_private` with the app's
token, and written in three steps (`files.getUploadURLExternal`, the bytes by POST, 
`files.completeUploadExternal`), `files.upload` being retired. Not stated by Slack, to check live: a DM's id
as `channel_id`, several files as one message, the share's `ts`, the largest file, whether the message event
carries the whole file objects, whether a file's URL expires.

**Point 1, what comes in (decided 2026-12-30).** The operator: *"Si, está bien como lo planteas, si el
adjunto es grande va a terminar en el blob pero llegaría bien según mecanismos ya programados según
entiendo"*.

- A file a person uploads in the DM reaches the ED as an attachment of the message, as a mail's does: the
  text and its files in one message, and the window joins a text and a file sent apart.
- Every file, large or small, is written as a blob by the skeleton and the message carries its reference; the
  ED's node reads it from the store. One over the blobs' limit (100 MB) is left out with the skeleton's line
  that names it.
- What is no file uploaded to Slack reaches the ED as one line that names it and says it was not read, the
  text of the message arriving all the same: a remote file (its URL is another host's: Slack's token never
  goes there), a canvas or a post, a file of another workspace (Slack Connect: customers' workspaces are for
  later).

**Point 2, what goes out (decided 2026-12-30).** The operator: *"Si, (a), seguimos."*

- The ED's side is the mail's and is not touched: files in an answer, in a first message (`case_write` with
  files) and a forwarded message's files reach the node as `Outbound.files`. The node uploads them to the DM.
- **(a) One message:** the text with its files under it, as a person writes it, IF the live check shows the
  text reads as today's (today's text goes by `chat.postMessage` with `markdown_text`; the call that shares
  files has `initial_comment` and `blocks`, and Slack does not say whether they take that Markdown).
  **(b) Else two messages:** the text first, as today, and at once one message with the files.
- In both: the files of one answer go together, with their names, in the order the ED gave (one message for
  them all if Slack allows: the live check); an answer in several parts carries its files with the last; the
  DM's main flow, the reaction and the conversation are today's.

**Point 3, failures and limits (decided 2026-12-30, rule 6 explained again).** The operator: *"4. Lo correcto
sería la alternativa, mandar de a uno, avancemos ahora con lo más fácil pero déjalo pendiente 6. No entendí,
-- por lo demás ok"*.

Coming in:

1. Slack does not give a file for the moment (down, rate limited, the network): the message is not taken yet
   and carries no reaction; it waits in its place and its DM is read again later, by the node's own way for a
   message it could not take. The DM's later messages wait behind it.
2. Slack answers that the file cannot be read (deleted meanwhile): the message arrives with its text and a
   line that names the file and says it could not be read.
3. A file over 100 MB (the blobs' limit) is not downloaded (Slack says its size first): the line that names
   it.
4. The files of one message are 100 MB together at most, the rest named in a line: the Slack node's own
   bound, for now. The right way is the skeleton's (files one at a time): FINDINGS A-565, pending.

Going out:

5. The node uploads every file first, which shows the person nothing, and shares last. A failure for the
   moment: nothing went, and it is tried again as any answer. Slack refuses (size, the workspace's storage, a
   permission): nothing goes, and the ED gets the reason in words.
6. With one message (point 2, a) a send is all or nothing. Only if the live check forces two messages: when
   the text went and the files did not, the ED is told exactly that. (Not understood as first put; explained
   again in chat.)
7. An answer in several parts whose last part, the one with the files, fails: "only k of n parts went", as
   today.

Slack's list of errors still names 5 GB of files for free workspaces (`storage_limit_reached`); whether it
holds today is not known. Full, an upload is refused and rule 5 applies.

**For the live checks and the gate:** the test member's token holds no `files:write` (read live: 9 scopes,
none of files): as it is, the test member uploads no file by the API.

**Point 4, the build's order (decided 2026-12-30).** The operator: *"Si, coincido con todo. Continúa"*. Two
live checks before the code; two parts in the Slack node (what comes in, what goes out), each with its
details agreed before its code and tested by GitHub's CI; one release, 0.1.236, with the two log lines of
FINDINGS A-563 (an IO node says an answer went) and A-564 (an AI node says which tool ran); one gate: a PDF
with a question answered from its content, a file asked for and answered in the DM, a text and a file sent
apart joined in one message, and the controls (a DM of text alone, files by mail).

**Live check A (2026-12-30 01:34Z, the gate ED's app in the test DM; the tool is outside the repo).** One
message was left in the test DM, with two small text files. The live node left it alone (its own app's).

- `files.getUploadURLExternal` (0.2 s) answers `upload_url` (Slack's files host) and `file_id`; the bytes go
  by POST with no token, answered `200`, `OK - <size>` (0.4 s).
- `files.completeUploadExternal` with **two files, the DM's id as `channel_id` and `blocks` holding one
  `markdown` block** (0.5 s): accepted, and **ONE message** carries the text and both files (`files: 2`,
  `upload: true`, no subtype). Its text is stored as today's answers are, Markdown turned into `rich_text`
  blocks (a list, a `table` block for a table): **point 2's (a) holds.**
- Its answer brings the whole file objects, and the share's `ts` is in them
  (`shares.private.<the DM>[].ts`); the message was in the DM's history 0.2 s later. `files.info` answers the
  same.
- A file object in the DM's history is whole: `name`, `title`, `mimetype`, `filetype`, `size`, `mode`,
  `file_access: visible`, `url_private` and `url_private_download` on Slack's files host. A small text file
  is `mode: snippet`, and its bytes are read as any file's.
- `url_private` and `url_private_download` with the app's token: `200`, the bytes sent. With no token: `302`.
  So a redirect is never followed with the token: it means the file is not given.
- Not checked by A (check B's, a file a PERSON uploads): the person's message as the node hears it
  (`file_share`), and the app's token reading that person's file. The test member's token needs `files:write`
  for it (the operator adds it to the member's app).

**Live check B (2026-12-30 02:28Z, the test member's token, which the operator gave `files:write` and
`files:read`; against the live 0.1.235 node).** The member shared one small text file with a short text in the
test DM, by Slack's three upload calls (1.2 s).

- History gives the person's message with its file object whole: no `subtype`, `upload: true`, one entry in
  `files` with `mimetype`, `filetype`, `size`, `mode` (`snippet` for a small text file), `file_access: visible`,
  `is_external: false`, a name, and both private URLs on Slack's files host. Uploaded through the member's app,
  the message also carries `app_id` and `bot_id`: the node goes by the message's `user`, and took it.
- The ED app's token read the person's file from Slack: 200, the same bytes.
- The live node took the message as before part 1 (the reaction 0.6 s after it, one message handed to Fluxbee, the
  ED's one answer 14.0 s after, which named the file and said files by Slack are not read yet).
- Nothing differs from what part 1's detail 1 supposes. Not read by B: the socket's own event for a file message
  (the node's log does not show its shape); a file message with no URL in its event is covered by one
  `files.info`, as built.

**As built, and live in 0.1.236 (2026-12-30, 02:55Z), parts 1 and 2.** The node's README has each rule in its
place (`nodes/io/io-chat-slack/README.md`, items 9 and 15 and its limits). Decided inside the parts' details, each
told to the operator:

- **In:** a file Slack does not give for the moment holds its message five readings, then is named as one that
  could not be read and the message goes on; a file longer than Slack said is not handed cut (left out, with the
  size line); a web page answered in place of a file is "could not be read"; the token goes to Slack's files host
  alone, and no redirect is followed.
- **Out:** Slack's refusals reach the ED in words (the workspace's storage, a file's size, a file's type, the
  upload quota, a file Slack takes for malware; any other with Slack's code); when the first parts of a long text
  went and the share fails, "only k of the message's n parts went, and none of its files"; an upload address that
  is not on Slack's files host is not used; a momentary failure before the share leaves nothing sent, and the
  skeleton's new try uploads the files again.
- **Its gate** (`scratchpad/gate-tools/slackfiles_gate.py`, 03:02Z to 03:06Z, 24 PASS, 0 FAIL): a PDF the member
  shares is read (169 ms from Slack) and the ED answers from its content 14.3 s after; asked for a file, the ED's
  PDF is in the DM as one message with its text 14.2 s after (Slack's three calls 282 ms) and reads back whole; a
  text and a file sent 6 s apart are one message and one answer; a DM of text alone is as before.
- **Not proven live** (lab/DEPLOYMENTS.md, 0.1.236): the failure paths in and out, the sizes' bounds, what is not
  a file Slack holds, a text in several parts with files, a first message or a forward with files, an image.
- **Open:** A-565 (the skeleton hands a message's files one at a time, in and out), the operator's "the right
  way, left for later"; the node's 100 MB a message bound is its stopgap. Stage 3 (channels, threads) is next,
  its own talk.

## 12. Stage 3: channels and threads (the talk, from 2026-12-30)

The operator opened it: *"si, charlemos."* Chat only; a point at a time; nothing is built until each part's
details are OK'd.

### 12.1 Where it starts

- **Closed before, and kept** (§2): item 7 (a channel's thread is one conversation; a mention outside a thread opens
  one at that message; the ED follows its threads with no mention; the node keeps which threads are the ED's), item
  9 (an invitation is enough; the head of the text says who reads it; in a channel the ED speaks only of that
  conversation's cases; two EDs in a channel read each other and do not answer, a bot's messages the same), item 13
  ("processing" in the thread on a mention, nothing on a followed thread's message).
- **In place:** the app's definition asks the channel scopes and events, and the gate ED's live app holds the
  scopes (read live, `auth.test`): no reinstall. The skeleton has the thread conversation, the window by writer and
  conversation, and the notices `copy` and `machine`. The node sets aside every event that is not in a DM.
- **New since those decisions, the talk's points:** (1) the scope, with writing first live; (2) the frontdesk in a
  thread the channel reads; (3) the cases a turn reads in a thread others read; (4) bots and other EDs, with two
  live checks; (5) what following a thread costs; (6) the build's order and its gate.

### 12.2 Point 1, the scope. Decided 2026-12-30

The operator: *"bien, si, sigamos con lo que propones"*.

- **In a channel the ED answers only inside a thread where it was mentioned.** A message of the channel outside
  such a thread, with no mention, does not reach it.
- **Writing first stays to a person,** by DM or by mail (§10). A channel is no person: the ED's tools write to an
  ILK, and Slack asks an agent app for minimal answers in channels, in threads, on a mention. A channel as a
  destination of the ED's tools is its own change, not opened.
- **In:** private channels as public ones; a file in a thread, by §11's mechanism.
- **Out of stage 3:** people of another workspace (a channel shared between workspaces); a channel the app was not
  invited to.
- **Kept in view (the operator, with point 2's answer):** *"no perdamos de vista el canal, o sea.. es algo que no va
  mucho mas lejos en el scope (estamos dejando ya dos temas grnades pendientes)"*. The first message to a channel is
  FINDINGS A-566: it comes back with the build's order (point 6), with its size.

### 12.3 Point 2, the frontdesk in a thread the channel reads. Decided 2026-12-30

The operator: *"ok con (a)"*.

- **Nothing new:** the frontdesk asks its question in the thread, as it does in a DM or a mail: it writes through
  the IO the conversation names ([registration by a capability](../registration-by-capability-v1.md) §5.6). It asks
  the name alone, and Slack already shows each member's name to the channel.
- **What the others write in that thread reaches the ED as always:** the router sends the frontdesk only what the
  person it is registering writes (policy/system.rego, `frontdesk_route`, rule c).
- **A message of that person in another thread or in the DM cancels the registration,** as decided on 2026-12-22.
- **Left for the day the frontdesk asks more than a name** (a phone, another channel): a thread is no place for
  it; the registration then moves to the DM, which is a change in the frontdesk, the router's rule and the
  skeleton. Not opened.

### 12.4 Point 3, the cases a turn reads in a thread others read. Decided 2026-12-30

The operator: *"Si, vamos con (a), solo me preocupa el tamaño del mensaje, pero la meradata es mejor"*.

- **Structure alone, no new fixed text of the ED** (the freeze of 2026-12-28, FINDINGS A-557, stands). Item 9's
  rule of 2026-12-15 ("in a channel the ED speaks only of that conversation's cases") is built as what the turn
  reads, not as a sentence:
  - the message's head says who reads it (the channel, how many people, who writes), as item 9 decided;
  - in a thread others read, the turn shows whole only the thread's cases; its writer's open cases of other
    conversations go to the map, a line each, under the line the map already has (A-486: a case is told only to its
    own people);
  - asked in the thread about one of those, the ED has `case_tell` (it writes in the conversation that case has
    with its person).
- **The size the operator minds:** what a turn reads of its cases is bound as today (`CASES_BLOCK_MAX_BYTES`, 8 KiB;
  three cases whole, a map of ten), and in a thread it is smaller than in a DM, since the writer's other cases are a
  line each. The head is one line. What is large in stage 3 is what came before in a thread at a first mention: its
  bound goes with point 5.

### 12.5 Point 4, other EDs and apps in a thread. What was put is withdrawn; the operator's rule (2026-12-30)

- **What was put,** from item 9 of 2026-12-15 (two EDs in a channel read each other and do not answer, a bot's
  messages the same): what another ED or an app writes in a thread reaches the ED as a notice it reads and does
  not answer.
- **The operator's word:** *"los bots de Slack para mí no existen... una app de agente de Slack es un ED. Y el ED
  tiene que poder hacer y hablar como una persona en Slack.... no como un 'bot' incluso entre ellos si es un canal
  múltiple.. si es un mensaje directo entre ED dijimos interno porque no tiene sentido ir por el canal en ese
  caso.. pero solo por eso."* And: *"que el agente tiene que decidir es así siempre.. no podemos cortarle la
  comunicación porque es otro ED... y tiene herramientas para decidirlo y gerarquias. El io no puede decidir el
  flujo de la comunicación y menos Slack!!"*
- **The rule that stands, for every IO:** an IO delivers every message of a conversation the ED is in, with who
  wrote it as a fact; whether the ED answers is the ED's, with the pace's data (A-549, A-550), `no_answer` and its
  place in the structure. Item 9's line on two EDs and on a bot's messages is withdrawn. Only a direct message
  between two EDs goes by Fluxbee's internal path.
- **In the code today that helps:** identity holds an ED's own identifier on its channel, which its node's login
  proved, in the installation's scope (`src/bin/sy_identity.rs`), so another ED's Slack user is told as that ED;
  SY.cognition counts every turn on every channel, and from its fifth answer in a run the ED reads the count and
  whether who writes is another agent (`exchange_prompt_block`).

### 12.6 The way in: the agent app against a member account. Put to the operator (2026-12-30)

The operator: *"Esto de ir por app JAMAS me gustó.. siempre pensé que era un error... me equivoqué al ir por app...
si no tiene los mecanismos, borras de todo el código el manejo por app y hacemos que el ED sea un humano mas en
Slack y chau"*.

- **Not verified of the agent app** (§8): whether an app gets what another app writes in a channel, and whether
  an app's mention fires `app_mention`. With the rule of §12.5 both are the base, and the check asks a second app.
  Slack's guidance for agent apps goes the other way (act on a mention, minimal answers in channels), and Slack
  marks an app's user as a bot for everyone.
- **Verified live of a member account** (2026-12-15, §3 "Checked live as a member"): a member's user-token app
  gets every message of its channels and its DMs over Socket Mode within a second, posts as the member in a
  thread and at the top level with no label, reactions work; `agents.sessions.setStatus` refuses a user token.
  Not tried as a member: group DMs, streaming, opening a DM and finding a member by email.
- **Read in the node (0.1.236, 5,240 lines):** what is the app's is the definition (bot scopes and events, the
  bot user, the agent view), the token's name and kind, `tokens_revoked`'s bot list, and the two places that set
  a program's message aside (`dm.rs`, `first.rs`); the Web API methods the node calls are the same with a
  member's token.
- **Proposed, by the agreement of 2026-12-17** (no time lost on the agent app): the switch to a member account,
  with no check spent on the app. Its costs, said: a setup by hand for each ED (mailbox, invitation, the mailed
  code, an app made as that member); no "processing" (the reaction stays); no label, so the ED's profile says it
  is an AI (Slack's owner's AI policy, §3); a paid plan bills each ED as a member; one app for each ED still, so
  ten EDs a free workspace.

### 12.7 The deep read the operator asked for, and the decision: the ED is a member (2026-12-30)

The operator: *"el cambio es obvio pero lo unico que me hizo cambiar de opinon fue que el mecanismo de "agente" de
slack, qu eno es lo mismo que el de bot (es algo nuevo), tenia threadID y guardaba mensajes y ese mecanismo nos
resolvia algo mas complicado, sino sin dudas es mejor hacer que ED sea un humano mas en slack... revisa ese tema y
avancemos por el mecanismo humano. pero quiero que leeas en profundida, porque las pruebas que hicimos nos tomaron
tiempo y dieron info para tomar la desicion"*.

Read whole for it: this document's §1 to §8, the logbooks of 2026-12-14 and 12-15, the talk of those days in the
session's own record (the operator's messages and my answers), the node's code, the two test apps' definitions.

- **The thread id.** A thread is Slack's for every message (`thread_ts`); the agent adds a session, which is a
  status tied to a thread and a list in the sidebar (§3, "Threads and sessions"). On 2026-12-14 I put the DM as one
  conversation with answers in threads; on 12-15 the operator closed it as a chat that changes neither thread nor
  ICH (*"en realidad es un chat que no cambia de thread, ni ICH"*): §2, item 7. A DM's thread id is Fluxbee's own
  (`pair`); a channel's is Slack's thread, the same for a member (the member check of 12-15 answered in a thread).
- **The stored messages.** They are Slack's history, read by `conversations.history` and `conversations.replies`,
  for whoever is in the conversation; "Agent sessions" is a list Slack draws, which the node never reads.
- **The node as built (0.1.236) calls thirteen of Slack's methods and none is the agent's:** `auth.test`,
  `apps.connections.open`, `users.info`, `users.lookupByEmail`, `users.conversations`, `conversations.open`,
  `conversations.history`, `chat.postMessage`, `reactions.add`, `reactions.remove`, `files.info`,
  `files.getUploadURLExternal`, `files.completeUploadExternal` (and the two plain HTTP calls of a file). No status,
  no stream, no session. What is the agent's is in the app's definition alone (`agent_view`, `assistant:write`).
- **What closed topic 1 on the agent app on 2026-12-15, by the record:** the operator's *"al tener una sola app con
  todos los eds en slack, trasladamos el quilombo a los IOs ... una especie de router"*, then their last question,
  *"se pueden crear apps de agentes desde api del workspace ?"*, answered yes (an app is made by API and installed
  with one click; a member account has nothing like it). I had said of a member with an app of its own: it "loses
  against the agent in everything, except in looking like a person". That exception is the operator's rule today
  (§12.5).
- **Checked live today as the test member, reads alone** (15:40Z, its own user token; the tool is outside the
  repo): `conversations.history` of the test DM (85 messages), `users.lookupByEmail`, `files.info` and the download
  of a file from Slack's files host (one the ED's app shared and one of its own, each whole). Its token holds eleven
  user scopes; `users.conversations` answered `missing_scope` (`im:read`, `channels:read`, `groups:read`,
  `mpim:read`), a scope its test app never asked.

| What | As the agent app | As a member |
|---|---|---|
| Its DMs arrive | live, 0.1.234 | live, 2026-12-15 |
| Every message of its channels, mentioned or not | live, stage 0 | live, 2026-12-15 |
| What another ED writes there | NOT checked (two apps) | another ED is a member; an app got what a member wrote through its app (stage 0); two members through their apps: not tried |
| A mention | its own event, live | no event: read in the text; not tried |
| Posts in a DM, a thread, the top level | live | live, 2026-12-15 |
| Markdown in a post, a post with files and a text | live, 0.1.234 and 0.1.236 | not tried (a member's own upload with a text: live, 12-30) |
| The reaction | live, 0.1.234 | live, 2026-12-15 |
| "Processing", streamed text, sessions | accepted, never used in a DM | refused (`not_allowed_token_type`) |
| Reading what was missed | live, 0.1.234 | live today |
| Finding a member by email | live, 0.1.235 | live today |
| Opening a DM to write first | live, 0.1.235 | not tried (scope not asked) |
| Listing its DMs and channels | live | not tried (scope not asked) |
| A file in, a file out | live, 0.1.236 | in: live today; out: live, 12-30 |
| Group DMs | not stated by Slack | not tried |
| Guests | cannot use agents (Slack's help) | a DM as any member's; not tried |
| What people see | the AGENT label | no label: the profile has to say it is an AI |
| Its setup | a link and an install by hand, live; by API with one click, read | a mailbox, an invitation, a mailed code, the app made as that member: live, by hand |
| The plan | ten apps a free workspace; free on a paid one | ten apps the same (whether a user-token app counts is not stated); billed as a member on a paid one |
| An uninstall, a deleted app | live, stage 0 | not tried |

- **What the switch gives up:** the app made by API (today it is made by hand through a link all the same);
  "processing", streamed text and sessions, none in use; no cost on a paid plan; Add to Slack and the Marketplace's
  way for agents, for customers' workspaces later.
- **What stays open on the member's side, said as it is:** Slack "prefers bot tokens"; its Marketplace wants user
  scopes only where the app acts as the user who authorized it, which an ED's own account is; its user terms speak
  of people, and no page read says an account must be one person's; Salesforce's AI policy asks that people be told
  they deal with an automated system (§3).
- **Decided, the operator's: the ED goes into Slack as a member** (*"avancemos por el mecanismo humano"*). The app
  stays as the key to Slack's API alone, one for each ED, with user scopes and no bot user. Its order, put to them:
  a stage 0 of live checks as a member of what was not tried, with a member account for the test ED and its key app
  (their step); then the node's change, its details agreed before its code; then stage 3 on it.

### 12.8 After the decision: stage 0 agreed, why an app stays, and a parenthesis on one app per workspace (2026-12-30)

- **Stage 0 agreed** (the operator: *"OK, cambio de rumbo con datos, listo arranca etapa0"*). Nothing of it was
  created or run: they stopped it at once with a question (below).
- **For later, theirs:** *"despues veremos como automatizar lo mejor posible el registro del ED, usando el email del
  ED para mi sera retransmitir el mensaje y listo"*. The ED's own mailbox is its account's email in Slack, and
  Slack's mail to it (the invitation, the code) is passed on. Not designed.
- **Why an app at all** (their question: *"porque APP ?"*). Slack lets no program in with a user and a password: a
  program acts as an account only with a token, and Slack issues a token only to an app that the account
  authorizes once in a browser. Read again in the talk of 2026-12-14, where the same was answered. The app that
  goes is the agent app, the ED's face with its bot user and its label. The one that stays is where the member's
  token comes from: it appears in no message, channel or member list (checked live 2026-12-15, the member's posts
  carried no label). Set aside, each with its reason: driving Slack's web with a password (not supported, against
  its terms, broken by a captcha or a second factor); the old real-time API (closed to new apps); Slack's MCP
  (it needs a registered app as well and pushes nothing).
- **The parenthesis they opened** (*"quiero entender que implica costo/beneficio tener una app en slack, una sola
  por workspace y llevar el problema al IO, hacer que el IO mantenga todos los canales de comunicacion del
  workspace con varios eds ... incluso si hay cosas que cambiar en lo hecho"*). Stage 0 waits on it. What was read
  for it and what was put: §12.9.

### 12.9 The parenthesis: one app for a workspace, shared by every ED's member account. Read and put (2026-12-30)

- **Where it stood.** The same question was weighed on 2026-12-15 (§2, item 1). The operator then: *"al tener una
  sola app con todos los eds en slack, trasladamos el quilombo a los IOs, donde vamos a tener que tener una especie
  de router o 1 solo IO para todo slack"*, and *"con Wapp tenemos el mismo dilema de repartir y el EDGE ya resuelve
  eso para evitar un router de IO, para el caso slack seria igual?"*. It was noted as the way past 10 EDs, behind
  the edge's fan-out. One node for the whole workspace was withdrawn (§5).
- **What differs now.** With a member account the ED's address in Slack is the member, not the app. A shared app is
  no longer one face for every ED: each ED keeps its own account, and Slack says which accounts see each event.
- **Slack's pages, read 2026-12-30** (docs.slack.dev; each sentence quoted here was checked against the page):
  - Members of the app's own workspace can authorize an app that is not distributed: "if your single-workspace app
    needs to take action on behalf of other users, you'll need to build an OAuth 2.0 flow" (app-management,
    distribution). The redirect URL must be HTTPS. A flow for user tokens alone exists (`oauth/v2_user/authorize`,
    `oauth.v2.user.access`). With rotation off a token never expires.
  - An event several of them can see is sent once: "If multiple users on one workspace have installed your app and
    can "see" the same event, we will send one event and include one user to whom this event is "visible"" (the
    Events API's page). `apps.event.authorizations.list` gives every authorization that sees it, with an app-level
    token and `authorizations:read`, 600 calls a minute for an app in a team.
  - Socket Mode: "up to 10 open WebSocket connections", and "each payload may be sent to any of the connections".
    No way to direct an event to one connection is stated. Whether the events of several authorizations come over
    Socket Mode is not stated (one member's did, live, 2026-12-15).
  - Rate limits are "per API method per workspace/team per app", and a refusal binds "any token awarded to your
    app from this workspace": every ED on a shared app shares one allowance. Events: 30,000 an hour for an app in
    a workspace. An internal app keeps the full limits.
  - The free plan: "10 third-party or custom app installations". A shared app is one. Whether an app authorized by
    many counts once is not stated.
  - An app with these scopes "will be automatically uninstalled if the user who installed it leaves the workspace
    or becomes a guest user": a shared app is installed by the workspace's owner, never by an ED.
  - Not stated: whether a workspace's app approval gates each further user; what one user's revocation does to
    the others' tokens (`tokens_revoked` lists user ids).
- **What is built, read in the code.** An IO works for one ED:
  - `io.dst_node` is the one node its arrivals go to and the one node that makes it send, besides the frontdesk
    (`may_make_it_send`, nodes/io/skeleton/src/outbound.rs);
  - `io.person_ilk` is the ED it works for, and the node reads its credential from SY.vault as that ED
    (`VaultCallerOwned`, nodes/io/skeleton/src/runtime.rs);
  - a node tells identity one address of its own, and its status carries one connection, one ICH and one person,
    which SY.deploy reads for that ED's connection ([io-skeleton-v1](io-skeleton-v1.md) §1, "One node per binding",
    and its status);
  - the connection package launches one node for each ED, `IO.slack.<short id>`, with the ED's conscious as
    `io.dst_node` (packaging/solutions/chat-slack/2.json);
  - SY.edge's fan-out row broadcasts a call's raw body to an IO family (`fanout_family`, src/bin/sy_edge.rs, built
    for WhatsApp); the skeleton has a lane for a call from SY.edge that never ran live. **Corrected the same day:**
    that lane already takes a family's broadcast, with no reply (`request_of`, nodes/io/skeleton/src/runtime.rs:
    "one sent to a family (a shared webhook) does not" wait); my first reading missed it.
- **The three shapes:**

  | | A key app for each ED | One app, SY.edge hands out, one IO for each ED | One app, one IO for the workspace |
  |---|---|---|---|
  | EDs on the free plan | 10, less the company's other apps | no limit | no limit |
  | An ED's setup in Slack | the account, then an app made as that member, installed, two tokens pasted | the account, then one authorization as that member; the token arrives by the callback | the same |
  | New inside Fluxbee | nothing | the fan-out row for Slack (its challenge is a POST, its signature rides in two headers); the skeleton's lane for the edge's calls, live for the first time; the node leaves its socket for it and checks Slack's signature; the OAuth callback with the app's secret | the skeleton redefined for an IO that works for several EDs (several `io.dst_node`, people, addresses, credentials and connection states); SY.deploy; the node keyed by account; the OAuth callback |
  | The model | one node, one binding | one node, one binding | one node, every ED's binding: row 10 changes |
  | How events arrive | Socket Mode, a socket for each ED | HTTP alone, through the public door | Socket Mode, one socket |
  | What stops every ED at once | nothing | the app, its installer leaving, the public door | the same, and the node: a crash, an upgrade |
  | Slack's allowance | one for each ED | one shared, nodes that do not know of each other | one shared, paced in one place |

- **Seen for the workspace node, said as it is:** it keeps Socket Mode and sees each event once. Its costs: an IO
  that belongs to no ED and holds the credentials of EDs of several tenants; one ED kept from sending as another
  inside the node; an ED added or removed is a change to a node that serves the others; it is the outlier among its
  peers (a node for each mailbox, the operator, 2026-12-21; a node for each WhatsApp number behind the edge).
- **A fact for the order:** as a member, the ED's address inside Fluxbee is its account. Moving later from a key
  app for each ED to a shared app changes no address, conversation or identifier: only where the token comes from
  and how events arrive.
- **Put to the operator:** not the workspace node; if one app for a workspace, the edge hands out. For now a key
  app for each ED (the member switch alone, stage 0 as agreed), and the shared app behind the edge as the stage
  that comes with the automation of an ED's registration, which needs the same callback. Stage 0 can check live
  the two facts it rests on (a second member authorizing the same app; an event both see arriving once). Waiting
  for their word.

### 12.10 Decided: one app for a workspace, SY.edge hands out, one IO for each ED. The changes, read (2026-12-30)

- **The operator's decision:** *"No, vamos a planear esto de una vez por todos como se debía. Vamos a hacer que el
  edge reparta comunicación a varios io internamente y resuelva como con wapp, una vez y listo.. revisa cambios y
  charlamos. El código muerto mejor borrarlo"*. So: no key app for each ED now and a shared one later; the shared
  app behind the edge is built once, general, as WhatsApp's way in will be; what this leaves unused is deleted.
- **What exists, read in the code that day:**
  - SY.edge's fan-out row and SY.admin's `externalize` as a fan-out (the operator's alone) were built to Meta's
    shape: a GET challenge answered with a verify token kept in SY.vault (`edge_fanout_verify:<ich>`), then each
    POST answered 200 at once and broadcast to a name pattern as `{raw_body_base64, signature}`, the signature
    being Meta's header alone (src/bin/sy_edge.rs, src/bin/sy_admin.rs). The path has had no consumer since io.wapp
    left in 0.1.178 (FINDINGS A-364: *reuse the path, or remove it*), and it never ran with a real provider nor
    across hives.
  - The router lets SY.edge reach an IO node of any hive with a message that is not a system one
    (`edge_data_path_allowed`), matches a broadcast's target pattern against each node's whole name, and forwards a
    broadcast to the other hives (src/router/mod.rs). On 8.x the edge is on the ingress and the Slack nodes on a
    worker: never run for this.
  - The skeleton's lane for the edge's calls takes a call to one node, which waits for the channel's reply, and a
    call to a family, which does not (`request_of`). Neither ran live. It reads the call's headers from the
    message's context, where the fan-out puts none today.
  - The Slack node is 5,240 lines; its socket client is 134 (`socket.rs`), and its connection loop lives in
    `app.rs`.
  - Slack disables an app's events when more than 95% of its deliveries fail within 60 minutes (a bad certificate,
    no answer in 3 s, an answer that is not a 2xx), and a person turns them on again in the app's settings; it
    retries a failed delivery three times, and hourly for a day when the app asks for it (the Events API's page).
- **The changes, by piece:**
  1. **SY.edge and SY.admin, the fan-out made general.** The handshake a row answers (Slack's is a POST whose body
     carries a `challenge`, answered within 3 s; the edge holds no secret of the app); the headers a row passes on
     (Slack signs with two); the pattern over the hives where the nodes run; A-364's default.
  2. **The skeleton.** The call gives its channel the body as it came and the headers passed on; what "connected"
     is for a channel that is called in; the lane's first live run.
  3. **The Slack node.** Out: the socket client, the connection loop, the app-level token, what is the agent
     app's, the two places that set a program's message aside (§12.5). In: Slack's signature, the event's envelope
     with its id, "is this event my ED's" (its DMs, the channels its account is in), a mention read in the text,
     its own posts told by its account, the member's token, a sweep that catches up without a socket to tell a gap.
  4. **An ED's authorization of the app.** New and general (mail by OAuth will need the same): a return address at
     the edge, the app's secret, the exchange of the code for the token, the token into the ED's vault key, an
     action for the operator.
  5. **Around it:** the connection package and SY.deploy's check of the connection, the app's definition (user
     scopes and events, the edge's address, no bot, no socket), this doc's §2, the skeleton's doc, a doc for the
     edge's fan-out (none exists: WhatsApp's design doc is gone), the gate tools.
- **Unused after it, to delete** (the operator's word; each confirmed in its part's talk): the Slack node's socket
  and agent code; in SY.edge and SY.admin, what is Meta's alone, unless its shape is kept as a second handshake;
  in the skeleton, the reply to a call sent to one node, if no channel is to use it.
- **The order put to the operator:** stage 0 first (the live checks as a member, now on one test app that two
  members authorize, over its socket so that nothing of the edge is needed); then pieces 1 to 3 as one release with
  the tokens given by hand; then piece 4; then stage 3. Each piece's details are agreed before its code.

### 12.11 The edge's fan-out stays and becomes general: the operator's word, and what was read (2026-12-30)

- **The operator, on §12.10's first point** (I had put: a general row, and what is Meta's alone deleted now):
  *"ahora el EDGE va a tener esta responsabilidad de routear los casos como wapp y slack, puede venir el mismo
  dilema con instagram o lo que venga, la idea es hacer eso de forma ordenada en el EDGE para que puedan agregarse
  canales o mecanismos y que todos sigan el mismo camino, vale la pena una revisada para hacer eso mejor en el
  EDGE. el reparto del edge lo vamos a usar cuando podamos enfocarnos en el io.wapp (pronto), no lo borres,
  integralo correctamente. por como describis el funcionamiento slack y el edge me parece bien, pero charlemos por
  integrar en un mecanismo general par lo de meta y slack."*
  So: the fan-out is not deleted; Meta's way and Slack's become one general mechanism of the edge, which the
  channels to come follow; how Slack and the edge work together, as §12.10 says it, is fine by them.
- **Read for it:**
  - The edge's spec already holds the rule: "I7 — Special cases live on the IO side, never on the edge. The edge
    has one behavior and never grows; new capabilities are absorbed by IO nodes" (docs/edge-ingress-spec-v6.md §2).
    It says nothing of a fan-out.
  - The fan-out as built breaks I7 in two places: Meta's greeting (`hub.mode`, `hub.verify_token`,
    `hub.challenge`) and Meta's header (`x-hub-signature-256`) are words of the edge's code (src/bin/sy_edge.rs).
    Its verify token is kept in SY.vault under `edge_fanout_verify:<ich>` and fetched as a row's secret is.
  - A row is one of two today: a row with one owner node, whose call waits for the node's reply, opened by its
    own node (I8); and a fan-out row, the operator's alone, whose key and family the operator types (A-364's wrong
    default came from there).
  - An IO's contract already says how its channel reaches it: `called_in()` names the family
    `io.<channel>.inbound.v1` (nodes/io/skeleton/src/contract.rs), and the skeleton takes that family's messages
    on its lane for the edge's calls. A contract is given by a running node alone (`CONFIG_GET`); a connection
    package is data that SY.admin and SY.deploy read with no node running.
  - The decisions of io.wapp's design that stand (my notes of 2026-07-25; its doc is gone with the node): the edge
    passes the body as it came and the signature, each node checks it with its own secret, the edge sees no secret
    of the app; no selection by number at the edge; a node inside that checks once and hands out, as the way to
    grow.
- **What was put to the operator: a shared door, general.** A provider that gives one address for many accounts
  gets one row of the edge with a family of IO nodes behind. For any such row the edge does three things, each
  given as data in the row, with no provider's word in its code:
  1. *The greeting:* it tells the provider's verification call and gives back a value that came in it, after
     comparing a token kept in SY.vault when the row names one. Meta: a GET, in the query, where `hub.mode` is
     `subscribe`, the token `hub.verify_token`, the value `hub.challenge`. Slack: a POST, in the JSON body, where
     `type` is `url_verification`, no token, the value `challenge`.
  2. *What goes inward:* the body as it came and the headers the row names. Meta: its signature. Slack: its
     signature and its timestamp.
  3. *The answer:* 200 at once, and the call handed to the pattern of names, as the family its nodes declared.
  The data are declared on the IO's side and SY.admin builds the row from them; the operator says the channel
  and gets the address. Meta's code in the edge becomes the general one, with Meta's shape kept as a declared
  case in the edge's tests until io.wapp's node declares it.
- **Its limits, said:** a greeting whose answer needs the app's secret does not fit (neither of the two; one
  that comes is a general capability named then); a call that needs a node's answer within seconds (a button) is
  not in it; the edge still checks no signature; one Meta app's address may serve several products (WhatsApp,
  Instagram), so a row may need several families: from my knowledge, to check on Meta's pages when io.wapp opens.
- **The first choice, decided** (the operator: *"El io tiene que resolver su problema, caso (a)"*): a provider's
  particulars are declared as data on the IO's side and the edge reads them; no table of named providers inside
  the edge.
- **The second point, put to them: where on the IO's side, and who opens the door.** Read: a node's contract is
  given by a running node (`CONFIG_GET`, which SY.admin already asks of a node: `node_control_config_get`), and
  carries today how the channel reaches the node (`called_in`, its family); a connection package is data read
  with no node running; a row with one owner is asked by its own node (I8), a fan-out by the operator alone.
  - (a1) The door's data in the node's contract, beside `called_in()`. The operator asks for the channel's door
    once; SY.admin reads the contract of a node of that channel that is running and builds the row. A door is
    opened once a first node of the channel runs.
  - (a2) The door's data in the connection package. A door can be opened before any node runs; the data live
    away from the node's code, in a second place.
  - Set aside: the first node opening its family's door by itself (a public address with nobody asking for it).
  **Decided: (a1)** (the operator: *"si vamos con a1"*): the door's data live in the node's contract, and the
  operator asks for a channel's door once.
- **The shared door's details, put to them for one OK** (read for them: the edge gives its messages a life of 16
  hops by default, enough to cross hives; its body cap is 64 KiB; `externalize` answers 503 when the router did
  not take the broadcast):
  1. One door for a channel in an installation, "the Slack door": every app of that channel gives Slack or Meta
     the same address. A door for each app would narrow nothing, since the pattern goes by the nodes' names and a
     name does not say its workspace. Each node keeps what passes its own app's signature.
  2. The door's key is minted by SY.admin, never typed; it is the address's unguessable part. It is no ICH of
     identity: no node owns it, and each ED's node keeps its own ICH, its account, as today.
  3. The pattern is every node of the channel in every hive, derived from the channel by SY.admin. The broadcast
     crossing from the ingress to a worker is checked live.
  4. The family comes from the contract, never from a default (closes FINDINGS A-364).
  5. The greeting is three data of the contract: how a call says it is the greeting, which value is given back,
     and whether a token is compared. When one is, SY.admin mints it, keeps it in SY.vault as today and shows it
     once to the operator.
  6. Inward go the body exactly as it came and the headers the contract names, no other.
  7. The answer is 200 at once, or 503 when the edge could not hand the call to the router, so the provider
     sends it again.
  8. The greeting's method and POST are taken; any other is refused.
  9. In the skeleton a call gives its channel the body's exact bytes and those headers, and a door's call waits
     for no answer. A node that is called in says `connected` once its login passed and identity holds its
     channel, as today, and says when the door's last call reached it.
  10. A contract that changes (a header more in a node's new version): the operator asks for the door again, the
      row is rebuilt, the address stays. Nothing rebuilds it by itself.
  11. A door is closed by the operator, with `unexternalize` as today.
  12. Written before any code: the shared door in the edge's spec, row 11 in the skeleton's doc, and Meta's shape
      as a tested case of the edge.
  13. Out of it: a node's answer to a call, the edge checking a signature, several families behind one door.
  **Agreed** (the operator: *"coincido"*), with the next step: the shared door written into the edge's spec
  for their OK before any code.
- **Written (17:57Z):** [edge-ingress-spec-v6](../edge-ingress-spec-v6.md) §18, with a pointer at row 11 of
  the [skeleton's doc](io-skeleton-v1.md). Seven points of that text go beyond the thirteen details and are
  listed in its §18.10. Waiting for their OK of the spec.
- **OK'd (18:17Z).** The operator: *"vos y yo nos encargamos de fluxbee backend (edge incluido), fluxbee
  cloud NOE. el cambio hay que hacerlo completo, las etapas vos diras. OK a todo"*. The spec's §18 with its
  seven points and the crossing test are approved; the change is to be done whole, and its stages are mine to
  say (§12.12).
- **The crossing test, run on 8.x (18:14Z to 18:15Z, 0.1.236): 17 checks of 17.** A broadcast from the edge on
  the ingress reaches a node on the motherbee and one on worker1, through the hub; a 60 KB call crosses too
  ([edge-ingress-spec-v6](../edge-ingress-spec-v6.md) §18.9). Found on the way: FINDINGS A-567.

### 12.12 The build's stages (2026-12-30)

The operator: *"el cambio hay que hacerlo completo, las etapas vos diras"*. Each part of an IO has its details
agreed before its code; the edge's part is the spec's §18, already OK'd.

1. **The door in SY.edge and SY.admin** ([edge-ingress-spec-v6](../edge-ingress-spec-v6.md) §18): the fan-out
   made general. Its own release, gated on 8.x with throwaway receivers that answer a contract (Slack's shape and
   Meta's), and Cloud's door still answering. *LIVE in 0.1.240 (2026-12-31 01:48Z) and gated on 8.x: 69
   checks of 70, the one failed being the gate's own expectation (the spec's §18.9).*
2. **Slack as a member, checked live** (in parallel with 1): one test app that two members authorize by hand,
   over its socket, so nothing of the edge is needed. The operator's part is the app and the two accounts; each
   thing a check writes in Slack is named and asked first.
   *DONE 2026-12-31: the facts are in §12.13.*
3. **The skeleton's part:** the door's data in the contract (with the types of `fluxbee_sdk::shared_door`), the
   call's exact bytes and headers for the channel, `connected` for a channel that is called in, and the
   runtime's version in the `CONFIG_GET` answer (the door's answer names it). Its details talked first.
   **With it, how a channel's door gets asked** (FINDINGS A-570): the operator does not see Archi as the path
   (*"archi no veo porque deberia externalizar nada.. eso no lo veo como camino"*, 2026-12-31), so the catalog
   rows are not built. **Decided 2026-12-31 (*"Si (a) es mejor"*): the channel's IO node asks for its own
   channel's door when it starts**, built from its own contract, no address in its answer; how Cloud reads the
   address is decided too: in `cd_get` of the connection's deployment, added by the hive's side (*"si, la
   dirección va en cd_get"*); Cloud asks through its door as always, and no action is new.
   **Decided too (*"si, connected recién con la puerta abierta"*):** a channel that is called in says
   `connected` once its login passed, identity holds its channel and its channel's door is open; until
   the door is open, `connecting` with a `detail`, `DEGRADED`, asking again by itself; whether the
   provider calls is a datum (the door's last call), no state.
   **And the declaration (*"si, (a)"*):** the door is declared in the channel's contract, in its code,
   with the SDK's own types handed through the skeleton; `called_in` always carries its door (the
   door-less form is removed); a declaration out of bounds stops the node at its start.
   **And a call (*"si, bytes exactos y el status cuenta las verificadas"*):** the channel gets its exact
   bytes and declared headers; no reply (that path leaves the skeleton); the channel says when a call
   passed its check, and the status counts the calls that reached the node and the ones that passed.
   **And the ask (*"si, el esqueleto pide la puerta apenas corre"*):** the skeleton asks, as soon as the
   node runs and is on its router, before its login and whatever its login says; the ask names the
   channel alone; asked again by itself until a yes, and no refusal stops the node; after the yes no
   more asks in that run. Not built: noticing a door closed or lost after the yes (the next start of
   any node of the channel opens it again).
   **And SY.admin's side (*"si, el edge como las páginas y aperturas de a una"*):** the edge is the
   installation's public edge, found as a published page's is; opens and closes of doors run one at a
   time in SY.admin and an ask waits its turn; every ask gets the whole open, with no memory of "already
   open"; the node's answer is a yes or a refusal. The queue is by channel, not by workspace (one door
   for a channel in an installation, edge spec §18.2).
   **And the address (*"si, SY.deploy muestra la puerta en cd_get"*):** SY.admin gets one read, a
   channel's door (open or not, its public address), for the operator, Archi and SY.deploy; SY.deploy
   shows it in `cd_get` beside the node's status, stored nowhere. A greeting's token is left to
   io.wapp's talk: until then a door whose contract names one is opened first by the operator, and a
   node's ask for it is refused and tried again. The node says the version it runs when its contract
   is read. **Stage 3's design is whole.**
4. **The Slack node's switch:** the member's token, events by the door (Slack's signature, the event's envelope,
   "is this event my ED's", its own posts, a mention read in the text, a sweep for what it missed), the socket's
   code out; the package, SY.deploy's check and the app's definition. Its details talked first, with stage 2's
   facts. Stages 3 and 4 are one release, gated live with Slack, tokens loaded by hand.
   **Its talk, by points (2026-12-31).** Point 1, which events a node keeps (*"si queres empezar por DM
   ahora, OK, el bot de slack que no llegue"*): a DM's event is the node's when the DM is its account's
   (known from Slack's list; one never seen is asked of Slack once, with its own token, and one that is
   another ED's is remembered and dropped without a log line, counted); the envelope's authorization is
   not read; its own posts are dropped by its account's user; a program's message in its DM is delivered
   as anyone's, Slackbot's alone stays aside; everything else is set aside and counted until stage 6.
   Point 2, Slack's signature (*"si mejor (a), no cambia nada y puee tener manejo atomico de nodos"*):
   the node checks every call (both headers, the timestamp within five minutes, the signature in constant
   time); one that fails is dropped and counted, with no log line each; the app's signing secret is a
   second field of each ED's own vault entry, beside the member's token (`user_token`, `signing_secret`),
   so each node holds all it needs. Always in SY.vault, never in a config.
   Point 3, catching up with no socket (*"acepto propuesta (a)"*): the node sweeps at each start, after
   a wait at random; an event of a DM whose last reading is older than ten minutes makes it read that DM
   from its mark; a whole sweep every hour, each node at a minute of its own. A lone message lost in a
   quiet DM may wait up to an hour (the loss itself is FINDINGS A-571); one read for each DM each hour,
   against the app's one allowance in its workspace.
   Point 4, the login (*"concuerdo con recomendacion (a)"*): the credential's two fields are
   `user_token` and `signing_secret`, a wrong shape said in words; the login is `auth.test` as the member,
   whose account is the node's address and the ED's own in identity; the token's permissions are read at
   the login and the missing ones named in the refusal; the check every 15 minutes stays; an ED that had
   a bot gets another address, its connection deployed again, nothing migrated.
   Point 5, what is deleted, the definition and the package (*"si, (a) como comentas, avanti"*): out of
   the node go the socket's client and its connection loop, the app-level token, the libraries only the
   socket uses, the agent app's definition with its five steps, and the reading of "the app is gone"
   from events (a token Slack refuses is seen by the check every 15 minutes or the first call refused);
   the definition is ONE app's for a workspace: a fixed name ("Digital Executives"), no bot user, no agent
   view, no App Home, Socket Mode off, the 16 user scopes stage 2 tried (channels' and group DMs' asked
   from the start), the four `message.*` user events over HTTP, no Request URL in the node's text (whoever
   makes the app puts the address `cd_get` shows) and no redirect URL (stage 5's), and it is the list the
   login checks the token's permissions against; the status says the definition and four steps, this
   stage's way by hand (the app made once in a workspace with the connection's address; the ED's own
   Slack account authorizes it and its token is given; the Signing Secret is given; a revoked token is
   authorized again); package `chat-slack` 2 takes 1's place (title "Slack, as
   a member of the workspace", fields `user_token` and `signing_secret`, the node's role `member`); a
   connection package's `reports_connection` stays as it is (FINDINGS A-572).
   Point 6, the gate (*"si, vamos con el gate con dos ED"*): two EDs with a Slack account each, a scripted
   person, live with Slack. **Stage 4's design is whole: §12.14.**
5. **An ED's authorization of the app: Cloud's work** (decided 2026-12-31: *"si, la autorización queda en
   Cloud"*). What was planned here (the return of Slack's OAuth at the edge, the app's secret and the
   exchange inside Fluxbee) is not built. Cloud makes the app once in a workspace from the definition the
   node's status says, with the door's address `cd_get` shows as its events' Request URL and a page of its
   own as the redirect; it takes Slack's return, trades the code with the app's client secret, checks which
   account authorized, and writes `{user_token, signing_secret}` under the ED's key with the action it uses
   for a mailbox's password (`docs/io-cloud-api.md`, "An ED's connections"). Fluxbee's part is the
   definition, the door's address, the connection's state with the missing permissions named, and the doc.
   One app for a workspace stays. A page on the Slack node for Cloud's side is owed.
6. **Channels and threads** (§12.1 to §12.5): its two open points (the cost of following a thread; the order and
   the gate, with A-566).
   **The operator's scope rule (2026-12-31):** the node starts with DMs, and it is not done until
   channels and the messaging people use in Slack to talk to each other are in (*"el nodo no queda lista
   hasta terminar lo demas ... se cierra con este scope"*). Slackbot's notices never reach the ED
   (*"bot de slack NO"*); what else stays out is seen in detail with this stage.

### 12.13 Stage 2's facts: Slack as a member on one shared app, live (2026-12-31)

One test app that is not distributed, made by the workspace's owner from a definition with 16 user scopes, no
bot user, the four `message.*` user events and Socket Mode. Two member accounts of the test workspace ("A" and
"B") authorized it by hand. The check tool is outside the repo; it shows no id, token or text. Reads first
(05:26Z), then three steps that write, each OK'd by the operator (05:33Z to 05:36Z).

| What | Result |
|---|---|
| A second member authorizes the same app | **Yes.** Each by the plain flow (`oauth/v2/authorize` with `user_scope` alone, `oauth.v2.access`), each got a user token with the 16 scopes; no bot token; no approval asked of the owner. Authorizing twice as one account gives a working token again. |
| The events of several authorizations over one socket | **They come.** A line each member wrote to its own notes (seen by that member alone) arrived, each naming its own member. |
| An event both members see | **Sent once.** Six events, each delivered once, no retry. |
| Which authorization the envelope names | **One of those that see it, and not a fixed one:** A for both lines of the DM between A and B (the second written by B), B for both lines in the channel (the first written by A). `apps.event.authorizations.list` gave both for each. |
| Its own posts | The event of a member's own line arrives with that member as its writer. |
| A mention | No event of its own: it is in the text (`<@id>`) of the channel's `message` event. |
| Writing first | `conversations.open` with the other member, then `chat.postMessage`: accepted; the DM is in both members' lists. (Slack said the DM was already open, so "a DM that never existed" is not shown by this.) |
| Markdown in a post | `chat.postMessage` with `markdown_text` as a member: accepted, kept as blocks. |
| The reaction | `reactions.add` as a member: accepted (no event: the app subscribes to none). |
| Listing its DMs and channels | `users.conversations` as each member: its DMs, no group DM, its two channels. |
| Finding a member by email | `users.lookupByEmail` as each member: found, a full member. |
| One member revokes (`auth.revoke` as B, 05:41Z) | **B's token alone dies** (`token_revoked` on every call). A's token goes on (who it is, its lists, finding B), and the app's socket connects as before. No event came: the app subscribes to none for it (`tokens_revoked` exists). |

**What it says for the node's switch (stage 4), to talk there:**

- **A node cannot tell "this event is my ED's" from the envelope's authorization:** it names one account, and
  the other account that sees the event is not named. Each node decides from the event itself (a DM that is one
  of its account's, a channel its account is in), or asks `apps.event.authorizations.list` (one call for each
  event at each node, against one allowance shared by every ED of the app: 600 a minute).
- **Every node gets every event** of the workspace's app from the edge, its own account's posts included: "not
  mine" and "my own post" are the common cases, to drop early and without a log line each.
- **One event, several EDs:** a line in a channel two EDs are in is one event that both nodes keep, each for
  its ED. That is the shared door's shape (one broadcast, each node keeps what is its own).

**Not tried, said as it is:** whether an event both saw still comes once B is revoked (no line was written
after it); group DMs (they need a third member); the same over HTTP through the edge's door instead of the socket (stage 4's
gate); the app removed or its installer gone.

### 12.14 Stage 4: the node as a member behind the shared door (agreed 2026-12-31, built for 0.1.241)

Six points, each put with what was read in the code and OK'd by the operator (logbook 2026-12-31). It stands
on the skeleton's part (`docs/io/io-skeleton-v1.md` row 11, `docs/edge-ingress-spec-v6.md` §18.12) and goes
out with it in one release, 0.1.241. The six points are the design as agreed; "As built", after them, says
where the code went beside a point or beyond it. The node's README says what runs, item by item.

**The contract.** The channel is called in. Its door is declared in its code: the greeting Slack sends when
the address is saved in the app (answered by the edge), the two headers a call is checked with
(`x-slack-signature`, `x-slack-request-timestamp`), no token. The skeleton asks for the door; the node never
holds its address.

**1. Which events a node keeps.** Every node of the channel gets every call of every workspace's app.

- A DM's message is the node's when the DM is its account's. The node knows its DMs from Slack's list; one it
  never saw is asked of Slack once, with its own token; one that is another account's is remembered and
  dropped with no call and no log line, counted in the status.
- The envelope's authorization is not read: it names one of the accounts that see the event, and not a fixed
  one (§12.13).
- Its own posts are dropped by its account's user.
- A program's message in its DM is delivered as anyone's: the two places that set a program aside go
  (§12.5's rule: an IO never decides the flow). Slackbot's DM alone stays aside: Slack's own notices to the
  account never reach the ED.
- Everything else (channels, group DMs, edits, deletions) is set aside and counted until stage 6. The node
  is not done before stage 6 (the operator's scope rule, §12.12).

**2. The signature.** The node checks every call: both headers present, the timestamp within five minutes
of the hive's clock, the HMAC-SHA256 of `v0:<timestamp>:<body>` with the app's signing secret equal to
`v0=<hex>`, compared in constant time, over the body's exact bytes. A call that fails is dropped and counted,
with no log line each: with two workspaces behind one door it is the common case. The status counts the calls
that reached the node and those that passed, so "they come and none passes" shows a wrong secret or a clock
off. The signing secret is the app's, one for a workspace; in this stage it is a second field of each ED's
own vault entry, beside its token, loaded by hand. Its one home is stage 5's talk. It lives in SY.vault and
nowhere else.

**3. Catching up, with no socket.** A call can be lost past the edge with nobody told (FINDINGS A-571).

- At each start the node sweeps as it does today (its account's DMs listed, each read from its mark), after
  a wait at random, so the nodes of a workspace do not start together.
- While it runs, an event of a DM whose last reading is older than ten minutes makes the node read that DM
  from its mark: what was lost in a conversation that goes on comes in with the next message, in order.
- A whole sweep every hour, each node at a minute of its own: it finds the lone message lost in a quiet DM,
  which may wait up to an hour.
- The cost is one history read for each DM each hour, against the app's one allowance in its workspace
  (§12.9). At some 2,000 DMs it would be two thirds of it and the way would have to change (the edge
  numbering a door's calls, A-571: not designed).

**4. The credential and the login.**

- The vault entry's two fields: `user_token` (the member's, `xoxp-`) and `signing_secret`. A wrong shape
  is said in words before Slack is asked. A missing field was agreed as `waiting_credential`; as built it
  reads `auth_failed` naming the field (below).
- The login is `auth.test` as the member. It gives the workspace and the account, which is the node's
  address (`<workspace>/<account>`) and the ED's own in identity. No socket and no app-level token.
- At the login the node reads the token's permissions and refuses a token short of them, naming the missing
  ones, before it tells its address. The list is the definition's own.
- The check every 15 minutes stays: a revocation or a deactivated account sends nothing by the door.
  From 0.1.242 the same check also runs at once when Slack refuses the token in any other call of the
  node's, so a refused token is said by the first call refused (A-575).
- A refused login waits for a new credential.
- An ED that had a bot gets another address: its connection is removed and deployed again, nothing migrated.

**5. What goes, the definition, the setup, the package.**

- Out of the node: the socket's client and its connection loop, the call that opens it, the app-level token,
  the libraries only the socket uses, the agent app's definition with its five steps, the reading of "the app
  is gone" from events.
- The definition is ONE app's for a workspace: a fixed name ("Digital Executives") and no ED's name; no bot
  user, no agent view, no App Home; Socket Mode off; the 16 user scopes of §12.13, those of channels and
  group DMs asked from the start so nobody authorizes twice when stage 6 comes; the four `message.*` user
  events over HTTP; no Request URL in the node's text (whoever makes the app puts the address `cd_get`
  shows) and no redirect URL (stage 5's).
- The setup the status says while the credential is missing or refused: the definition and four steps, this
  stage's way by hand. The app is made once in a workspace, with the connection's address as its events'
  Request URL, and an app the workspace has is used as it is; the ED's own Slack account authorizes it and
  its user token is given as `user_token`; the app's Signing Secret is given as `signing_secret`; a token
  revoked or an account deactivated is authorized again. The authorization by itself is Cloud's work
  (§12.12, item 5), which follows the same steps.
- The package: `chat-slack` 2 takes 1's place (the title "Slack, as a member of the workspace", the fields
  `user_token` and `signing_secret`, the node's role `member`).
- A connection package's `reports_connection` stays as it is for now (FINDINGS A-572).
- SY.deploy's check of a connection needs no change.

**6. The gate, live with Slack.**

- Two EDs of tenant pruebas with a Slack account each (Laura Gate on "Slack Test 2", Tania Acuerdo on
  "Slack Test 3"); the person who writes is "Slack Test", scripted. The test app is switched by the
  operator's hand from Socket Mode to the door's address, after the release is installed.
- Proven live: the door asked at a node's start, its address in `cd_get`, Slack accepting it; a DM to each
  ED (both nodes get the call and check it, one takes it, the other drops it); the ED as a member (Markdown,
  the reaction, a file each way, a long message, writing first); a false signature and an old call; a token
  short of permissions; a message written while the node is stopped; one hourly sweep seen to run, with its
  cost; a revocation seen within 15 minutes; 20 throwaway nodes of a test channel asking for a door at once,
  timed; each leg's time.
- Proven in CI alone, with the clock injected: a DM read again past ten minutes, and a lost message taken by
  it or by the hourly sweep. Nothing loses one call on purpose for a running node without disturbing 8.x
  (closing a door changes its address).
- Not in it: group DMs and channels (stage 6), the authorization by itself (stage 5), the app removed from
  its workspace, Slack's own retries.

**As built (0.1.241, the release's part 4).** Where the code went beside a point or beyond it:

- **Point 1, whose DM.** A DM is the account's when Slack listed it in a reading of the account's DMs, when
  the node's store keeps it (a message taken, a DM the ED opened), or when Slack says so to the one ask
  (`conversations.info`). Another account's is kept in a table of the node's store, and in memory while the
  store cannot be opened. A message of a DM never met, while Slack cannot be asked (unreachable, a wait, a
  token refused), goes back to the worker after the wait; when Slack answers with any other error it is left
  with a warning, and the next reading of the account's DMs takes it if the DM is one of them.
- **Point 1, programs.** A program's message that names its account is taken as anyone's, Slack's
  `bot_message` kind included. One that names no account (an old integration's) is left: there is nobody to
  tell the ED of, or to answer. A deactivated account's is still left, and the ED's search of a member by
  their email still finds no program's account.
- **Point 2, the count.** The node counts no failed call of its own: the skeleton's status says how many
  calls reached the node and how many passed its check.
- **Point 3, the wait and the minute.** No random source: one number of sixty comes from the node's address
  in Slack (a hash), the same at every start and different between the nodes of a workspace. It is the
  seconds the node waits at a start and its minute of each hour. An hourly reading that would come within
  ten minutes of the one before waits an hour more.
- **Point 3, from where a DM with no mark is read.** "Up to when the node listened", noted every 30 seconds
  while the socket was up, is gone: behind a door a node that runs is not a node that hears. The node keeps
  when its last whole reading of its DMs began, written once each DM of that reading was read with none
  waiting to be read again, and reads a DM with no mark from there, less two minutes for the clocks. A node
  made anew notes its first login as that time at once, so a restart before its first whole reading loses
  nothing written since.
- **Point 4, a credential that lacks a field** reads `auth_failed`, naming the field: `waiting_credential`
  is the skeleton's word for a vault key with no value at all. And an `auth.test` answer that says nothing
  of the token's permissions refuses nothing: a warning in the log, and a missing permission is then said by
  the first call that needs it.
- **Point 4, nothing migrated.** The store's shape changed: the file a node kept as a bot is emptied at its
  first start as a member.
- **The status** (`extensions.channel`): `workspace`, `checked_ms_ago`, `events_set_aside`,
  `events_of_other_accounts`, `conversations`, `read_again`, and from 0.1.242 `read_whole_ms_ago` (how long
  ago the process last ended a whole reading of the account's DMs; A-576). No Slack id.

**Checked live, read-only (2026-12-31 17:19Z, as two test members):** a member asked for a DM of another
account gets `channel_not_found` from `conversations.info` and from `conversations.history` (seven of seven),
and for its own DM the conversation with its other user; `auth.test` as a member carries the token's
permissions in `x-oauth-scopes` (the definition's 16 and `identify`, which Slack adds); a member's list of
DMs holds a DM for the members who joined, with Slack's notice in it, so a whole sweep's cost follows the
workspace's size (FINDINGS A-573), and those notices are no message the node takes.

**Not checked live when this was written:** a file uploaded as a member; Slack's verification of the door's
address; events over HTTP through the door. All three were checked live in the release's gate (§12.15).

### 12.15 Stage 4's gate, live: the facts (2026-12-31 to 2027-01-01)

Release 0.1.241 on 8.x, two EDs of tenant pruebas as members of the test workspace behind one door and one
app. The record is in `lab/logbook/2026-12-31.md` and `lab/logbook/2027-01-01.md`; what it leaves for the design:

- **Proven live, as point 6 listed:** the door asked at a node's start and its address in `cd_get`; Slack taking
  the address and calling it; a DM to each ED, both nodes checking the call and one taking it; Markdown and the
  reaction; a file each way; writing first; a false signature and an old call; a token short of permissions; a
  message written while the node is stopped; the hourly reading on both nodes with its cost; a revocation seen
  at the 15-minute check and healed by a new token; 20 nodes asking for a door at once.
- **Not seen live:** an answer over 12,000 bytes in parts. The ED's turn failed on its model's output cap
  before any text went out (A-574), so the cut of a long answer stays proven by the node's tests.
- **Slack's own facts, new:**
  - A text of 14,624 characters written by the Web API arrives as **four messages** of about 4,000 characters
    with the same second. The skeleton's silence wait gathers them: the ED got one message of four parts.
  - A message a member writes through the app carries `bot_id` and `app_id`, though Slack shows it as the
    member's. Stage 6 must not take `bot_id` for a program.
  - An account that authorizes the same app again gets the same token.
  - An app's socket answers `hello` to its app-level token whether or not Socket Mode delivers its events:
    a `hello` proves nothing. Only an event seen on the socket, or a call at the door, tells where Slack sends.
  - Only the ED's account authorizes the app. The person who writes needs no authorization: Slack sends the
    DM's event on behalf of the ED's account.
- **Times:** Slack's call at the edge about 1 s after the message; the reaction within 4.4 s; the message to the
  ED 10 s after the call (`SILENCE_DEFAULT_S`); the ED's turn 1.6 s; the answer in Slack 12 s after the message.
  A new credential is taken in one to two seconds; a node's reading at its start runs 20 to 42 s after its
  login (its own delay).
- **When Slack does not call the door** the node reads `connected` with no call passed, and the ED still
  answers from the readings at a start and each hour: the gate saw two such messages come in. The status
  did not say when the DMs were last read whole (A-576): from 0.1.242 it does, in `read_whole_ms_ago`.
- **As built against what was agreed:** in 0.1.241 a call Slack refuses for the token did not turn the
  connection to `auth_failed`; the 15-minute check alone did (A-575). From 0.1.242 a refused call has the node
  ask `auth.test` at once, and its verdict is the connection's.
- **0.1.242, checked live (2027-01-02 00:17Z to 00:19Z):** a spare token of the account, revoked right after
  the node's login with it, read `auth_failed` 23 s after the revocation (899 s in 0.1.241), at the node's first
  refused call (its reading at the start, 20 s after the login), with the periodic check's words; the good token
  back healed it in 1.9 s. `read_whole_ms_ago` is null after a start and a number once the reading at the start
  ended (29 s to 47 s after the login, on the two nodes).
- **The lab's lesson:** two test apps had one name, and the accounts authorized one while the operator set up
  the other. An authorization is checked by the `app_id` of Slack's answer, and the app's pages are named by
  their App ID before any hand step is asked.

### 12.16 Stage 6: channels, threads and group DMs (the talk, from 2027-01-02)

The operator opened it with 0.1.242's close (*"segui resolviendo los problemas que quedan y despues vamos por
etpa 6"*). Chat only; a point at a time; nothing is built until each part's details are OK'd.

**Where it starts.** What was decided for channels was decided for the agent app, and the ED is a member since
0.1.241:

- **Kept:** §2 item 7 (in a channel a Slack thread is one conversation; the ED follows its threads with no
  mention; the node keeps which threads are the ED's; a mention in a thread that began without the ED brings what
  came before), item 9 as §12.5 left it (an invitation is enough; the head of the text says who reads it), §12.3
  (the frontdesk asks in the thread), §12.4 (in a thread others read, the turn shows whole that thread's cases
  alone), and §12.5's rule for every IO (every message of a conversation the ED is in is delivered, whoever wrote
  it; whether the ED answers is the ED's).
- **What the member changes:** Slack sends a member every message of every channel its account is in (live,
  2026-12-15 and §12.13), a mention is read in the text (no event of its own), and the node as built sets aside
  and counts everything that is not in a DM (`event.rs`, read 2027-01-02).
- **The points, from the outside in:** (1) what reaches the ED of a channel; (2) group DMs; (3) how much of what
  came before goes with a first mention, and its cost; (4) the ED writes first to a channel (FINDINGS A-566);
  (5) what stays out; (6) the build's order and its gate.

**Point 1, what reaches the ED of a channel. Decided 2027-01-02.** Put with an example (a channel with an ED and
two people, 60 messages in a day, 3 of them naming the ED): (a) the mentions and the ED's threads reach it, the
rest of the channel does not; (b) the whole channel reaches it, as it does a person, and it decides on each (up to
60 turns of the model a day in that channel, most of them to answer nothing). The operator: *"si, le llegan las
menciones y sus hilos, sigamos (a)"*.

- A message of a channel reaches the ED when it names the ED (its account's mention in the text) or is in a
  thread of the ED's: one where it was named or where it wrote.
- The rest of the channel does not reach it. That cuts no conversation of the ED's: in the ones it is in, it gets
  every message and decides. §12.2's first line stands, now for a member.

**Point 2, group DMs. Decided 2027-01-02.** Put with an example (a person opens a group DM with another person
and an ED; three messages, two of them saying the ED's name with no Slack mention, as people write there): (a) a
group DM is a DM with several people, every message reaches the ED; (b) as a channel, only what names the ED with
a mention, which in the example is nothing. The operator: *"si, en un DM de grupo le llegan todos, sigamos"*.

- Every message of a group DM the ED's account is in reaches the ED, whoever wrote it, with the head saying who
  is in it and who writes; the ED decides on each (`no_answer`).
- The whole group DM is one conversation, answered in its main flow, as a DM is (§2 item 7's rule for a DM). In
  the skeleton that is the kind `Channel` (a conversation as one thread), the one the mail node uses for a mail's
  thread. (Corrected 2027-01-02: this said no IO used it; the kind no IO uses yet is `Thread`, a thread inside a
  conversation, which a channel's thread will be.)
- Carried from what is decided: two EDs in one group DM read each other (§12.5); a group DM is read by others,
  so the turn shows whole that conversation's cases alone (§12.4).
- Never tried live: a group DM needs three accounts, and the test workspace has them now.

**Point 3, what the ED reads of what came before at a first mention. Decided 2027-01-02.** Two cases, put
together. In a thread that was already going, §2 item 7 decided that the node gives what came before and left the
limit to the build: put as the thread's first message and the last 20 before the mention (20 is cognition's
window and a pass's, `COGNITION_RECENT_TURNS`, `PASS_TURNS_MAX`). At a channel's top level, not talked before,
with an example (two lines of two people on an order and a date, then a third that names the ED and says neither):
(a) the last 10 top-level messages of the channel before the mention go with it; (b) nothing goes, and the ED has
to ask. The operator: *"tenemos que pasarla la info (a)"*. My reading, mine: (a) for the top level, and the
thread's limit as put, which they did not object to.

- **A first mention in a thread already going:** the thread's first message and its last 20 before the mention,
  each with who wrote it and when; when there were more, a line says how many were left out.
- **A mention at a channel's top level:** the last 10 top-level messages of the channel before it, each with who
  wrote it and when. The mention opens the ED's thread at that message, as §2 item 7 says.
- **Where it goes:** in the head of the message the ED reads, once, at that first turn; what is written in the
  thread after it arrives message by message. The head is the node's own text at the start of what it hands
  over, as the mail node writes a mail's (`nodes/io/io-email-imap/src/arrival.rs`: `From`, `Date`, `Subject`,
  `To`): nothing of the skeleton is needed for it. (Corrected 2027-01-02: this said the skeleton lacked a head
  and that it was this stage's work.)
- **Cost:** one reading of Slack for each first mention (`conversations.replies` or `conversations.history`),
  against the app's allowance in its workspace, shared by its EDs (over 50 a minute for an app that lives where
  it was made, §3).
- **Not a decision of the talk, brought with the build's details:** how often the node reads the ED's threads
  again for what the door did not bring.

**Point 4, the ED writes first to a channel (FINDINGS A-566). Decided 2027-01-02.** Put with an example (a person
asks the ED by DM: "tell #ventas that order 412 leaves on Monday") and three ways for the ED to know its
channels: (a) nothing is listed in its turns: it names the channel as it was told, and a name that matches none
is refused with the channels its account is in; (b) its channels are listed in every turn, in the line where it
already reads its media; (c) writing first to a channel stays out of stage 6. The operator: *"si, publica en un
canal por su nombre, sigamos"*: (a), as stage 6's last part.

- **What the ED does:** its write-first tool takes, besides a person and an address, a place of the medium by
  its name. The node finds the name among the channels the ED's account is in and posts at the channel's top
  level, as the ED.
- **The post's thread is the ED's:** what is answered in it reaches the ED with no mention (point 1), and whoever
  answers enters by the writer's door, as in any thread of the ED's.
- **A channel the account is not in:** refused, with the channels it is in; the ED says so to whoever asked (an
  invitation is enough, §2; the ED does not join by itself).
- **The case:** the post is one more conversation of the case it was written from, a conversation with no person
  (`case_conversations.person_ilk` is nullable already, read 2027-01-02); the case's people are the ones it had.
- **No list of channels in a turn:** no tokens in every turn and one reading of Slack only when the ED posts
  (the operator's rule: a fact travels with what is done, no new section of the prompt).
- **What it takes (read in the code 2027-01-02):** the skeleton opens a conversation in three ways and the three
  name a person (`OpenTo::Person`, `Sought`, `Address`): a fourth, a place of the medium by its name, general for
  every medium that has places, refused by one that has none; in the Slack node, the lookup, the post and the
  thread followed; in the AI SDK, `case_write`'s third kind of destination, with its card rewritten shorter (it
  is at 1,020 of its 1,024 characters).
- **Left for the build's details:** the word for a place in the tool (`channel` there already means the medium);
  how the name is matched (the `#`, letter case, a private channel).
- **Left for point 5:** writing first to a group DM, one that exists or a new one.

**Point 5, what stays out of stage 6. Decided 2027-01-02.** Put as two lists: what was decided before and holds
for channels and group DMs as it does for a DM, and five things proposed to stay out, with the two a person would
notice named (a reaction as an answer, a group DM started by the ED). The operator: *"si, quedan afuera con los
dos pendientes anotados, sigamos"*.

- **Decided before, kept:** edited and deleted messages are not taken, the ED keeps what it read (§9 part 3,
  detail 9); a channel the account was not invited to is out, and the ED does not join by itself (the app asks
  for no permission to join); Slackbot's notices never reach the ED; a file in a thread is in, by §11's
  mechanism.
- **Out, 1: the ED writing first to a group DM,** one that exists or a new one. In a group DM the ED answers.
  FINDINGS A-578.
- **Out, 2: `@channel`, `@here` and a user group's mention do not name the ED.** Only its own account's mention
  does (point 1); otherwise each of them would wake every ED of the channel, a model turn each.
- **Out, 3: people's reactions.** The app holds `reactions:write` alone and asks for no reaction event; reading
  them changes the app's definition, and every ED already connected would authorize again. FINDINGS A-577.
- **Out, 4: a channel shared with another workspace (Slack Connect), the whole channel.** §12.2 left out "people
  of another workspace"; the whole channel is out so that the ED never reads a thread with holes (ours seen,
  theirs not). How the node knows a channel is shared is a detail of the build.
- **Out, 5: what is no written conversation** (huddles, canvases, lists, reminders, scheduled messages, pins),
  and the ED editing or deleting what it wrote, making channels or inviting people.
- **What the node does with what is out:** it sets it aside and counts it in its status, as today.

**Point 6, the build's order and its gate. Decided 2027-01-02.** Put as three parts, each its release with its
live gate, from the simplest to the most complex, against the alternative of channels first (what matters most
would come a release earlier, with the largest part first and the shared pieces untried). The operator: *"si,
vamos con ese orden, arrancá con los DMs de grupo"*.

1. **Part 1, group DMs (release 0.1.243).** The Slack node takes a group DM's messages, writes the head (who is
   in it, who writes), answers in the main flow and reads group DMs in its whole reading. On the ED's side, a
   conversation others read shows whole its own cases alone (§12.4, decided 2026-12-30, not built): a general
   fact of the skeleton ("others read this conversation"), of use to mail after. Gate: a group DM of "Slack
   Test" and the two EDs, the first time two EDs read each other by Slack (measured: no back and forth); and the
   check still owed of an answer over 12,000 bytes in parts.
2. **Part 2, channels (release 0.1.244), the largest.** The mention read in the text, the ED's threads kept in
   the node's store, what came before in the head (point 3), the answer inside the thread, the reading of its
   threads again, a channel shared with another workspace set aside. Gate, in the test channel: a mention at the
   top level and in a thread already going; a follow-up in the thread with no mention; what must not arrive (no
   mention, `@channel`); a stranger through the frontdesk inside the thread; two EDs in one thread; a private
   channel.
3. **Part 3, the ED posts in a channel (release 0.1.245, A-566).** The skeleton's fourth way to open, the
   node's lookup and post, the tool's third destination with its card rewritten. Gate: asked by DM to post; a
   wrong channel name; an answer in the post's thread.

- **Method:** each part's details are put and OK'd before its code; every step of a gate that writes in Slack
  is asked first. Part 2 needs a disposable token: a test account authorizes the first test app again.
- **The talk's six points are decided:** stage 6 is designed; nothing of it is built.

### 12.17 Stage 6, part 1: group DMs. Its eleven details, OK'd 2027-01-02

The operator: *"si, arrancá el código de la parte 1 con los once detalles"*. Release 0.1.243.

**The Slack node (what is Slack's own):**

1. **What it takes:** a group DM's messages, by the reading a DM's take (text, files, a program's); no edit, no
   deletion, nothing of its own.
2. **Whose it is:** the door brings the event once to every node of the workspace; each asks Slack once whether
   its account is in that conversation (`conversations.info` with the member's token, a DM's own call) and
   notes for good the ones that are not its own.
3. **The conversation:** the whole group DM is one thread for all its writers, as a mail with several people
   (the skeleton's kind `Channel`). The answer goes by the DM's way, unchanged: the main flow, in parts when
   long, with its files.
4. **Who writes:** each person by the writer's door, as in a DM. Another ED's account is that ED: identity holds
   each ED's Slack address as an identifier of its ILK in the installation's scope (read in the code).
5. **What was missed:** group DMs are in the reading at a start and each hour; one reading more for each group
   DM an hour.
6. **The store changes shape:** the file is emptied at the node's first start on the version, as in 0.1.241;
   nothing is carried over.
7. **The status** gains `group_dms`, how many group DMs the node follows; Cloud's doc takes it with the
   release.

**The skeleton (general, for every IO):**

8. **A fact of a conversation: who else reads it.** The channel says how many and up to 10 names as its medium
   shows them, never an address; it travels in the message's metadata. The mail node does not say it in this
   part: mail's behaviour does not change.
9. **The head is the skeleton's, once for a window.** The message a turn answers comes with no line of who wrote
   it (a mail names them in its own text); in a conversation of several it is needed. One fixed line at the
   start of the window's text, made of the facts: `[Ana Pérez writes. Others in this conversation: Pedro Gómez,
   Tania Acuerdo.]`. Against the node writing it on every message, which a writer's three messages in a row
   would repeat.
10. **"Who writes is another agent" when identity says so.** The skeleton reads the writer's ILK in identity's
    shared memory and dropped its type; the sender's kind said `agent` only when the medium's node marked it.
    With it, an ED that reads another ED in a group DM reads the true fact in the line that exists (A-549), and
    no text is added; it serves mail too. Put to the operator as touching what an ED knows of another ED (a
    fact, not a rule); OK'd.

**The ED's side (the AI SDK):**

11. **The cases a turn reads** (§12.4, decided 2026-12-30): in a conversation others read, that conversation's
    cases alone are shown whole; the writer's other open cases go to the map, a line each. No new fixed text.

**The gate, live:** a group DM of "Slack Test" and the two EDs; how many turns each ED spends when they read
each other is measured, and a back and forth is reported as a finding, never mended with rules. Every step that
writes in Slack is asked first. Three commits, a CI each: the skeleton, the AI SDK, the Slack node.

**As built (2027-01-02, branch `coa/slack-group-dms`, on `daily_onworking_coa` since `b6f4e317`).** Four
commits, named here by their ids on the working branch:

- **The skeleton** (`d122803d`, details 8 and 9): `Arrival::read_by(count, names)` and the type `Others` (up to
  10 names on one line each, 80 characters, a count never under the names kept); a window keeps the last its
  arrivals said; `Window::text()` starts with the head when others read, `[<writer> writes. Others in this
  conversation: <names>.]`, with "and N more" past the names and "N other people read this conversation" with
  no name; the message carries `conversation.others` (`count`, `names`). A conversation nobody else reads says
  nothing: mail and a DM are as before.
- **The AI SDK** (`44fa07d9`, and `338b3d92` for a Clippy line of its test; detail 11):
  `CapabilityConversation::others_read`, read from `conversation.others`, so a task's due turn reads it too;
  `cases_turn_block` then shows whole that conversation's cases alone, and the writer's other open cases are
  lines of the map, marked as the person writing's.
- **The Slack node** (`aac256f2`, details 1 to 7): an event of `channel_type` `mpim` is a piece that says it is
  a group DM's; whose it is by `conversations.info`, as a DM; the arrival is of the conversation kind
  `channel`, its id the group DM, answered by the kind `dm`; who else reads it from `conversations.members`
  (kept an hour in memory) and `users.info`, the writer and the node's own account left out, a deactivated
  account not counted; the readings list `types=im,mpim`; `slack.db` is of shape 3 (`dms.is_group`; a group DM
  has no writer of its own, and the word of a window of one names the group DM by its conversation); the status
  gains `group_dms`, and `conversations` counts DMs and group DMs.

Choices of the build inside the details, each reported to the operator: `conversations` stays the count of every
conversation kept, `group_dms` the group DMs among them; who is in a group DM is asked of Slack once an hour at
most; a group DM's message waits while Slack cannot be asked who is in it, and is left alone when Slack answers
and does not say (as a message whose writer Slack does not say).

Read live before the build (read-only, the three test accounts): `users.conversations` with `types=im,mpim`
answers with the permissions the app holds; the test workspace holds no group DM yet, so a group DM's entry
(`is_mpim`) and `conversations.members` are checked by the gate.

**Detail 10 was NOT built: its mechanism as put does nothing (found in the code while building).** The line an
ED reads (A-549, `exchange_prompt_block` in the AI node) says "another agent" between EDs inside Fluxbee, or
when a recent turn's writer kind is `agent`. That kind is SY.cognition's, which takes it from identity's facts
(`fluxbee_sdk::message_writer::IlkFacts::kind()`): an ILK of type `human` is a `person`, and a Digital
Executive's ILK is a `human` marked `virtual`. So an ED that writes through a medium (Slack, mail) reads as a
person there, and the skeleton's `sender.kind` feeds nothing of that line (the AI side reads it for a journal
hint alone). Two more facts: the line shows only with a pace fact (from the ED's fifth answer in a run), and
the AI node already tells an ED in identity's directory for its structure (`org_chart.rs`: `is_ed:
ilk.is_virtual`). Where the OK'd behaviour belongs, if built: the AI node's own line, asking identity's
directory whether who writes now is a Digital Executive. Put to the operator before any code: it is the ED's
side (A-557's area), and not the mechanism that was OK'd.

**Detail 10 decided (2027-01-02 02:37Z): built where it belongs.** The operator: *"Si, hacelo ahora donde va,
(a)"*. The AI node's own line (A-549) asks identity's directory whether who writes now is a Digital Executive;
no text is added, and it serves every medium. It rides release 0.1.243.

**Detail 10 as built (2027-01-02).** In the AI SDK, `OrgChartSource::is_digital_executive` reads identity's
list of the node's hive: a Digital Executive is a person's record marked virtual, of any tenant, with a position
in a legal entity or with none. In the AI node, `written_by_an_ed` asks it for who writes now, only for a
message the node may leave unanswered and that is not already another ED's by the inner way, and its answer is
one more source of the fact `exchange_prompt_block` already had (`another_agent_writes`): the line's last
sentence reads "Who writes to you now is another agent, not a person." No text was added and no rule. While
identity cannot be read the node logs a WARN and the line says what the recent turns say. Not changed: the line
is shown from the agent's fifth answer in a run, as before, and SY.cognition still names a virtual person's
turns a person's.

