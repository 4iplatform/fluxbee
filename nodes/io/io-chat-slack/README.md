# io-chat-slack: io.chat.slack

An ED as a member of a Slack workspace, behind the channel's shared door, on the IO skeleton. The
design is [docs/io/io-slack-v1.md](../../../docs/io/io-slack-v1.md) (the switch to a member:
§12.12 to §12.14); the skeleton's spec is
[docs/io/io-skeleton-v1.md](../../../docs/io/io-skeleton-v1.md); the door is
[docs/edge-ingress-spec-v6.md](../../../docs/edge-ingress-spec-v6.md) §18.

**Stage 4 of the switch** (io-slack-v1 §12.14): one Slack app serves a workspace, each ED of it is
a member whose own Slack account authorized the app, and one node runs for each ED. The node takes
the messages of the DMs of its account and writes the ED's answers there; the ED may write first
in a DM (io-slack-v1 §10). **Stage 6, part 1** (io-slack-v1 §12.16, §12.17): the group DMs its
account is in are taken too. Channels and threads come with stage 6's next parts: until then every
such event is set aside and counted, and **the node is not complete**. An edit or a deletion is
never taken (§12.16, point 5).

## Its contract

- the channel `slack`, the type in identity of its ICH and of a Slack identifier; its config under
  `slack`;
- no field to fill in;
- one credential, `auth`, of resource type `slack`: `{user_token, signing_secret}`, both in the
  vault entry of the ED's connection. `user_token` is the token Slack gives the ED's own Slack
  account when it authorizes the workspace's app (`xoxp-`); `signing_secret` is the app's Signing
  Secret, the same for every ED of the workspace;
- it is called in: Slack calls the channel's shared door on SY.edge, which the skeleton asks for
  at the node's start. Its door, declared in the node's code: Slack's greeting when the address is
  saved in the app (`url_verification`, answered by SY.edge with its `challenge`), the two headers
  a call's signature is checked with, and no token to compare;
- its messages arrive in pieces;
- it finds its people by one more type of identifier, `email` (io-skeleton-v1-stage-2 §4): a member
  of its workspace the node has no address of.

Its package is `chat-slack` 2 (packaging/solutions/chat-slack), of the family `chat`, with no
address: the node learns it once logged in.

## What it does

1. **What a person or Fluxbee Cloud has to do** is in the skeleton's status while the vault entry
   holds no credential or the node refused it, in `extensions.connection.setup`: the definition of
   the workspace's app (`manifest`) and the steps (`steps`), the same for every ED of a workspace.
   Making the app, its authorization by the ED's account and loading the credential are Fluxbee
   Cloud's (docs/io-cloud-api.md); the door's address the app calls is in `cd_get`.
2. **The login:** it checks the two fields' shape (a bot's token or an app-level token given as
   `user_token` is said so, by its kind and never by its value), then calls `auth.test` with the
   member's token: who the account is in its workspace, and which permissions the token holds
   (`x-oauth-scopes`). A token short of the definition's permissions is refused, naming the ones
   it lacks. A credential that lacks a field or is refused reads `auth_failed`, with why. Its
   address, `<team>/<account>`, is told to the skeleton, which writes the account on the ED as one
   more ICH, its id made from that address, and the address as the ED's own identifier of type
   `slack` (io-skeleton-v1 §4, row 10).
3. **Slack's calls:** SY.edge hands every call of the door to every node of the channel, so each
   node checks each call: both headers present, the timestamp within five minutes of the hive's
   clock, and the HMAC-SHA256 of `v0:<timestamp>:<body>` with the app's signing secret equal to
   the signature, over the body's exact bytes. One that fails is dropped without a word: it is
   another workspace's app's, or nobody's. The skeleton's status counts the calls that reached
   the node and the ones that passed (`extensions.door.calls`).
4. **Whose DM:** the app is the workspace's, so Slack's calls bring every node the messages of
   every ED's DMs. A DM the node knows to be its account's is taken (Slack listed it, the node
   took a message of it or opened it). One it never met is asked of Slack once with its own token
   (`conversations.info`, which answers `channel_not_found` for a DM of two other members).
   Another account's is noted in `slack.db`, and what the door brings of it is dropped from then
   on with no call and no log line, counted (`events_of_other_accounts`). A group DM is told the
   same way: each node of an ED that is in it takes it, and every other node notes it as not its
   own.
