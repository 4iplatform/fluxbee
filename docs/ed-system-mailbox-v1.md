# Every ED's own mailbox (v1)

> **Status:** decided 2026-12-21; stage 1 (the service) built and running on the lab's mail server since
> 2026-12-21 (§7); stage 2 (the release) talked again the same day, when the code showed two facts (§1.3,
> §1.5), and built (§8), its gate on 8.x pending. The talk, point by point with the operator's words, is in
> [FINDINGS](../lab/logbook/FINDINGS.md), A-516. It replaces, in part, [digital-executive-v1](digital-executive-v1.md)
> §61 (an ED born with a nominal email that Fluxbee Cloud proves with a code) and the email blank of
> [io-cloud-api](io-cloud-api.md)'s ED birth.

## 1. What it settles

Every Digital Executive (ED) is born with a mailbox of its own at `@ed.fluxbee.ai` that works from its first
minute. The operator, 2026-12-19: *"un ED no vive sin un email"*; and *"imagino la creación de la casilla en el
CD de deploy con el paquete"*.

1. **One mail server for every installation.** `ed.fluxbee.ai` is Fluxbee's domain, and a domain has one
   server that takes its mail, so one server serves the EDs of every installation (farm), as Fluxbee Cloud
   does. Its formalities (reverse name, Spamhaus, FINDINGS B-19) are done once. An ED's mail does not go
   through Cloud: its node speaks IMAP and SMTP to that server, as any mail connection does.
2. **A small service of ours on that server makes the mailboxes.** It has three operations: make, delete and
   list a mailbox. Each installation's SY.admin calls it straight, as SY.admin already calls the ACME CA for
   the edge's certificate ([acme.rs](../src/bin/sy_admin/acme.rs)). Not an IO node in every installation (it
   would only forward), not SSH (a shell on a server every installation shares). It replaces the manual
   `fb-mailbox` for the EDs' mailboxes. **Later, an IO.email.server** keeps that server: it makes, maintains,
   logs and deletes its mailboxes, and SY.admin reaches the server through it (the operator, 2026-12-21:
   *"es para gerenciar la creacion, mantenimiento, logs y borrado de emails … pero es demasiado grande ahora"*).
   Until then every function is SY.admin's on the inside and the service's on the server; the IO takes the
   service's place and nothing of SY.deploy or of the ED changes.
3. **The ED's package makes the mailbox at the birth, through SY.admin** (the normal path: SY.deploy asks
   SY.admin, as it does for every other part of a birth). The mailbox is the birth's first step: if its name
   is taken, or the service does not answer, the ED is not made and nothing of it is left (the operator:
   *"casilla interna es el primer paso, si falla eso, falla el ED"*). SY.deploy undoes nothing by itself
   (src/bin/sy_deploy/runner.rs): a step after it that fails leaves the ED `failed` with its mailbox; the same
   order sent again goes on from there and makes no second mailbox; `cd_remove` of the ED deletes it.
4. **Its password goes straight to the vault, seen by nobody.** SY.admin makes it at random, gives it once to
   the service (which keeps only its hash, as Dovecot does) and puts it in the tenant's vault as the
   credential of the ED's mail connection.
5. **The ED's package launches its mailbox's node at the birth:** an `io.email.imap`, one per mailbox, as for
   any mailbox, a node of the ED's own package (an executive holds no connection, which is a package of its
   own). It is born complete: the mailbox and its credential exist before the node is launched (the operator:
   *"con el email de fluxbee naceria completo, porque tendrias todo antes de lanzar el nodo IO"*). The
   server's data come from the installation's configuration, never from the order. It lives and dies with the
   ED.
6. **The address's form:** Fluxbee Cloud gives the name before the `@`, made as Cloud chooses, and it is taken
   as given: `pepita` makes `pepita@ed.fluxbee.ai`, `psosa` makes `psosa@ed.fluxbee.ai` (the operator: the
   logic stays in Cloud). The service decides whether it is free, as the owner of its domain. The address is
   the system's by construction, so Cloud proves nothing with a code.
