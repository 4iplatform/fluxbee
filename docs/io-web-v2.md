# io.web v2: the edge as reverse proxy, Archi through Cloud, artifacts

*IO.web and IO.cloud are SY.web and SY.cloud, SY services, since 0.1.182
([io-to-sy-v1](io-to-sy-v1.md)); this design names them as they were.*

**Status:**

- The direction was agreed with the operator on 2026-10-22 and 2026-10-23.
- Stage 1 is designed and reviewed (§11):
  - release 0.1.84, the door ready for a second host, is validated on 8.x (2026-10-23; ledger
    0.1.84);
  - release 0.1.85, the proxy and io.web, is validated on 8.x (2026-10-24; ledger 0.1.85):
    `https://archi.<id>/` serves io.web's page through the edge.
- Next is stage 2, **redefined with the operator on 2026-11-13 (§12)**: io.web as a transparent
  reverse proxy for exposures that Cloud publishes and enables through io.cloud, each with its own
  host, its sessions minted from a one-time link, and enablements that expire. §12 supersedes §10's
  open questions and §9's step 2.
- Stage 2.1, §12.6's step 1, is complete (0.1.145 to 0.1.148; its gate passed on 2026-11-18). What
  is left was **redefined with the operator on 2026-11-19 (§13)**: a transparent proxy, straight to
  Cloud's iframe. §13 supersedes §12.3's two stages (own tab, then iframe), §12.4's limits per
  exposure, and §12.6's steps 2 and 3. Built and live in 0.1.150 and 0.1.151 (2026-11-19); the
  operator saw Archi working inside Cloud's iframe on 2026-11-20. **The track is closed.**
- FINDINGS A-89 and A-90, the proxy's and io.web's limits under load, are live since 0.1.99
  (2026-11-04, checked on 8.x):
  io.web's handshakes have slots of their own, and the proxy gives each client a share, has
  io.web close first and ends a stalled body.

**What this document is.** The single place that records where this track stands, so the next
iteration starts from here and not from the conversation. It supersedes:

- the io.web beta spec ([history](history/io-web-spec-beta-v1.md)), of which it keeps the reverse
  proxy to a fixed internal upstream over mTLS;
- the Archi-through-Cloud path of [host-posture §4.3](host-posture-and-exposure-spec-v1.md) and
  its decisions O5 and O6 (§5 below);
- a draft of 2026-10-22, *edge-publishing-v1*, never committed, that went too far (§8).

---

## 1. Decisions and principles

**What is needed** (the operator, 2026-10-23):

- **Publish Archi as a URL,** together with the Fluxbee tools that Fluxbee Cloud shows.
- **Publish artifacts:** HTML pages with their JS, and files for download.
- **No upload path.** *"Todos los archivos que suban van a venir por sus propios canales: wapp,
  slack, api"*; *"el upload lo hace el html de archi"*. Cloud exposes no chat for now.

