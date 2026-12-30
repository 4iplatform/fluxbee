# io-chat-slack: io.chat.slack

An ED's own Slack app, reached by Socket Mode, on the IO skeleton. The design is
[docs/io/io-slack-v1.md](../../../docs/io/io-slack-v1.md); the skeleton's spec is
[docs/io/io-skeleton-v1.md](../../../docs/io/io-skeleton-v1.md).

**Stage 2** (io-slack-v1 §7, §9): the app connects, takes a person's messages in a DM with it, and
writes the ED's answers there. The ED may write first in a DM (io-slack-v1 §10). Channels and threads
come with stage 3: every other event is acknowledged at once and set aside.

## Its contract

- the channel `slack`, the type in identity of its ICH and of a Slack identifier; its config under
  `slack`;
- no field to fill in;
- one credential, `auth`, of resource type `slack`: `{bot_token, app_token}`, the app's Bot User
  OAuth Token (`xoxb-`) and its app-level token with `connections:write` (`xapp-`);
- it dials out, and its messages arrive in pieces;
- it finds its people by one more type of identifier, `email` (io-skeleton-v1-stage-2 §4): a member
  of its workspace the node has no address of.

Its package is `chat-slack` (packaging/solutions/chat-slack), of the family `chat`, with no address:
the node learns it once connected.

## What it does

1. While it has no tokens, or Slack refused them, the skeleton's status carries what a person has to
   do, in `extensions.connection.setup`: the app's definition with the ED's name (`manifest`) and
   the steps (`steps`). Fluxbee Cloud makes the link from the definition and guides the person.
2. It checks the two tokens' shape (swapped tokens are said so), then calls `auth.test` with the
   bot's: who the app is in its workspace. Its address, `<team>/<bot user>`, is told to the
   skeleton, which writes the app on the ED as one more ICH, its id made from that address, and
   the address as the ED's own identifier of type `slack` (io-skeleton-v1 §4, row 10).
3. It opens a Socket Mode connection (`apps.connections.open` with the app-level token), and
   acknowledges every envelope at once on the connection it came by.
4. When Slack warns it will close a connection (`disconnect`), it opens the next one; when the old one
   closes, the next takes over (a renewal).
5. An uninstall (`app_uninstalled`, or `tokens_revoked` naming its bot user) ends `listen` as a
   refused login: the skeleton waits for a new credential, or the node's config given again. An app
   deleted says nothing, so `auth.test` runs again every 15 minutes: `account_inactive` ends it the
   same way.
6. It pings every 30 s; a connection silent for 120 s is taken as lost, and `listen` starts again.

## A DM's messages

7. **What it takes:** a person's message in a DM with the app. The app's own posts, Slackbot's, a
   bot's, a deactivated account's, an edit and a deletion are left alone (the ED keeps what it
   read).
8. **Who wrote:** the first time it meets a user it asks Slack (`users.info`), and keeps the answer
   an hour in memory. The writer's address is `<team>/<user>`, with the name Slack shows. Their
   email goes as proven (`Writer::proven("email", …)`) only when Slack marks it confirmed and they
   are a full member, no guest, of the app's own workspace; SY.identity then takes them as who a
   mail from that address would be (io-slack-v1 §9).
9. **Its text:** Slack's codes become words (`@Name`, `#channel`, a link's label and address), so
   no Slack id reaches the ED.
   **Its files** (io-slack-v1 §11) reach the ED as the message's attachments, as a mail's do. A
   file a person uploaded (Slack's `hosted` or `snippet`) is read from Slack's files host
   (`files.slack.com`) with the bot's token, one at a time, no redirect followed: Slack answers a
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
13. **Reading what was missed:** once connected, each of the app's DMs is read from its mark
    (`conversations.history`), 1.5 s apart, the oldest message first. A DM with no mark is read from
    when the node last listened, less two minutes. A node made anew reads nothing older than its
    first connection. The first message of a DM that comes by the socket has its DM read first, so
    the order holds. One reading takes 1,000 messages at most, the newest.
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
    a full member, of the app's own workspace) with the one asked, case aside. A bot's user or a
    deactivated account is nobody. The first that passes is answered: their address, the name Slack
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
- The reading at a connection makes one call per DM: hundreds of DMs take minutes.
- A person's edit or deletion of a message the ED already read is not told to the ED.
- An app that is not internal to its workspace gets 15 messages a minute from Slack's history
  (io-slack-v1 §3): the reading is built for an internal app.
- A node that crashes loses from memory what waited in a window; the reading from the mark brings
  it again.
- A reply a person writes inside a thread of the DM is taken as it comes by the socket, and answered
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

`extensions.channel`: `workspace` (its name), `connected_ms_ago`, `renewals`, `checked_ms_ago` (the
last `auth.test` that went well), `events_set_aside` (whatever is no person's message in a DM),
`conversations` (the DMs it keeps a mark of) and `read_again` (the messages a reading brought that
no event had). No Slack id: the skeleton's `extensions.ich` names the node's channel by its ICH. A
store that cannot be opened is its `last_error`, `store_unavailable`.

## Its files

| File | What it is |
| --- | --- |
| `src/app.rs` | the channel: the contract, `listen`'s loop, the status |
| `src/dm.rs` | a DM's way through the node: the worker that takes each message, the windows' words, the reading of what was missed, the answer |
| `src/event.rs` | what a message is: a person's in a DM, or one left alone |
| `src/files.rs` | a message's files: which are read from Slack, their bounds, the line for one that is not |
| `src/first.rs` | the ED writes first: the DM opened with a person, and a member found by their email |
| `src/people.rs` | who a user is: their address, their name, and their email when Slack answers for it |
| `src/text.rs` | a text in and out: Slack's codes as words, a long answer in parts |
| `src/mark.rs` | a DM's progress: its mark, and what is owed beyond it |
| `src/store.rs` | `slack.db`: each DM's progress, the messages met, up to when the node listened |
| `src/ts.rs` | a message's `ts`: its id and its time |
| `src/web.rs` | the Web API calls, a file's bytes, and a refused token in words a person acts on |
| `src/socket.rs` | Socket Mode's frames, the acknowledgement, the TLS |
| `src/manifest.rs`, `src/manifest.json` | the app's definition and the steps |