7. **When the ED is removed** (`cd_remove`), its mailbox is deleted with its mail and its password's key, and
   its name is free again (the operator, 2026-12-22, FINDINGS A-535 and A-540, built in 0.1.225, §9: *"sacar un
   ED libera su nombre"*). The ED's person stays marked, with its history and with no address, so a new ED with
   the name is born as any other, with no purge, and its mailbox is a new and empty one. On the mail server the
   address stays held by the installation that made it, so no other installation takes it: Acme's `pepita@`
   never goes to an ED of another installation. Within the installation a freed name is any tenant's (*"queda
   libre para cualquier tenant, la regla es de Cloud"*): whom it is given to is Fluxbee Cloud's rule, and mail
   sent to it reaches the ED that takes it. Nothing takes back a removed ED's ILK: a birth is a new person.
8. **A customer's own mailbox** is one more mail connection (`email-imap`) with its own address, and when there
   is one, the ED writes first by it; otherwise by its Fluxbee mailbox, which is made in any case. Which one
   is the default may later be a function of Cloud's (the operator, 2026-12-21: *"primero cerremos el email
   default"*). Its address is written as one more identifier of the ED when its node logs in
   (an ED's identifier is written when it is proven, [ich-and-identifiers-v1](ich-and-identifiers-v1.md) §4).
9. **How Fluxbee Cloud adds it is Cloud's work** (the operator: *"ese trabajo es de cloud. solo documentar"*).
   Two ways: Cloud orders the `email-imap` connection in a second step, after the birth, which works with this
   design as it stands; or a more complex ED package that takes the customer's mailbox at the birth, built
   when Cloud asks for it.

## 2. The service's guard

The operator, 2026-12-21: the service is never open outside; it talks with SY.admin alone. Three layers:

1. **The internal network alone.** It listens on the internal network; the ingress never forwards its port
   (it forwards only 25, the mail's).
2. **A key per installation.** Each installation's SY.admin has a key of its own for the service, in the vault
   like its ACME accounts (a namespace SY.admin's admin API never writes). Without it the service answers
   nothing; with it, the service knows which installation asks.
3. **Each mailbox is the installation's that made it.** An installation lists and deletes its own alone, and
   gives again only the addresses it holds.

Later: mutual TLS (as the router's :9000) when installations reach the service from outside the internal
network, and who gives an installation its key when it is connected (in the lab, by hand).

## 3. The flows

**A birth** (Fluxbee Cloud orders `pepita` for tenant pruebas):

1. SY.deploy, with the ED's package, asks SY.admin for the mailbox `pepita@ed.fluxbee.ai`.
2. SY.admin makes a password, asks the service with the installation's key; the service answers made, or
   `taken`, or does not answer. Anything but made: the birth stops there, with that code.
3. SY.admin puts the password in tenant pruebas' vault, under the key of the ED's mail connection.
4. SY.deploy makes the ED as today (its person with that email, its document, its conscious) and its
   mailbox's `io.email.imap`, from the installation's configuration, with the credential assigned to it.
5. The mailbox's node finds its credential, logs in and says so in its status.

**A removal:** `cd_remove` of the ED retires its nodes, the mailbox's among them; SY.deploy marks the ED's
person with the removal's reason, and identity frees every address it was born with; then SY.deploy asks
SY.admin to delete the mailbox: the service deletes it and keeps the address held by the installation, and
SY.admin deletes the mailbox's key from the tenant's vault (FINDINGS A-540). It is the one secret of a tenant
the hive deletes on its own, since the hive made it for the mailbox this ends; every other is deleted by
Fluxbee Cloud alone.

**A customer's mailbox, later:** Fluxbee Cloud orders `email-imap` into the ED's grouping with the customer's
server and password. Its node logs in and writes the address as an identifier of the ED. The ED writes first by
that connection.

## 4. What changes in the code

- **The service** (new, its own crate, out of the installation's package): HTTP on the internal network;
  make, delete, list; the keys of the installations it serves; its record of each mailbox's installation and
  of the addresses held; Postfix's and Dovecot's files as `fb-mailbox` writes them today. Installed on the
  mail server (VM 104 in the lab) by a script of its own.
- **SY.admin:** the service's client; two actions that SY.deploy alone calls (make a mailbox, delete one); a
  configuration section on the motherbee (the service's address, the domain, and the IMAP and SMTP data of the
  connection it launches); its key in the vault.
- **SY.deploy:** the birth's first step (the mailbox), an executive's mailbox node, the mailbox deleted at
  `cd_remove`. `ADDRESS_NOT_THE_EDS` goes: a customer's mailbox has its own address, never the ED's system
  one. As built, `ONE_EMAIL_PER_ED` goes too: an ED holds a customer's mailbox per address, each IO named by
  its address (§8).
- **The package:** `plain-ed` 7, with a blank for the mailbox's name in place of `email` and its mailbox's
  node.
- **The ED's software:** with two mail connections, it writes first by the customer's.
- **Fluxbee Cloud's contract** ([io-cloud-api](io-cloud-api.md)): the email blank and its proof by code go; the
  mailbox's name comes in; the customer's mailbox in the two ways of §1.9. A notice on the Cloud page, on the
  operator's word.
- **Nothing converts** (pre-beta): an ED born before has no system mailbox, and is removed and made again
  (on 8.x: Pepita by the Cloud developer; my test EDs by me), each told before.

## 5. The build

1. **The service,** installed on VM 104 and checked from the motherbee (make, list, delete, a wrong key, a
   name taken, an address held). No release of Fluxbee: it is not in the installation's package. Small.
2. **One release of Fluxbee:** SY.admin, SY.deploy, `plain-ed` 7, the ED's choice of connection, and the docs
   it makes false (sy-admin, sy-deploy, io-cloud-api, digital-executive). Its gate on 8.x: an ED born with its
   mailbox, a mail in and its answer out, a name taken, the service stopped at a birth, a removal and the
   address held, a customer's mailbox added after. Medium.

## 7. Stage 1, as built (2026-12-21)

The service is `fb-ed-mailbox` ([platform/ed-mailbox](../platform/ed-mailbox/)), a member of the root workspace
so CI builds and tests it, and out of every installation's package.

- **Its API** (`Authorization: Bearer <the installation's key>`; anything else answers 401 with no body):
  `GET /v1/mailboxes` (the installation's mailboxes, active and held); `POST /v1/mailboxes`
  `{"name", "password"}` (answers the address, or `INVALID_NAME`, `RESERVED`, `INVALID_PASSWORD` with 400,
  `TAKEN` with 409); `DELETE /v1/mailboxes/{address}` (answers `held`, or `NOT_FOUND` with 404, `NOT_YOURS`
  with 403). A failure of the server answers `SERVER_ERROR` with 500, and the users file is left as it was.
- **Its files:** `/etc/fb-ed-mailbox/config.json` (0600: where it listens, the domain, Dovecot's users file,
  the mail's root, the hash command `doveadm pw -s SHA512-CRYPT`, the command after a change, and the
  installations, each by the SHA-256 of its key); `/var/lib/fb-ed-mailbox/state.json` (0600: each mailbox's
  installation, active or held). It refuses to start on an unspecified address (`0.0.0.0`, `::`).
- **An installation is added** with `fb-ed-mailbox installation add NAME KEY_SHA256`, then a restart. The key is
  made where it is used and never reaches the mail server: only its SHA-256 does.
- **Installed as a package of its own,** `fluxbee-ed-mailbox` (the operator, 2026-12-21: a .deb of its own,
  so it stays in order): [build-deb.sh](../platform/ed-mailbox/build-deb.sh) builds it on the build box with
  its own version, and `scripts/apt-repo-publish.sh --deb` publishes it in the same apt repo as Fluxbee's; the
  mail server installs and upgrades it with `apt`. The package carries the binary and a hardened systemd unit;
  the configuration is written once by hand (`fb-ed-mailbox init LISTEN DOMAIN`) and the package never touches
  it; an upgrade restarts the service.
- **On the lab's server** (VM 104): it listens on `10.10.10.70:8790`; the server's firewall lets only the
  motherbee (`10.10.10.10`) reach that port, and VM 102 forwards only port 25. The server reaches no private
  network but the apt repo (`192.168.8.241:8900`), for this package. A changed users file is taken
  by `fb-mailbox rebuild`, which writes Postfix's map. It serves no installation yet: 8.x's key comes with
  stage 2, from its SY.admin.
- **Checked from the motherbee** with two throwaway installations (removed after, with their records): no key
  and a wrong key answer 401; a mailbox made is listed and its password opens it over IMAP; making it again,
  a mailbox made by hand and a reserved name are refused; another installation cannot delete it; deleted, its
  password opens nothing and the address is held (the other installation cannot take it, its own makes it
  again); an unknown address is not found. Dovecot's users file kept its owner and mode, and Postfix's map
  its lines.

## 8. Stage 2, as built (2026-12-21)

- **SY.admin's configuration:** hive.yaml's `ed_mailbox` section on the motherbee, read at each call (a
  change of it is an update's, [hive-config-update-v1](hive-config-update-v1.md)): `service_url`
  (`http://10.10.10.70:8790` in the lab), `domain` (`ed.fluxbee.ai`), `imap_host` and `smtp_host`, and optional
  `imap_port`, `imap_security`, `smtp_port`, `smtp_security`, `tls_fingerprint`. A field it does not know, a
  URL that is not http(s), a domain not in lowercase or a host missing leaves the section off, with why; no
  section is an installation with no mailboxes for its EDs, where a birth is refused (below).
- **SY.admin's key to the service:** `ed_mailbox_service` in the root tenant's vault, owned by SY.admin, made
  at random the first time a status or a make needs it; its SHA-256 goes to SY.admin's log and to
  `ed_mailbox_status`, for the operator to register on the server (§7). The admin API never reads or writes it
  (`RESERVED_KEY`), and Fluxbee Cloud cannot either (a reserved prefix of [vault.rs](../crates/fluxbee_sdk/src/vault.rs)).
- **SY.admin's three actions** ([ed_mailbox.rs](../src/bin/sy_admin/ed_mailbox.rs)):
  - `ed_mailbox_status` (`GET /ed-mailbox/status`), the operator's, Archi's and SY.deploy's read: whether it is configured (or why not), the domain, the
    server's data, the key's SHA-256, and a look at the service (2 s): reachable, authorized, the
    installation's name and its mailboxes active and held.
  - `ed_mailbox_make {tenant_id, address, credential_key, assigned_ilk}`, SY.deploy's alone: makes a password
    (64 hex), asks the service, and puts the password (`{"password"}`, as io.email.imap reads it) under the
    key in the tenant's vault, assigned to the mailbox IO's ILK alone (resource type `imap`). Its codes:
    `MAILBOX_NOT_CONFIGURED`, `MAILBOX_DOMAIN_CHANGED` and `MAILBOX_TAKEN` (409), `MAILBOX_NAME_INVALID`
    (400), `MAILBOX_KEY_NOT_REGISTERED` and `MAILBOX_SERVICE_REFUSED` (502), and the retryable
    `MAILBOX_SERVICE_UNAVAILABLE`, `MAILBOX_PASSWORD_NOT_STORED` (a put that failed: the mailbox is deleted
    on the service first) and `VAULT_UNAVAILABLE`.
  - `ed_mailbox_delete {tenant_id, address, credential_key}`, SY.deploy's alone: the mailbox deleted on the
    service, then, since 0.1.225, its key from the tenant's vault (§9). A mailbox the service holds no more is
    done, and so is a key the vault holds no more: the answer says `mailbox_found` and `key_found`. Its codes:
    `MAILBOX_NOT_YOURS` (403), the retryable `MAILBOX_KEY_NOT_DELETED` (the mailbox is deleted and its key is
    not: the step is asked again), and the same codes for the service's key and the service.
- **The package, `plain-ed` 7:** the blank `mailbox_name` (type `mailbox_name`: 1 to 64 of `[a-z0-9._-]`, the
  names the service makes) in place of `email`; a `mailbox` section that names that blank and the node; the
  node `mailbox` (io.email.imap, its middle name part `imap`, work role `channel`, named by its address:
  `IO.imap.<short id>.<name>_<domain>`), whose config takes the
  references `mailbox.address`, `mailbox.credential_key` and the server's `mailbox.imap_host` and the rest;
  the person's email is `{"$ref": "mailbox.address"}`; the conscious's config names `system_mailbox`, the
  mailbox's node.
- **SY.deploy at the order:** with a package that has a mailbox, it reads `ed_mailbox_status` (unanswered:
  `BUSY`, retryable; not configured: `MAILBOX_NOT_CONFIGURED`, refused before anything); the address is the
  name `@` the domain, in lowercase, and the ED's email; one another deployment holds is `ADDRESS_TAKEN`. The
  record keeps the mailbox (`name`, `address`, `credential_key` = `ed_mailbox:<short id>`, and the server's
  data as read).
- **SY.deploy's run:** `ed_mailbox_make` is the first step, skipped when the key holds a value (the mailbox was
  made by an earlier try); then the person, its document, its conscious, and the mailbox's IO with its key.
  A refusal SY.admin calls retryable is tried again; any other fails the ED there.
- **SY.deploy's removal:** after the person's mark, `ed_mailbox_delete`, only when the ED's key holds a value
  (a birth that failed at its make made no mailbox: the address may be another's). Since 0.1.225 the mark
  names the removal and the delete takes the key with the mailbox (§9).
- **The mailbox IO's name** (the operator, 2026-12-21, FINDINGS A-516; R8 of
  [io-skeleton-v1](io/io-skeleton-v1.md)): the system mailbox is no special mailbox, so its IO is named as any
  mailbox's, by its whole address after the short id, the domain after a `_`, in lowercase, each character a
  node name does not take turned into `-`: `IO.imap.ed4qm7k2xa.pepita_ed.fluxbee.ai@worker1`, and a customer's
  `IO.imap.ed4qm7k2xa.ventas_acme.com@worker1`. A node's full name is at most 128 bytes (identity's shared
  memory): a longer address is `BLANK_INVALID`. A removed mailbox added again takes back the IO of its own
  address (FINDINGS A-373 matches the node's name).
- **A customer's mailbox:** `email-imap` with an address of its own; one that names the ED's system mailbox is
  `ADDRESS_TAKEN`. As many as the ED holds, one per address (`ONE_EMAIL_PER_ED` is gone); the same
  address again, or one whose node's name another of the ED's mailboxes holds, is `ADDRESS_TAKEN`.
- **The ED's software:** ai.generic reads `system_mailbox` from its config, and the case tools' first message
  goes by a mail channel of the ED other than that node when there is one
  ([write_first.rs](../crates/fluxbee_ai_sdk/src/write_first.rs)).
- **The status read's path (after 0.1.224's gate, FINDINGS A-532):** `ed_mailbox_status` was built with its
  mesh access for Archi and no path, and Archi's tools reach SY.admin by path alone, so Archi could not read
  it. It has its route now, `GET /ed-mailbox/status`, as every read of Archi's: the operator's API, the
  catalog's pattern and example, and Archi's translation. The make and the delete keep none.

## 9. An ED's removal, as built (0.1.225)

FINDINGS A-535 and A-540, seen on 8.x after 0.1.224's gate: a removed ED's person, marked, kept the address it
was born with until the operator purged it, so a new ED with that mailbox name failed at
`create_virtual_person` with `ILK_DELETED`, after the service had made the mailbox again; and each removed ED
left its mailbox's key in its tenant's vault for good. The operator's four decisions (2026-12-22):

1. *"sacar un ED libera su nombre"*: an ED's removal frees its mailbox name.
2. *"queda libre para cualquier tenant, la regla es de Cloud"*: a freed name is any order's of the
   installation, as the mail service gives it. A tenant grants no permission
   ([ilk-tenant-model-v1](ilk-tenant-model-v1.md)), so nothing holds a name for the tenant that had it.
3. *"el borrado libera toda dirección con la que nació"*: what the birth wrote, the removal takes back, the
   email of an ED of `plain-ed` 6 (a customer's mailbox) too.
4. The removal deletes the mailbox's key, its last step.

A refusal at the order was not at hand: SY.deploy reads no address in identity
([ich-and-identifiers-v1](ich-and-identifiers-v1.md) §5, point 6).

- **SY.identity:** `ILK_DELETE` takes the reason `ed_removed`, from the operator's SY.admin alone (its exact
  name, as the ED's birth is) and for an ED's person alone (`INVALID_REQUEST` for any other ILK). The mark then
  clears every identifier the person's record holds, which is the email it was born with: an address one of
  its IO nodes wrote went with that node already (ich-and-identifiers-v1 §11.2.1). The record is written
  whole, to the database and to the replicas, and the answer counts them (`freed_identifiers`). The person
  stays marked, never purged; restored (`restore_ilk`), it comes back with no address. It is the removal's
  step, not any mark's: a delete with no reason (the operator's, Fluxbee Cloud's) keeps the addresses reserved
  until the purge, as before; and the removal of an ED marked so before frees them too, its reason then
  `ed_removed`.
- **SY.admin:** `delete_ilk` relays a `reason` for SY.deploy alone (`INVALID_REQUEST` from the operator's API,
  Archi's executor or any other node). `ed_mailbox_delete` takes `credential_key`, an ED's mailbox key and no
  other, and deletes it after the mailbox.
- **SY.deploy:** the person's mark goes with the reason, sent whether the shared memory holds the person or
  not (one marked before is out of it); an ILK identity holds no more is done. The mailbox and its key go
  last. A removal tried again after the key went has nothing left to delete: the key is what says a mailbox
  was made.
- **What stays as it was:** each node's ILK is marked, never purged; the purge is the operator's; a
  connection's removal alone frees nothing of the ED's (its IO's address goes with its node).

## 6. Open

- The keys' issuer when an installation is connected (Cloud, or the operator).
- Mutual TLS, when the service leaves the internal network.
- A default mailbox or a choice by capability, when an ED has two: maybe a function of Cloud's.
- The IO.email.server (§1.2), which keeps the server.
- **A make cut in the middle:** if SY.admin stops after the service made the mailbox and before the vault
  holds its password, the next try finds the address `TAKEN` and the ED fails; its removal deletes no mailbox
  (its key holds no value), so the mailbox stays on the server, active, until it is deleted there by hand.
  Rare (a stop inside one action); the IO.email.server, or a make that takes back an address its own
  installation holds active with no password stored, closes it.