**One door, several managers** (*"particionar el problema de entrada en una puerta, varios gestores
de problemas"*):

- **The edge is the door.** TLS, routing by host and path, generic protections (limits, methods,
  headers, slow clients). It has three surfaces (§3).
- **Each manager is an IO node and handles its own security,** *"como fue pensado siempre"*.
  - io.cloud handles Cloud.
  - io.web handles Archi's sessions and the tools behind the proxy.
  - Each channel's IO node handles its channel.
- **Sensitive things get their own host.** Archi lives on `archi.<id>`, never on the host of
  published content (D13).

**The principles for files** (the operator, 2026-10-22):

1. **Files move between hives only through Syncthing.** Nodes carry references, commands and
   metadata.
2. **Asset management is IO.blob's.**
3. **Whoever generates a file writes it into the blob first,** then asks IO.blob or SY.admin, with
   a command that carries the reference, to expose it.
4. **Files enter Fluxbee through the IO node that faces their source.** The node fetches them by
   reference, as io.slack does with Slack's files.
5. **The edge publishes the URL that connects to the asset.** It manages no assets.

**How to proceed** (the operator, 2026-10-23):

- **Fluxbee has many legs; this is not a security track only.** A new piece is a first-class
  citizen of the system (§6).
- **Design and build from the outside in:** the skeleton first, then the organs (§9).

---

## 2. What exists (verified in the code, 2026-10-23)

**The edge** (`src/bin/sy_edge.rs`) serves four routes: `/e/:ich`, `/e/:ich/*extra`,
`/public/:key` and `/healthz`.

**`/e/<ich>`, the channels,** works as designed in [edge v6](edge-ingress-spec-v6.md):

- **The HTTP request becomes a Fluxbee message** to the IO node that owns the channel.
- **The answer is always `200 application/json`.** The node sets neither the status nor any header.
- **The whole message is capped at 64 KiB:**
  - the router closes a node's socket on a frame over 128 KiB;
  - the body travels inside the JSON, escaped as text or in base64 (+33 %);
  - so the edge keeps half the frame as a margin.
- **This is enough for the channels.** None sends a file in its webhook: they send a reference, and
  the node fetches the file.
  - **WhatsApp** sends a `media_id`. io.wapp has to fetch the media from Meta's API, which is
    planned in its code but not built; io.wapp is test-grade.
  - **Slack** does not use the edge. io.slack opens an outbound connection (Socket Mode) and
    downloads attachments by their private URL. Slack accepts Socket Mode only for apps installed
    in one's own workspaces: an app distributed publicly would receive its events over HTTP,
    through `/e/`, with small payloads.
  - **io.api** rejects attachments. An integrator that needs to send a file would send a link, and
    io.api would fetch it.

**`/public/<key>`, single-file artifacts** ([io-blob-spec-v1](io-blob-spec-v1.md)):

1. A node on the mesh calls `publish_artifact` on SY.admin.
2. IO.blob@motherbee copies the file to `public/<sha256>`.
3. The Syncthing folder `fluxbee-blob-public` carries it one way to the ingress.
4. The edge serves it from that local copy.

The key is a 256-bit capability, valid for at most 30 days.

- **HTML is one sandboxed page** that can load nothing external.
- **Other files** download named by their hash.
- **The only publisher** is ai.generic's `publish_html_page`.

**The real reverse proxy** (browser → edge → internal HTTP service) was the third surface in the
io.web beta spec. It was never built.

**The mesh socket cannot carry web traffic.** It holds 128 KiB per message and does not stream.

**Archi** listens only on `127.0.0.1:3000` of the motherbee, with no authentication (D4, D10).

- It streams its chat with server-sent events.
- It accepts uploads: software up to 128 MiB, attachments up to 8 × 10 MiB.
- Today it is reached on the motherbee or through an SSH tunnel.

**io.cloud** runs on the motherbee.

- Cloud presents a fixed bearer, and the edge compares it on the `/e/` row before forwarding.
- io.cloud handles the tenant and permissions, and relays Cloud's operations to SY.admin.

**io.web** exists only as a name: in the orchestrator's list of core IO runtimes, and in a vault
check.

**Defects found in what exists** (FINDINGS A-81..A-86):

- **A-81:** an agent on a worker cannot publish.
- **A-82:** the edge logs capability keys.
- **A-83:** an unbuildable response answers an empty 200 without security headers.
- **A-84:** `bundle_upload` follows symlinks and extracts with no caps.
- **A-85:** io.slack's file fetch has no timeout and buffers everything.
- **A-86:** stalled readers can block the edge's downloads.

---

## 3. The target architecture

| Surface of the edge | For | Behind it | State |
| --- | --- | --- | --- |
| `/e/<ich>` | the channels: HTTP to a Fluxbee message | the channel's IO node | built, kept |
| `/public/…` (later renamed) | artifacts: static files and pages | the edge's local copy of `public/`, brought by Syncthing | built, to improve (§7) |
| reverse proxy | applications: Archi, Fluxbee tools | io.web, over an internal HTTP channel | to build |

**The internal HTTP channel:**

- HTTP with mutual TLS from the ingress to io.web, on a new port of the motherbee.
- It accepts only the ingress's mesh certificate. The motherbee already accepts the ingress on its
  mesh ports; this is one more, with the same logic.
- It carries streaming in both directions: pages, Archi's event stream, uploads to Archi.
- **The edge connects only to that fixed upstream,** never to a host or port named in a request or
  a route (from the beta spec).

**Placement:**

| Piece | Where | Why |
| --- | --- | --- |
| SY.edge | ingress | the door |
| io.cloud | motherbee | it sends commands to SY.admin, which refuses every caller on an ingress (A-62); it reads identity, which the ingress does not hold |
| io.web | motherbee | next to Archi, which listens on loopback (D4); the load of a few operators |
| IO.blob | motherbee | as today |
| artifacts | served by the edge from its copy of `public/` | downloads never load the motherbee, which curates each file once |

**No manager runs on the ingress.** It would put the managers outside the door: a compromised
ingress would control Cloud and Archi, not only see traffic. **No new hive** (the operator).

---

## 4. Archi through Cloud

1. **The code.** The operator, logged into Cloud, asks for Archi. Cloud asks SY.admin, through
   io.cloud, for a one-time code: about 120 s, bound to the Archi host, single use, logged.
2. **The exchange.** Cloud opens `https://archi.<id>/<exchange path>` top-level, never embedded
   (D9). The edge routes it to io.web, which redeems the code and sets a session cookie for that
   host only.
3. **Every later request:** the edge proxies it to io.web, io.web checks the session and passes the
   request to Archi on loopback.

- **Archi does not change** (D10).
- **Uploads** made from Archi's page travel through the same proxy into Archi, which writes them
  into the blob.

**What it needs outside the code:**

- the DNS record `archi.<id>`, made by hand by the operator (D12);
- a certificate for that name, issued by SY.admin's ACME client (0.1.82), which now serves more
  than one name;
- the edge choosing the certificate by name.

---

## 5. What changes in the October decisions

| Decision | Was | Now |
| --- | --- | --- |
| O5 (trust anchor for Archi through Cloud) | (a) end to end: the edge passes `archi.<id>` through by SNI without opening TLS; Cloud signs the mint with a key pinned on the motherbee | The edge terminates TLS and proxies. io.web owns the sessions, as each IO node owns its security. Signing the mint is still open (§10). The residual is the one io.cloud already has: a compromised ingress sees live traffic, and could ride a live session |
| O6 (certificates) | each holder its own certificate; io.web's for `archi.<id>` through the passthrough | the edge holds the certificates of every host it terminates, all issued by SY.admin's ACME client |
| D7, D13, D14 | io.web v2 = session-gated Archi plus artifacts; Archi never shares a host with tenant content; io.web handles artifacts | kept. Artifacts are served by the edge from `public/`, and managed by IO.blob with SY.admin |

---

## 6. io.web and the proxy as first-class citizens

A new node is not a special case. Every leg of Fluxbee has to know it:

| Leg | What it means here |
| --- | --- |
| Packaging | the runtime in the `.deb` and `base-nodes.json`; core-update and rollback like any node |
| Orchestrator | placement, spawn, the watchdog, reconcile, removal; inventory and versions |
| Control plane | CONFIG_GET/SET through the common IO control plane over the SDK's (`managed_control_plane.rs`); no field in stage 1, so it boots CONFIGURED on its defaults and is FAILED_CONFIG only for a config it refuses; the config contract documented ([sy-web.md](nodes/sy-web.md)) |
| Identity | its ILK in the root tenant, like the other system IO nodes |
| Vault | its secrets (for example the key that signs sessions) by `vault_ref` |
| SY.admin | the actions and HTTP routes that declare proxy routes and mint codes; `mesh_access` rows; the action catalog |
| Router and policy | its name and the messages it exchanges; whatever the system policy needs |
| The edge | the third surface: proxy routes pushed by SY.admin, rebuilt after a reimage, one certificate with a name per host |
| Cloud | the operation that asks for the code, relayed by io.cloud (the Cloud tables and catalog) |
| Archi | its tools and handbook, and its write list if new actions mutate |
| Observability | logs in its unit's journal (its mesh messages are all system ones, which the router stream does not copy); `NODE_STATUS_GET` with the port's state in `extensions.web`; health in `ops.py health` |
| Posture | the new motherbee port, 9200; no role writes host rules today, and the parked host-posture stage 4 must admit tcp 9200 from the ingress; the ingress's outbound connection |
| Docs and tests | node page, references, unit tests, CI, the gate on 8.x |

The edge's new surface has the same list from the edge's side.

---

## 7. Artifacts: what stays to decide

To be designed after the proxy. What is known:

- **Served by the edge** from its local copy of `public/` (§3), with SY.admin as the authority and
  IO.blob as the manager.
- **The operator's earlier answers (2026-10-22):**
  - a secret link that keeps its URL across versions;
  - expiry when asked for;
  - static content only.
- **Open:**
  - is an artifact one self-contained HTML page, or a multi-file site? Pages like Claude's
    artifacts are one file that loads libraries from a CDN, which today's sandbox blocks;
  - who publishes besides the agents (Archi, the operator);
  - original names on download.
- **Lessons from the reviews of the withdrawn draft** (§8), to reuse:
  - The edge cannot message SY.admin. Any reconcile is SY.admin polling the edge.
  - The edge stores and logs only `SHA-256(key)`.
  - A release switch carries a generation that never goes back.
  - An HTML page needs a content policy that names its own path, not `'self'`.
  - Names go out with RFC 6266 `filename*`.
  - Ownership is bound to an ILK, never to a node name.
  - Every new action needs its `mesh_access` row, its policy class, Archi's write list, and the
    Cloud tables.

---

## 8. Withdrawn (do not propose again without a new reason)

From the draft of 2026-10-22:

- **Uploads through the edge,** and an inbox folder from the ingress to the core: files enter
  through their own channels.
- **The edge as a proxy for files instead of a local copy:** files move through Syncthing.
- **A common fetcher for Cloud-provided URLs** (`ingest_file`), multi-file site bundles, per-tenant
  quotas, SQLite ledgers. None is needed for the current goal. They may return with a concrete need.

---

## 9. Next: from the outside in

A proposal to discuss with the operator before any code:

1. **The skeleton.**
   - io.web boots as a managed node: config, status, logs, inventory.
   - SY.admin pushes the edge a proxy route for `archi.<id>`.
   - The edge reaches io.web through the internal channel.
   - The browser gets one page from io.web through the edge, with a valid certificate for
     `archi.<id>`.
   - Archi stays out of it until there are sessions.
2. **The organs, one at a time,** each with its own review and gate:
   1. sessions from Cloud's one-time code, and Archi behind them;
   2. the operator's own way in (without Cloud);
   3. artifacts (§7);
   4. other Fluxbee tools behind io.web.

---

## 10. Open questions

1. **The mint.** Does Cloud sign its request with a key pinned on the motherbee, so a compromised
   ingress cannot ask for codes (O5's remaining half)? Or is Cloud's bearer through io.cloud enough,
   as for every other Cloud operation?
2. **Who may enter Archi.** Archi has no notion of users: whoever enters is "the operator". Does
   Cloud decide who is an operator (D8)?
3. **The operator without Cloud:** the motherbee or an SSH tunnel, as today, or io.web's own login.
4. **Which other Fluxbee tools** go behind io.web.
5. **The routes declared to the edge:**
   - only by host (`archi.<id>` → io.web);
   - or also by path on the main host;
   - and who may declare them: SY.admin only, from configuration.

---

## 11. Stage 1: the skeleton (design, reviewed 2026-10-23)

**Goal.** From a browser outside, `https://archi.<id>/` answers a page served by io.web on the
motherbee, through the edge, with a valid certificate. Archi stays out until sessions exist
(stage 2). This answers §10.5 for now: routes by host only, declared by SY.admin from
configuration.

**One review round** (fit with the code, security) split it into two releases. The certificate
for two names goes first, alone with the door's own fixes, because it is the piece that can take
PROD's `/e/` down.

**DNS (done, 2026-10-23):** `archi.hive-k3m9x7q2.fluxbee.ai` is a CNAME of `hive-k3m9x7q2.fluxbee.ai`
(71.182.182.80). The domain has no CAA record.

### 11.1 Release 0.1.84: the door ready for a second host

**Validated on 8.x (2026-10-23).** A-81 ran without the model, through a mesh client carrying
a test agent's identity. See the ledger's 0.1.84 entry.

1. **The declaration.** The motherbee's `hive.yaml` gets `web: {archi: true}`.
   - It needs at least one key: a bare `web:` reads as absent.
   - The host is derived: `archi.` + the host of `admin.public_base_url`. The domain never comes
     from code.
   - SY.admin reads it at boot and logs the declared host.
2. **One certificate for both names** (SY.admin's ACME client).
   - **What changes in the client:**
     - the settings hold a list of names;
     - one order carries every identifier, and every authorization is armed, readied, polled and
       cleared (the edge already keeps challenges per name);
     - the CSR carries every name, and coverage and chain checks run per name;
     - the status lists the names.
   - **`acme.json` keeps parsing,** with its `name` fields read as a one-name list. This is tested
     against PROD's file, so an upgrade never starts from an empty state.
   - **The transition is explicit,** as in 0.1.82, since a served certificate that misses a name
     only raises an alert and the issuance cap holds automatic orders:
     1. add `web:`;
     2. restart SY.admin;
     3. run `POST /acme/test`;
     4. run `POST /acme/renew`, which is forced and bypasses the cap.

     Removing `web:` takes effect at the next renewal.
   - **The main name is never held hostage.** When a combined order fails only on the added name,
     or the renewal is overdue, the client orders the main name alone. It keeps
     `name_not_covered` open, so the operator sees it.
   - **The public page will not show io.web's version:** Certificate Transparency logs publish
     `archi.<id>` anyway.
3. **The edge serves by host.**
   - **One canonical host per request:**
     - taken from the absolute-form authority if there is one, otherwise from the single Host;
     - two Hosts, or a Host that disagrees with the authority, gets 400;
     - lowercase, one trailing dot and `:443` stripped; other ports never match a route.
   - **Dispatch by host comes before any path route:**
     - a declared web host never gets `/e/` or `/public/` (D13). In this release it answers 404,
       with the security headers;
     - any other host keeps today's routes. Unknown hosts may move to 404 (host-posture §4.4) once
       nothing calls the edge by IP.
   - **Routing is per request,** never by SNI. With one certificate for both names, a different
     SNI gains nothing.
4. **The web routes reach the edge, and survive it.**
   - `EDGE_WEB_ROUTES {routes: [{host, upstream: "io.web"}]}` carries the full set. The edge
     accepts no other upstream.
   - SY.admin pushes it from its own 60 s loop, not the ACME loop, which runs every 6 h.
   - The edge keeps the set on disk, as it keeps its endpoints, so a restart serves it at once.
   - It travels on the edge's `tls` command channel, since the system loop can be held 60 s by a
     publication.
   - It is admitted only from `SY.admin@motherbee`. That means the router's edge command and
     response lists, `PROTECTED_SYSTEM_ACTIONS` and the policy's edge service actions, with both
     wasm files rebuilt.
5. **The door's own fixes:**
   - **A-87:** a single byte must not hold a connection forever. Connections are served with
     hyper's HTTP/1 builder and its head-read timeout, which starts before the first byte. There
     is no protocol sniffing and no HTTP/2: today h2 is reachable only by prior knowledge, and
     nothing uses it.
   - **A-86:** a minimum rate and an idle deadline, in a wrapper around every connection's
     stream, covering `/public`, `/e/` bodies and later the proxy. The peer address is kept, for
     the logs and for X-Forwarded-For later.
   - **A-88:** an `/e/` error never returns internal detail to the internet.
   - **A-83:** a response that cannot be built is a 500 with the security headers.
   - **A-82:** the edge stores and logs `SHA-256(key)`. Its `publications.json` is converted
     once, and the conversion is reported.
6. **In the same release:**
   - `turns.ctx`/`seq` and their index are dropped (step 2 of 2);
   - **A-81:** before taking its publication lock, SY.admin asks the producer's hive to send its
     blob folder (`sync_hint`, without waiting for idle), and waits up to 30 s for the file in the
     motherbee's `active/`. Any curate error releases what was curated.

**Gate:**

- **The certificate:**
  - `POST /acme/test`, then `/acme/renew`;
  - the served certificate names both hosts, and `/acme/status` lists both.
- **Hosts:**
  - `https://archi.<id>/` and `/e/…` on it answer 404, with a valid certificate;
  - on the main host, `/e/` (IO.cloud) and `/public` work as before.
- **Connections:**
  - a connection sending one byte, and one sending an h2 preface, are closed at the header
    timeout;
  - a restarted edge still answers 404 for the Archi host.
- **The rest:**
  - the columns are gone;
  - an agent on worker1 publishes a page.

### 11.2 Release 0.1.85: the proxy and io.web

**Validated on 8.x (2026-10-24).** The review added two rules this section did not have:

- a role-gated mesh server keeps no TLS sessions, so a resumed session never skips the registry;
- core IO runtimes run only in the root tenant and under their canonical names.

See the ledger's 0.1.85 entry and FINDINGS A-89..A-92.

1. **One shared module in the SDK** (behind a feature): the mesh TLS material and one reader of
   the hive registry. The router, SY.admin, the edge and io.web use it; today it is spread between
   the router library and the SY.admin binary.
2. **The edge proxies a web host to io.web.**
   - **The upstream:**
     - the host the ingress's router dials, on the port of one SDK constant shared with io.web
       (never 8443, which the handbook documents as the edge's old port);
     - its certificate is verified inside the handshake, with rustls' WebPki verifier over the
       mesh CA and the server name `motherbee`.
   - **Per-route policy:** in this stage, GET and HEAD only, with no body.
   - **Framing and headers:**
     - the framing is rebuilt: `Content-Length`, `Transfer-Encoding` and `Expect` are never
       copied, and any TE other than `chunked` is refused;
     - hop-by-hop headers, and the ones `Connection` lists, are stripped first;
     - the edge then sets its own `X-Forwarded-*`, `Forwarded` and `X-Request-Id`, replacing any
       the client sent (with `X-Real-IP`, `True-Client-IP`, `X-Original-URL`, `X-Rewrite-URL`);
     - Upgrade, CONNECT and TRACE are refused;
     - hop-by-hop headers are stripped from responses too.
   - **Errors and limits:**
     - an upstream failure is a fixed 502 with the request id;
     - a cap on in-flight proxied requests answers a quick 503;
     - the upstream connect and response-head have timeouts.
3. **io.web:** a new managed IO runtime, a first-class citizen (§6).
   - **Where it runs:** crate `nodes/io/io-web`, the motherbee only (a fail-closed self-check),
     the root tenant.
   - **Its configuration:** the common IO control plane, CONFIG_GET/SET. The port comes from the
     shared constant.
   - **How it starts.** `base-nodes.json` lists it with `boot: false`, so it runs only where the
     operator starts it: `run_node IO.web@motherbee` in the root tenant, one explicit step that
     the ledger records, as for any new runtime on an existing hive.
   - **TLS:**
     - its server certificate is the motherbee's mesh leaf;
     - a client verifier admits only a certificate whose hive the registry lists, live, with the
       role `ingress`;
     - connections from a hive that leaves the registry are cut, as the router does.
   - **What it serves:**
     - `GET /`: a minimal page, with no version and nothing internal, carrying
       `frame-ancestors 'none'`, `nosniff` and a strict CSP;
     - `GET /healthz`;
     - everything else is 404.
   - **Like any node:** NODE_STATUS_GET, logs in its unit's journal (as io.blob and io.cloud; the
     router stream carries messages, not node logs), inventory, upgrades with the core.
4. **The operator:**
   - `GET /web/status` (`web_status`) shows the host, the certificate's names, the route the edge
     acknowledged, and io.web's state;
   - `ops.py health` prints a `web` line.

**Gate:**

- the page is served from outside;
- worker1 is refused at io.web's handshake;
- a POST is refused at the edge;
- the restart and route checks of 0.1.84 still pass.

### 11.3 Before stage 2 (sessions)

These come from the security review:

- a `__Host-` session cookie;
- CSRF by exact Origin against `https://archi.<id>`, never against the Host header;
- the edge passes only `__Host-` cookies on the proxy, and none on the main host;
- proxy logs carry paths without their query, so the exchange code never reaches a journal;
- io.web answers 401 from the headers before reading any body;
- large bodies only on upload paths, counted on the bytes streamed.

---

## 12. Stage 2 redefined (the operator, 2026-11-13): exposures through io.web

The operator's words are quoted in Spanish; everything else is the decision as agreed in that
conversation. The code was read first: §12.1 is what exists today.

**Status:** stage 2.1, §12.6's step 1, is complete: built in four releases
([io-web-v2-stage-2-1.md](io-web-v2-stage-2-1.md) §8), live in 0.1.145 to 0.1.148, and its gate passed
on 8.x with 0.1.148 (2026-11-18). R1 (the SDK's messages and the reserved
vault prefix) and R2 (the router) came first; R3 brought SY.admin's
exposures (the registry, the actions only Fluxbee Cloud asks for, the certificate's names read
live) with the edge, io.web and io.cloud; R4, Cloud's catalog, opened them to Cloud. hive.yaml's
`web:` is retired with R3: Archi's host is the exposure Cloud publishes.

### 12.1 What exists (read in the code, 2026-11-13)

- **The pipe is built and secure** (0.1.84–0.1.85, its limits 0.1.99):
  - the edge terminates TLS with one ACME certificate, a name per host, and routes by host;
  - it connects to one fixed upstream only, io.web on the motherbee's port 9200, over mutual TLS;
  - io.web admits only the mesh certificate of a connected ingress, re-checked during the
    connection;
  - the edge rebuilds the framing, strips the hop-by-hop headers both ways, sets the forwarding
    headers itself (never the client's), and drops the method overrides and URL-rewrite headers;
  - it paces slow clients and gives each client a share.
- **The forwarding is not built.**
  - The edge's web surface takes GET and HEAD only, with no body and no upgrade (no WebSockets),
    HTTP/1 only (`web_policy_refusal`, `serve_http` in `src/bin/sy_edge.rs`).
  - io.web reads no request body and forwards nothing: it serves its own placeholder page
    (`respond` in `nodes/io/io-web/src/web.rs`). Archi is not behind it yet.

### 12.2 The model

- **io.cloud is the root door** into the hive, its token set by hand. *"Esa primera entrada da la
  capacidad de exponer lo demás"*: every exposure is asked for by Fluxbee Cloud only, through the
  edge and io.cloud to SY.admin, the standard path of Cloud's commands. Nothing else may ask for
  one (*"el pedido de exteriorizar viene por io.cloud solamente"*).
- **An exposure is one external URL on a host of its own, mapped to one internal upstream**, as a
  reverse proxy (*"io.web expone 1 url externo con uno interno"*). The upstream is fixed when the
  exposure is published and never comes from a request.
- **The upstreams allowed:**
  - Archi, always on the motherbee (the designed exception);
  - a third-party system in the infrastructure or on the same network: a hive by name (resolved
    to its internal address from the registry) or an internal address, and a port. Its own
    website, its JavaScript and its own API if it has one.
- **Never a Fluxbee service** (*"lo que no quería era un backdoor con un nodo hecho e instalado
  para Fluxbee"*): no exposure targets SY.admin, the router, identity, Syncthing, io.web itself or
  any managed node. Fluxbee's own functions always enter through an io.* node.
- **io.web runs on the motherbee and is the only hop from the DMZ inward.** It opens the
  connection to the upstream. An exposed service listens on the internal network and should have
  its own authentication, since it is reachable there without the proxy.
- **No third-party proxy product.** The pipe stays on hyper and rustls, as built; Pingora, a
  library, stays an option inside io.web if balancing, caching or retries are ever needed.

### 12.3 Access: publish, enable, sessions

- **Publish and enable are two steps** (*"no quede el url abierto para siempre con el mismo
  token"*).
  - Publishing creates the exposure, its host and its upstream, closed.
  - Enabling opens it for a window. Cloud asks for it through io.cloud, with the duration it
    chooses, capped at 8 hours and renewable.
  - Cloud may close it at any time (*"para ver si le baja o no el website al cliente"*). An
    enablement that ends without renewal closes the exposure by itself.
- **Each enablement mints a new secret,** the one that signs the exposure's sessions. Rotation is
  implicit; nobody rotates by hand as in v1 (*"tampoco quiero andar rotando como v1"*).
- **The way in:**
  - while the exposure is enabled, Cloud asks, through io.cloud, for a one-time access link:
    about 120 s, single use, bound to the exposure's host, logged;
  - the browser opens it, and io.web sets a session cookie for that host;
  - the session ends after 30 minutes idle, and at the end of the enablement at most.
- **Archi is used only from inside Cloud** (*"archi se usa sólo dentro del cloud"*).
  - Stage 2a: Cloud opens Archi in its own tab. The cookie is a host-only `__Host-` cookie,
    `Secure`, `HttpOnly`, `SameSite=Strict`, with §11.3's points.
  - Stage 2b: Cloud embeds Archi in its iframe (*"fluxbee cloud ahora es iframe"*). The same
    server-side session travels in a partitioned cookie (`SameSite=None; Partitioned`), with
    `frame-ancestors` limited to Cloud's origin and the request's Origin checked. The session lives
    in io.web and the cookie only carries it, so 2b changes no more of io.web (*"que la evolución de
    cookie a otra cosa sea fácil, no rehacer el io.web"*). Each browser's support of partitioned
    cookies is checked at 2b.

### 12.4 A transparent proxy, and a grade A

- **Every method with its body**, streaming both ways: forms, uploads (Archi takes up to 128 MiB),
  server-sent events, WebSockets, long-lived connections; limits and timeouts per exposure.
- **The forwarding headers** set by the edge only: `X-Forwarded-For`, `X-Forwarded-Proto`,
  `X-Forwarded-Host`, `Forwarded`; never the client's (as built).
- **The response headers** for a grade A on the usual scans (SSL Labs, Mozilla Observatory,
  securityheaders): `Strict-Transport-Security`, `X-Content-Type-Options: nosniff`,
  `Referrer-Policy`, `Permissions-Policy`, `Content-Security-Policy` with `frame-ancestors`; the
  ones that leak, such as `Server` and `X-Powered-By`, removed. TLS 1.2 and 1.3 only, with strong
  ciphers (*"recordar que tenga los X- necesarios ... para que el website no sea considerado
  clase C"*).

### 12.5 Open for the build

- Each exposure's host needs a DNS record and a certificate: the certificate from SY.admin's ACME
  client, as for `archi.<id>`. The DNS record by hand per host (D12), or one wildcard DNS record for
  the hive's names (a DNS record, not a wildcard certificate): the operator's call when the first
  third-party exposure comes.
- How a third-party upstream is declared (a hive and a port, or an internal address and a port)
  and the list of Fluxbee's own ports refused.
- The operator without Cloud (§10, question 3) stays as today: the motherbee or an SSH tunnel.

### 12.6 The build, from the outside in

1. **Exposures and access:** SY.admin's actions, from io.cloud only (publish, enable with its
   duration, disable, the one-time link) and Cloud's catalog; the edge's routes per exposure host
   and their certificates; io.web's sessions (the link redeemed, the cookie, idle and enablement
   expiry, the per-enablement secret in the vault). Behind it, io.web's placeholder page still.
2. **The transparent proxy:** io.web forwards to the exposure's upstream; the edge takes every
   method, bodies and upgrades on an exposure with a valid session; the response headers of §12.4.
   Archi in its own tab (2a).
3. **The iframe** (2b), when Cloud needs Archi inside its page.

Steps 2 and 3 became one step on 2026-11-19: §13.

Each with its review and its gate on 8.x. Stage 2.1's build design, with the operator's decisions
of 2026-11-13: [io-web-v2-stage-2-1.md](io-web-v2-stage-2-1.md). It corrects §12.1 and §12.2 where the
code differs: one certificate serves every host, a name per host; an exposure's host is
`<label>.<main host>`; Cloud-only needs a new rule, since Archi reaches every listed action today.

---

## 13. What is left, redefined (the operator, 2026-11-19): a transparent proxy, straight to Cloud's iframe

The operator's words are quoted in Spanish; everything else is the decision as agreed in that
conversation. The code was read first: §13.2. For what is left of stage 2, §13 supersedes §12.3's
two stages (Archi in its own tab, then in Cloud's iframe), §12.4's "limits and timeouts per
exposure", and §12.6's steps 2 and 3, which become one. Stage 2.1's exposures, links, sessions and
registry stay as built.

**Status:** agreed in the talk of 2026-11-19, the gate of §13.9 included. The build design is
[io-web-v2-stage-2-2.md](io-web-v2-stage-2-2.md). Built and live in 0.1.150 and 0.1.151 (2026-11-19), its
gate passed on 8.x; the operator saw Archi working inside Cloud's iframe in a real browser on
2026-11-20, the gate's last step. Closed.

### 13.1 Decisions

1. **What io.web is for:** the website of a system, with its backend, its JavaScript and its calls
   to its own server (*"la idea es que io.web sea para sistemas complejos o websites con backend o
   JS, llamados internos"*). Artifacts are not io.web's: a static file that the edge hands a
   browser, with everything it runs inside it (§7 is unchanged).
2. **Straight to the target: Archi inside Cloud's iframe** (*"el sistema final es io.web que este en
   un iframe dentro del sistema fluxbee cloud"*). There is no stage in its own tab first: the
   system is in alpha and has no users (*"tal vez valga la pena ir directo"*).
3. **A transparent reverse proxy.** What Archi does on its local port it does the same inside
   Cloud's iframe (*"archi deberia funcionar igual que como funciona dentro de fluxbee, en el puerto
   local, por eso el reverse proxy debe ser lo mas transparente posible"*). Fluxbee adds three
   things only:
   1. **the entry:** Cloud's one-time link, redeemed for the session cookie (built in 2.1);
   2. **the end:** a disable, an unpublish or the end of the access cuts everything of the
      exposure at once, what is open included (§13.4);
   3. **the permission** for Cloud's page to frame it (`frame-ancestors`; §13.7).

   It adds no time, no size and no rewrite of its own: the application's own rule (*"el timeout
   tiene que ser el de archi interno, el reverse proxy no veo porque tenga que cambiar la
   dinamica"*).
4. **One domain.** Everything runs under `fluxbee.ai`: Cloud's page on `cloud.fluxbee.ai` while
   Fluxbee Cloud's team develops it, the same domain afterwards (*"todo va a correr bajo
   fluxbee.ai"*). For the browser, Cloud's page and every exposure host (`*.hive-<id>.fluxbee.ai`)
   are then one site. The iframe is not a third party, and 2.1's cookie (`__Host-`,
   `SameSite=Strict`) travels inside it as it is, with no partitioned cookie. A hive with a domain
   of its own inside Cloud's iframe would need one; that is not a case today.
5. **The cookie stays.** The operator asked whether it could be avoided (*"si se pueden evitar
   mejor"*). A transparent proxy cannot avoid it: the browser must carry, on every request of the
   page (the HTML, its calls, its streams), something that shows it came in through Cloud, and only
   a cookie travels by itself without a change to the site.
   - A token in the URL breaks the sites that use absolute paths, and leaves the credential in the
     history and the logs.
   - With no session, the host is open to anyone for the whole window, and every host is public in
     the Certificate Transparency logs.
   - A header the site sends itself is no longer transparent.

   It costs nothing more: it is built (2.1), and decision 4 keeps it first-party.
6. **Only the web.** An exposure admits only the browser that came in through Cloud's link, so no
   script and no other system uses it. The API for machines stays io.api and io.cloud (*"abrir una
   api por el reverse proxy no es para eso"*). §12.2's "its own API if it has one", for a
   third-party system, becomes what its own page calls.
7. **A renewal interrupts nobody** (the operator's choice of option (a)):
   - a session passes to the exposure's new enablement on its next request: its cookie is signed
     again with the new key;
   - what is open is cut only when the exposure is left without access (§13.4).

   Cloud's way to throw everyone out is a disable and a new enable, as 2.1 §3.4 already had it for
   a stolen cookie. This replaces 2.1 §3.4's row for a renewal, where the previous enablement's
   sessions ran to its end.

### 13.2 What exists (read in the code, 2026-11-19)

**Archi's website** (`src/bin/sy_architect.rs`):

- axum, on `127.0.0.1:3000` unless `JSR_ARCHITECT_LISTEN` or hive.yaml's `architect.listen` says
  otherwise (:92, :235-237, :6450-6459). 2.1 §2.2 made Archi's address io.web's own constant; since
  that setting can move it, io.web reads the same one (for the build design).
- One HTML page at `/` (:7725-7727). Its JavaScript does everything on the same host, with URLs
  built from the page's own path (:19172-19183):
  - the chat, `POST /api/chat`, which answers when the agent's turn ends (:10068-10091); each model
    call may take up to 600 s (:259) and a turn makes several (FINDINGS A-142);
  - uploads, `POST /api/software/upload`, multipart, up to 132 MiB (:109-111, :6563);
  - the chats, `GET`, `POST` and `DELETE` under `/api/sessions` (:20911-20967);
  - the status every 15 s and the chats every 5 s, every 60 s and 15 s while the page is hidden
    (:19187-19190);
  - the live messages, an SSE stream (:21849): Archi reads its messages every 1 s and sends one
    event per new message, a ping every 5 s, and at most 16 streams (:8656-8660, :8691-8751).
- No WebSocket, no cookie, no `Content-Security-Policy`, no `X-Frame-Options`, and no check of
  `Host` or `Origin` (:9866-). Archi runs behind the proxy unchanged (D10).

**The edge** (`src/bin/sy_edge.rs`):

- An exposure host takes GET and HEAD only, with no body and no `Upgrade` (:4764-4800).
- It waits 30 s for io.web's response head, and cuts io.web's body after 30 s of silence (:4347,
  :4998). The first is A-142.
- It relays io.web's body frame by frame as each arrives (:5016-5040), and its paced stream
  writes through and holds nothing (:4240-4275). Neither the edge nor io.web compresses. An error
  in io.web's body cuts the client's connection.
- It sets the forwarding headers itself and never passes the client's; `Cookie` keeps only its
  `__Host-` pairs (:4835-, A-351).
- It adds its own security headers to every answer that lacks them (:3965-3977, :5929-5938):
  `cache-control: no-store`, `x-content-type-options: nosniff`, `referrer-policy: no-referrer`,
  `x-robots-tag`, and `content-security-policy: default-src 'none'; frame-ancestors 'none'`. It
  sends no `Strict-Transport-Security`.
- Its defenses, by default: 256 connections per address (:139); 128 proxied requests in flight, 16
  per address (:144-147); the pace it asks of slow peers.

**io.web** (`nodes/io/io-web/src/web.rs`) forwards nothing. Its own answers carry `default-src
'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'` (:518-532).

**The upstream** that SY.admin records has a kind, a hive or an address, and a port, and no scheme
(`WebExposureUpstream`, `crates/fluxbee_sdk/src/protocol.rs:797-805`).

### 13.3 The pass-through

- **Every method an application uses, with its body streamed** both ways and never held whole;
  never `CONNECT` or `TRACE` (a tunnel, an echo). HTTP/1.1 at the edge and at io.web.
- **No limit of the proxy's own:** no wait for an answer, no cut for silence, no size. The edge's
  two 30-second limits go for exposure hosts, which settles A-142 for the proxy. A connection ends
  when the browser or the application closes it, or when the access ends (§13.4).
  - The session's 30 minutes idle never end an open page: Archi's page calls every 5 to 60 s.
- **The defenses against whoever has no session stay** (§13.2). io.web answers 401 from the
  headers, before reading a byte of a body (2.1 §3.3), so no body crosses without a session.
- **Streams:** every frame goes on as it arrives, at the edge and at io.web, never gathered and
  never compressed, so an SSE event reaches the browser when the application writes it (*"que el
  texto fluya palabra por palabra en tiempo real"*). Archi's chat answers whole, at its turn's end;
  its live messages are the SSE stream. The gate measures the cadence: Archi's ping every 5 s
  arrives every 5 s.
- **WebSockets** (§12.4): `Upgrade: websocket` crosses the edge and io.web, which then copy bytes
  both ways; §13.4's cut applies to them.
- **The forwarding headers** are the edge's, and io.web passes them to the upstream with the public
  `Host`.
- **Cookies** (A-351): the system's own cookies pass. Fluxbee's (`__Host-fluxbee_*`) are removed
  before the upstream, and a `Set-Cookie` of that name from the upstream never reaches the browser.
  2.1's sliding cookie is added to proxied answers.
- **The application's headers pass untouched.** What Fluxbee adds is §13.7.

### 13.4 The end: what is open is cut at once

- io.web keeps, per exposure, what is open: requests waiting for the upstream's answer, streams and
  WebSockets.
- When the exposure is left without access, io.web cuts all of it at once (*"io.web mata el socket
  activo al instante y no espera a que termine ese request"*). That happens with a disable, an
  unpublish, or the end of its last enablement by io.web's own clock.
  - **A request still waiting** (Archi's chat): io.web answers 401 and closes its connection to the
    upstream. Archi gets what it gets today when its tab is closed mid-turn.
  - **An open stream:** io.web ends it, and the edge cuts the browser's connection. The browser's
    `EventSource` tries again, gets 401 and stops.
  - **A WebSocket:** both sides are closed.
- **A renewal ends nothing** (decision 7): the exposure keeps its access, and each session moves to
  the new enablement on its next request. A session that makes no request between a renewal and
  the previous enablement's end fails at its next one, and Cloud's link brings it back; Archi's
  page calls at least every 60 s.
- **The bound:** in 2.1's gate a disable reached io.web, acknowledged, in 0.57 s; the cut travels
  with it. 2.2's gate measures it.

### 13.5 Third-party systems: to keep in mind (the operator's example, Odoo; not urgent)

- An Odoo installed in the infrastructure and used through the edge is an exposure with the
  upstream `{kind: hive, hive: <worker>, port}`: recorded since 2.1, dialled from 2.2.
- **WebSockets on a second port.** From version 16, Odoo's live bus is a WebSocket at
  `/websocket`. With workers, Odoo serves it on a port of its own (`gevent_port`, 8072), apart from
  the web (8069). An exposure is one host and one port, so Odoo with workers needs a second route
  for that path: a change to §12.2's model, decided when Odoo comes.
- **Forwarding headers.** Odoo trusts them only with `proxy_mode = True` in its configuration;
  without it, it builds `http://` links. That is part of installing it behind Fluxbee.
- **The iframe.** Forum reports say Odoo's login page (and, in 17, its web client) sends
  `X-Frame-Options` and `frame-ancestors 'self'`, which refuse a frame from Cloud's origin. With
  the application's headers untouched it would not show in Cloud's iframe. When it comes, either
  io.web replaces those headers with Cloud's origin for that exposure (the one exception to
  decision 3), or the system opens in its own tab. To be read in Odoo's code then.
- **Two logins.** Fluxbee's cookie opens the door, like an invisible VPN, and Odoo keeps its own
  login. Single sign-on (OpenID Connect) comes later, with a prerequisite: a session knows its
  exposure but not its person, since Cloud's link names nobody. Cloud, which holds people's logins,
  would name the person in the link and be Odoo's OpenID provider. This meets §10's question 2
  (who may enter Archi). Fluxbee's cookie is `SameSite=Strict`, so a redirect back from an
  identity provider on another site arrives without it and gets a 401; Cloud, under `fluxbee.ai`,
  has no such problem.
- **The upstream's scheme** (http or https, and the certificate of an internal https upstream) is
  not recorded (§13.2). It is open until the first third-party exposure.
- **Cookies across the site.** Every `*.fluxbee.ai` host is one site (decision 4). An upstream can
  plant `Domain=fluxbee.ai` cookies into the other hosts, which is session fixation against another
  hive's system. Whether io.web strips the `Domain` attribute of an upstream's `Set-Cookie`, making
  it host-only, is a rewrite like the framing one: a question for the first third-party exposure.
  Cloud is safe if its own credentials are host-only `__Host-` cookies, a requirement on Cloud
  (build design §6).

### 13.6 Withdrawn

- Two stages, Archi in its own tab and then in Cloud's iframe (§12.3's 2a and 2b): straight to the
  iframe (decision 2).
- The partitioned cookie (`SameSite=None; Partitioned`): one domain does not need it (decision 4).
- Limits and timeouts of the proxy's own, per exposure (§12.4) or per kind of upstream (a proposal
  of 2026-11-19, with figures): the application's rule (decision 3).
- Sessions without a cookie (a token in the URL, or no session): decision 5.

### 13.7 The headers, and Cloud's origin (decided 2026-11-19)

**Two facts order it.**

- The scanners (SSL Labs, securityheaders, Mozilla Observatory) have no session. On an exposure
  host they see io.web's own 401 page; on the main host, the edge's answers. Only whoever came in
  sees the application's page. The grade A of §12.4 is therefore Fluxbee's own answers', and the
  application's answers follow decision 3.
- The edge adds its security headers to every answer that lacks them (`src/bin/sy_edge.rs:3965-3977`).
  Archi sends no CSP, so the edge would give its page `default-src 'none'; frame-ancestors 'none'`:
  no JavaScript, and Cloud's frame refused. The edge must change.

**The headers** (the operator approved the table):

| | Fluxbee's own answers (io.web's 401 and `/.fluxbee/*`, the edge's) | The application's answers |
| --- | --- | --- |
| Today's strict headers (`default-src 'none'`, `no-store`, `no-referrer`…) | stay | never added |
| `Strict-Transport-Security`, one year | added | added |
| `Permissions-Policy`, every feature off | added | not added: it could turn off something the application uses |
| `frame-ancestors` | Cloud's origins, in place of `'none'`: an ended session shows io.web's page inside Cloud's frame, not the browser's error | Cloud's origins, in a CSP header of its own |
| `X-Content-Type-Options: nosniff` | already there | added when missing |
| `Server`, `X-Powered-By` | — | removed |

- **Why a CSP header of its own:** the browser enforces every CSP header it gets, so Fluxbee's only
  limits who frames, and the application's CSP stays as it is.
- **Why no `Referrer-Policy: no-referrer` on the application's answers:** some applications
  (Django, for one) check `Referer` against CSRF on a POST.
- **The grade:** SSL Labs gives A+ only with HSTS. With HSTS and `Permissions-Policy`, Fluxbee's own
  answers carry every header the scanners ask for. Archi has no CSP of its own; one would be a
  change to Archi, later if wanted.

**Cloud's origin: a field of `publish_cloud_endpoint`** (the operator's call: *"vamos por el
comando"*).

- The hive learns its Cloud when Cloud's door is opened, before any exposure: io.cloud first, then
  Cloud's operations through it to SY.admin. Archi receives none of them and does not know it is
  exposed.
- `cloud_origins`: one or more `https://<host>` origins. More than one covers a move, while
  `cloud.fluxbee.ai` and the root live together. SY.admin keeps them in its exposures registry and
  sends them to io.web and the edge with its pushes; the field's checks are the build design's
  ([io-web-v2-stage-2-2.md](io-web-v2-stage-2-2.md) §2).
- Without one, nobody frames an exposure, which then works in its own tab only.
- Changing it is running the command again, which rotates Cloud's token, as every publish does. On
  PROD, whose door is published, that is one rotation when 2.2 arrives, and then one each time
  Cloud moves.
- **Considered, not taken:**
  - A DNS TXT record for the whole domain (for example `_fluxbee-cloud.fluxbee.ai`): one edit for
    every hive. But SY.admin resolves addresses only, with the system's resolver
    (`src/bin/sy_admin/acme.rs:2041`), so a TXT needs a new DNS library. And without DNSSEC the
    answer is not authenticated, while this datum is the permission to frame Archi.
  - A field of `enable_exposure`, named by Cloud at each enable.

### 13.8 The `Origin` check on what writes (decided 2026-11-19, option (a))

- **Why.** Every `*.fluxbee.ai` host is one site (decision 4), and `SameSite=Strict` stops other
  sites only, never a sibling. Take a page on a sibling host, such as a third party's exposure on
  another hive with a hostile page or an XSS. While the operator has Archi open, it can send `POST
  https://archi.<id>/api/chat`: the browser attaches the session cookie, io.web forwards it, and
  Archi takes it as typed by the operator. The page cannot read the answer, but the message goes
  in. `/api/chat` needs no `session_id` (`src/bin/sy_architect.rs:440-445`) and reads its body as
  JSON whatever its `Content-Type` (:10068-10080), so a plain form, which a browser sends with no
  preflight, is enough.
- **The rule.** io.web answers 403, and forwards nothing, when a request writes (POST, PUT, PATCH,
  DELETE) or opens a WebSocket without coming from the exposure's own page.
  - From its own page means `Sec-Fetch-Site: same-origin` (or `none`), which every current browser
    sends.
  - Without that header, it means an `Origin` equal to `https://<the exposure's host>`.
  - A request with neither header is not a browser's cross-origin request, and passes.
  - This is the algorithm of Go's `net/http.CrossOriginProtection` (Go 1.25).
  - Reads (GET, HEAD) pass as they are.
- **Archi.** Its page calls its own host only, inside Cloud's frame too: `Sec-Fetch-Site` compares
  the page that asks with the host it asks. Nothing changes for Archi.
- **Third parties, later.** A legitimate write from another origin into a system, such as an
  identity provider's or a payment's POST back, is refused. When single sign-on comes with Cloud as
  the provider, the exposure also admits Cloud's origins.
- **Not taken:**
  - Making each hive a site of its own (`fluxbee.ai` in the Public Suffix List) would stop the
    siblings at the cookie, but would make Cloud's page another site too: the iframe would become
    a third party, against decision 4.
  - Not checking leaves the example open.

### 13.9 Observability and the gate (agreed 2026-11-19)

- **Logs** stay local. io.web writes one line per forwarded request when it ends, joined to the
  edge's by its request id: the exposure, the method, the path without its query, the status,
  the bytes each way, the times to the head and in all, and how it ended. It never writes a
  cookie, a query or a body. A stream or a WebSocket also writes a line when it opens.
- **Status** per exposure: what is open, what was forwarded by class, the 401 and 403 refusals,
  the upstream's failures, the cuts and the sessions moved. The `web` line of `ops.py health`
  adds what is open and the failures.
- **The gate on 8.x**, after the smoke:
  - the rotation that names Cloud's origin, told to Cloud's team first;
  - a throwaway test upstream on worker1, which exercises with no model call a 90 s answer,
    the SSE cadence, a 100 MB upload, a WebSocket, the forwarding headers, the cookies, the
    header table, the `Origin` check, the cut (measured per socket) and the renewal;
  - Archi through the proxy, with one real chat turn, the one model call;
  - the iframe in a real browser, once, with Cloud's team (done on 2026-11-20: the operator saw
    Archi working inside Cloud's page).
- The details are in the build design's §7.

Then the build design, its review, the releases and the gate on 8.x.