5. **A token that stops working** says nothing by the door (an authorization revoked, an account
   deactivated), so `auth.test` runs again every 15 minutes, and at once when Slack refuses the
   token in any other call of the node's (a reading, a send, a reaction): `token_revoked` or
   `account_inactive` ends `listen` as a refused login, and the skeleton waits for a new
   credential, or the node's config given again. `auth.test` is the one judge: a call refused
   for a permission of its own, with a token `auth.test` still takes, leaves the connection as
   it is.
6. **What the door did not bring** is read from the DMs themselves (item 13): at each start, each
   hour, and when a message comes of a DM not read for ten minutes.

## A DM's messages

7. **What it takes:** a message someone wrote in a DM of its account. A program that writes there
   with an account of its own is taken as anyone: the ED decides what to do with it. The node's
   own posts, Slackbot's notices, a message that names no account (an old integration's), a
   deactivated account's, an edit and a deletion are left alone (the ED keeps what it read).
8. **Who wrote:** the first time it meets a user it asks Slack (`users.info`), and keeps the answer
   an hour in memory. The writer's address is `<team>/<user>`, with the name Slack shows. Their
   email goes as proven (`Writer::proven("email", …)`) only when Slack marks it confirmed and they
   are a full member, no guest, of the node's own workspace; SY.identity then takes them as who a
   mail from that address would be (io-slack-v1 §9).
