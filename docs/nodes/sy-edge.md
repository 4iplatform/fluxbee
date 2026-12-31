# SY.edge

SY.edge is the public door of a Fluxbee mesh. On the ingress hive it serves HTTPS and turns each
request on an externalized channel (`/e/<ich>`) into a mesh message for the node that owns the
channel, an IO node or SY.cloud, then returns that node's reply. It also serves the static files
that `SY.admin` published for producers (`/public/<key>`). It resolves no identity: it forwards by
the owner name SY.admin gave it, and it takes commands only from `SY.admin@motherbee`. Its
certificate comes from SY.vault; it swaps a new one in place and answers the ACME TLS-ALPN-01
challenge SY.admin arms when it orders one ([ACME design](../acme-edge-certificates-v1.md) §4). It
chooses each request's host before any path: only its main name, an IP literal or no host reach
`/e/` and `/public/`; the web hosts, those of the exposures Fluxbee Cloud publishes through
SY.cloud, go to SY.web on the motherbee, through a transparent reverse proxy over the mesh's mutual
TLS, its third surface ([io.web v2](../io-web-v2.md) §11.2, §13;
[stage 2.2](../io-web-v2-stage-2-2.md) §3); any other host answers 404.

Source: `src/bin/sy_edge.rs`; the certificate checks it shares with SY.admin are in
`src/tls_material.rs`. The URL commands it receives are sent by `SY.admin`
(`handle_externalize`, `handle_unexternalize`, `handle_list_externalized`,
`handle_publish_artifact` in `src/bin/sy_admin.rs`).

| | |
| --- | --- |
| Binary | `/usr/bin/sy-edge` (`packaging/build-deb.sh`, `RUST_BINS` entry `sy-edge:sy_edge`) |
| Node name | `SY.edge@<hive>` (`NODE_NAME`, default `SY.edge`, in `Config::load`) |
| Role | ingress (the release's list for the role, `src/release_settings.rs`) |
| systemd unit | `sy-edge.service`: `After=network.target rt-gateway.service`, `Wants=rt-gateway.service`, `Restart=always`, `RestartSec=5`, `TimeoutStopSec=15` |
| Listens on | `edge.listen` from hive.yaml, ingress role only (`resolve_http_listen`); `add_hive` asks for it, e.g. `0.0.0.0:443` |
| Dials | SY.web, for the web hosts only: the host of `wan.uplinks[0].address` on port 9200 (`IO_WEB_PORT`), over the mesh's mutual TLS (see The proxy to SY.web) |
| State | `/etc/fluxbee/edge.endpoints.json`, `/var/lib/fluxbee/state/sy-edge/publications.json`, `/var/lib/fluxbee/state/sy-edge/web_routes.json`, reads `/var/lib/fluxbee/blob/public` |

## Where it runs

- The ingress hive's node list is the release's for the role (`SY.config.routes`,
  `SY.opa.rules`, `SY.edge`; `src/release_settings.rs`). `add_hive` with `role=ingress` installs
  their units from it (`system_nodes_for_role(HiveRole::Ingress)` in
  `src/bin/sy_orchestrator.rs`), and the ingress' own orchestrator, of the same release, runs them.
- The binary itself does not refuse a role. It always connects to the router, but it binds the
  public listener only when `role` is `ingress`, or when `SY_EDGE_HTTP_LISTEN` is set
  (`resolve_http_listen`). On any other role it serves no door: a VAULT_SECRET_CHANGED for its
  TLS key is ignored (no `EdgeTls`, so `tls_secret_change_action` gets no key), and the TLS
  commands are answered with an error.
- There is no SY.identity on the ingress hive. The edge computes its own ILK from its L2 name
  (`fluxbee_sdk::deterministic_system_ilk_id` in `main`), uses it to read its secrets from the
  vault, and stamps it as `meta.src_ilk` on the requests it forwards to a channel owner.

## How it starts

On a spoke the unit file is written by the orchestrator: `core_service_unit_contents` in
`src/bin/sy_orchestrator.rs` gives `sy-edge` and `sy-orchestrator` (and no other unit)
`After=network.target rt-gateway.service` and `Wants=rt-gateway.service`. The packaged unit on the
motherbee (`gen_unit sy-edge ...` in `packaging/build-deb.sh`) has the same ordering. Neither
orders `sy-vault`: the vault is on the motherbee. A vault edge does not need it at boot anyway: when
the secret cannot be read it starts AWAITING and re-reads on its own (see TLS below).
`Restart=always` remains the retry for a crash and for a disk edge whose files do not load.

`main` in `src/bin/sy_edge.rs`, in order:

1. `Config::load` reads `/etc/fluxbee/hive.yaml` (`role`, the `edge:` section, and for the proxy
   `hive_id` and `wan.uplinks[0].address`) and the environment. A missing or unparsable hive.yaml
   gives no `edge:` section, so no public listener (`load_hive_edge`). `wan:` is the router's
   section and is read leniently (`first_uplink_address`): a shape the edge does not expect leaves
   the proxy without an upstream, never the door without its listener.
2. Logging from `RUST_LOG` (default `info,sy_edge=debug,fluxbee_sdk=info`), reloadable at run
   time (see Config).
3. Connects to the router (`RouterDispatcher::connect_with_retry`, retry every 1 s). The door's
   four commands (the three TLS ones and `EDGE_WEB_ROUTES`) go to their own command channel,
   every other `system` message to one shared channel (`build_sy_edge_rpc_profile`).
4. Loads the endpoint table from `endpoints_path` (`load_registry`), the public artifact table
   from `publications_path` (`load_public_registry`, which drops expired or invalid rows and
   converts a file that still holds capability keys, see State on disk), and the web hosts from
   `web_routes_path` (`WebRouteTable::load`).
5. Fetches channel secrets from the vault for rows that carry only a `secret_ref`, and a shared
   door's greeting token by its `token_ref` (`resolve_secrets`). A channel whose secret the vault did not give (the
   vault not reachable yet, as when the ingress restarts before the motherbee answers) refuses
   every request, 401, until it resolves: the edge asks again every 30 s (FINDINGS A-353).
6. If a public listener is configured (ingress role, or `SY_EDGE_HTTP_LISTEN`): resolves the TLS
   mode (`TlsMode::resolve`) and builds it, then starts the HTTP frontend (`run_frontend`).
   - `vault`: one read of the secret (`start_vault_tls`). If it cannot be served, the edge starts
     AWAITING instead of exiting, binds the port anyway, and re-reads in the background.
   - `disk`: the files must load and pass the checks, else `main` returns an error and the
     process exits.
   - An invalid TLS configuration (an empty `tls_vault_key`, only one of `tls_cert`/`tls_key`)
     also exits. The public port is never bound in plaintext unless the mode is `plaintext`.
   - The proxy's upstream is built once (`IoWebClient::for_hive`): the line
     `sy-edge web proxy ready: web hosts go to io.web` names it, or an ERROR says what is missing
     (the mesh TLS material, `hive_id`, `wan.uplinks`) and every web host answers 502 until it is
     fixed and the edge restarts.
7. Starts the door's command task (`run_tls_commands`), beside the system loop.
8. Starts a reaper that every 600 s drops expired public rows and, if it dropped any, rewrites
   the publications file.
9. Runs the system message loop until the router channel closes.

## HTTP surface

Every request is dispatched by its host first, before any path (`Door::handle`):

1. **The host** (`request_host`, `canonical_host`): the authority of an absolute-form target when
   there is one, otherwise the single `Host` header; the name lowercase with one trailing dot
   dropped, and its port, unless it is 443 (or empty). Two `Host` headers, a `Host` that disagrees
   with the target's authority, or one that does not parse: `400 BAD_HOST`.
2. **Who gets the door's own routes** (`host_route`, host-posture §4.4): a request with no host
   at all (HTTP/1.0, an empty `Host`), an IP literal, and the edge's main name on any port. The
   main name comes from the certificate served (`main_certified_name`, see Web hosts) and is never
   a web host.
