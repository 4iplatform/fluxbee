# io-chat-slack: io.chat.slack

An ED's own Slack app, reached by Socket Mode, on the IO skeleton. The design is
[docs/io/io-slack-v1.md](../../../docs/io/io-slack-v1.md); the skeleton's spec is
[docs/io/io-skeleton-v1.md](../../../docs/io/io-skeleton-v1.md).

**Stage 1** (io-slack-v1 §7): the app connects and says so in its status. It takes no message yet:
every event is acknowledged at once and set aside, and the node sends nothing.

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

## Its status

`extensions.channel`: `workspace` (its name), `connected_ms_ago`, `renewals`, `checked_ms_ago` (the
last `auth.test` that went well) and `events_set_aside`. No Slack id: the skeleton's
`extensions.ich` names the node's channel by its ICH.

## Its files

| File | What it is |
| --- | --- |
| `src/app.rs` | the channel: the contract, `listen`'s loop, the status |
| `src/web.rs` | the Web API calls (`auth.test`, `apps.connections.open`), and a refused token in words a person acts on |
| `src/socket.rs` | Socket Mode's frames, the acknowledgement, the TLS |
| `src/manifest.rs`, `src/manifest.json` | the app's definition and the steps |
