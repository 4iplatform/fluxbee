# Every ED's own mailbox (v1)

> **Status:** decided 2026-12-21, not built yet. The talk, point by point with the operator's words, is in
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
   `fb-mailbox` for the EDs' mailboxes.
3. **The ED's package makes the mailbox at the birth, through SY.admin** (the normal path: SY.deploy asks
   SY.admin, as it does for every other part of a birth). The mailbox is the birth's first step: if its name
   is taken, or the service does not answer, the ED is not made and nothing of it is left.
4. **Its password goes straight to the vault, seen by nobody.** SY.admin makes it at random, gives it once to
   the service (which keeps only its hash, as Dovecot does) and puts it in the tenant's vault as the
   credential of the ED's mail connection.
5. **The package launches the mail connection at the birth:** an `email-imap` connection in the ED's grouping,
   with the server's data from the installation's configuration, which finds its credential already there.
6. **The address's form:** the Fluxbee Cloud user chooses the name before the `@`, and Cloud suggests one from
   the ED's name. The service decides whether it is free, as the owner of its domain. The address is the
   system's by construction, so Cloud proves nothing with a code.
7. **When the ED is removed** (`cd_remove`), its mailbox is deleted with its mail, and its address stays held
   by the installation that made it: only that installation can give it again (the same ED made again takes
   back its retired ILK, and its address with it). Why: if Acme's `pepita@` went to an ED of Beta, the mail of
   Acme's customers would reach Beta.
8. **A customer's own mailbox** is one more mail connection, and when there is one, the ED writes first by it;
   otherwise by its Fluxbee mailbox, which is made in any case. A default or a choice by capability is not
   defined: the easiest first. Its address is written as one more identifier of the ED when its node logs in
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
4. SY.deploy makes the ED as today (its person with that email, its document, its conscious), then the
   `email-imap` connection in its grouping, from the installation's configuration.
5. The connection's node finds its credential, logs in and says so in its status.

**A removal:** `cd_remove` of the ED removes its connections; SY.deploy asks SY.admin to delete the mailbox;
the service deletes it and keeps the address held by the installation; the vault key goes with the
connection.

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
- **SY.deploy:** the birth's first step (the mailbox), the connection launched at the birth, the mailbox
  deleted at `cd_remove`. `ONE_EMAIL_PER_ED` and `ADDRESS_NOT_THE_EDS` change: an ED holds its system
  mailbox's connection and at most one customer's, whose address needs not be the one it was born with.
- **The package:** `plain-ed` 7, with a blank for the mailbox's name in place of `email`.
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

## 6. Open

- The keys' issuer when an installation is connected (Cloud, or the operator).
- Mutual TLS, when the service leaves the internal network.
- A default mailbox or a choice by capability, when an ED has two.