3. **A web host** (Web hosts below) goes to SY.web for every path, `/healthz` included (The proxy
   to SY.web below): it never reaches `/e/` or `/public/` (io-web-v2 D13). Only on its own port:
   the same host with any port but 443 is an unknown host (io-web-v2 §11.1, "other ports never
   match a route"), and gets the 404 below, never the door's routes either.
4. **Any other host** answers `404 NOT_FOUND` while a certificate is served. With none
   (plaintext, or a vault edge still awaiting) the edge cannot tell its main name, and every host
   but a web host keeps the door's routes. When the certificate's names tell no main name
   (unrelated names), each of them that is not a web host is the door's.
5. **The door's own routes** (`main_routes`):

| Route | Methods | What it does |
| --- | --- | --- |
| `/e/:ich` | any | Forward to the channel owner (`invoke_root` → `invoke`) |
| `/e/:ich/*extra` | any | Same, with `extra` passed as the path (`invoke_extra`) |
| `/public/:key` | GET, HEAD (else 405 with `Allow: GET, HEAD`) | Serve a published blob (`serve_public_artifact`) |
| `/healthz` | any | Answers `ok` |

Routing is per request, never by SNI. Each connection goes through the acceptor of the TLS
section below (`accept_tls`) unless the mode is `plaintext`, then HTTP (`serve_http`): hyper's
HTTP/1 server only. There is no protocol sniffing and no HTTP/2 (an h2 preface is refused as a bad
HTTP/1 request). The one upgrade is a web host's WebSocket (see The proxy to SY.web), which then
runs in its connection's scope. The main `ServerConfig` has no client authentication and an empty
ALPN list. The plaintext mode runs the same server, with the same limits, without TLS.

Limits on the door (`serve_door`, `serve_http`, `DoorLimits`):

- **Connections:** at most `MAX_CONNECTIONS` (4096) at once, TLS handshakes included, and at
  most `max_connections_per_ip` (256 by default; 0 turns it off) from one peer address
  (`PeerSlots`; an IPv6 peer counts by its /64, an IPv4-mapped address as its IPv4). Both are
  counted at accept, before the handshake; one more is closed at once, and the refusals are
  logged at most once per 10 s, with their count and the peer that hit the cap. Behind a NAT that
  rewrites source addresses, every client is one peer: check what the edge sees before trusting
  the per-address caps.
- **Request heads (A-87):** the TLS handshake has its own 10 s timeout (TLS section). After it,
  every request head must arrive within `HTTP_HEADER_READ_TIMEOUT` (30 s), through hyper's timer,
  which starts before the first byte. A client that sends nothing, one byte or an h2 preface, and
  an idle keep-alive connection, are closed at the latest when it fires. hyper buffers at most
  64 KiB per connection (`max_buf_size`): a longer head gets `431`.
- **Pace (A-86):** every connection's stream is wrapped (`PacedStream`). While the edge waits on
  the peer (a write the peer does not take, or a read while a handler waits for request body
  bytes), the connection spends a credit of 30 s that every 1024 bytes moved refill by one second,
  never above 30 s (`DOOR_PACE`, `Pace`). A peer that moves nothing for 30 s, or keeps moving less
  than 1 KiB/s, gets an I/O error that ends the connection, its handler and the permits they hold
  (a download slot, an `/e/` slot, a proxied request's slot). The time the edge spends on its own
  work (a channel's handler, SY.web) is never charged: hyper keeps reading to notice an end of file
  while a request is served, and only the request body sets the demand (`BodyDemand`,
  `DemandBody`). hyper reads a body's first bytes before the handler runs, so the read leaves its
  waker on the demand, and the handler's first wait wakes it: a body that never starts is cut too.
- **Delivery, not buffer room (A-86):** each accepted socket gets `TCP_NOTSENT_LOWAT` = 16 KiB
  (`track_delivery`, Linux), so it reports itself writable only once less than that is still
  unsent. Otherwise Linux wakes a writer when its send queue drains to two thirds of a buffer that
  grows with the congestion window, and one wait on a slow mobile link could outlast the credit.
- **TCP keepalive (stage 2.2 §3.1):** each accepted socket, and each socket to SY.web, probes its
  peer after 60 s with nothing received, every 10 s, and the sixth probe left unanswered ends the
  connection: two minutes (`TCP_KEEPALIVE`, `keep_alive`). The proxy puts no wait of its own on
  an answer, so a peer gone without a FIN or a reset (power lost, a partition) would otherwise hold
  a stream, a WebSocket or a pending answer, and their slots, for ever. Like the connect timeout
  this is reachability, never a wait on the application: a live peer answers the probes however
  long it stays silent.
- **The peer's address** from the accept loop reaches every handler as
  `ConnectInfo<SocketAddr>` (`Door::handle`), for the logs (`request_peer`), and the proxy, for
  `X-Forwarded-For` and `Forwarded`.
- **A failed accept** (out of file descriptors, say) waits 100 ms before the next one, instead of
  spinning.

Error bodies are JSON: `{"ok": false, "error_code": ..., "message": ...}` (`http_error`; the
proxy's 502 adds `request_id`). The message is fixed text per code, never an error's detail,
which goes to the edge's log only (A-88).

The door's headers (`with_security_headers` in `Door::handle`; io-web-v2 §13.7, stage 2.2 §3.2):

- **HSTS on every answer of a TLS door,** on every host, the edge's own and SY.web's:
  `Strict-Transport-Security: max-age=31536000` (`HSTS`), unless the answer carries its own. There
  is no `includeSubDomains`: a main host that is an own domain's apex would bind every name under
  it for a year, and each exposure host gets its own from its own answers. A `plaintext` door
  sends none, since browsers ignore it over HTTP.
- **The edge's own answers** get each of the security headers they lack (`SECURITY_HEADERS`, so a
  handler's own header stays): `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`,
  `Referrer-Policy: no-referrer`, `X-Robots-Tag: noindex, nofollow, noarchive`,
  `Permissions-Policy` with every feature off (`PERMISSIONS_POLICY`: camera, microphone,
  geolocation, payment, USB and the rest, each `=()`), and
  `Content-Security-Policy: default-src 'none'; frame-ancestors 'none'` (`OWN_CSP`). That covers
  the `/e/` relay, a shared door's greeting, axum's own 404 and 400, `/healthz`, every
  `/public` answer, an unknown host's 404, a refused host's 400, and the proxy's own errors on a
  web host (its 502, 503, 429, 405, 400 and 408). A published artifact's `200`, `206` and `304`
  (`OwnContentPolicy`) are content, not Fluxbee's own pages: they keep the content policy the
  artifact chose, the sandboxed page its own CSP, a download or a static file none, since a
  `default-src 'none'` can stop a browser's PDF viewer and artifacts may be framed; and they get no
  `Permissions-Policy`, so a copy button or fullscreen in an artifact keeps working. HSTS still
  applies to them, and `/public`'s errors (its 404, 405, 416, 429, 503) are the edge's own pages
  and get the whole set. A response the edge cannot build (an invalid header value, say) is a
  `500 INTERNAL_ERROR` with them, never an empty 200 (`built`, A-83).
- **On a web host whose routes name frame origins** (`frame_origins`, see Web hosts), the edge's
  own answers there take `default-src 'none'; frame-ancestors <the origins>` in place of `'none'`
  (`WebRouteTable::framed_content_policy`), so an edge error inside Fluxbee Cloud's frame shows
  the edge's page, not the browser's. With none, they keep `'none'`, as the main host and every
  other host always do.
- **An answer from SY.web** (`IoWebAnswer`) gets HSTS and nothing else: SY.web sets its own
  headers and the application's (stage 2.2 §4.4, §4.5). The edge adds no content policy, no
  `nosniff` and no `Cache-Control` to it, so the application's page runs as it does on its own
  port.

### `/e/<ich>`: forwarding into the mesh

`invoke`, step by step:

1. **Capacity.** One permit per request from a semaphore of `MAX_INFLIGHT` (default 1024). None
   free: `503 SERVICE_UNAVAILABLE`.
2. **Lookup.** The `ich` must be in the endpoint table: else `404 NOT_FOUND`.
3. **A door's greeting in the query.** For a shared door whose greeting is read from the query
   ([A shared door](#a-shared-door)), a call with the greeting's method whose query holds the
   greeting's fields is answered here, before any body is read (`door_greeting_response`).
4. **Methods.** If the row lists `methods`, any other method gets `405 METHOD_NOT_ALLOWED`. A
   door's methods are its greeting's and `POST`, whatever its row says.
5. **Auth.** See the next section. Failure: `401 UNAUTHORIZED`.
6. **Body.** Read up to `HTTP_ENVELOPE_INLINE_LIMIT_BYTES` (64 KiB); larger:
   `413 BODY_TOO_LARGE`. A body that comes slower than the door's pace, or is not whole within
   `INLINE_BODY_TIMEOUT` (30 s; a chunked body that keeps just above the pace would otherwise hold
   an `/e/` slot for minutes): `408 BODY_TIMEOUT`, and the connection ends. A non-UTF-8 body is
   base64-encoded.
7. **A door's call.** For a shared door: a greeting read from the body is answered here; a call
   that is no greeting and no `POST` gets `400 NOT_A_GREETING`; any other call is handed inward
   as one broadcast and the caller gets `200` at once ([A shared door](#a-shared-door)).
8. **Forward.** Otherwise one unicast message to `owner_l2_name`:
   - `meta.msg_type` = the row's `inbound_family`, `meta.ich` = the channel,
     `meta.src_ilk` = the edge's own ILK;
   - `meta.context` = `{method, path, query, headers}`, where `headers` keeps only
     `content-type`, `accept`, `accept-language`, `user-agent`, `x-request-id`
     (`ALLOWED_REQUEST_HEADERS`, `filter_request_headers`); `Authorization`, cookies and
     `X-Forwarded-*` never go in;
   - payload = the body parsed as JSON, else the text, else `{"body_base64": ...}`.
   The whole envelope must fit in 64 KiB (`ensure_http_envelope_within_limit`), else
   `413 REQ_TOO_LARGE` (the sizes go to the log).
9. **Reply.** Waits for any message with the same `trace_id` (`edge_reply_matcher`) up to
   `HANDLER_TIMEOUT_MS` (default 30 000). The reply payload becomes the body of a
   `200 application/json` response; the node cannot choose the HTTP status. Router
   `UNREACHABLE`/`TTL_EXCEEDED`: `502 HANDLER_UNREACHABLE`. Timeout: `504 HANDLER_TIMEOUT`
   (`rpc_error_to_http_status`, `rpc_error_code`). A handler with no room for the request
   answers `NOT_TAKEN` (`node_busy`; since 0.1.143; FINDINGS A-295). The wait ends at once,
   and the edge answers `502 HANDLER_ERROR`, a code other failures share. An edge before 0.1.143
   takes a `NOT_TAKEN` for the handler's reply and answers `200` with its payload, the handler's
   name in its `detail`: during a deploy, while the handler runs 0.1.143 and the edge does not yet.
   Each code answers a fixed message
   (`rpc_error_message`, A-88); the error's text, with its trace, target and message family, is
   logged with the channel and the peer, and never sent.

### Channel auth modes

`AuthMode` has two values (`public`, `shared-secret`):

- **public**: no check at the door.
- **shared-secret**: the request needs `Authorization: Bearer <token>`, compared in constant time
  (`bearer_matches`, `constant_time_eq`). An empty stored secret never matches. After a rotation the
  previous token stays valid for 10 minutes (`SHARED_SECRET_GRACE_MS`, set in `apply_open_url`, kept
  in RAM only). The edge keeps one previous token, the current one an open replaces: a second
  rotation within the 10 minutes drops the first token at once, and a restart ends the grace.
  Nothing extends it (FINDINGS A-317, the operator's call of 2026-11-12). A door that moves to
  another edge keeps no grace on the old one. SY.admin's `publish_cloud_endpoint` first records the
  new edge in SY.cloud's config, which SY.cloud trusts at once, then opens the new door and sends
  the old edge `EDGE_CLOSE_URL`, asked twice (A-317), so the previous token stops at once. An old
  door that did not close (the answer's `warning` names it) forwards what it takes to SY.cloud,
  which drops it, and refuses every token once its edge restarts, the vault keeping the channel's
  token for the new edge. A door that does not open after the vault took the new token (the edge
  refused `EDGE_OPEN_URL` or did not answer it) has SY.admin roll the vault's key back to the token
  before it (since 0.1.139, the operator's call of 2026-11-12), so the edge that serves the Cloud's
  token reads it again when it restarts; on a move the key's owner stays the new edge, and the old
  edge reads none (FINDINGS A-317). SY.admin then puts SY.cloud's config back to the edge it trusted
  before, or none. The rollback reaches the vault, not an edge's memory: an edge that took the open
  but whose answer SY.admin never got (`apply_open_url` answers, then `resolve_secrets` reads the
  new token at once) serves the new token until it restarts, with the one before it for its 10
  minutes, since a `VAULT_SECRET_CHANGED` re-reads only an entry that holds no secret. SY.admin's
  answer says so (0.1.139's integration review).

Where the token comes from (`handle_externalize` in `src/bin/sy_admin.rs`): SY.admin mints one
(`mint_entry_token`, two UUIDv4 in hex) unless the caller sent `secret`, stores it in SY.vault as
`edge_channel_secret:<ich>` with `owner_node` = the edge, and sends the edge only the
`secret_ref`. The edge reads the value back with its own ILK (`resolve_secrets`). The caller gets
the token in the `externalize` reply (`token`). A shared door is `public` at the door: each node
behind it checks its provider's signature. Its greeting token, when its contract names one, is
stored as `edge_door_token:<channel>:<edge hive>`, owned by the edge, and fetched the same way.

### A shared door

One public address a provider calls for a whole channel, handed to every IO node of that channel
(design: [edge-ingress-spec-v6](../edge-ingress-spec-v6.md) §18; since 0.1.240 it takes the place
of the fan-out row). Nothing in the edge names a provider: what a provider needs comes in the row,
from the contract of the channel's node (`fluxbee_sdk::shared_door`).

- **The row** (`SharedDoor`): `ich` is the address's unguessable key, no ICH of identity;
  `owner_l2_name` is empty and `auth_mode` is `public`; `inbound_family` is the family of a call;
  `shared_door` holds the `channel` (`slack` for the nodes named `IO.slack.*`), the `greeting`
  (`method`, `in`: `query` or `body`, `when`: the fields that say "this is the greeting",
  `give_back`: the field whose value is the answer, `token`: the field that carries the door's
  token, when the provider sends one), the `headers` handed inward and the token's `token_ref`.
  The pattern a call is handed to is derived, `IO.<channel>.*@*` (`SharedDoor::pattern`).
- **One door per channel.** A door opened under a new key takes the place of its channel's old
  one (`insert_row`). `EDGE_CLOSE_URL` takes `{ich}` or `{channel}`.
- **The greeting** (`is_door_greeting`, `door_greeting_response`): a call with the greeting's
  method whose fields (the query's, or the top-level strings of a JSON body,
  `json_top_level_strings`) hold every `when` value. With a token declared, the call's token is
  compared in constant time: wrong, missing, or not read from the vault yet, `403 FORBIDDEN`. Then
  `200 text/plain` with the value of the `give_back` field; none, or one over 512 bytes
  (`DOOR_GIVE_BACK_MAX_BYTES`): `400 BAD_GREETING`.
- **A call** (`invoke`, step 7): one broadcast, `meta.target` the pattern, `meta.msg_type` the
  row's `inbound_family`, `meta.context` `{method, path, query, headers}` where `headers` holds
  only the headers the row names that came, payload `{raw_body_base64}`, the body's exact bytes.
  It carries no `meta.ich`: the key is the secret part of the address. The caller gets `200` with
  an empty body at once, or `503 DOOR_SEND_FAILED` when the router did not take the message. The
  edge waits for no node and holds no secret of a provider's app.
- **Logs** name a door `door:<channel>` (`row_label`), never its key.
- **A stored row with no owner and no door** (a fan-out row of before 0.1.240) is dropped when
  the table is read at boot (`rows_to_registry`).

### `/public/<key>`: published blobs

`serve_public_artifact`:

- `key` must be 64 lowercase hex characters, and its SHA-256 present in the public table, with
  `expires_at` in the future; otherwise `404 PUBLIC_ARTIFACT_NOT_FOUND`. The table holds only
  `SHA-256(key)` (`key_sha256`): neither the disk nor a log line of the DMZ holds a key, and the
  hash it holds opens nothing (A-82).
- `ETag` is the SHA-256 in quotes; a matching `If-None-Match` gets `304`.
- At most `public_max_inflight` (default 128) downloads at once; else `503 PUBLIC_BUSY`. One
  peer address holds at most `public_max_inflight_per_ip` of them (default 8; 0 turns it off);
  one more from it gets `429 PUBLIC_PEER_BUSY`, logged at most once per 10 s with the peer. Both
  slots are held until the last byte, or until the connection ends.
- The file is `<blob_public_root>/<public_name>`, opened with `O_NOFOLLOW`, checked to stay inside
  the root and to have the recorded size (`open_public_artifact_file`).
- One byte range is supported (`206`, or `416` for a bad range).
- Headers: `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`,
  `X-Robots-Tag: noindex, nofollow, noarchive`, `Referrer-Policy: no-referrer`,
  `Content-Disposition` inline or attachment, and for `sandboxed-html-v1` a sandboxing
  `Content-Security-Policy`; HSTS on a TLS door, and no `Permissions-Policy` (see HTTP surface: an
  artifact is content, not one of Fluxbee's own pages).

Allowed content (`validate_public_artifact_row`): `sandboxed-html-v1` with
`text/html; charset=utf-8`; `static-v1` with plain text, JSON, PDF, PNG, JPEG, WebP or GIF
(`allowed_static_content_type`); `download-v1` with `application/octet-stream` as an attachment.

The bytes reach the ingress through Syncthing, not through the mesh. SY.admin's
`publish_artifact` asks `SY.blob@motherbee` to curate the file, then sends `EDGE_PUBLISH_BLOB`; the
edge acks only after the file shows up under the public root with the right size and SHA-256
(`wait_for_public_artifact_ready`, polling every 250 ms up to `public_ready_timeout_ms`, default
60 000).

### The proxy to SY.web

The door's third surface ([io.web v2](../io-web-v2.md) §11.2): every request for a web host, on
any path, goes to SY.web on the motherbee (`WebProxy::forward`). Nothing else is reached through
it, never a host or a port that a request or a route names. Since stage 2.2 it is a transparent
pass-through ([io.web v2](../io-web-v2.md) §13.1, decision 3; [stage 2.2](../io-web-v2-stage-2-2.md)
§3): every method but CONNECT and TRACE, with its body streamed, and WebSockets; once SY.web is
reached the edge puts no time of its own on the answer, and the application's own rule decides
how long it takes (A-142 for the proxy).

**The upstream** (`IoWebClient`, built once at boot by `IoWebClient::for_hive`):

- **Where:** the host this hive's router dials, the host of `wan.uplinks[0].address` in hive.yaml
  (on PROD `10.10.10.10`), on `IO_WEB_PORT` (9200, `fluxbee_sdk::mesh`).
- **TLS, mutual, over the mesh:** the edge presents its hive's leaf from
  `/var/lib/fluxbee/tls/<hive_id>/` (`MESH_TLS_DIR`), and verifies SY.web's certificate inside the
  handshake with rustls' WebPki verifier over the mesh CA, under the name `motherbee`
  (`IO_WEB_SERVER_NAME`, `MeshTlsMaterial::client_config_by_name`), never the address it dials. A
  leaf of another hive from the same CA fails the handshake. It never resumes a TLS session: SY.web
  checks the registry only on a full handshake.
- **One connection per proxied request:** TCP with keepalive (see the door's limits), TLS, then
  hyper's HTTP/1 client, which hands its stream over on a WebSocket's 101 (`with_upgrades`),
  closed when the response ends, or the WebSocket. Nothing is pooled: on the LAN a handshake costs
  milliseconds, and no request can desync another on its way to SY.web.
- **Without the material, a valid `hive_id` or an uplink,** the edge logs why at boot (ERROR) and
  every web host answers the 502 below. It never falls back to plaintext, or to the router's
  CA-only verifier. Its answer to `EDGE_WEB_ROUTES` says so (`upstream`, see Web hosts), so
  SY.admin's `GET /web/status` shows it.

**The route's policy** (`web_policy_refusal`), applied before anything reaches SY.web. Every other
method passes, an extension method (WebDAV's, say) included, each with its body:

| Request | Answer |
| --- | --- |
| CONNECT (a tunnel) or TRACE (an echo of the request, its cookies included) | `405 METHOD_NOT_ALLOWED`, `Allow: GET, HEAD, POST, PUT, DELETE, PATCH, OPTIONS` (`WEB_ALLOW`) |
| an `Upgrade` that is no WebSocket handshake: a protocol but `websocket`, two `Upgrade`s or a list, a method but GET, no `Connection` naming `upgrade` (`is_websocket_handshake`) | `400 UPGRADE_NOT_ALLOWED` |
| a WebSocket handshake its connection cannot upgrade (HTTP/1.0: hyper upgrades HTTP/1.1 only) | `400 UPGRADE_NOT_ALLOWED` |

Who may write is SY.web's to decide: it answers 401 without a session, from the headers and before
reading a byte of the body, and 403 to a write from another origin (io-web-v2 §13.8). The method
overrides never reach it (`DROPPED_REQUEST_HEADERS`), so no GET reaches an upstream as a write past
that check.

**What SY.web gets** (`io_web_request`, `io_web_request_headers`):

- the method, and the target in origin form (`/path?query`) whatever form the client sent;
- the client's headers, first without the hop-by-hop ones (`Connection`, `Keep-Alive`,
  `Proxy-Connection`, `TE`, `Trailer`, `Transfer-Encoding`, `Upgrade`, `Proxy-Authorization`,
  `Proxy-Authenticate`) and every header a `Connection` header names (`strip_hop_by_hop`), then
  without `Content-Length`, `Expect`, `Host`, `Forwarded`, `X-Request-Id`, every
  `X-Forwarded-*`, `X-Real-IP`, `True-Client-IP`, `X-Original-URL`, `X-Rewrite-URL` and the
  method overrides `X-HTTP-Method-Override`, `X-HTTP-Method` and `X-Method-Override`
  (`DROPPED_REQUEST_HEADERS`);
- then the edge's own, in place of any the client sent: `Host` (the web host, in canonical form),
  `X-Forwarded-For` (the peer address the accept loop saw; an IPv4-mapped one as its IPv4),
  `X-Forwarded-Proto` (`https`, or `http` on a plaintext door), `X-Forwarded-Host` (the web
  host), `Forwarded` (RFC 7239, `for=<peer>;proto=<proto>;host=<host>`, an IPv6 peer as
  `"[<address>]"`) and a fresh `X-Request-Id` (a UUID);
- `Connection: close`, so SY.web closes first (see Errors and limits); a WebSocket handshake gets
  `Connection: upgrade` and `Upgrade: websocket` in its place, and its `Sec-WebSocket-*` headers
  pass as the client sent them;
- every cookie pair the client sent whose name is a token, whatever the name and whatever the value
  (A-351; stage 2.2 §3.1), in their order, in one `Cookie`, each after the first behind a `;` and a
  space; with none left, no `Cookie` at all (`client_cookies`). Every `Cookie` the client sent is
  split at each `;`, and the spaces and tabs around each pair go. A value is not checked: browsers
  send values with spaces, commas and quotes. The split at every `;` and the name's check are the
  safety, so only a pair whose name is not a token (a space or a separator in it, or no name at
  all: no `=`, or `=value`) stays out, and the pairs beside it pass. Fluxbee's own cookies
  (`__Host-fluxbee_*`) reach SY.web too, which checks the session (stage 2.1 §4) and removes them
  before any upstream (stage 2.2 §4.3). Every `*.fluxbee.ai` host is one site (io-web-v2 §13.1,
  decision 4): a cookie that Fluxbee Cloud, or any host of the site, sets with `Domain=fluxbee.ai`
  reaches every exposure and so every upstream, which is why Cloud's own credentials must be
  host-only `__Host-` cookies. The edge reads no session and logs no cookie. The main name's
  routes get no cookie (`/e/`'s allowlist);
- the client's body, as it comes (`DemandBody`, so the door's pace still applies while SY.web waits
  for it), never gathered. hyper frames it again: `Content-Length` when its size is known,
  chunked otherwise. hyper's client takes a GET or a HEAD of unknown size for bodiless and would
  drop its body, so the edge asks for chunked itself whenever the size is unknown; and hyper sends
  no `Content-Length` for an empty body, which some servers answer 411 on a POST, so a client's
  `Content-Length: 0` goes on as it came on any method but GET and HEAD (`io_web_request`). A
  client's `Expect: 100-continue` is answered by the edge's own server when SY.web starts reading
  the body. `Authorization` passes as the client sent it.

**What the client gets** (`from_io_web`): SY.web's status and headers, without the hop-by-hop ones
and those SY.web's `Connection` names, and without a `Content-Length` that a `Transfer-Encoding`
overrode (`strip_io_web_response_headers`). The body streams frame by frame as SY.web sends it,
through the door's paced stream, never gathered and never compressed, and hyper frames it again.
The edge adds HSTS on a TLS door and nothing else (see the door's headers above): the table's
headers are SY.web's (stage 2.2 §4.4, §4.5). An error in SY.web's body (SY.web's cut, io-web-v2
§13.4) ends the client's connection.

**WebSockets** (stage 2.2 §3.1): `Upgrade: websocket` on a GET whose `Connection` names `upgrade`
reaches SY.web with the handshake's pair. On SY.web's 101 to it, and only when that 101 switches to
`websocket`, the client gets a 101 with SY.web's headers (as above), `Sec-WebSocket-Accept`,
`-Protocol` and `-Extensions` as SY.web sent them, and `Upgrade: websocket` and
`Connection: upgrade`, which the strip removes and hyper never adds to a 101
(`switched_to_websocket`). Any other 101 is the fixed 502 below. Then the tunnel (`tunnel`) copies
bytes both ways as they come, each piece flushed at once:

- **It runs in its connection's scope** (`ConnectionTunnel`, `serve_http`). hyper's connection
  resolves the moment it hands its stream over, which would drop the door's permit and the
  address's slot, and the 101's empty body would give the request's slots back (A-90). So the
  tunnel runs where the connection ran and holds all four until it ends.
- **The first end ends both sides,** the client's or SY.web's, a close or an error: SY.web's side
  is dropped at once, and the client's stream is closed, a close the door's pace bounds.
  `copy_bidirectional` would half-close and wait for the other side, and a client that never
  closed would keep its slots. SY.web's cut is such an end.
- **The pace** applies to what the edge writes to the client, never to what it waits to read: an
  idle WebSocket is never taken for a slow client, and one that stops reading what the edge writes
  is cut after 30 s.

**Errors and limits:**

- **Any failure to get SY.web's response head** answers `502 UPSTREAM_UNAVAILABLE`, with a fixed
  message and the request id, in the body (`request_id`) and in `X-Request-Id`
  (`io_web_unavailable`). That is: no upstream, a refused connection, a TLS handshake the edge
  refuses (SY.web's certificate does not verify), SY.web refusing the edge's certificate, a reset
  or a close before the head, a `101` to what is no WebSocket handshake or one that switches to
  anything but a WebSocket, and the connect timeout. In TLS 1.3 SY.web's refusal
  (`access_denied`) is the first thing the edge reads after it sends the request: the edge's
  connect succeeds first. The detail (`IoWebFailure`) goes to the edge's log only.
- **The client's own body failing before SY.web's head** is no failure of SY.web's: it is not
  counted, not in `last_failure`, and logged at DEBUG. The client gets `408 BODY_TIMEOUT` when the
  door's pace cut the body, as on `/e/`, and `400 BODY_INCOMPLETE` otherwise (a framing that does
  not parse, or a client gone mid-body, whose answer then reaches nobody) (`client_body_failed`).
- **`IO_WEB_CONNECT_TIMEOUT`, 5 s:** the TCP connection and the TLS handshake, together. Reaching
  SY.web is the edge's own work, and the only time it puts on SY.web.
- **No wait of its own after that** (stage 2.2 §3.1; 2.1's 30 s for the head and 30 s of silence in
  the body are gone): the edge waits for SY.web's head, and between its frames, as long as the
  client stays. A request ends when the client or SY.web ends it, or its connection's peer stops
  answering TCP keepalive. Archi's chat turn, which may take minutes (A-142), reaches the client.
- **`web_max_inflight`, 128 by default (0 turns it off):** the proxied requests in flight at
  once, each with its own connection to SY.web, each held from the request to the response's last
  byte, or to the end of its WebSocket, or to the end of the client's connection. A stream or a
  WebSocket holds its slot all its life; Archi's page holds one stream. One more gets a quick
  `503 WEB_BUSY` and never reaches SY.web; the refusals are logged at most once per 10 s, with their
  count.
- **`web_max_inflight_per_ip`, 16 by default (0 turns it off):** the share of those one client
  address holds, its IPv6 /64 as one (`PeerSlots`, A-90). One more gets a quick
  `429 WEB_PEER_BUSY` and never reaches SY.web.
- **`Connection: close` to SY.web:** SY.web closes each proxied request's connection first, with
  its TLS close_notify. The edge then drops it with that close_notify unread, so the connection
  ends in resets and neither side keeps a TIME_WAIT. No port of the ingress toward the motherbee
  waits after a request (A-90; seen on the wire on 8.x with 0.1.99). A WebSocket's connection ends
  with the WebSocket, by whichever side ends first.
- **hyper's buffer** on a connection to SY.web is 64 KiB (`IO_WEB_MAX_BUF`), as on the door's
  own connections.

**Logs:** the edge's lines name SY.web `io.web`, its name in the protocol. One INFO line per
request SY.web answers, `sy-edge proxied a request to io.web`. A
request SY.web does not answer is counted, and the failures are logged at most once per 10 s, as
the refusals at the cap are: the WARN `sy-edge: io.web did not answer proxied requests (502): ...`
carries `failed` (how many since the last line) and the last one's `error`. Each line carries
`request_id`, `method`, `host`, `path` without its query (stage 2's exchange code rides the query,
§11.3), `status`, `duration_ms` (to the response head, as before: a stream's or a WebSocket's life
is not in it) and `peer`, the WARN those of the last failure. A WebSocket logs one more INFO line
when it closes, `sy-edge: a WebSocket through io.web closed`, with the same `request_id`, `host`
and `peer`, `bytes_from_client` and `bytes_to_client`, `lifetime_ms`, `ended` (`client` or
`io.web`, the side whose end, or failure, ended it) and `error` (empty for a clean close). A
request the route's policy refuses, and a client's body that fails, are DEBUG lines. SY.web logs
the same request under the same `request_id` (stage 2.2 §4.8), so the edge's lines and SY.web's
join by it.

## Mesh messages

Handled one at a time in the loop at the end of `main`, except the door's four commands (the
three TLS ones and `EDGE_WEB_ROUTES`): the RPC profile sends those to their own channel
(`RPC_CH_TLS`, `build_sy_edge_rpc_profile`), and `run_tls_commands` answers each in its own task
over the shared state, so they never wait behind `EDGE_PUBLISH_BLOB` (up to 60 s) or a secret
resolution.

| Message | From | What happens |
| --- | --- | --- |
| `EDGE_OPEN_URL` | `SY.admin@motherbee` | Validate the row and upsert it by `ich`, persist the table, fetch its secret, reply `{status, ich, url}` (`apply_open_url`) |
| `EDGE_CLOSE_URL` | `SY.admin@motherbee` | Remove the row named by `ich`, or a channel's shared door named by `channel` (absent is `ok`, `closed: false`), persist (`apply_close_url`) |
| `EDGE_LIST_URLS` | `SY.admin@motherbee` | Return the rows without secret values, a door's with its `shared_door` (channel, pattern, headers, greeting method, whether it has a token) (`apply_list_urls`) |
| `EDGE_PUBLISH_BLOB` | `SY.admin@motherbee` | Validate, wait for the file, add the public row (`apply_publish_blob`) |
| `EDGE_UNPUBLISH_BLOB` | `SY.admin@motherbee` | Remove the public row by `publication_id` (`apply_unpublish_blob`) |
| `EDGE_TLS_STATUS` | `SY.admin@motherbee` | What the listener serves: mode, state, the leaf (`tls_status_answer`; shape in the TLS section) |
| `EDGE_TLS_RELOAD` | `SY.admin@motherbee` | Re-read the certificate once and swap it in place if it passes (`tls_reload_answer`; vault edge only) |
| `EDGE_ACME_CHALLENGE` | `SY.admin@motherbee` | Arm or clear a TLS-ALPN-01 challenge (`acme_challenge_answer`; vault edge only) |
| `EDGE_WEB_ROUTES` | `SY.admin@motherbee` | Replace the web hosts and their frame origins with the full set, keep it on disk, answer the set applied and the proxy's upstream (`web_routes_answer`; see Web hosts) |
| `VAULT_SECRET_CHANGED` | `SY.vault@<vault_hive>` | Re-fetch channel secrets; reload the certificate when the notice is about its key (below) |
| `CONFIG_GET` / `CONFIG_SET` | `SY.admin@motherbee` | The edge's own config (`apply_node_config`) |
| `NODE_STATUS_GET` | an orchestrator, or SY.admin / SY.vault of the same hive | Default status reply (`try_handle_default_node_status`) |

The nine `EDGE_*` commands are checked twice. The router delivers a protected SYSTEM action only
if `policy/system.rego` allows its origin (`prepare_local_delivery` in `src/router/mod.rs`; rule
(1) for the `EDGE_*` commands, rule (2) for `CONFIG_GET`/`CONFIG_SET`, rules (3)–(5) for
`NODE_STATUS_GET`). The edge then accepts an `EDGE_*` command only when the router-stamped
`src_l2_name` equals `EDGE_CONTROL_AUTHORITY`, `"SY.admin@motherbee"`
(`authorize_edge_service_command`; constant in `src/router/system_policy.rs`); a TLS or
web-routes command from anyone else changes nothing and gets `{status: "error"}`. A
VAULT_SECRET_CHANGED from any origin other than its vault is logged and ignored. SY.vault
addresses the notices about the edge's own secrets to it as a unicast; the router keeps
SY.vault's broadcast out of the DMZ (A-78, [SY.vault](sy-vault.md)).

Row checks on open (`validate_endpoint_row_for_open`): `ich` not empty; `inbound_family` not
empty and not `system`; a unicast row's `owner_l2_name` must be a fully-qualified `IO.*` node or
SY.cloud, Fluxbee Cloud's door, and no other SY node (`is_row_owner`), and, for `shared-secret`, it
needs a `secret` or `secret_ref`; a shared door has no owner and `auth_mode` `public`, a channel
name, a greeting and headers within the SDK's bounds (`fluxbee_sdk::shared_door`: at most 4 `when`
fields and 8 headers, names of at most 64 characters, never `authorization`, `cookie` or `host`)
and, when its greeting names a token, a `token` or a `token_ref` (`validate_shared_door`).

Who may open what is decided in SY.admin before the edge is asked: an `IO.*` node only for a
channel it owns (`authorize_channel_command`), the operator for any channel (SY.cloud's door with
`publish_cloud_endpoint`), and a channel's shared door only by the operator. See
[SY.admin](sy-admin.md).

## Web hosts

The hosts the door serves only through SY.web ([io.web v2](../io-web-v2.md) §11.1): the hosts of
the exposures Fluxbee Cloud publishes through SY.cloud, each `<label>.<main name>`
([io.web stage 2.1](../io-web-v2-stage-2-1.md) §2). SY.admin pushes them with `EDGE_WEB_ROUTES` at
each publish and unpublish, and every minute. Archi's host, `archi.<id>`, is one of them once
Cloud publishes it; SY.admin's `web:` declaration in hive.yaml is retired (stage 2.1 §0). The edge
keeps them in `WebRouteTable`, read by every request (see HTTP surface).

`EDGE_WEB_ROUTES` carries the full set, `{routes: [{host, upstream}], frame_origins}`, and
replaces it whole (`web_routes_answer`). `frame_origins` (since stage 2.2, §3.2) are the origins
that may frame the edge's own answers on a web host (see the door's headers): the page of the
Fluxbee Cloud that manages the hive, which SY.admin keeps as `cloud_origins` from
`publish_cloud_endpoint` (stage 2.2 §2) and names only when there is one; absent is none, and none
frames nothing. The payload refuses unknown fields, so an edge before 2.2 refuses a set that names
an origin whole and keeps its last one: every edge runs 2.2 before SY.admin names the first. A set
is refused, and the one served stays, when:

- it holds more than 64 hosts (`MAX_WEB_ROUTES`): SY.admin publishes at most 16 exposures
  ([io.web stage 2.1](../io-web-v2-stage-2-1.md) §2.1), and the edge keeps a looser bound of its
  own (§5.4), so no push grows the set every request scans past it;
- a host is not a DNS name once in `canonical_host` form: a port other than 443, a wildcard, an
  IP literal (`validate_web_routes`, `is_dns_host_name`);
- a host appears twice;
- an `upstream` is anything but `"io.web"`, SY.web's name in the protocol (`WebUpstream` admits
  no other; the edge never connects to a host or a port a route names);
- a host is the edge's main name, which would take `/e/` and `/public/` off it. The edge tells
  its main name from the certificate it serves (`main_certified_name`): its only DNS name (PROD
  before the combined certificate), or the one every other name lies under (after it, every web
  host, `<label>.<main name>`, lies under the main name). With unrelated names, or no certificate
  served (awaiting, plaintext), it cannot tell, and the check is skipped;
- a frame origin is anything but `https://`, a lowercase DNS host (`is_dns_host_name`: labels of
  letters, digits and inner hyphens; no wildcard, no IP literal) and an optional `:port` (1 to
  65535), with nothing else: no path, query, fragment, user, space, quote or separator
  (`is_frame_origin`). The edge checks the syntax only, so nothing can ride into its content
  policy as it came; SY.admin checks the rest of its rule (at most 4, no duplicate) before it names
  one.

The answer is `{status: "ok", routes, frame_origins, changed, persisted, upstream}`: the set served
from now on, in canonical form and sorted, its frame origins as given (`[]` for none), whether it
differs from the one before (a change of the origins alone is one), whether the file holds it, and
the proxy's way to SY.web (`WebProxy::upstream_status`), which SY.admin shows as `routes.upstream`
in `GET /web/status`:

- `state`: `ready`, or `unavailable` when the edge found no upstream at its boot; then `reason`
  says what is missing (the mesh TLS material, `hive_id`, `wan.uplinks`), and every web host
  answers 502 until it is fixed and the edge restarts;
- `last_failure`: the last proxied request SY.web did not answer, `{at, kind}` (Unix seconds, and
  `no_upstream`, `connect`, `handshake`, `connect_timeout`, `http_handshake`, `head`, or
  `switched_protocols` for a 101 to what is no WebSocket handshake or one that switches to anything
  but a WebSocket; `IoWebFailure::kind`), or null; never anything of the request. Since stage 2.2
  there is no `head_timeout`: the edge puts no time on SY.web's head. A client's own body that
  fails is never one.

The set is written to `web_routes_path` through a synced temporary file and a rename, only when
the file does not already hold it; a failed write is logged at ERROR, the set is served anyway, and
the next push writes it again. The file keeps `frame_origins` beside `routes`, and leaves it out
while there is none.

At boot the file is read before the door opens, so a restarted edge proxies a web host at once; no
file is no web host. It is read before any certificate: once the boot read of the
certificate serves one, a route that names the main name is dropped, logged at ERROR, and written
over at the next push (`WebRouteTable::forget_main_name`); a request for the main name gets the
door's routes in any case (`host_route`). A corrupt or unreadable file, or one holding a set over
the cap (more than 64 hosts; the edge never writes one), is an ERROR and starts with no web host
until SY.admin pushes the set again, within a minute; meanwhile the web host is an unknown host,
and gets the same 404.

## TLS and the certificate

The design is [ACME certificates for the public edge](../acme-edge-certificates-v1.md) §4. All of
it lives in `EdgeTls`, shared by the acceptor, the TLS command task, the system loop's vault
notices and the awaiting re-reads.

### Modes

`TlsMode::resolve`, from the `edge:` section (see Config):

| Mode | When | What it serves |
| --- | --- | --- |
| `vault` | `tls_vault_key` is set (it wins over disk files) | The secret under that key, `{"cert": "<PEM chain>", "key": "<PEM key>"}`, read with the edge's own ILK (`VaultSecretSource`, `VaultCallerOwned`). Its owner must be `SY.edge@<edge hive>` (comment in `packaging/hive.yaml.example`). The only mode that reloads and answers ACME. |
| `disk` | `tls_cert` and `tls_key` are both set | The two PEM files, read once at boot (`EdgeTls::from_disk`). |
| `plaintext` | none of them | No TLS. `add_hive` writes it only with `ingress.allow_plaintext: true`, never on port 443. |

An empty `tls_vault_key`, or only one of `tls_cert` and `tls_key`, is refused at boot.

### The checks

Material passes `tls_material::inspect`, the same function SY.admin runs before it stores a
certificate: the chain parses and is not truncated (more `BEGIN CERTIFICATE` markers than parsed
certificates, PB-2), the key matches the leaf, and the leaf is valid now (not expired, not before
its start) (`check_material`).

Two weak chains depend on what is served (`EdgeTls::apply_material`): a truncated chain, judged on
the certificates the parser kept, and a leaf with no intermediates, which strict clients (Go,
Python `ssl`, webhooks) refuse.

- **Something is served:** a reload that would replace it with a weak chain refuses it. Re-reading
  the chain already served is never a refusal.
- **Nothing is served** (at boot, while awaiting, a disk edge): the weak chain is served and logged
  at ERROR (`log_tls_chain_diagnosis`). An edge up on a weak chain beats an edge that is down.

### The acceptor

Every TLS connection is accepted with `tokio_rustls::LazyConfigAcceptor`, which reads the
ClientHello before a configuration is chosen (`accept_tls`, `EdgeTls::route_hello`):

| ClientHello | Configuration | Then |
| --- | --- | --- |
| ALPN exactly `["acme-tls/1"]`, and a challenge armed for its SNI (lowercase, no trailing dot) | that challenge's, with `alpn_protocols = ["acme-tls/1"]` | finish the handshake and close; HTTP is never reached |
| ALPN exactly `["acme-tls/1"]`, and nothing armed for its SNI, or no SNI | none | close |
| anything else, `acme-tls/1` mixed with other protocols included | the main one: the served certificate, empty ALPN list | the HTTP routes above |
| anything else, while awaiting | none | close |

One timeout, 10 s (`TLS_HANDSHAKE_TIMEOUT`), covers reading the ClientHello and finishing the
handshake, on every path. A client that sends nothing, or stops halfway, is dropped.

### The ACME challenge

SY.admin arms a challenge with `EDGE_ACME_CHALLENGE` while it orders a certificate (design §6).
The edge mints the TLS-ALPN-01 certificate itself, so no private key crosses the mesh
(`acme_challenge_certificate`):

- a fresh P-256 key and an empty subject;
- SAN = the name, which must be a DNS host name: no wildcard, no IP literal;
- the critical `acmeIdentifier` extension (RFC 8737) holding the digest. The digest must be 64 hex
  characters, checked before rcgen, which asserts its length.

The challenge's `ServerConfig` is built from a `CertifiedKey` directly
(`acme_challenge_server_config`). rustls' `with_single_cert` re-parses the leaf with webpki, which
refuses the unknown critical extension the certificate exists to carry.

An armed challenge lives in memory under its name until `ttl_secs` passes (600 s by default, 1800 s
at most) or a clear names the same digest. A newer arm replaces an older one, and a late clear
never removes it.

### Hot reload (PB-1, closed)

The main configuration sits behind a lock that each new connection reads. `EdgeTls::reload`:

1. reads the secret once (15 s, `VAULT_TLS_READ_TIMEOUT`; no retry loop on this path);
2. checks it;
3. swaps only when it passes. Connections already open finish on the configuration they started
   with. Identical material (the same chain) swaps nothing, and `loaded_at` stays.

Each read also records which vault write the edge serves: the secret's version and its metadata's
`updated_at`, both from the VAULT_GET answer. A vault rollback re-mints version numbers, so only
the pair names one write. A re-read of the chain already served moves the pair to the write just
read. (SY.vault answers a VAULT_GET with the record's metadata, the same a VAULT_GET_METADATA
returns, so the edge makes no second call; the router's edge gate admits only VAULT_GET anyway.)

A refusal keeps the current certificate and says why. When a serving edge gets no verdict from the
vault (`transient`) it logs a WARN, not the ERROR of a refused secret. Nothing exits, and reloads run
one at a time. Three things trigger one:

- `EDGE_TLS_RELOAD` from SY.admin.
- A `VAULT_SECRET_CHANGED` for the edge's own key (`tls_secret_change_action`; matched by key, not
  by `resource_type`). Put, rotate, rollback and SY.vault's boot re-announce all reload; the
  re-read tells a re-announce from a change, since a vault rollback re-mints version numbers. The
  reload runs in its own task, so the loop never waits on the vault for it. A delete keeps
  serving what is loaded; an assignment changes nothing.
- The awaiting re-reads (next).

### Awaiting

A vault edge whose secret cannot be served at boot starts with no main configuration instead of
exiting (`start_vault_tls`). A missing secret used to crash-loop the unit, so a new ingress could
never answer the challenge for its first certificate. While awaiting it:

- answers armed `acme-tls/1` handshakes, closes every other TLS handshake, and never serves
  plaintext;
- re-reads the secret on its own and starts serving when good material appears
  (`run_awaiting_rereads`, `AWAITING_SCHEDULE`). A reload or a vault notice can get there first.

| The verdict it awaits on | Re-reads |
| --- | --- |
| `transient` (a cold boot: the vault is not up yet) | every 3 s for the first 2 minutes, then as below |
| `not_found`, `forbidden`, `invalid_material` | after 30 s, then twice as late each time, up to 5 min |

The reason is kept typed (`TlsRefusal::from_vault_error`) and reported by `EDGE_TLS_STATUS`. It is
logged at ERROR at boot and whenever it changes; repeats are a WARN, or DEBUG for the fast
transient re-reads.

| `reason` | When |
| --- | --- |
| `not_found` | the vault has no secret under the key (`KEY_NOT_FOUND`) |
| `forbidden` | the vault refused the edge (`UNAUTHORIZED`: a wrong owner, an inactive tenant) |
| `invalid_material` | the secret itself is wrong: no `cert`/`key`, a chain the checks refuse, a request or stored value the vault calls invalid (`INVALID_REQUEST`, `INVALID_VALUE`), or a value too large to hand over (`REPLY_TOO_LARGE`) |
| `transient` | no verdict on the secret (the SDK's `vault_gave_no_verdict`): the vault did not answer, its answer did not parse, or it could not do its job (`IDENTITY_UNAVAILABLE`, `STORAGE_ERROR`, `IO_ERROR`, `ENCRYPTION_ERROR`, `NODE_ERROR`, `MASTER_KEY_NOT_AVAILABLE`, and any code it may add) |

A refused reload uses the same reasons. SY.admin must not roll a certificate back on `transient`:
nothing was said about the secret.

### The fingerprint

Everywhere the edge reports one (`EDGE_TLS_STATUS`, the logs) it is the SHA-256 of the leaf's DER,
in hex (`tls_material::LeafInfo`), the same value SY.admin computes.

### The TLS commands

All three come from `SY.admin@motherbee` only, and answer `{status: "error", error}` when they
cannot run: another origin, an edge with no public listener, or a RELOAD or CHALLENGE on a
`disk` or `plaintext` edge.

| Command | Request | Answer |
| --- | --- | --- |
| `EDGE_TLS_STATUS` | `{}` | `status: "ok"`, `mode`, `tls_vault_key` (null unless `vault`), `state` (`serving` or `awaiting`), `reason` and `detail` (awaiting only), the served leaf (`leaf_pem`, `fingerprint`, `not_before`, `not_after`, `names` (its DNS SANs), `issuer`, `chain_len`, `loaded_at`), and the vault write it came from: `vault_version` (integer) and `vault_updated_at` (the secret's metadata `updated_at`, as SY.vault gives it). Times are Unix seconds. The two `vault_*` fields are null off the vault (`disk`, `plaintext`) and while awaiting; a `plaintext` edge is `serving` with null leaf fields. |
| `EDGE_TLS_RELOAD` | `{}` | One re-read and verdict: the STATUS fields after it (`vault_version` and `vault_updated_at` included), `changed`, and when refused `refused: {reason, detail}`. A refusal is still `status: "ok"`. |
| `EDGE_ACME_CHALLENGE` | `{name, digest, ttl_secs?}` to arm, `{name, digest, clear: true}` to clear; other fields are refused | `{status, name, armed, expires_at}`: what stays armed for the name after the command |

## Config

`hive.yaml`, section `edge:` (`EdgeSection`), each with an environment override
(`Config::load`):

| Key | Env | Default |
| --- | --- | --- |
| `listen` | `SY_EDGE_HTTP_LISTEN` (bypasses the role check) | none: no door |
| `endpoints_path` | `SY_EDGE_ENDPOINTS` | `/etc/fluxbee/edge.endpoints.json` |
| `publications_path` | `SY_EDGE_PUBLICATIONS` | `/var/lib/fluxbee/state/sy-edge/publications.json` |
| `web_routes_path` | `SY_EDGE_WEB_ROUTES` | `/var/lib/fluxbee/state/sy-edge/web_routes.json` |
| `blob_public_root` | `SY_EDGE_BLOB_PUBLIC_ROOT` | `/var/lib/fluxbee/blob/public` |
| `max_connections_per_ip` | `SY_EDGE_MAX_CONNECTIONS_PER_IP` | 256 (0: no cap) |
| `public_max_inflight` | `SY_EDGE_PUBLIC_MAX_INFLIGHT` | 128 |
| `public_max_inflight_per_ip` | `SY_EDGE_PUBLIC_MAX_INFLIGHT_PER_IP` | 8 (0: no cap) |
| `public_ready_timeout_ms` | `SY_EDGE_PUBLIC_READY_TIMEOUT_MS` | 60 000 |
| `web_max_inflight` | `SY_EDGE_WEB_MAX_INFLIGHT` | 128 (0: no cap) |
| `web_max_inflight_per_ip` | `SY_EDGE_WEB_MAX_INFLIGHT_PER_IP` | 16 (0: no cap) |
| `tls_vault_key` | `SY_EDGE_TLS_VAULT_KEY` | none |
| `vault_hive` | `SY_EDGE_VAULT_HIVE` | `motherbee` |
| `tls_cert`, `tls_key` | `SY_EDGE_TLS_CERT`, `SY_EDGE_TLS_KEY` | none |

Environment only: `CONFIG_DIR` (default `/etc/fluxbee`), `NODE_NAME`, `NODE_VERSION`,
`ROUTER_SOCKET` (default `/var/run/fluxbee/routers`), `UUID_PERSISTENCE_DIR` (default
`/var/lib/fluxbee/state/nodes`), `TTL` (16), `HANDLER_TIMEOUT_MS` (30 000), `MAX_INFLIGHT`
(1024), `RUST_LOG`.

hive.yaml only, outside `edge:`, for the proxy: `hive_id` (its mesh TLS material,
`/var/lib/fluxbee/tls/<hive_id>/`) and `wan.uplinks[0].address` (SY.web's host), the ones
add_hive writes for the ingress. Neither has an environment override: the upstream is never
anything but the motherbee the router dials.

`add_hive` writes the ingress hive.yaml `edge:` block (`resolve_add_hive_ingress_section` and the
template in `src/bin/sy_orchestrator.rs`): `ingress.listen` is required; `ingress.tls_vault_key`
is required unless `ingress.allow_plaintext: true`, and plaintext is refused on port 443;
`ingress.vault_hive` defaults to `motherbee`; `ingress.endpoints_json` is refused ("publish URLs
with externalize").

Live config: `CONFIG_SET` applies `log_level` at once (reloads the log filter); every other key
is answered as `restart_required` and not applied. `CONFIG_GET` returns the current
`log_level` (`apply_node_config`).

## State on disk

- `endpoints_path`: the channel table, rewritten after each open or close through a `.json.tmp`
  file and a rename (`persist_registry`). It keeps `secret_ref` and a door's `token_ref`, never the
  secret values (`registry_to_persisted_rows`). Read at boot so the edge starts with its routes.
- `publications_path`: the public artifact table, written to a `.json.tmp` with mode 0640,
  synced, then renamed (`persist_public_registry`, `write_state_file`). Each row holds
  `key_sha256`, never the capability key (A-82). A file written before 0.1.84 holds `key`: the
  first load hashes every key, rewrites the file without them, and logs one line with how many
  rows carried one (`load_public_registry`, `hash_capability_key`). The conversion is one way: an
  older edge cannot read the new file and would start with an empty public table. A load drops
  invalid rows and logs how many. Every write (a publication, an unpublication, the expiry reaper,
  `reap_public_registry`) happens while it holds the table's write lock: one writer of the file at
  a time, and always the latest table.
- `web_routes_path`: the web hosts, `{routes: [{host, upstream}], frame_origins}`
  (`frame_origins` left out while there is none), written the same way (see Web hosts).
- `blob_public_root`: read only. Filled by Syncthing from the motherbee.
- The node UUID under `UUID_PERSISTENCE_DIR`.
- Nothing about TLS: the certificate is read from SY.vault (or the disk files), and the armed ACME
  challenges live in memory only.

## Failure behavior

- **No usable certificate.** A vault edge starts AWAITING and re-reads on its own; the reason is
  logged at ERROR and reported by `EDGE_TLS_STATUS` (see TLS). A disk edge whose files do not load
  exits, and systemd retries every 5 s; so does an invalid TLS configuration. The port is never
  bound in plaintext in either case.
- **A bad new certificate.** A reload refuses it, keeps serving the current one and answers why;
  nothing restarts.
- **The certificate deleted from the vault.** The edge keeps serving what it loaded.
- **Bad files.** An unreadable or invalid endpoints file starts an empty table (every `/e/` gets
  404). An invalid publications file starts an empty public table. An unreadable or invalid web
  routes file starts with no web host, so a web host is an unknown host (404) until SY.admin's
  next push, within a minute.
- **SY.web down or refusing.** Each proxied request answers the fixed 502 with its request id, and
  the edge logs why, at most once per 10 s with the count; nothing restarts. No mesh TLS material,
  `hive_id` or uplink at boot: every web host answers 502 until it is fixed and the edge restarts
  (the boot ERROR says which, and so does `upstream` in the answer to `EDGE_WEB_ROUTES`). More than
  `web_max_inflight` requests at once: a quick 503; more than `web_max_inflight_per_ip` from one
  address: a quick 429.
- **SY.web slow or silent.** Waited for as long as the client stays, its head and between its
  frames: the edge puts no time of its own on it (stage 2.2 §3.1). A request, a stream or a
  WebSocket ends when the client or SY.web ends it, SY.web's cut included, or when TCP keepalive
  finds its peer gone, within two minutes. Until then it holds its slots.
- **Slow, stalled or greedy clients.** A client below the door's pace loses its connection, and
  the download, `/e/` or proxied slot it held: one that stops reading what the edge writes (a
  download, a stream, a WebSocket), and one that sends a body the edge waits for too slowly (`/e/`,
  or a proxied body: `408 BODY_TIMEOUT`). A head that does not arrive in 30 s, or an `/e/` body not
  whole in 30 s, ends it too. One address past its share of connections, downloads or proxied
  requests is refused (see HTTP surface).
- **Secret not fetched.** The channel answers 401 until a later `resolve_secrets` succeeds: on
  the next `EDGE_OPEN_URL` or the next VAULT_SECRET_CHANGED from its vault.
- **Owner down or slow.** 502 or 504 per request; the edge keeps running.
- **Router channel closed.** The loop ends, `main` returns, and systemd restarts the unit.

## Not there yet

- The edge issues nothing itself: SY.admin orders the certificate and stores it in SY.vault
  (design §6), or the operator puts a PEM chain and key there by hand. The edge answers the
  challenge and serves what the vault holds.
- One certificate for every name: the edge chooses no certificate by SNI. SY.admin's ACME client
  orders one that names the main host and every web host, and the edge terminates TLS for all of
  them (io-web-v2 §5, O6; §11.1).
- The proxy keeps no connection to SY.web between requests: each one is a new TCP connection and
  TLS handshake, closed by SY.web once its response ends (A-90).
- A web host is one host and one port: an application that serves its WebSocket on a port of its
  own (Odoo with workers) needs a second route, a change to the exposures' model decided when it
  comes (io-web-v2 §13.5).
- The `shared-secret` mode is one static bearer per channel. There is no other auth mode.
- The owner node's reply is always sent as `200 application/json`.

## Health

- `curl -s https://<public host>/healthz` answers `ok` (the route is served on the public
  listener itself).
- `systemctl status sy-edge` on the ingress hive. The log line
  `sy-edge public HTTPS frontend ready (TLS)` means the port is bound; `serving=false` on it means
  the edge is AWAITING a certificate.
- `EDGE_TLS_STATUS` (sent by SY.admin) says what the door serves, or why it awaits.
- The proxy: `sy-edge web proxy ready: web hosts go to io.web` at boot names the upstream, and
  each proxied request leaves its line, and each WebSocket one more when it closes (see The proxy
  to SY.web). On the motherbee, `GET /web/status` shows its upstream and last failure
  (`routes.upstream`), and the frame origins the edge took. Through the edge,
  `curl -s https://<exposure host>/.fluxbee/healthz` asks SY.web's own health check
  ([io.web stage 2.1](../io-web-v2-stage-2-1.md) §5.5); `archi.<id>` answers 404 until Cloud
  publishes it.
- The open channels: `GET /channels/externalized?edge_node=SY.edge@<ingress>` on SY.admin
  (`list_externalized` → `EDGE_LIST_URLS`).

## Links

- [SY.admin](sy-admin.md): `externalize`, `publish_cloud_endpoint`, `publish_artifact`.
- [SY.orchestrator](sy-orchestrator.md): `add_hive` for the ingress role, units, Syncthing.
- [SY.vault](sy-vault.md): where the TLS material and channel tokens live, and its notices to the
  edge (A-78).
- [ACME certificates for the public edge](../acme-edge-certificates-v1.md): the certificate, its
  checks and the three TLS commands.
- [The router](rt-gateway.md): the system policy that admits the `EDGE_*` commands.
- [Edge ingress spec v6](../edge-ingress-spec-v6.md): the design (ICH model, invariants).
- [io.web v2](../io-web-v2.md): the web hosts and the proxy to SY.web (§11).
- [Blob publication spec](../io-blob-spec-v1.md): curation and the public folder (SY.blob's).
- [Host posture spec](../host-posture-and-exposure-spec-v1.md): what is exposed on each role.
