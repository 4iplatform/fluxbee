# Every ED's own mailbox (v1)

> **Status:** decided 2026-12-21; stage 1 (the service) built and running on the lab's mail server since
> 2026-12-21 (§7); stage 2 (the release) talked again the same day, when the code showed two facts (§1.3,
> §1.5), and being built. The talk, point by point with the operator's words, is in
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
7. **When the ED is removed** (`cd_remove`), its mailbox is deleted with its mail, and its address stays held
   by the installation that made it: only that installation can give it again (the same ED made again takes
   back its retired ILK, and its address with it). Why: if Acme's `pepita@` went to an ED of Beta, the mail of
   Acme's customers would reach Beta.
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

**A removal:** `cd_remove` of the ED retires its nodes, the mailbox's among them; SY.deploy asks SY.admin to
delete the mailbox; the service deletes it and keeps the address held by the installation. The vault key
stays, as every secret does: only Fluxbee Cloud deletes secrets, with a whole tenant.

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
  `cd_remove`. `ONE_EMAIL_PER_ED` stays as it is (the system mailbox is no connection), and
  `ADDRESS_NOT_THE_EDS` goes: a customer's mailbox has its own address, never the ED's system one.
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

## 6. Open

- The keys' issuer when an installation is connected (Cloud, or the operator).
- Mutual TLS, when the service leaves the internal network.
- A default mailbox or a choice by capability, when an ED has two: maybe a function of Cloud's.
- The IO.email.server (§1.2), which keeps the server.
