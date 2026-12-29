# io-chat-slack: io.chat.slack

An ED's own Slack app, reached by Socket Mode, on the IO skeleton. The design is
[docs/io/io-slack-v1.md](../../../docs/io/io-slack-v1.md); the skeleton's spec is
[docs/io/io-skeleton-v1.md](../../../docs/io/io-skeleton-v1.md).

**Stage 2** (io-slack-v1 §7, §9): the app connects, takes a person's messages in a DM with it, and
writes the ED's answers there. Channels and threads come with stage 3: every other event is
acknowledged at once and set aside.

## Its contract

- the channel `slack`, the type in identity of its ICH and of a Slack identifier; its config under
  `slack`;
- no field to fill in;
- one credential, `auth`, of resource type `slack`: `{bot_token, app_token}`, the app's Bot User
  OAuth Token (`xoxb-`) and its app-level token with `connections:write` (`xapp-`);
- it dials out, and its messages arrive in pieces.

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
   no Slack id reaches the ED. A file that came with it is named in a fixed line that says files
   sent by Slack are not read yet.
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
    left unanswered keeps it, as "seen". A message that carries files is refused to its sender with
    the reason, and nothing of it is sent: files by Slack are a later stage.

## Its limits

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
| `src/people.rs` | who a user is: their address, their name, and their email when Slack answers for it |
| `src/text.rs` | a text in and out: Slack's codes as words, a long answer in parts |
| `src/mark.rs` | a DM's progress: its mark, and what is owed beyond it |
| `src/store.rs` | `slack.db`: each DM's progress, the messages met, up to when the node listened |
| `src/ts.rs` | a message's `ts`: its id and its time |
| `src/web.rs` | the Web API calls, and a refused token in words a person acts on |
| `src/socket.rs` | Socket Mode's frames, the acknowledgement, the TLS |
| `src/manifest.rs`, `src/manifest.json` | the app's definition and the steps |