9. **Its text:** Slack's codes become words (`@Name`, `#channel`, a link's label and address), so
   no Slack id reaches the ED.
   **Its files** (io-slack-v1 §11) reach the ED as the message's attachments, as a mail's do. A
   file a person uploaded (Slack's `hosted` or `snippet`) is read from Slack's files host
   (`files.slack.com`) with the member's token, one at a time, no redirect followed: Slack answers a
   file it does not give with a redirect to its sign-in page. What is not read is named in one
   line of the text, the text arriving all the same:
   - no file uploaded to the workspace (a link to a file kept elsewhere, a canvas or a post,
     another workspace's file): "…was not read: it is not a file uploaded to this Slack
     workspace";
   - larger than 100 MB, or not fitting beside the message's other files, which hold 100 MB
     together at most: "…was left out…". The size is the one Slack says, so such a file is not
     downloaded; one longer than Slack said is cut and left out the same;
   - Slack did not give it (a redirect, 403, 404: deleted meanwhile): "…could not be read from
     Slack".

   A file Slack does not give for the moment (rate limited, a 5xx, the network) stops the
   message: it is not taken, it gets no reaction, and its DM is read again later with its
   later messages behind it. At the fifth reading such a file is named as one that could not be
   read and the message goes on. When a message says too little of a file Slack holds (no
   address), Slack is asked once (`files.info`).
10. **The hand-off:** an arrival of the pair's conversation, its id the message's `ts`, answered by
    the kind `dm` with its DM. It waits in its writer's window in the skeleton (10 s of silence, 60 s
    at most). Once the skeleton took it, it gets the `eyes` reaction.
11. **The window's word** (`Listen::went`): its messages reached the ED, and the DM's mark moves;
    or they never will, and they are left, their reaction taken off; or they did not for the
    moment, and the DM is read again from its mark after the wait the skeleton names.
12. **The mark:** the last message of a DM at or before which every message reached the ED or never
    will. It is kept, with the messages owed beyond it, in `slack.db` (SQLite, mode 0600) in the
    node's own directory. Two instances of the channel, the one a new credential starts and the one
    before, share it, and each step on it is one transaction. A store that cannot be opened leaves
    the marks in memory, and the node reads DEGRADED (`store_unavailable`).
13. **Reading what the door did not bring** (io-slack-v1 §12.14 point 3), three ways:
    - **at each start**, after a wait of the node's own of up to a minute, each DM Slack lists for
      the account is read from its mark (`conversations.history`), 1.5 s apart, the oldest message
      first;
    - **each hour**, at the node's own minute, all of them are read again the same way;
    - **a message that comes by the door** has its DM read from its mark first, when the DM was
      not read in the last ten minutes: a message the door lost before it comes with it, in its
      order.

    The node's own number, of sixty, comes from its address in Slack: the same at every start, and
    different between the nodes of a workspace, which share what Slack lets the app call. A DM
    with no mark is read from when the node's last whole reading of its DMs began, less two
    minutes; a node made anew, from its first login, and nothing older. One reading takes 1,000
    messages at most, the newest.
14. **A message Slack brings late,** at or before its DM's mark: taken when the node never met it and
    it is no older than 15 minutes; one it met is a repeat, and dropped.
15. **The answer:** `chat.postMessage` with `markdown_text`, in the DM's main flow. A text longer
    than 12,000 bytes goes in several messages, cut where a paragraph ends, 1.1 s apart. An answer
    (`Outbound::answers`) takes the reaction off the messages of the window it answers; a message
    left unanswered keeps it, as "seen".
    **Its files** (io-slack-v1 §11; an answer's, a first message's, a forwarded message's) go with
    its text in ONE message, as a person writes one. Each file is uploaded first, in the ED's
    order and under the name the ED gave it (`files.getUploadURLExternal`, then its bytes by POST
    to Slack's files host, with no token): uploaded, a file is nobody's to see. The share comes
    last, one call for every file with the text as a `markdown` block
    (`files.completeUploadExternal`, the DM as `channel_id`). A text in several parts goes as
    today and its last part carries the files; files with no text go alone.
    A file that does not go leaves nothing of the message sent: for the moment (rate limited, a
    5xx, the network), the skeleton tries again, and Slack discards what was uploaded and never
    shared; refused by Slack (the workspace's storage, a file's size or type), the ED gets the
    reason in words. When the first parts of a long text went and the share fails, the ED is told
    how many parts went and that no file did.

## A group DM

A DM of several people goes the way a DM goes (io-slack-v1 §12.17), with these differences:

- **Every message of it reaches the ED,** whoever of the group wrote it, and nobody has to name the
  ED. Each writer goes by the writer's door, so another ED's account is that ED.
- **One conversation for the whole group:** an arrival of the conversation kind `channel`, its id
  the group DM, so every writer's messages fall in one thread, each writer in their own window.
  The answer goes in the group DM's main flow, by the kind `dm`, as a DM's does.
- **Who else reads it:** the arrival says how many are in the group DM beside the writer and the
  node's own account, and the names Slack shows for them (`Arrival::read_by`). The skeleton writes
  it once at the head of the window's text and in the message's `conversation.others`, never an
  address. Slack is asked who is in a group DM once an hour at most (`conversations.members`), and
  who each is as for any writer (`users.info`, kept an hour). A deactivated account is not
  counted; one Slack does not tell of for the moment is counted with no name. While Slack cannot
  be asked who is in it, the message waits and its group DM is read again later; when Slack
  answers and does not say, the message is left alone.
- **The readings** of what the door did not bring (item 13) list the group DMs with the DMs
  (`users.conversations`, `types=im,mpim`): one call for each, at each start and each hour.
- **In `slack.db`** a group DM is kept with no writer of its own. The file's shape changed with
  it: a file of the shape before is emptied at the first start, and the node reads nothing older
  than that start less two minutes, as one made anew.
- **The ED does not write first in one** (FINDINGS A-578).

## The ED writes first

16. **`open(address)`:** the skeleton asks for a conversation with a person, by their address in the
    channel, `<team>/<user>`, as identity holds it. One of another workspace is refused, and so is
    anything that is not one workspace and one user. `conversations.open` gives the DM, the one
    there is or a new one, and nothing is sent. The conversation is the pair's and its way back the
    kind `dm` with the DM, so the person's answers fall in the thread the ED wrote in. The DM is
    kept with its writer, as one a person wrote in.
17. **`find(known)`:** for a person the node has no address of, the skeleton hands their emails, as
    identity holds them. Each is asked of Slack in order (`users.lookupByEmail`); whom Slack gives
    is read as a writer is (item 8), and counts only when Slack answers for their email (confirmed,
    a full member, of the node's own workspace) with the one asked, case aside. A program's account
    or a deactivated one is nobody. The first that passes is answered: their address, the name Slack
    shows, and that email as proven. The skeleton writes the address on the person by the writer's
    door, then opens.
18. **What Slack refuses** is said in words, with no address: an email nobody has is "nobody"; a
    wait Slack asks for, an unreachable Slack or a refused token is "could not look". An instance
    that has not reached Slack yet opens nothing: it does not know its workspace.
19. **The ED's first message** goes as an answer does (item 15), with no reaction: it answers no
    message.

## Its limits

- Slack finds a member by the email of their profile alone; a guest is nobody for the node, since
  Slack does not answer for a guest's email.
- A reading of the account's DMs makes one call for each DM Slack lists, at each start and each
  hour. Slack lists a DM for the members who joined the workspace too, with its own notice in it,
  so the cost follows the workspace's size, not how many people write to the ED (FINDINGS A-573).
- Channels and threads are set aside until stage 6's next parts. The ED does not write first in a
  group DM (FINDINGS A-578), and a person's reaction to a message never reaches it (FINDINGS
  A-577).
- A message of a DM the node never met, while Slack cannot be asked whose it is, waits and is
  asked about again; when Slack answers and does not say, it is left to the next reading of the
  account's DMs.
- A person's edit or deletion of a message the ED already read is not told to the ED.
- An app that is not internal to its workspace gets 15 messages a minute from Slack's history
  (io-slack-v1 §3): the reading is built for an internal app.
- A node that crashes loses from memory what waited in a window; the reading from the mark brings
  it again.
- A reply a person writes inside a thread of the DM is taken as it comes by the door, and answered
  in the DM's main flow. One that was missed is not read again: Slack's history of a conversation
  leaves a thread's replies out.
- A message with no text of its own and no file (a message of another conversation shared alone) is
  left alone.
- The files of one message are held in memory until the skeleton takes them, so they are bound
  together (100 MB): the right way is the skeleton's, a channel handing its files one at a time
  (FINDINGS A-565).
- One worker takes every message, so while a large file is read the messages of the other DMs
  wait.
- The files of an answer are in memory, all of them, while it is sent (the skeleton reads them
  before it hands the answer: FINDINGS A-565).
- A token Slack refuses shows at a file as a redirect, as a deleted file does: the file is named
  as not read. The node's other calls say the refusal.

## Its status

`extensions.channel`: `workspace` (its name), `checked_ms_ago` (the last `auth.test` that went
well), `events_set_aside` (Slack's calls that are no message someone wrote in a DM or a group DM),
`events_of_other_accounts` (the messages of DMs and group DMs of other accounts of the workspace,
dropped), `conversations` (the DMs and group DMs it keeps a mark of), `group_dms` (how many of
them are group DMs), `read_again` (the messages a reading brought that
no event had) and `read_whole_ms_ago` (how long ago this process last ended a reading of all the
account's DMs with none left waiting; null until its first one, which a start runs within its
first minutes). No Slack id: the skeleton's `extensions.ich` names the node's channel by its ICH. A
store that cannot be opened is its `last_error`, `store_unavailable`. The door is the skeleton's to
say, in `extensions.door`: whether it is open, the last refusal, and the calls that reached the
node and passed its check.

## Its files

| File | What it is |
| --- | --- |
| `src/app.rs` | the channel: the contract, `listen`'s loop, the status |
| `src/dm.rs` | a DM's way through the node: whose it is, the worker that takes each message, the windows' words, the readings of what the door did not bring, the answer |
| `src/event.rs` | what a message is: one someone wrote in a DM or a group DM, or one left alone |
| `src/files.rs` | a message's files: which are read from Slack, their bounds, the line for one that is not |
| `src/first.rs` | the ED writes first: the DM opened with a person, and a member found by their email |
| `src/people.rs` | who a user is: their address, their name, and their email when Slack answers for it |
| `src/text.rs` | a text in and out: Slack's codes as words, a long answer in parts |
| `src/mark.rs` | a DM's progress: its mark, and what is owed beyond it |
| `src/store.rs` | `slack.db`: each DM's and each group DM's progress, the messages met, the DMs of other accounts, up to when its DMs were read |
| `src/ts.rs` | a message's `ts`: its id and its time |
| `src/web.rs` | the Web API calls, a file's bytes, and a refused token in words a person acts on |
| `src/sign.rs` | a call's signature, checked with the app's signing secret |
| `src/manifest.rs`, `src/manifest.json` | the definition of the workspace's app, its permissions as the login checks them, and the steps |
