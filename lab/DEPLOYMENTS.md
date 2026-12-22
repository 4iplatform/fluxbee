# DEPLOYMENTS — record of the versions deployed to PROD (audit)

> **Append-only** ledger of every version that TOUCHES production (`fb-pve0011` @ `192.168.8.11`
> since 2026-12-16; before, `pve` @ `192.168.8.207`). It is the audit record: **which** version,
> **when**, **which commit**, **what changed**, **how it was verified** and **how it is rolled
> back**. One row in the table + one detailed entry per version.
>
> **Rule (HANDBOOK §12): no `apt install` in prod — and no core-update to a spoke — without an
> entry here.** Without an entry, the deploy is not done.
>
> **Snapshots: one per VM (HANDBOOK §12; three from 2026-09-25, one since 2026-10-29).** The "by
> snapshot" rollback of an older entry no longer exists: only the last release's snapshot is kept.
> The path that remains is `apt install fluxbee=<previous>`, as far back as the repo goes: it keeps
> the newest 10 versions (since 2026-10-29).
>
> Siblings: [`logbook/HANDBOOK.md`](logbook/HANDBOOK.md) (deploy recipes), [`logbook/METHOD.md`](logbook/METHOD.md)
> (how the infra is operated), `logbook/YYYY-MM-DD.md` (narrative logbook), [`logbook/FINDINGS.md`](logbook/FINDINGS.md)
> (findings/bugs). This doc is ONLY the ledger of the versions in prod. Dates in **ART (−03)**;
> the prod host's journal is in EDT (see METHOD §1).

## Quick table (audit)

| Version | Date (ART) | Commit | Scope | Status | Rollback |
|---|---|---|---|---|---|
| **0.1.225** | 2026-12-22 | `58987273` | motherbee + spokes (core): an ED's removal frees every address its person holds and deletes its mailbox's key (A-535, A-540: identity's reason `ed_removed`, SY.deploy's alone through SY.admin); the IO skeleton's one order: the login, then the channel written, then `connected` once identity holds it, a refusal straight to `address_refused` (A-539, A-537; SY.deploy checks a connection after its relation); "try again" is an order, `cd_upgrade` of a connection to the version it runs with nothing changed, and the same credential saved again or SY.vault's start begins nothing (A-538, A-541); Archi's four reads (A-532, A-534). No package changes, nothing stored converts | ✅ live, health clean on the four hives; gate 102 PASS, the smoke's 24 and the standing EDs' 9: an ED removed and born again with its name and no purge, a person marked by hand freed by the removal, a birth that made nothing removed clean, a blocked login that takes no address, the same credential and a vault restart that begin nothing, the order to try again (a refused login, then a refused address), a refused channel that never says `connected` in 180 readings, Archi's four reads. The control on 0.1.224 with the same steps: 9 FAIL, each fix's "before". Cleaned in pruebas, approved: Gate Buzon's five marked ILKs, five removed records, four `ed_mailbox:` keys of EDs that are no more. Found: nothing new in the product (A-542, low, from the build) | the snapshots `pre-0-1-225` (each machine at 0.1.224, on fb-pve0012), or `apt install fluxbee=0.1.224`: nothing stored changed shape |
| **0.1.224** | 2026-12-21 | `9dc26aa7` | motherbee + spokes (core): every ED is born with its own mailbox at the installation's mail server (A-516 stage 2): `plain-ed` 7 with the blank `mailbox_name`, SY.admin's `ed_mailbox_status` / `ed_mailbox_make` / `ed_mailbox_delete`, hive.yaml's `ed_mailbox` section; each mailbox's IO named by its address (`IO.imap.<short id>.<local part>_<domain>@<hive>`, R8), so an ED holds as many customer's mailboxes as it has (`ONE_EMAIL_PER_ED` gone). By hand: hive.yaml's section on the motherbee; SY.admin's key registered on the mail service (VM 104) as `fluxbee-8x`. Nothing converts: the EDs born before keep running with no system mailbox | ✅ live, health clean on the four hives; gate 51 PASS, the smoke's 21 and the standing ED's 4: a birth before the key is registered, a birth with its mailbox, mail in and out, a name taken, the service stopped at a birth and its resume, three customer's mailboxes in one ED (one truly connected, each answering from itself), a removal. In pruebas, to stay: Laura Buzon (`ed2coxbmyx`, gate224b@ed.fluxbee.ai). Found: Archi cannot read `ed_mailbox_status` (A-532, and three more reads, A-534); a stale blank text (A-533); a removed ED's name is not given again until its person is purged (A-535); making the standing ED again after the gate: the check says `connected` for a refused channel (A-537), the same credential saved again tells no node (A-538) | the snapshots `pre-0-1-224` (each machine at 0.1.223, on fb-pve0012); the mail service's installation and hive.yaml's section came after them |
| **0.1.223** | 2026-12-21 | `cc4b28db` | motherbee + spokes (core): the ICH revamp's stage 4, naming whom to write to (A-515): an open takes a person's ILK or `{address, register}` and the node refuses `not_registered` and `own_address`; a copy names a person by ILK and the IO skeleton finds its address; the ED's software reads no identifier, kept so by a guard in CI; a pass's contact is an ILK, a name and a medium. No stored data changes shape, nothing deleted | ✅ live, health clean on the four hives; gate 39 PASS, the smoke's 21 and the standing ED's 4: a person written to by name, an address written in the mail, a name two people hold, a case's person told again by name, a pass with its copy and the new owner's own mail. In pruebas, to stay: the legal entity's structure, Marta Ruiz and Raul Rumbo. Found: a pass's new owner writes to its contact twice (A-530); shown again: A-529 | the snapshots `pre-0-1-223` (each machine at 0.1.222, on fb-pve0012) |
| **0.1.222** | 2026-12-20 | `a79d2466` | motherbee + spokes (core): the ICH revamp's stage 3, the message (A-515, A-513): a message says the connection's ICH and its writer by kind and name, no address and no route; the IO skeleton's index of conversations; the ED's conversations, answers and names alone; WF's `ich` (store's schema 10) | ✅ live, health clean on the four hives; gate 44 PASS and the standing ED's 4: the smoke node, the stopped node's read, the EDs' channels in identity, the thread with copies and its reminder (it left as an answer to the conversation's last mail), no address in any message's meta, a case of the shape before renewed by its person's next mail. Shown and not settled: the mail's text carries its From/To/Cc lines, so the model writes addresses (A-529) | the snapshots `pre-0-1-222` (each machine at 0.1.221, on fb-pve0012); not the package alone: 0.1.221 does not read a WF store at schema 10 nor a conversation kept in the new shape |
| **0.1.221** | 2026-12-20 | `7cbb0974` | motherbee + spokes (core): a joined person's cases are told to the ED as that same person's (A-527), SY.identity says why it does not start when its database is missing and it may not create it (A-524), the factory reset leaves a legal entity to its tenant's step (A-526). No stored data changes. The first deploy with the hive's machines on fb-pve0012 (moved live the same evening, B-29) | ✅ live, health clean on the four hives; gate 17 PASS: the standing ED before, during and after, the smoke node, the stopped node's read, and A-527 live (after a merge the ED tells the person both of her cases, the one it had denied on 0.1.220 too). A-524 and A-526 not exercised (no database emptied, no reset run) | the snapshots `pre-0-1-221` (each machine at 0.1.220, on fb-pve0012), or `fluxbee=0.1.220` from the repo: nothing stored changed |
| **0.1.220** | 2026-12-20 | `2165d993` | motherbee + spokes (core): the ICH revamp's stages 1 and 2 (A-515: identity's store, a channel is only what a node connects, a person's identifiers a table of their own; one person, one ILK, the alias with no end), the end of a channel (A-519, A-520: a channel lives while its node connects it, no `enabled`), a typed phone at a registration (A-523). Nothing backward compatible: every tenant but the root one removed on 8.x before it, and SY.identity's database emptied after the install | ✅ live, health clean on the four hives; its gate so far, with no model call: the door's registrations 9 PASS (identifiers by scope and source, the same ILK at a second registration, A-523), the smoke node and the stopped node's read; with the EDs born again (the operator's keys loaded): channels and identifiers as designed, contacts, registrations and merges, the end of a channel (A-519), 60 checks pass. Found A-527: a joined person's case is shown to the ED under the contact's old name, and the ED denies it (the fix written, to release) | the snapshots `pre-ich-0-1-220` alone: the old identity database is gone |
| **0.1.219** | 2026-12-18 | `af39a714` | motherbee + spokes (core): io.chat.slack and the package chat-slack 1 (an ED's own Slack app, by Socket Mode; the Slack IO's stage 1, which sends nothing yet), the IO skeleton's connection with no address (A-512: the address told once connected, the app's steps in the status, a refused login or address stops `listen`), A-431 (a version never changes an ED's personality) | ✅ live; its gate in tenant `pruebas`, 25 PASS and 6 FAIL, none the product's: Laura Gate's Slack connection born waiting for its keys with her app's definition, connected 2.6 s after them, one slack ICH, a DM set aside, the same ICH after a restart; the two keys swapped refused in words and not tried again; A-431's refusal live. The first deploy on qcow2 disks (B-23) | snapshot `pre-slack-0-1-219` |
| **0.1.218** | 2026-12-14 | `1201fdaa` | motherbee + spokes (core): A-507 (a contact merged into a person leaves `list_ilks` at once, Cloud's and Archi's; the SDK reads the identity SHM's aliases), A-446 (every TLS on rustls 0.23.49, ring's provider and config builders from one SDK function), A-508 (the .deb's removal stops every unit it installs; the build refuses a unit its prerm does not name) | ✅ live; its gate in tenant `pruebas`, 33 PASS: on 0.1.217 a contact merged into Diego was still listed by both listings, on 0.1.218 the same contact, its alias still on, by neither, and a new merge left the door's list the moment it answered; every binary with rustls on 0.23.49 across the four hives and the IMAP IO, the WAN's mTLS, the door and the mailboxes serving; the installed prerm names the package's 18 units | snapshot `pre-ringtls-0-1-218` |
| **0.1.217** | 2026-12-14 | `56fbb940` | motherbee + spokes (core): A-504 (a mail's Word and Excel files reach the model as text; an old binary Office file is not read, with its reason), A-503 (a person's other emails; a contact who wrote first from one merges into the person), A-505 (a removed channel leaves no row, so it stays removed across SY.identity's restart), A-502 (a turn waits for its files until one deadline) | ✅ live; its gate in tenant `pruebas`, 29 PASS (2 FAIL of the tool's own): Laura Gate read a contract's tracked change, a workbook's formulas and dates, and asked for an old .xls again as .xlsx or PDF; a contact who wrote first from `rumbo77@lab.test` merged into Marta, and her next mail was answered as hers; nine refusals; a removed email and phone stayed removed across SY.identity's restart (on 0.1.216 the phone came back); a file that never comes answered in 22.69 s (42.72 s before); A-506 and A-507 found | snapshot `pre-office-0-1-217` |
| **0.1.216** | 2026-12-13 | `4cb3f36f` | motherbee + spokes (core): A-499 (one blob root for SDK nodes, the hive's; ai.generic refuses a set `blob_root`), A-500 with A-338's ED part (every wait for a file looks every 500 ms; a named file not here yet is waited for up to 20 s, then `file_not_here`, retryable, `file_gone` only past its 30 days; the model input waits for the message's blobs within the turn's one deadline), A-501 (a run's desired state that fails says why, `DESIRED_STATE_INVALID`; `SOURCE_NOT_FOUND` only for a package with no copy); the cases plan's step 4 (docs) | ✅ live; its gate in tenant `pruebas`: a file written on the motherbee and sent at once to `AI.pruebas@worker1` waited for and read, one model call, the code in 11.63 s (on 0.1.215 refused at once, read only through the model's `read_blob`, two calls, 15.45 s); a file that never comes waited for about 20 s; the door's 46 ops and catalog, plain-ed 5 refused; a capability's PDF in juan's answer; A-502 found | snapshot `pre-blobwait-0-1-216` |
| **0.1.215** | 2026-12-13 | `3d4969d9` | motherbee + spokes (core): the ED's layer 3, step 4 (A-493): a capability's particular responsibilities (a package's `responsibilities`; the door's capability document, written by SY.deploy with `set_capability_document` into identity; the ED reads them on each capability's line, and beyond their limits its boss approves) and its files (wf-generic's `reply` and `notify` carry `files`; what a capability returns goes in the ED's answer); A-498 (a case passed again from its contact's new thread forwards the message and takes the thread) | ✅ live; its gate in tenant `pruebas`, 28 PASS (2 FAIL of the tool's own): oeeasy-support 3 and pdf-maker 1 released through Archi; an upgrade that writes the document alone, in 4.6 s; beyond the limits Laura Gate asked Carlos, her boss, and told juan so, within them she decided alone; a capability's PDF in juan's answer; A-498 validated; A-499, A-500 and A-501 found | snapshot `pre-caps-0-1-215` |
| **0.1.214** | 2026-12-13 | `ca92795d` | motherbee + spokes (core): A-497, the ED's case tools (the AI SDK): a pass names its contact by its ICH (`<channel>://<address>`, identity's order) and never by ILK, in the case, in the mail to a person and in what the receiving ED reads; it carries the message answered once (forwarded, not in the history too); a person in a case with no name and no address is labeled by their ICH | ✅ live; its gate in tenant `pruebas`: Carlos's pass mails read *"Its contact: email://ana@lab.test"*, no ILK, Ana's message once and forwarded; Laura Gate's pass to Laura Sur with the history and the message forwarded; A-497 validated; the tool's FAIL explained (content repeated from 0.1.213's gate, a check that read the copy, a label check too strict); A-498 found | snapshot `pre-ich-0-1-214` |
| **0.1.213** | 2026-12-13 | `aad2123a` | motherbee + spokes (core): the ED's layer 3, step 3 (A-492): the movements between EDs (`case_pass`, a consult by `case_write`, the answer) by the internal path between the EDs' conscious nodes, the receiver's screen, the copies (Cc) after a pass (the IO skeleton and io.email), `cases.db` shape 3 and the fuse; plain-ed 6 with the recipe; A-495 (a registration's phone refused with its reason) and A-496 (`forward` a name of the skeleton) | ✅ live; its gate in tenant `pruebas`, 29 PASS (2 FAIL of the tool's own): a pass introduced in copy, the reply to both answered by the new owner alone, the old thread going on, a consult with no mail between the EDs, a pass to a person by mail, a forged message dropped, an ED with no position writing by mail, the fuse still; A-495 validated; A-497 found | snapshot `pre-moves-0-1-213` |
| **0.1.212** | 2026-12-13 | `7962e7f7` | motherbee + spokes (core): the ED's layer 3, step 2 (A-491): each turn of an ED's conscious carries its place in the tenant's legal entity, the message says what its writer is to the ED, and `org_chart` reads who handles what; a person's phones are channels in identity's SHM (`update_person`'s `phones`, a registration's phone) | ✅ live; its gate in tenant `pruebas`, 30 PASS and 1 FAIL (A-495: a registration's taken phone reaches Cloud as `register_failed`): Laura Sur names owners and their allowed channels without limits, takes a discount to its approver, knows her boss and Marta above her; Pedro, unplaced, says so; phones written, refused, held by worker1 | snapshot `pre-place-0-1-212` |
| **0.1.211** | 2026-12-12 | `45bebba4` | motherbee + spokes (core): the ED's layer 3, step 1 (A-490): the tenant's legal entity (a new ILK type, `legal_entity`, SHM code 3) with its positions, written by Fluxbee Cloud one position at a time and checked whole by identity; read by the operator and Archi; `update_person` (a registered person's name and phone) | ✅ live; its gate in tenant `pruebas`, 77 PASS: the legal entity named and renamed, six positions with two EDs, every rule refused with each failure named and nothing changed, a holder who is gone reads as vacant (people marked, an ED removed), the 1 MiB bound, the pages, the files on both hives, the operator's and Archi's reads | snapshot `pre-legal-0-1-211` |
| **0.1.210** | 2026-12-12 | `b1ee576c` | motherbee + spokes (core): the form is the ED's (A-489): 0.1.209's card words reverted to 0.1.208's, which say what `files` and `forward` do with no preference between them | ✅ live; its gate, 20 PASS: asked to send Juan's PDF, now and in 3 minutes, the ED forwarded his mail, Carlos got the PDF and nobody else did; a case's answer with a PDF reached Juan forwarded again (the forwards' §1.2); asked to forward, it forwarded | snapshot `pre-outcome-0-1-210` |
| **0.1.209** | 2026-12-11 | `421904bd` | motherbee + spokes (core): the cards' words for `files` and `forward` (A-489): a file of the message the ED answers goes alone in `files`, `forward` when its writer asks that the message itself go | ✅ live, then 0.1.210; its gate, 19 PASS and 4 FAIL: A-489 not fixed (asked to send Juan's PDF, the ED still forwarded his mail, now and by the alarm), and a case's answer with a PDF now reaches Juan as the PDF alone, not forwarded (the forwards' §1.2) | snapshot `pre-cards-0-1-209`, dropped |
| **0.1.208** | 2026-12-11 | `2b812ebd` | motherbee + spokes (core): the ED's files in the messages it writes (A-473): `files` in `case_write`, `case_tell` and `task_add` names a file of the turn (one it made, one of the message it answers, one its alarm keeps); `task_add` keeps files and a message to forward in `cases.db` | ✅ live, then 0.1.209; its gate, 27 PASS, 3 FAIL and 2 SEE: a made spreadsheet went to Carlos and left Juan's answer; a message kept 3 minutes was forwarded at its time; asked to send a PDF Juan sent, the ED forwarded his mail (A-489, the cards' words, for 0.1.209) | snapshot `pre-files-0-1-208`, dropped |
| **0.1.207** | 2026-12-11 | `344d4032` | motherbee + spokes (core): ai.generic warns of a missing person only for a person's message an IO wrote, not at each request a capability's door passes (A-478); the AI SDK's frame-limit test writes no blob (A-480) | ✅ live, then 0.1.208; its gate, 10 PASS and 0 FAIL: `oeeasy-support` 2's agent took a question with no warning; the test passes as root on fb-build, no blob left | snapshot `pre-srcilk-0-1-207`, dropped |
| **0.1.206** | 2026-12-11 | `1090ca40` | motherbee + spokes (core): a forward the ED writes to someone new always goes as `Fwd: ` and the forwarded subject, the ED's `Subject:` line left out (A-488) | ✅ live, then 0.1.207; its gate, 15 PASS and 0 FAIL: the forward to the gate's Gmail mailbox as `Fwd: Catalogo 92B23`, `fwdask` again | snapshot `pre-fwdsubject-0-1-206`, dropped |
| **0.1.205** | 2026-12-11 | `513c97d2` | motherbee + spokes (core): an ED forwards the message it answers, with its files, to someone new (`case_write`) or to someone of the case in their thread (`case_tell`), across channels; a person with no name has none in identity's shared memory (A-483); `list_hives`' tenant refusal names no exposure (A-487) | ✅ live, then 0.1.206; its gate, 38 PASS and 2 FAIL: the forwards whole with their PDFs, a 150 KiB mail whole, none of a machine's mail or a bounce; one FAIL the gate tool's, one A-488 (a forward under the ED's own subject, without `Fwd: `) | snapshot `pre-forwards-0-1-205`, dropped |
| **0.1.204** | 2026-12-11 | `ffe4e9d3` | motherbee + spokes (core): Fluxbee Cloud lists the installation's hives, each with its role and whether it is alive (`list_hives`); an ED tells a case only to its own people (A-486) | ✅ live, then 0.1.205; its gate, 29 PASS and 0 FAIL: `list_hives` through the door, and `samecompany`: someone of the same company told nothing of another's case | snapshot `pre-cloudhives-0-1-204`, dropped |
| **0.1.203** | 2026-12-11 | `f4b812a7` | motherbee + spokes (core): a closed case stays in the ED's sight and opens again with new work in it, so a matter goes on in its people's threads (A-485) | ✅ live, then 0.1.204; its gate, 64 PASS and 0 FAIL: the two steps that failed on 0.1.202 pass, a case closed on 0.1.202 opened again; the operator's own Gmail tried, on 0.1.202 | snapshot `pre-casereopen-0-1-203`, dropped |
| **0.1.202** | 2026-12-11 | `8f738b3d` | motherbee + spokes (core): a machine's mail (an out-of-office answer) leaves the route a case keeps for that person, so the ED's next message to them goes (A-484) | ✅ live, then 0.1.203; its gate, 25 PASS and 0 FAIL: the two steps that failed on 0.1.201 pass; the operator's own Gmail tried on it | snapshot `pre-caseroute-0-1-202`, dropped |
| **0.1.201** | 2026-12-11 | `e28b5273` | motherbee + spokes (core): each mail placed in its conversation by an index of the mailbox (A-481); a conversation the ED opens goes on as one thread, its later mails answering the last one, and a subject line at an answer's head left out (A-482) | ✅ live for 80 min, then 0.1.202; its gate, 75 PASS and 5 FAIL: one Gmail thread, replies that name only their parent placed, forwards read whole; 3 FAIL are A-484, an older bug it found, one the cases' design (A-485), one the gate's own | snapshot `pre-mailthreads-0-1-201`, dropped |
| **0.1.200** | 2026-12-10 | `e6460630` | motherbee + spokes (core): the ED's cases (A-475, steps 1 and 2): a registry in the ED's own node, six case tools, each turn's cases, tasks as a case's alarms, and the plan's cleanup; a new mail's `Subject:` line is its first line only | ✅ live; its gate, 62 PASS and 2 FAIL, both the gate's own: the asker told in their thread 3 s after the answer (A-475 validated), two people in one case, an alarm come due, a reminder; first mails 1-6 s after the ask; it found A-481 and A-482 | snapshot `pre-cases-0-1-200` |
| **0.1.199** | 2026-12-10 | `cf6d8862` | motherbee + spokes (core): each turn of an ED's conscious lists its capabilities, so it asks them what they answer (A-479); a note above a first mail's `Subject:` line is left out, and the due task asks for the message alone (A-476); and `oeeasy-support` 2 in Archi's store | ✅ live; its gate, 39 PASS and 1 FAIL: the capabilities' block in each turn, and the four OEEasy questions its guide answers went to `oeeasy-support` 2 (A-479); the four first mails began with the mail itself (A-476); the asker was not told of Carlos's answer (A-475, the FAIL) | snapshot `pre-capblock-0-1-199` |
| **0.1.198** | 2026-12-09 | `28ea161a` | motherbee + spokes (core): a person's address is found whether identity enabled it or not, so an ED writes first to a person by name (A-114); a mail an ED writes first to another ED is answered, not taken as a copy (A-474); and the first capability in Archi's store, `oeeasy-support` 1, offered to every tenant | ✅ live; its gate, 30 PASS and 5 FAIL: by name, between two of a name, by address and to another ED whole; the asker told in a new mail, not in their thread (A-475); one first mail's subject was the model's note (A-476); two EDs traded thanks three rounds (A-477); the capability released, in every tenant's catalog, deployed and asked; 2 FAIL were the package's draft, 1 the gate's clean (B-21) | snapshot `pre-edfix-0-1-198` |
| **0.1.197** | 2026-12-09 | `0daed2f7` | motherbee + spokes (core): an ED just born answers busy until its definition is there, and its IO brings the mail again (A-472); an ED writes first: `task_add`'s `to` opens a new conversation through its own mailbox, to a name or an address (A-114) | ⚠️ live; its gate, 17 PASS and 6 FAIL: A-472 whole; A-114 by address whole (a person who wrote, an address nobody held, one said in words refused); by name it found nobody (`person_address` took only enabled entries, A-114), and another ED took a new mail as a copy (A-474); 3 FAIL of the gate's own; both fixed on branches, for 0.1.198 on the operator's word | snapshot `pre-writefirst-0-1-197` |
| **0.1.196** | 2026-12-09 | `d19d1dd0` | motherbee + spokes (core): an answer whose mail server refuses the ED's password waits for the new one, for the agent's hour, as one whose server is down does (A-459's part left); it is the IO skeleton's, so every channel has it | ✅ live, its gate: 6 PASS; a reminder due while the login was refused arrived once after the new password, where on 0.1.195 it was lost; it found A-472 | snapshot `pre-loginwait-0-1-196` |
| **0.1.195** | 2026-12-08 | `2b48658a` | motherbee + spokes (core): an answer the mail server does not take for a minute goes again for an hour (A-459); with the motherbee down an ED goes on with its last AI key (A-466), and so does SY.cognition (A-468) | ✅ live, its gate with the motherbee's machine shut down in the middle: 19 PASS, and 2 FAIL of the tool's own; it found A-469 to A-471, low | snapshot `pre-sendagain-0-1-195` |
| **0.1.194** | 2026-12-07 | `3ea61e96` | motherbee + spokes (core): identity's shared memory is no longer closed to its readers while it is rewritten, so an ED keeps its person (A-467); a restart of the motherbee leaves every mailbox connected (A-465); an agent's turn waits for its key (A-466) | ✅ live, the short gate with what 0.1.193 did not pass: 16 PASS, 0 FAIL; it found A-468, low | snapshot `pre-keepperson-0-1-194` |
| **0.1.193** | 2026-12-07 | `5ab17611` | motherbee + spokes (core): a mail that comes while another is taken is read at once (A-462); an ED closes in its notes what it finished (A-458); a call of `no_answer` with no reason is refused (A-464); a node that stops no longer fills its log (A-463) | ✅ live, the ED's gate: 45 PASS, 1 FAIL (a line 0.1.192 had left open); two steps written after it found A-465, A-466 and A-467, older bugs, fixed in 0.1.194 | snapshot `pre-mailnow-0-1-193` |
| **0.1.192** | 2026-12-07 | `251c5c73` | motherbee + spokes (core): a message is not lost while its node is down, and a node ends what it has in hand before it stops (A-454); an ED may leave a message unanswered (A-457) and knows what it deals with (`deals_with`, a fifth setting; `plain-ed` 5); two EDs in one mail do not answer each other (A-456); a person registered after their first mail is known (A-455); a connection confirmed sooner (A-453) | ✅ live, the ED's gate whole: 59 PASS, 6 FAIL (3 of the gate's own tool; A-462, an older bug, twice; A-458, not whole); it found A-463 and A-464; the four fixed in 0.1.193 | snapshot `pre-notlost-0-1-192` |
| **0.1.191** | 2026-12-07 | `86e811dd` | motherbee + spokes (core): a file the model cannot take no longer fails an agent's turn (A-451): it goes as a line that names it and says why, and so does one the provider refuses for what it holds; the IO skeleton tells a writer whose message was answered with an error (A-452), and between two tries `last_error` says the connection's state (A-450) | ✅ live, gate0291: every check passed (33 PASS; 2 FAIL of the gate's own tool, fixed and run again); it found A-453, low | snapshot `pre-files-0-1-191` (`apt install fluxbee=0.1.190` alone; nothing recorded changed) |
| **0.1.190** | 2026-12-06 | `db493af0` | motherbee + spokes (core): the IO skeleton sends an ED's answers (A-447) and registers its address on its ED (A-448); io.email.imap's refused login says the server's words (A-449) | ✅ live, gate0289 whole: every check passed (78 PASS; 4 FAIL of the gate's own tools, fixed and run again); it found A-450, A-451 and A-452, fixed in 0.1.191 | snapshot `pre-mailsend-0-1-190` (`apt install fluxbee=0.1.189` alone brings back a mailbox that never answers) |
| **0.1.189** | 2026-12-06 | `8104f0f1` | motherbee + spokes (core): io.email.imap, an ED's mailbox over IMAP and SMTP, the first channel IO on the IO skeleton (docs/io/io-email-imap-v1.md); SY.vault's reserved keys (A-424); SY.deploy's connections, whose check records the IO's state and fails nothing (A-429), with the package `email-imap` 2; the skeleton's A-440, A-441, A-442 and A-444 | ⚠️ installed, gate0289 stopped at its step `thread`: 27 PASS, 1 FAIL, an ED's answers never go out (A-447); fixed in 0.1.190 | snapshot `pre-mail-0-1-189` (`apt install fluxbee=0.1.188` alone, once no ED has a mailbox) |
| **0.1.188** | 2026-12-05 | `45c6c73d` | motherbee + spokes (core): A-420, the operator's patch: SY.vault's boot re-announcement restarts SY.identity and SY.storage only when the vault answers another postgres secret than the one their pool runs with (the mechanism to review at its root, A-437); A-438, a primary SY.identity that cannot open its database, or load its store, does not start, and systemd tries again every 5 s | ✅ live, gate0288 21 PASS, 0 FAIL, no model call | snapshot `pre-identity-0-1-188` (`apt install fluxbee=0.1.187` alone; nothing recorded changed) |
| **0.1.187** | 2026-12-04 | `42cbb22b` | motherbee + spokes (core): A-434 + A-435, the operator's call: `rollback_to`, and a going back's `to`, leave out the versions with the content a deployment runs, and `cd_rollback`'s refusal names the way out of a failed upgrade (`cd_upgrade` to the version it runs); A-433, SY.admin's `list_cloud_actions`, which nothing read, removed (registry 36, 139 actions; Cloud's door answers it from the SDK's catalog, as before) | ✅ live, gate0287 32 PASS, 1 FAIL (a copy left until SY.deploy's start: A-436), 2 model calls | snapshot `pre-rollback-0-1-187` (`apt install fluxbee=0.1.186` alone reads the same records) |
| **0.1.186** | 2026-12-04 | `63c413a3` | motherbee + spokes (core): deployment versions, Release 1 (docs/deployment-versions-v1.md): a deployment's versions by hash, its package and its blanks' values, one per run that ends well; `cd_upgrade` in place and `cd_rollback` to one of its last three versions as a new version, each node's config set live or with a restart (an IO never restarted), the nodes a version drops retired and taken back on their own ILKs; SY.deploy's copies held by the first order, the target and the last three versions; Archi's release refused for a version a deployment holds with another content (`VERSION_IN_USE`); SY.admin's two orders (registry 35, 140 actions) and Cloud's door (40); 8.x's deployments removed and forgotten before the deploy, the standing ED born again | ✅ live, gate0286 61 PASS, 1 FAIL (the gate tool's read, redone), 4 model turns; found A-435 | snapshot `pre-versions-0-1-186` (`apt install fluxbee=0.1.185` alone reads the records, but not one `upgrading`, and a retired node as live) |
| **0.1.185** | 2026-12-04 | `fb20e847` | motherbee + spokes (core): the package catalog from one store (FINDINGS A-427): one reader in the core library of the .deb's packages and Archi's releases, for Archi's listing and SY.deploy's catalog alike; SY.deploy's catalog read from the files, each order pinning its version's copy; Archi's release checked at staging, three versions kept, the operator's withdraw, offer and delete as Archi's own recorded SCMDs; SY.admin's `cd_publish`, `cd_unpublish` and `cd_delete_source` out (registry 34); `CATALOG_NOT_READY` gone | ✅ live, gate0285 29 PASS, 0 FAIL, no model call; A-427 closed; P5's `published/` removed by hand | snapshot `pre-onestore-0-1-185` |
| **0.1.184** | 2026-12-04 | `3ff94dab` | motherbee + spokes (core): the ED's settings (an ED's zone, country, region and default language in its person's document; Cloud's `set_ed_settings`; ai.generic reads them live; plain-ed 4 with no `additional_languages`, FINDINGS A-423); the maintenance release (plain-ed 1 to 3, WhatsApp's blank and the old IO nodes' code out; SY.deploy's `cd_delete_source` and `cd_forget`); A-425 (a purge removes the person's documents) and A-426 (an unpublish deletes the exposure's keys) | ✅ live, gate0284 41 PASS (2 FAILs of the gate tool, redone), 4 model calls; 8.x's test data phase 2; found A-428 | snapshot `pre-maint-0-1-184` (`apt install fluxbee=0.1.183` alone leaves the standing ED without its definition) |
| **0.1.183** | 2026-12-03 | `fd9e1181` | motherbee + spokes (core): FINDINGS A-417 (no runtime pin in SY.deploy: a deployment's nodes run the version their package names, `current` unless it names one; the record names none, and `cd_get`, `cd_list` and `cd_tree` name a node's version only in its `status`) and A-418 (a spoke's orchestrator writes needrestart's exclusion of Fluxbee's units with its core units, at each boot and each core update) | ✅ live, gate0283 19 PASS, 0 FAIL (1 SEE: the two old IO.imap nodes keep their pins, stopped); found A-420 | snapshot `pre-nopin-0-1-183` |
| **0.1.182** | 2026-12-03 | `5ce31a04` | motherbee + spokes (core): io.cloud, io.web and io.blob become SY services (docs/io-to-sy-v1.md): SY.cloud, SY.web and SY.blob @motherbee, units of the .deb with system ILKs; the old IO nodes retired and Cloud's door published again (a new URL and token); `get_ilk` by email answers without `matches` (A-399), A-256 closed by deletion; the operator's brake, `close_all_exposures` | ✅ live, gate0282 34 PASS (2 FAILs of the gate tool, redone); found A-417, A-418, A-419 | snapshot `pre-sy-0-1-182` (the IO nodes are gone: `apt install fluxbee=0.1.181` alone does not bring them back) |
| **0.1.181** | 2026-12-02 | `b0d5b51c` | motherbee + spokes (core): FINDINGS A-383 (an ED's email is no one else's on `ILK_ADD_CHANNEL` to a person and on a person's restore) and A-414 (a package whose runtime the installation lacks answers `RUNTIME_NOT_AVAILABLE`, not retryable) | ✅ live, gate0281 12 PASS (1 FAIL of the gate tool, redone) | snapshot `pre-a383-0-1-181` · `apt install fluxbee=0.1.180` |
| **0.1.180** | 2026-12-02 | `81248976` | motherbee + spokes (core): an ED born with its email and no connector (notes §61: `plain-ed` 3, every connection an order of its own, `EMAIL_CONNECTION_REQUIRED` gone); FINDINGS A-412 (`cd_list`'s summary pages), A-413 (removed base runtimes leave the manifest), A-397 (`plain-ed` 1 withdrawn); the old packages unpublished | ✅ live, gate0280 18 PASS; found A-414 | snapshot `pre-ednoconn-0-1-180` · `apt install fluxbee=0.1.179` |
| **0.1.179** | 2026-12-01 | `7c018bcf` | motherbee + spokes (core): the channel IO runtimes leave the package (io.api, io.imap, io.linkedhelper, io.slack, io.wapp; set aside in `TOMIGRATE/`) and the IO skeleton's crate; FINDINGS A-409 (`task_list`'s card), A-391 (Cloud pages `cd_list`), A-392 (`list_cloud_actions`' summaries), A-390 (a re-sent order keeps its failure), A-375 (`VERSION_TOO_OLD`), A-403 (counts of what holds something) | ✅ live, gate0279 11 PASS; found A-413 | snapshot `pre-ed179-0-1-179` · `apt install fluxbee=0.1.178` |
| **0.1.178** | 2026-11-30 | `44121f92` | motherbee + spokes (core): FINDINGS A-408 (the ED sees its five soonest pending tasks after its `Now:` line in every turn, and `task_add` answers the same person's other pending tasks) | ✅ live, gate0278 15 PASS, 1 FAIL (A-409, low) | snapshot `pre-a408-0-1-178` · `apt install fluxbee=0.1.177` |
| **0.1.177** | 2026-11-30 | `24eff0cc` | motherbee + spokes (core): FINDINGS A-406 (`get_current_time`'s card takes a turn's `Now:` line as the time) and A-407 (an ED's zone handed only once its definition names a personality: no false no-zone WARN at a birth); A-408's card text (move, never a second task) in, its behavior unchanged | ✅ live, gate0277 17 PASS, 1 FAIL (A-408 still open) | snapshot `pre-a406-0-1-177` · `apt install fluxbee=0.1.176` |
| **0.1.176** | 2026-11-30 | `aaa82996` | motherbee + spokes (core): the ED's tasks and its time (docs/digital-executive-v1-tasks.md; notes §58): `EVENTS.md` dated in the ED's zone with the zone written, "Now:" in every turn, tasks as SY.timer one-shots of the conscious marked as tasks (`task_add`, `task_list`, `task_close`, `task_move`), a due task's turn answered into the conversation it was set in, `NOT_TAKEN` while busy or unconfirmed, a promise not kept a WARN | ✅ live, gate0276 28 PASS (5 FAILs: 3 of the tool, A-406 and A-408 found) | snapshot `pre-tasks-0-1-176` · `apt install fluxbee=0.1.175` |
| **0.1.175** | 2026-11-30 | `6ba19fd8` | motherbee + spokes (core): FINDINGS A-405 (the software dates EVENTS.md: each line an ED adds starts with the node's clock in UTC to the minute, an undated `[closed: …]` takes it too, the card's example names no date) and A-404 (ai.generic's `tools.json` packaged compact, 45 KiB of the 96 `get_runtime` carries; the build stops past 96 KiB, CI fails past 80%) | ✅ live, gate0275 20 PASS | snapshot `pre-a405-0-1-175` · `apt install fluxbee=0.1.174` |
| **0.1.174** | 2026-11-30 | `a11579a5` | motherbee + spokes (core): the ED's own memory and the copies (docs/digital-executive-v1-memory.md; notes §55, §56): `MEMORY.md` and `EVENTS.md` beside a confirmed ED's conscious's `config.json`, its tools `own_file_read` and `own_file_edit` (changes under one lock), `MEMORY.md` first in every turn with the 80% notes, `CONFIG_GET`'s `own_files` and `CONFIG_SET`'s `own_file` on the hash read; a copy, a machine's mail and a bounce run that conscious's model with nothing sent, the loop bound never | ✅ live, gate0274 45 PASS (5 FAILs re-run PASS: 4 of the tool, 1 of the test's fact) | snapshot `pre-edmem-0-1-174` · `apt install fluxbee=0.1.173` |
| **0.1.173** | 2026-11-29 | `ce9d2d54` | motherbee + spokes (core): FINDINGS A-402 with A-400 and A-401 (packages: a vault entry gives one node one blank's key, of the blank's `resource_type`, never an AI provider's; a literal or `$ref` key, or a blank given twice, refuses the package) | ✅ live, gate0273 15 PASS (5 tool FAILs, re-run PASS) | snapshot `pre-a402-0-1-173` · `apt install fluxbee=0.1.172` |
| **0.1.172** | 2026-11-29 | `a1d3d39b` | motherbee + spokes (core): FINDINGS A-394 and A-396 (IO.cloud: `get_ilk` by email finds an ED's email, every summary marks an ED `virtual`), A-393 and A-395 (SY.deploy: a connection added later that did not connect is sent again, `CREDENTIAL_IN_USE`; SY.admin's help and 409) | ✅ replaced by 0.1.173 | snapshot `pre-a393-0-1-172` (deleted 2026-11-30) · `apt install fluxbee=0.1.171` |
| **0.1.171** | 2026-11-29 | `88378d97` | motherbee + spokes (core): FINDINGS A-385 and A-386 (SY.identity: a replica publishes its hive's SY nodes' system ILKs alone, the primary takes nothing else from it and removes nothing because of a frame; a registration never names the seed's source) | ✅ replaced by 0.1.172 | snapshot `pre-a385-0-1-171` (deleted 2026-11-30) · `apt install fluxbee=0.1.170` |
| **0.1.170** | 2026-11-28 | `3197dddf` | motherbee + spokes (core): FINDINGS A-373 fixed forward (SY.deploy reads a node retired a moment ago as absent) and A-384 (SY.identity keeps the primary's mark on a replica's push) | ✅ replaced by 0.1.171 | snapshot `pre-a384-0-1-170` (deleted 2026-11-29) · `apt install fluxbee=0.1.169` |
| **0.1.169** | 2026-11-28 | `d663a0a1` | motherbee + spokes (core): FINDINGS A-373 and A-382 (SY.deploy: a removed deployment's nodes revived on their ILKs; a connection active only once its IO confirmed its ED), A-376, A-377, A-378 (SY.identity: an ED's email its alone at a Cloud signup, a registration and a restore; io.cloud passes `ADDRESS_TAKEN` to Cloud), SY.admin's help | ✅ replaced by 0.1.170 | snapshot `pre-a373-0-1-169` (deleted 2026-11-29) · `apt install fluxbee=0.1.168` |
| **0.1.168** | 2026-11-28 | `1793ae71` | motherbee + spokes (core): the Digital Executive's stage 4, release 4D ([stage 4](../docs/digital-executive-v1-stage-4.md) §2, §5, §6): the package kind `connection` with its sheet; SY.deploy's birth of an ED with its email connection, the IO first (`CONNECTION_FAILED`, no ED born), the identifying email, `ADDRESS_TAKEN` at once, connections added later (`ONE_EMAIL_PER_ED`, `ADDRESS_NOT_THE_EDS`); plain-ed 2, email-imap 1, whatsapp 1; SY.admin's help and codes; Cloud's cd_deploy takes `connections` (the Rust SDK's list); io.imap's A-380 | ✅ replaced by 0.1.169 | snapshot `pre-ed4d-0-1-168` (deleted 2026-11-29) · `apt install fluxbee=0.1.167` |
| **0.1.167** | 2026-11-28 | `b9828d0f` | motherbee + spokes (core), the IO nodes' workspace: the Digital Executive's stage 4, release 4C ([stage 4](../docs/digital-executive-v1-stage-4.md) §3, §8): the mail family crate (`nodes/io/mail`) and `io.imap`, a base runtime (IMAP to read and SMTP to send, its marks and its Sent copy on the mail server, the certificate pinned, `take_since`, nothing taken until its ED is confirmed); io-common's `process_inbound_with_context` (additive) | ✅ replaced by 0.1.168 | snapshot `pre-ed4c-0-1-167` (deleted 2026-11-28) · `apt install fluxbee=0.1.166` |
| **0.1.166** | 2026-11-28 | `eed8d042` | motherbee + spokes (core), SY.identity, SY.admin and an Archi test: the Digital Executive's stage 4, release 4A ([stage 4](../docs/digital-executive-v1-stage-4.md) §1): an ED born with the email that identifies it (its vouched email and its channel in the installation's scope, unique: `ADDRESS_TAKEN`, `ILK_DELETED`); a channel on an ED only from its own channel IO (`NOT_ITS_CHANNEL`), taken over, never a second record; a sender looked up in order (an ED's address, a Cloud login's email, the tenant's key, a vouched email, someone new) | ✅ replaced by 0.1.167 | snapshot `pre-ed4a-0-1-166` (deleted 2026-11-28) · `apt install fluxbee=0.1.165` |
| **0.1.165** | 2026-11-28 | `4ff1f733` | motherbee + spokes (core), shared code: the Digital Executive's stage 4, release 4B ([stage 4](../docs/digital-executive-v1-stage-4.md) §3.1, §4): io-common's `register_own_address`, `InboundConfig.require_person` and `ConnectionStatus` (no IO uses them yet); the AI SDK's notice (`meta.context.io.notice`), kept and never answered | ✅ replaced by 0.1.166 | snapshot `pre-ed4b-0-1-165` (deleted 2026-11-28) · `apt install fluxbee=0.1.164` |
| **0.1.164** | 2026-11-28 | `9fb56246` | motherbee + spokes (core), four branches: the Digital Executive's stage 3, release 3C ([stage 3](../docs/digital-executive-v1-stage-3.md) §1–§4, §7): the solution package in the core library (kinds executive/capability/infrastructure, origin, offered_to, WF nodes with deploy templates); SY.deploy's catalog from what Archi publishes (`cd_publish`/`cd_unpublish`), the tenant grouping, capability deployments with their door, `plain-ed` out of its binary and shipped in `/usr/share/fluxbee/solutions/`; Archi's CI published at its start and `release_package` from its chat; SY.admin's publish actions and SY.deploy's WF row; SY.wf-rules' delete that retires its node | ✅ replaced by 0.1.165 | snapshot `pre-ed3c-0-1-164` (deleted 2026-11-28) · `apt install fluxbee=0.1.163` (SY.deploy's published/ records stay, unread) |
| **0.1.163** | 2026-11-28 | `27909748` | motherbee + spokes (core), the WF engine and SY.wf-rules: the Digital Executive's stage 3, release 3B ([stage 3](../docs/digital-executive-v1-stage-3.md) §5, §6.1): a capability's door, a WF that `start_from` the ED's conscious (or `{"consciouses": "tenant"}`), checked in identity; `reply` (`CAPABILITY_REQUEST_RESPONSE`, done, pending or error) and `notify` (a later result to the conscious that asked); `request_actions` in its `WF_HELP`; the compiler refusing any other send to a starter conscious; only a request from a conscious gets in | ✅ replaced by 0.1.164 | snapshot `pre-ed3b-0-1-163` (deleted 2026-11-28) · `apt install fluxbee=0.1.162` (the WF store's schema v8 adds a column) |
| **0.1.162** | 2026-11-27 | `7da4782b` | motherbee + spokes (core), shared code: the Digital Executive's stage 3, release 3A ([stage 3](../docs/digital-executive-v1-stage-3.md) §2, §6, §6.1): identity's roles `connector` (4) and `capability` (5, which may work for nobody: a capability for all of a tenant's EDs) in the SHM's three copies and SY.identity; the AI SDK's `ask_capability` (an ED's capabilities from identity, their doors' help, a `CAPABILITY_REQUEST` with the turn's conversation, 60 s) and the turn on a later result answered to the person's IO; ai.generic registers it for a conscious; the Go SDK's `LookupIlkByNode`, `IsConsciousOf`, the ILK's tenant | ✅ replaced by 0.1.163 | snapshot `pre-ed3a-0-1-162` (deleted 2026-11-28) · `apt install fluxbee=0.1.161` (nothing one-way) |
| **0.1.161** | 2026-11-27 | `aec9d4b6` | motherbee + spokes (core), io.wapp alone: FINDINGS A-372, a writer is provisioned at the primary's SY.identity by default, as io.api does (a worker's io.wapp asked its own hive's replica, `NOT_PRIMARY`) | ✅ replaced by 0.1.162 | snapshot `pre-a372-0-1-161` (deleted 2026-11-28) · `apt install fluxbee=0.1.160` (nothing one-way) |
| **0.1.160** | 2026-11-27 | `ee04ca05` | motherbee + spokes (core), five branches: the Digital Executive's stage 2, release 2D ([stage 2](../docs/digital-executive-v1-stage-2.md) §2–§11): the new node SY.deploy (orders `cd_deploy`/`cd_get`/`cd_list`/`cd_remove`/`cd_catalog`/`cd_tree`, the source `plain-ed` 1 with the operator's native texts, one step builder and runner, journaled, converging on a retry or a restart), SY.admin's six orders and SY.deploy's row, Cloud's six ops (IO.cloud's translation), ai.generic's `speaks_as`, io.wapp's `io.person_ilk`, Archi's routes and its three manifest versions kept, the packaging | ✅ replaced by 0.1.161 (gate0260 50 PASS; A-372 fixed there) | snapshot `pre-ed2d-0-1-160` (deleted 2026-11-28) · `apt install fluxbee=0.1.159` (SY.deploy's state stays on disk, unread) |
| **0.1.159** | 2026-11-27 | `91587ba0` | motherbee + spokes (core), three binaries, one branch each: the Digital Executive's stage 2, release 2C ([stage 2](../docs/digital-executive-v1-stage-2.md) §1, §9, §10). SY.identity: `ILK_CREATE_VIRTUAL` born with its id (idempotent, `ILK_ID_TAKEN`), `ILK_SET_WORKS_FOR`, `ILK_SET_DOCUMENT` (migration v8, the file in `blob/people/`, its hash in the SHM), `ILK_DELETE`'s `node_retired` reason; the orchestrator: `kill_node`'s `retire_instance`, the people folder; SY.admin: `create_virtual_person`'s `ilk_id`, `set_ilk_works_for`, `set_person_document`, `kill_node`'s retire | ✅ replaced by 0.1.160 | snapshot `pre-ed2c-0-1-159` (deleted 2026-11-27) · `apt install fluxbee=0.1.158` (migration v8 only adds two columns) |
| **0.1.158** | 2026-11-27 | `c285c567` | motherbee + spokes (core), shared code alone: the Digital Executive's stage 2, release 2B ([stage 2](../docs/digital-executive-v1-stage-2.md) §6.1, §7, §10): the AI SDK's `speaks_as` (an agent speaks as the person its config names while identity confirms it, its own ILK otherwise) and the IO family's `io.person_ilk` (an inbound message names the IO's person as `dst_ilk` while identity confirms it), unset everywhere; the identity SHM's last 8 bytes named `document_hash` | ✅ replaced by 0.1.159 | snapshot `pre-sdk-ed2-0-1-158` (deleted 2026-11-27) · `apt install fluxbee=0.1.157` (nothing one-way) |
| **0.1.157** | 2026-11-27 | `105ee2f0` | motherbee + spokes (core), shared code alone: the Digital Executive's stage 2, release 2A ([stage 2](../docs/digital-executive-v1-stage-2.md) §1.1, §10): the identity SHM's version 7, every `IlkEntry` naming whom its ILK works for (`works_for`) and its role (`work_role`), 1184 bytes, in its three copies with one shared layout fixture; SY.identity's migration v7, record, replication and projection, the primary's relation standing on every replica push; nothing sets it yet. With A-367 (a Go SDK test's race) | ✅ replaced by 0.1.158 | snapshot `pre-shm7-0-1-157` (deleted 2026-11-27) · `apt install fluxbee=0.1.156` (migration v7 only adds two columns; SY.identity recreates its region at the version it runs) |
| **0.1.156** | 2026-11-26 | `0a5be3fb` | motherbee + spokes (core), the router alone: the Digital Executive's stage 1 cleanup, release two. The router's binding of a person's `src_ilk` comes out whole (its rule, its watcher, its report lines, and the identity reader's ILK kinds it read): the router and `src/shm` are 0.1.153's again | ✅ replaced by 0.1.157 | snapshot `pre-edclean2-0-1-156` (deleted 2026-11-27) · `apt install fluxbee=0.1.155` (nothing one-way) |
| **0.1.155** | 2026-11-26 | `4cb16973` | motherbee + spokes (core), two binaries, one branch each: the Digital Executive's stage 1 cleanup, release one (the operator, 2026-11-26: the security path went ahead of the flow and bent the next stage's design). SY.identity: a virtual person takes channels as any person does, and an IO's provision of its address resolves to it (merges, in or out, still refused); io.api: `by_ilk` names a virtual person again | ✅ replaced by 0.1.156 | snapshot `pre-edclean-0-1-155` (deleted 2026-11-26) · `apt install fluxbee=0.1.154` (nothing one-way) |
| **0.1.154** | 2026-11-25 | `ba6d0d9a` | motherbee + spokes (core), the router alone, the Digital Executive's stage 1, release B ([digital-executive-v1-stage-1](../docs/digital-executive-v1-stage-1.md) §3): the router binds a person's `src_ilk` to its sender (IO, WF, SY; a virtual person's to SY) on its three paths, in REPORT mode (a would-be refusal only logs `src_ilk_bind would_refuse`, throttled); a background watcher publishes the view of the hive's persons and aliases, the message path never reads the region | ✅ replaced by 0.1.155; its binding taken out in 0.1.156 | snapshot `pre-router-ed1-0-1-154` (deleted 2026-11-26) · `apt install fluxbee=0.1.153` |
| **0.1.153** | 2026-11-25 | `93a4024a` | motherbee + spokes (core), the Digital Executive's stage 1, release A ([digital-executive-v1-stage-1](../docs/digital-executive-v1-stage-1.md)): the identity SHM's virtual-person bit (`ILK_FLAG_VIRTUAL`, its three copies), SY.identity's virtual person (migration v6, `ILK_CREATE_VIRTUAL` from SY.admin@motherbee only, the `ILK_VIRTUAL` refusals of merges, re-registration, channels and provisions), SY.admin's `create_virtual_person` and Cloud's person actions refused on an ED, io.api's `by_ilk` refusing one, Archi's SCMD route | ✅ live, gate0253 31/31 PASS (one tool FAIL re-run PASS) | snapshot `pre-ed1-0-1-153` · `apt install fluxbee=0.1.152` (migration v6 only adds a column) |
| **0.1.152** | 2026-11-20 | `9dfe1a4d` | motherbee + spokes (core), two binaries, one branch each: Archi (SY.architect) takes an identity's whole lifecycle in SCMD on SY.admin's own routes (purges included, run directly as every SCMD; each mutation tracked, apart from what Archi's AI may write; the dead staged-action path removed), A-348 (SCMD config `?replace` and the binding fields), A-307's Archi part (`BUSY`), A-327 (the explanation turn reads the prompt cache); SY.admin A-358 (a `hive` upstream at an address io.web refuses is refused at publish, `HIVE_ADDRESS_REFUSED`) and A-337 (the plan review sees no secret; a plan holding the mask refused), the purge help as the code has it | ✅ live, checked on 8.x | snap `pre-archi-0-1-152` (all 4 VMs) · `apt install fluxbee=0.1.151` + 0.1.151's `update_installation` (nothing one-way) |
| **0.1.151** | 2026-11-19 | `890d258f` | motherbee + spokes (core), io.web stage 2.2's R2, the binaries, one branch per binary ([io-web-v2-stage-2-2](../docs/io-web-v2-stage-2-2.md) §8): io.web a transparent reverse proxy to each exposure's upstream (every method, bodies and streams frame by frame, WebSockets, no wait of its own; the Origin check; the header table; a renewal moves the sessions; what is open cut at once when the access ends), SY.edge the pass-through (every method but CONNECT and TRACE, bodies, WebSockets in their connection's scope, no wait of its own, TCP keepalive, every cookie pair, HSTS, frame_origins), SY.admin `publish_cloud_endpoint`'s `cloud_origins`; with A-356 and A-357 (SY.admin's executor contract) | ✅ live, checked on 8.x | snap `pre-web22-0-1-151` (all 4 VMs) · `apt install fluxbee=0.1.150` + 0.1.150's `update_installation` (nothing one-way; exposures go back to the placeholder; io.web's and the edge's files hold the origins, which their 0.1.150 refuses: each serves SY.admin's next push, within 60 s; 0.1.150's SY.admin drops the origins from its registry, so name them again after coming back) |
| **0.1.150** | 2026-11-19 | `671dc2ca` | motherbee + spokes (core), the Rust SDK alone, io.web stage 2.2's R1 ([io-web-v2-stage-2-2](../docs/io-web-v2-stage-2-2.md) §8): `IO_WEB_EXPOSURES` carries `cloud_origins`, the origins of the Fluxbee Cloud page that may frame the exposures, absent on the wire while empty; SY.admin and io.web send and read none before R2 | ✅ replaced by 0.1.151 | snap `pre-websdk-0-1-150` (deleted 2026-11-19) · `apt install fluxbee=0.1.149` + 0.1.149's `update_installation` (nothing one-way) |
| **0.1.149** | 2026-11-19 | `0874f4e0` | motherbee + spokes (core), two small fixes 0.1.148's gate found: A-353 (SY.edge asks the vault again every 30 s for a channel secret it missed at boot, where Cloud's door refused every request until a restart) and A-354 (a host reads pending, not held, while its own ACME order runs) | ✅ replaced by 0.1.150 | snap `pre-fix-0-1-149` (deleted 2026-11-19) · `apt install fluxbee=0.1.148` + 0.1.148's `update_installation` (nothing one-way) |
| **0.1.148** | 2026-11-18 | `90996258` | motherbee + spokes (core), small changes in one release: io.web stage 2.1's R4 (the Rust SDK's Cloud catalog names the six exposure ops: Cloud reaches them; SY.admin's Cloud catalog carries what the relay sends, within a mesh reply), A-352 (`send_node_message` refuses the protected SYSTEM actions and SY.vault's writes) and A-350 (io.cloud and io.api take the nodes they answer to from no config.json); io.web stage 2.1's full gate | ✅ replaced by 0.1.149 | snap `pre-web21r4-0-1-148` (deleted 2026-11-19) · `apt install fluxbee=0.1.147` + 0.1.147's `update_installation` (nothing one-way; Cloud's exposure ops closed again, published exposures kept) |
| **0.1.147** | 2026-11-18 | `56be48ee` | motherbee + spokes (core), io.web stage 2.1's R3, the binaries, one branch per binary ([io-web-v2-stage-2-1](../docs/io-web-v2-stage-2-1.md) §8): SY.admin (the exposures' registry and six actions, Fluxbee Cloud's own access class, io.web's keys among the node-only vault keys, `web:` retired; ACME certifies the published hosts read live, DNS first, name-change orders outside the cap, and no exposure host can hold the main name's renewal), SY.edge (only `__Host-` cookies to io.web, at most 64 web hosts), io.web (the exposures' set from SY.admin alone, one-time links, the session cookie), io.cloud (the six ops translated, closed until R4; a non-string envelope tenant refused) | ✅ replaced by 0.1.148 | snap `pre-web21-0-1-147` (deleted 2026-11-18) · `apt install fluxbee=0.1.146` + 0.1.146's `update_installation` (nothing one-way; `archi.<id>` routed again by `web:`) |
| **0.1.146** | 2026-11-13 | `39f33517` | motherbee + spokes (core), the router alone, io.web stage 2.1's R2 ([io-web-v2-stage-2-1](../docs/io-web-v2-stage-2-1.md) §8): A-349 (no turn of Fluxbee Cloud's channel, a message IO.cloud sends or one addressed to it by name, for SY.storage nor for cognition), and `IO_WEB_EXPOSURES` and `IO_WEB_ACCESS_LINK` protected, SY.admin@motherbee alone (`web_service_actions` in system.rego, both wasm rebuilt) | ✅ replaced by 0.1.147 | snap `pre-router-0-1-146` (deleted 2026-11-18) · `apt install fluxbee=0.1.145` + 0.1.145's `update_installation` (nothing one-way; Cloud's requests stored in `turns` again) |
| **0.1.145** | 2026-11-13 | `6514bded` | motherbee + spokes (core), the Rust SDK alone, io.web stage 2.1's R1 ([io-web-v2-stage-2-1](../docs/io-web-v2-stage-2-1.md) §8): the messages SY.admin is to send io.web, `IO_WEB_EXPOSURES` and `IO_WEB_ACCESS_LINK` with their answers, their types and io.web's error codes (no node sends them before R3), and `web_exposure_key:` among the vault prefixes Cloud may not write, so io.cloud's `put_token`, `assign_token` and `delete_token` refuse it | ✅ replaced by 0.1.146 | snap `pre-websdk-0-1-145` (deleted 2026-11-13) · `apt install fluxbee=0.1.144` + 0.1.144's `update_installation` (nothing one-way; Cloud could write a `web_exposure_key:` key again) |
| **0.1.144** | 2026-11-13 | `3343b49a` | motherbee + spokes (core), the operator's calls on the bug push's findings, one branch per binary: the orchestrator (A-343: no call to Syncthing on the threads that serve its commands; A-346 (b): a config patch, or `run_node`'s config, with a top-level `config` key refused), SY.admin and Archi's handbook (A-346 (a): set_node_config's HTTP help names the route's body; A-344: what `WF_NODE_NOT_DEPLOYED` means and what to do) | ✅ replaced by 0.1.145 | snap `pre-orch-0-1-144` (deleted 2026-11-13) · `apt install fluxbee=0.1.143` + 0.1.143's `update_installation` (nothing one-way; the stalls come back) |
| **0.1.143** | 2026-11-13 | `93fe0d3a` | motherbee + spokes (core), the Rust SDK alone: A-295 (a Rust node's command channels, two lanes of 1,024 messages or 8 MiB, the system lane first; a message without room is answered `NOT_TAKEN node_busy`, retryable, and a `NOT_TAKEN` ends a pending request), A-309 (a call its caller drops leaves nothing pending), A-269's call (b) (each record one line, escaped, cut at 16 KiB, every Rust binary), A-285's Cloud catalog text; A-336 recorded | ✅ replaced by 0.1.144 | snap `pre-rustsdk-0-1-143` (deleted 2026-11-13) · `apt install fluxbee=0.1.142` + 0.1.142's `update_installation` (nothing one-way; the unbounded channels come back) |
| **0.1.142** | 2026-11-13 | `bc62240f` | motherbee + spokes (core), the AI SDK alone: A-294 (a reply over the frame fails alone, the runtime goes on), A-290 (a saturated AI node reads `DEGRADED` `ai_runtime_saturated`, its load in its status), A-325 (ai.generic and SY.frontdesk.gov leave `VAULT_SECRET_CHANGED` unanswered), A-339 (and a `NOT_TAKEN` or an error answer, with a WARN), A-327's `tool_choice` (no caller yet) | ✅ replaced by 0.1.143 | snap `pre-aisdk-0-1-142` (deleted 2026-11-13) · `apt install fluxbee=0.1.141` + 0.1.141's `update_installation` (nothing one-way; A-294's restart comes back) |
| **0.1.141** | 2026-11-13 | `2f1a0e1e` | motherbee + spokes (core), the Go SDK alone: A-329 (the Go SDK answers `NOT_TAKEN node_busy`, retryable, to the sender of each message its command channel cannot hold, two lanes of 1,024 messages or 8 MiB, where it held 64 and dropped the rest unseen; SY.timer sends again a fire its target answers so, while on time), A-264 (a WF's text past the frame, 128 KiB, goes as a blob, the operator's call (b)), A-325's Go sibling (SY.timer leaves `VAULT_SECRET_CHANGED` unanswered), with A-338 recorded | ✅ replaced by 0.1.142 | snap `pre-gosdk-0-1-141` (deleted 2026-11-13) · `apt install fluxbee=0.1.140` + 0.1.140's `update_installation` (nothing one-way; A-329's drops come back) |
| **0.1.140** | 2026-11-13 | `28564648` | motherbee + spokes (core), the router alone: A-269's router part (the router refuses at HELLO a node name that is not an L2 name, ASCII letters, digits, `.`, `-` and `_` on each side of one `@`, at most 256 bytes, before any line prints it; its review: both local accept loops log a failed connection's error quoted, escaped and cut) | ✅ replaced by 0.1.141 | snap `pre-router-0-1-140` (deleted 2026-11-13) · `apt install fluxbee=0.1.139` + 0.1.139's `update_installation` (nothing one-way; A-269's router part comes back) |
| **0.1.139** | 2026-11-12 | `204ee161` | motherbee + spokes (core), the bug push's binaries, one branch per binary, eight branches: SY.admin (A-297: an empty `?hive=` is every hive's; A-304: a WF package another hive holds refused; A-305 and A-306: a manifest lock waited for 60 s at most, answered retryable, and a removal's use read with no lock held; A-312: build metadata refused; A-316: an edge's secrets never read back; A-317: the Cloud's door recorded before its token, the vault rolled back when the door does not open; A-318, A-319, A-324, A-328), the orchestrator (A-296; A-299; A-300: `RELAUNCH_DUE`; A-301: a fresh join's surviving key; A-308: the Cloud's `list_nodes` in a lane of its own; A-310; A-330; A-331: `BOX_RUNS_ANOTHER_HIVE`), SY.architect (A-124: a secret an answer brings shown once, kept masked; A-315, A-320, A-321), SY.frontdesk.gov (A-303: `identity_unavailable`), SY.cognition (A-332: a grace of 5 s), SY.timer 1.7 (A-326: an index per list filter, a 16 MiB page cache), the WF engine and SY.wf-rules (A-302: the engine in the status; A-307: `BUSY`; A-333: one read of the index) | ✅ replaced by 0.1.140 | snap `pre-push-0-1-139` (deleted 2026-11-13) · `apt install fluxbee=0.1.138` + 0.1.138's `update_installation` (nothing one-way: SY.timer 1.6's start rebuilds its indexes and leaves the new ones) |
| **0.1.138** | 2026-11-12 | `38ecd878` | motherbee + spokes (core), A-278 alone (the Go SDK, the Rust SDK and the WF engine): a WF reconciles all its pending timers: the Go SDK's `ListPage` and the Rust SDK's `list` and `list_page` say where the timers past a list start, and the WF's reconcile reads every page of SY.timer's list (200 at the most), never taking a timer past the last one listed as missing; its review: when the list stops before its end, a timer past its time and past the last one listed is fired, and the one SY.timer may hold cancelled | ✅ replaced by 0.1.139 | snap `pre-a278-0-1-138` (deleted 2026-11-12) · `apt install fluxbee=0.1.137` + 0.1.137's `update_installation` (nothing one-way; A-278 comes back) |
| **0.1.137** | 2026-11-12 | `55fbdd85` | motherbee + spokes (core), the sweep's seven binaries, one branch per binary, with A-322 and A-323: SY.admin (A-243: an IO or WF node takes its own pages down, only its own; A-263: the update's background reads at once; A-273: a failed record of the Cloud's door tried once more; A-280: a failed publish answers within its budget, its clean-up after the answer; A-311's and A-314's help), the orchestrator (A-282: a check with no answer restarts a service only at a boot that found a replaced binary; A-283: Syncthing restarted after 5 min with no answer, at most once an hour, its unit with `TimeoutStopSec=30`; A-311: `get_hive` refuses an id that is not a hive id, and the registry's readers skip such a directory), SY.identity (A-277: a hive the registry does not list is refused), the WF (A-284: a count-only instance count), SY.cognition (A-292: a turn the agent refused leaves its communication), IO.cloud (A-293: a retryable frontdesk error answers `FRONTDESK_UNAVAILABLE`, a malformed registration is refused before anything is created), SY.architect (A-286 and A-287: an SCMD keeps `+` and decodes each segment once; A-298: a publish recreates no node; A-322: after a confirmed plan Archi's model tells what each step answered; A-323: no core node stopped through Archi) | ✅ replaced by 0.1.138 | snap `pre-sweep-0-1-137` (deleted 2026-11-12) · `apt install fluxbee=0.1.136` + 0.1.136's `update_installation` (nothing one-way; the sweep's items come back, A-298's redeploy among them) |
| **0.1.136** | 2026-11-12 | `ba2addb2` | motherbee + spokes (core), the AI SDK alone: A-257 (the AI runtime reads every message while its 4 workers run LLM turns: a status, help or config request runs at once beside them on a direct lane of 64 places, and so does a handoff in the shape the frontdesk parses, on at most 8 of them and within 30 s; the turns start on the 4 workers in the order they came, with up to 128 waiting, and the next one is answered `ai_runtime_busy` at once, never run); its review's texts: an AI node answers status and help at once however busy only on ai.generic 0.1.136 or later, and ai.generic running its model for a handoff on the direct lane is a known limit | ✅ replaced by 0.1.137 | snap `pre-aisdk-0-1-136` (deleted 2026-11-12) · `apt install fluxbee=0.1.135` + 0.1.135's `update_installation` (nothing one-way; A-257 comes back) |
| **0.1.135** | 2026-11-11 | `9a6ffb6d` | motherbee + spokes (core), the router alone: A-272 (split horizon: a broadcast that came over the WAN goes on to every WAN peer but the one it came from, so no router sends a broadcast back to its peer, and over IRP a router that is not the gateway hands none back to the gateway), A-268 (two FIB builds at once are stored in the order they began, so a build that read before a change never undoes that change's rebuild); `ops.py health` checks `wandrops=0` from then on | ✅ replaced by 0.1.136 | snap `pre-router-0-1-135` (deleted 2026-11-12) · `apt install fluxbee=0.1.134` + 0.1.134's `update_installation` (nothing one-way; the WAN echoes come back, and now that `HEALTH_OK` checks `wandrops=0` the hives that drop them fail health: the motherbee whenever a node broadcasts over the WAN, a spoke when its own nodes do) |
| **0.1.134** | 2026-11-11 | `8539bc64` | motherbee + spokes (core), the orchestrator alone, a hotfix: A-314 (a node unit systemd does not have reads as not running: on the hives' systemd 255 `systemctl is-active` exits 4 for it, which 0.1.133 read as no answer, so no node could be launched and a stopped node whose unit was gone could be neither started nor purged and read `UNKNOWN`); its review: `kill_node` and `remove_node_instance` refuse an `SY.*` or `RT.*` name (`INVALID_REQUEST`) before anything is done, as `run_node` does | ✅ replaced by 0.1.135 | snap `pre-orch-0-1-134` (deleted 2026-11-11) · `apt install fluxbee=0.1.133` + 0.1.133's `update_installation` (that brings A-314 back); to 0.1.132 by apt (nothing one-way found) |
| **0.1.133** | 2026-11-11 | `45c736e4` | motherbee + spokes (core), one branch per binary, the sweep's end: SY.identity and SY.admin (A-191: a system ILK is retired, never deleted, at SY.identity's start for an SY node its release no longer runs, and by `retire_hive_ilks` or `remove_hive` for a removed hive; A-232: SY.identity's listings refuse a cursor not theirs without repeating it), SY.admin (A-255: `publish_cloud_endpoint` applies the edge to the running IO.cloud; A-260 and A-274: the expiry sweep and a take-down call the edge and IO.blob outside the publication lock; A-281: no version removed while some hive's use of it was not read; A-285's texts), SY.timer 1.6 (A-258: its refusals logged, bounded; A-259: the heap holds the pending timers only; A-266: a page its `limit` cuts answers `next_cursor`), the orchestrator (A-240: a status read writes nothing, `status_version` gone from the answer; A-241: a worker cleans its own blob staging; A-267 and A-271: a check with no answer acts on nothing; A-281's use across the hives, `hives_without_runtimes`), SY.wf-rules (A-270: no delete without force of a WF node that is not `RUNNING`; A-281: a delete names the versions it left), SY.architect (A-279 with A-288: Archi's SCMD reads decode their query and keep it) | ✅ replaced by 0.1.134 (deployed 22:35Z, replaced 23:32Z; its gate found A-314) | snap `pre-sweep-0-1-133` (deleted 2026-11-11) · `apt install fluxbee=0.1.132` + 0.1.132's `update_installation` (nothing one-way found: the system ILKs 0.1.133 retired stay retired, harmless to 0.1.132) |
| **0.1.132** | 2026-11-11 | `36135e52` | motherbee + spokes (core), the router alone: A-245 (a far router's `UNREACHABLE` or `TTL_EXCEEDED` reaches a sender on another spoke: the hub hands it on toward the spoke whose LSA lists the sender), A-195 (no WAN frame arrives before what names its sender: a new link's first frames are the LSA and the hub's reachability; the hub tells every spoke of a hive's changed nodes as its LSA comes; A-261, A-262 with it), A-265 (the hub rebuilds its FIB as it applies an LSA, and as a hive goes stale), A-246 (a broadcast answered once, by the router it entered), A-253 (a stream record too big for a batch named in the router's journal, its ids quoted, escaped and cut, at most 10 between two alarm lines), A-208 with A-247 (the several-routers mode, unsupported: no wedge, answers over the link a frame came from); `ops.py health` counts the router's lines only when the pattern opens the message | ✅ replaced by 0.1.133 | snap `pre-router-0-1-132` (deleted 2026-11-11) · `apt install fluxbee=0.1.131` + 0.1.131's `update_installation` (nothing one-way; the wire is the same) |
| **0.1.131** | 2026-11-11 | `0f6b54f1` | motherbee + spokes (core), one branch per binary, from the sweep: SY.admin (A-242: no removal refused for published pages, each ok answer names them in `pages_left_up`; A-249 closed with it; A-251: SY.timer's refusals answered by their code; A-250 (a): a short read while a hive restarts, asked again at once), SY.timer 1.5 (A-238: a canceled timer aged by its cancel, schema 4; A-244: the lock map drops a timer's entry), IO (A-91: io.blob CONFIGURED on its defaults, io.cloud UNCONFIGURED `missing_edge_node` without an edge; A-226; A-223's spec), WF (A-254: a timer SY.timer does not take goes again until it does, the store at v7; the 366-day bound in wf.engine and SY.wf-rules), the orchestrator (A-252: a new spoke switches Syncthing's posture at its join's peer link) | ✅ replaced by 0.1.132 | snap `pre-sweep-0-1-131` (deleted 2026-11-11) · `apt install fluxbee=0.1.130` + 0.1.130's `update_installation` (the older SY.timer and wf.engine read schema 4 and store v7; A-233's and A-212's page refusals come back) |
| **0.1.130** | 2026-11-10 | `8604debf` | motherbee + spokes (core), the Go SDK alone: A-228 (an RPC error for a router notice carries `reason`, `original_dst`, `last_hop`), A-239 (`TimerInfo.canceled_reason`; SY.timer serializes the SDK's `TimerInfo`), A-218's ECHO leftovers (`MSGEcho`/`MSGEchoReply` gone; SY.timer and wf-generic take the AI nodes' notice rule; SY.timer answers an ECHO `TIMER_UNKNOWN_VERB`) | ✅ replaced by 0.1.131 | snap `pre-gosdk-0-1-130` (deleted 2026-11-11) · `apt install fluxbee=0.1.129` + 0.1.129's `update_installation` (nothing one-way; the wire is the same) |
| **0.1.129** | 2026-11-10 | `9b396e3e` | motherbee + spokes (core), the router alone: A-222 (a bounded queue per link, 1,024 frames or 8 MiB counted as heap, the senders' share 960 / 7 MiB; a message past it refused `LINK_BUSY` with an answer, the node never disconnected), A-209 (no router answers a tap copy; the router clears a `via_tap` a node sets), A-221 (an agent's turn goes to cognition only once its link took it) | ✅ replaced by 0.1.130 | snap `pre-router-0-1-129` (deleted 2026-11-10) · `apt install fluxbee=0.1.128` + 0.1.128's `update_installation` (nothing one-way) |
| **0.1.128** | 2026-11-10 | `89fd1fd8` | motherbee + spokes (core), the Rust SDK alone: A-218 (`TNT_APPROVE`, seven dead action names, ECHO/ECHO_REPLY/TIME_SYNC gone; SY.identity's migration v5 drops `identity_vocabulary` and `identity_tenants.approved_by`; the identity shared memory exactly as it was), A-237 (an intermediate answer marked `accepted`), A-248 (an AI node used as a tap target answers nothing, its copies counted) | ✅ replaced by 0.1.129 | snap `pre-sdk-0-1-128` (deleted 2026-11-10) · `apt install fluxbee=0.1.127` + 0.1.127's `update_installation` (SY.identity of 0.1.127 ignores migration row 5, never names the dropped column, and recreates the empty vocabulary table) |
| **0.1.127** | 2026-11-10 | `d2b344bb` | motherbee + spokes (core), one branch per binary: SY.orchestrator (A-199's step 1: reads apart, at most 4 waiting on one hive, a command that panics answered; hive-config stage 5: the blob folders follow their dist folder, and the blob GC runs only on the motherbee (A-188); A-196's restart marker; A-232's refusals); SY.admin (A-233: no purge while a node has a page up or a publish in flight; A-231, the ledger keeps a page down 30 days; A-234, the HTTP head and body caps; A-232; A-171, the manifest's lock file); SY.vault (A-200, one pass at the boot's announcement); SY.timer (A-220, canceled with a reason, schema v3; `LINK_BUSY` retried; A-232) | ✅ replaced by 0.1.128 | snap `pre-reads-0-1-127` (deleted 2026-11-10) · `apt install fluxbee=0.1.126` + 0.1.126's `update_installation` (SY.timer of 0.1.126 reads the v3 table) |
| **0.1.126** | 2026-11-10 | `cf005771` | motherbee + spokes (core): A-219: an existing worker goes behind the egress, and back, by an explicit action (`set_hive_egress` / `clear_hive_egress`, the operator's word or Archi's plan with CONFIRM; `SYSTEM_EGRESS_ROUTE` between the orchestrators, protected; guards, a record, a probe, the motherbee's confirm, commit or revert, the start's resume; `/versions`' egress state); with A-225 (a removed worker's IPv6 file, the boot judging IPv6 by the kernel, the probe's reason) | ✅ replaced by 0.1.127 | snap `pre-egress-0-1-126` (deleted 2026-11-10) · first `clear_hive_egress` of every worker behind the egress (a release before 0.1.126 cannot), then `apt install fluxbee=0.1.125` + 0.1.125's `update_installation` |
| **0.1.125** | 2026-11-10 | `f39e2bb0` | motherbee + spokes (core): the sweep's calls: published pages listed (`GET /artifacts`), taken down by the factory reset, and a tenant's purge refused while one is up (A-212); no default tenant and two different tenants refused (A-213); every fixed text in English and the frontdesk answering in the person's language (A-214); a WF forward to another IO node names no one (A-215); the frontdesk retrying a transient failure (A-216); wf-generic staying up on a failed store (A-217); one-time conversions removed (A-210, mostly); hive.yaml written atomically by `set_storage` (A-224); SY.admin's HTTP answering a failed handler (A-229); Archi asking for a node's tenant (A-230); Archi's runtime redeploy keeping each node's tenant (A-235); a removed ingress's SY.edge stopped (A-236) | ✅ replaced by 0.1.126 | snap `pre-clean-0-1-125` (deleted 2026-11-10) · `apt install fluxbee=0.1.124` + 0.1.124's `update_installation` (SY.identity of 0.1.124 still reads every record 0.1.125 writes) |
| **0.1.124** | 2026-11-10 | `bffaf4f2` | motherbee + spokes (core): the router's release: a WAN session runs its cleanup however it ends and a send into a dead link is answered (A-203, the links between sibling routers and to nodes too); a WAN peer silent for the dead interval is cut (A-207), and a WAN handshake has a deadline; a sender's message the router's additions take over the frame is answered `FRAME_TOO_LARGE`, a broadcast everywhere or nowhere (A-202); the router no longer reads hive.yaml's `ai` and blob keys; with SY.admin's installation update record (A-204, A-205, and its review round's fixes), SY.timer refusing a `TZ=`/`CRON_TZ=`/`@` cron spec (A-206), wf-generic out of the core (A-211) and A-181's leftover texts | ✅ replaced by 0.1.125 | snap `pre-router-0-1-124` (deleted 2026-11-10) · `apt install fluxbee=0.1.123` + 0.1.123's `update_installation` (the installation file v7 stays; 0.1.123's router needs hive.yaml's `ai` and blob keys valid, as they are on 8.x) |
| **0.1.123** | 2026-11-09 | `e6f6c93f` | motherbee + spokes (core): hive-config-update-v1's stage 4: SY.admin's installation update (`update_installation`, the operator's word; `get_installation_update`, Archi's read) brings every hive to the motherbee's core and installation file, core then config, kept in SY.admin's state dir and resumed after a restart; what it leaves alone, with why (a hive rolled back with `core_rollback` keeps its core and the update is `held`; a hand-edited copy gets no config); the automatic step, once per hive and target, for a hive that did not answer and comes back; `set_installation_ai` opens it, Archi follows it, `ops.py deploy` runs it; with A-198: a mesh reply that does not fit the frame answers `REPLY_TOO_LARGE` with its outcome, optional `limit`/`cursor` pages on the listings that grow (every row without them, as before), an executor run's answer cut to fit; and A-201: Archi reads the admin command log | ✅ replaced by 0.1.124 | snap `pre-inst-0-1-123` (deleted 2026-11-10) · `apt install fluxbee=0.1.122` + `ops deploy 0.1.122`'s per-spoke core update (SY.admin's `installation-update.json` stays, ignored by 0.1.122) |
| **0.1.122** | 2026-11-09 | `6c6d963d` | motherbee + spokes (core): hive-config-update-v1's stage 3c: the operator changes the installation's `ai` through SY.admin (`get_installation`, Archi's read; `set_installation_ai`, the operator's word, through Archi's confirmed plan or loopback), A-11's checks, the motherbee's orchestrator writes the next version and every hive applies it (`SYSTEM_UPDATE` category `config`), restarting only the start readers whose engine changed; SY.admin's executor and Archi take it at their next use; with A-197: Archi reads SY.admin's catalog in its compact view over the mesh | ✅ replaced by 0.1.123 | snap `pre-inst-0-1-122` (deleted 2026-11-09) · `apt install fluxbee=0.1.121` + core-update of the spokes (the installation file stays at its version, which 0.1.121's readers read the same) |
| **0.1.121** | 2026-11-08 | `84d123ae` | motherbee + spokes (core): hive-config-update-v1's stage 3b: the motherbee writes the installation file's version 1 from its hive.yaml `ai` and distributes it (`fluxbee-dist-installation`, following vendor's members); the join copies it and writes no `ai`; SY.admin, SY.architect, SY.cognition, SY.frontdesk.gov and ai.generic read it; `/versions` shows each hive's `config` | ✅ replaced by 0.1.122 | snap `pre-inst-0-1-121` (deleted 2026-11-09) · `apt install fluxbee=0.1.120` + core-update of the spokes (keep each hive.yaml `ai`; a worker joined by 0.1.121 needs it put back, HANDBOOK) |
| **0.1.120** | 2026-11-08 | `0f516fdd` | motherbee + spokes (core): the AI SDK alone, hive-config-update-v1's stage 3a: the installation file's type and reader (`fluxbee_ai_sdk::installation`), used by no reader yet | ✅ replaced by 0.1.121 | snap `pre-aisdk-0-1-120` (deleted 2026-11-09) · `apt install fluxbee=0.1.119` + core-update of the spokes |
| **0.1.119** | 2026-11-08 | `b7f20c52` | motherbee + spokes (core): the orchestrator alone: the Syncthing watchdog leaves a hive's Syncthing to a join in flight (the motherbee's during an add_hive or remove_hive, a spoke's during its finalize), and asks again right before it restarts it (A-194) | ✅ replaced by 0.1.120 | snap `pre-watch-0-1-119` (deleted 2026-11-08) · `apt install fluxbee=0.1.118` + core-update of the spokes |
| **0.1.118** | 2026-11-08 | `9ea2f812` | motherbee + spokes (core): a fresh worker joins again (A-190): a receive-only folder is reverted only once its source has been connected and sharing it for 60 s; the join's finalize goes on while its vendor is still arriving, fits its probe in the motherbee's wait and answers each step's time; a core update with nothing new restarts nothing; `ops timeline` and `ops deploy`'s phase times | ✅ replaced by 0.1.119 | snap `pre-join-0-1-118` (deleted 2026-11-08) · `apt install fluxbee=0.1.117` + core-update of the spokes |
| **0.1.117** | 2026-11-08 | `e1c5e5ab` | motherbee + spokes (core): hive-config-update-v1's stage 2: the release's settings live in the code, by role (`src/release_settings.rs`): each role's SY nodes, their order and waits, and the blob's and dist's topology, with today's values; the orchestrator, SY.identity and SY.vault read the table, the joins stop writing those keys, an old hive.yaml's are ignored and named once; a node a release drops or adds is settled by the new orchestrator's start, and `core_rollback` undoes it; `ops deploy` waits for each spoke's settle (A-181) | ✅ replaced by 0.1.118 | snap `pre-relkeys-0-1-117` (deleted 2026-11-08) · `apt install fluxbee=0.1.116` + core-update of the spokes (the 8.x hives keep their old keys, which 0.1.116 needs) |
| **0.1.116** | 2026-11-08 | `9616278d` | motherbee + spokes (core): the orchestrator alone, hive-config-update-v1's stage 1: the start never stops on a dist mismatch, it reports it in /versions (`core.awaiting_update`) and checks again every minute (A-186); a hive whose vendored Syncthing does not match its manifest runs the one installed and reports it (`vendor.awaiting_update`, A-189) | ✅ replaced by 0.1.117 | snap `pre-start-0-1-116` (deleted 2026-11-08) · `apt install fluxbee=0.1.115` + core-update of the spokes |
| **0.1.115** | 2026-11-08 | `02731d26` | motherbee + spokes (core): the AI SDK alone: a provider's error is typed, OpenAI retries like Anthropic and reads the status first, a refusal, a missing key or an answer with nothing to send are their own errors, cognition counts them apart from invalid outputs, and the person gets one fixed English text (A-184) | ✅ replaced by 0.1.116 | snap `pre-aisdk-0-1-115` (deleted 2026-11-08) · `apt install fluxbee=0.1.114` + core-update of the spokes |
| **0.1.114** | 2026-11-08 | `f8425df5` | motherbee + spokes (core): the Go SDK alone: a Go node says HELLO once at start, and a 5 s deadline bounds every handshake (A-183) | ✅ replaced by 0.1.115 | snap `pre-gosdk-0-1-114` (deleted 2026-11-08) · `apt install fluxbee=0.1.113` + core-update of the spokes |
| **0.1.113** | 2026-11-08 | `f72ca82e` | motherbee + spokes (core): the Rust SDK alone: a node's handshake with its router is bounded by 10 s, where a router that never answered held it forever (A-182) | ✅ replaced by 0.1.114 | snap `pre-rustsdk-0-1-113` (deleted 2026-11-08) · `apt install fluxbee=0.1.112` + core-update of the spokes |
| **0.1.112** | 2026-11-08 | `1dc2eb40` | motherbee + spokes (core): the sprint's sixth release: the first agent on a thread takes what people said there before it, rebuilt on its review (A-173, SY.cognition); a second sy-orchestrator started by hand refuses and exits (A-180), and a drift alert read for another hive says what it holds, which Archi passes on (A-175's interim) | ✅ replaced by 0.1.113; its gate found A-185 | snap `pre-take-0-1-112` (deleted 2026-11-08) · `apt install fluxbee=0.1.111` + core-update of the spokes |
| **0.1.111** | 2026-11-08 | `cc01f86f` | motherbee + spokes (core): the sprint's fifth release, the router alone: a second rt-gateway started by hand refuses and exits, leaving the live one's sockets, shared memory and stream alone (A-177); `wan.mtls` fails closed (A-178); the baked system policy is checked against its Rego in CI, the policy compile made deterministic for it (A-179, with sy-opa-rules) | ✅ replaced by 0.1.112 | snap `pre-router-0-1-111` (deleted 2026-11-08) · `apt install fluxbee=0.1.110` + core-update of the spokes |
| **0.1.110** | 2026-11-07 | `eb972451` | motherbee + spokes (core): the sprint's fourth release, each item on its own binary: Archi removes runtime versions and hives, deletes and restores tenants (A-172 and its family, SY.admin); three texts (A-176: SY.timer, SY.wf-rules, SY.architect); the egress's internet alert and a worker's IPv6 read back (A-174, SY.orchestrator) | ✅ replaced by 0.1.111 | snap `pre-family-0-1-110` (deleted 2026-11-08) · `apt install fluxbee=0.1.109` + core-update of the spokes |
| **0.1.109** | 2026-11-07 | `3f292500` | motherbee + spokes (core): the sprint's third release, on SY.admin, the orchestrator and the seed (one branch): a base runtime goes back to its package's version through Archi (A-122); a join over a password chooses `harden_ssh` (A-165); the vault help's types (A-164); an identity read that names a spoke goes to the primary (A-169); three small ones (A-170) | ✅ replaced by 0.1.110 | snap `pre-reset-0-1-109` (deleted 2026-11-07) · `apt install fluxbee=0.1.108` + core-update of the spokes |
| **0.1.108** | 2026-11-07 | `7f18a610` | motherbee + spokes (core): the provider holds an agent's answer to its response contract inside the tool loop too (A-150; the shared AI SDK, so alone) | ✅ replaced by 0.1.109 | snap `pre-contract-0-1-108` (deleted 2026-11-07) · `apt install fluxbee=0.1.107` + core-update of the spokes |
| **0.1.107** | 2026-11-07 | `6c107a9b` | motherbee + spokes (core): the sprint's second release: the narrator says "the agent" only of the AI agent (A-167); SY.admin's `cognition_clear` has a hive's SY.cognition drop everything it keeps, behind the operator's CONFIRM, and the factory reset clears every hive's cognition with it (A-160) | ✅ replaced by 0.1.108 | snap `pre-train2-0-1-107` (deleted 2026-11-07) · `apt install fluxbee=0.1.106` + core-update of the spokes |
| **0.1.106** | 2026-11-07 | `9f19bcc5` | motherbee + spokes (core): the sprint's first release, four changes on different binaries ([METHOD](logbook/METHOD.md) §9): the episode gate says why it turns a proposal down (A-163); Archi takes a page down, behind the operator's CONFIRM (A-120); a restore minds the email only in its own tenant (A-80); the tool cards say the code's values (A-103) | ✅ replaced by 0.1.107 | snap `pre-train1-0-1-106` (deleted 2026-11-07) · `apt install fluxbee=0.1.105` + core-update of the spokes |
| **0.1.105** | 2026-11-07 | `f4d1c0f4` | motherbee + spokes (core): a line a WF relays between two people names where it went and, when its message names them, whom (A-161, [cognition-hands-v1](../docs/cognition-hands-v1.md) §12.9): the agent reads it as not said to it, and cognition's tagger and narrator read the same; an answer with no text says its `stop_reason` (A-162) | ✅ replaced by 0.1.106 | snap `pre-relayto-0-1-105` (deleted 2026-11-07) · `apt install fluxbee=0.1.104` + core-update of the spokes |
| **0.1.104** | 2026-11-06 | `1a3fe3ce` | motherbee + spokes (core): the rest of A-137 ([cognition-hands-v1](../docs/cognition-hands-v1.md) §12): the lines a WF relays between people reach the agent that takes the conversation back, cognition analyzes people's turns with no agent and their writers pay, episodes are public news on every hive and the agent's package carries them, and SY.wf-rules keeps a solution on one hive | ✅ replaced by 0.1.105 | snap `pre-news-0-1-104` (deleted 2026-11-07) · `apt install fluxbee=0.1.103` + core-update of the spokes |
| **0.1.103** | 2026-11-06 | `8af07c3d` | motherbee + spokes (core): SY.cognition keeps its state in its own file on its hive (A-158; [cognition-hands-v1](../docs/cognition-hands-v1.md) §11): closed items leave it, SY.storage drops the cognition tables, and the router's stream and the SDK lose `storage.cognition.*` | ✅ replaced by 0.1.104 | snap `pre-cogstate-0-1-103` (deleted 2026-11-06) · `apt install fluxbee=0.1.102` + core-update of the spokes |
| **0.1.102** | 2026-11-06 | `476bf231` | motherbee + spokes (core): A-137's feelings, each person's and fading with their own turns, read by the agent (A-155; [cognition-hands-v1](../docs/cognition-hands-v1.md) §10), the tagger's affect signals (A-157), the averages and `last_seen_at` (two of A-156's three), and a person with no name | ✅ replaced by 0.1.103 | snap `pre-feelings-0-1-102` (deleted 2026-11-06) · `apt install fluxbee=0.1.101` + core-update of the spokes |
| **0.1.101** | 2026-11-05 | `abf2a8d4` | motherbee + spokes (core): A-137's first part, who wrote each message and which turns cognition analyzes ([cognition-hands-v1](../docs/cognition-hands-v1.md)), at most 10 timers in a WF definition (A-153), a quiet WF conversation that closes on its own (A-154), and the empty `wf: {}` block | ✅ replaced by 0.1.102 | snap `pre-writer-0-1-101` (deleted 2026-11-06) · `apt install fluxbee=0.1.100` + core-update of the spokes |
| **0.1.100** | 2026-11-05 | `b052722b` | motherbee + spokes (core): the sprint's block 3, the message trace (A-138) with the frontdesk's identity note, SY.timer 1.3's `TIMER_LIST` in pages (A-151), Archi's confirm sentence once (A-152) | ✅ replaced by 0.1.101 | snap `pre-trace-0-1-100` (deleted 2026-11-05) · `apt install fluxbee=0.1.99` + core-update of the spokes |
| **0.1.99** | 2026-11-04 | `34cff128` | motherbee + spokes (core): the sprint's blocks 1 and 2, SY.timer 1.2 (A-115), Archi's staged turn (A-147), the router's VPN warning and protected verbs (A-146, A-100), `bundle_upload` (A-84), io.slack's download (A-85), io.web's handshakes and the edge's proxy (A-89, A-90) | ✅ replaced by 0.1.100 | snap `pre-sprint-0-1-99` (deleted 2026-11-05) · `apt install fluxbee=0.1.98` + core-update of the spokes |
| **0.1.98** | 2026-11-03 | `b8f41f1c` | motherbee + spokes (core): a workflow's name follows the runtime naming policy (A-145) | ✅ replaced by 0.1.99 | snap `pre-namefix-0-1-98` (deleted 2026-11-04) · `apt install fluxbee=0.1.97` + core-update of the spokes |
| **0.1.97** | 2026-11-03 | `b91260a5` | motherbee + spokes (core): SY.admin's executor dispatches a fixed step through the tool's own dispatch (A-144) | ✅ replaced by 0.1.98 (gate in course) | snap `pre-dispatchfix-0-1-97` (deleted 2026-11-03) · `apt install fluxbee=0.1.96` + core-update of the spokes |
| **0.1.96** | 2026-11-03 | `3726dca1` | motherbee + spokes (core): two fixes from WF Case 5's gate, SY.admin's executor and identity writes (A-144, A-143), and Archi's chat CONFIRM | ✅ replaced by 0.1.97 (gate in course) | snap `pre-gatefix-0-1-96` (deleted 2026-11-03) · `apt install fluxbee=0.1.95` + core-update of the spokes |
| **0.1.95** | 2026-11-03 | `a864b0aa` | motherbee + spokes (core); SY.architect's own model `claude-opus-5-5` (`ai.model`, CONFIG_SET); the motherbee's `hive.yaml` back on `claude-sonnet-5-5`; the old gate (WF gate0192, its agents and roles) removed | ✅ replaced by 0.1.96 (gate in course) | snap `pre-wfcase5-0-1-95` (deleted 2026-11-03) · `apt install fluxbee=0.1.94` + core-update of the spokes; SY.architect's `config.json` back to `{"ai":{"model":null}}` |
| **0.1.94** | 2026-11-02 | `9ee729a6` | motherbee + spokes (core); the gate's WF redeployed; `AI.pruebas@worker1`'s config set again without `runtime.immediate_memory`; later the motherbee's AI on `claude-opus-5-5` (Archi) | ✅ replaced by 0.1.95 | snap `pre-wfcase4-0-1-94` (deleted 2026-11-03) · `apt install fluxbee=0.1.93` + core-update of the spokes, then the gate's WF and AI.pruebas back on their 0.1.93 definition and config |
| **0.1.93** | 2026-10-30 | `c70ad89` | motherbee + spokes (core) | ✅ replaced by 0.1.94 | snap `pre-cogturns-0-1-93` (deleted 2026-11-02) · `apt install fluxbee=0.1.92` + core-update of the spokes |
| **0.1.92** | 2026-10-30 | `4e20b88` | motherbee + spokes (core) + the gate's `IO.slack.gate0192@motherbee` and its vault secret (tenant `pruebas`) | ✅ replaced by 0.1.93 | snap `pre-wfcase3-0-1-92` (deleted 2026-10-30) · `apt install fluxbee=0.1.91` + core-update of the spokes |
| **0.1.91** | 2026-10-30 | `75a6786` | motherbee + spokes (core) | ✅ replaced by 0.1.92 | snap `pre-wfcase1-0-1-91` (deleted 2026-10-30) · `apt install fluxbee=0.1.90` + core-update of the spokes |
| **0.1.90** | 2026-10-29 | `e6b07fc` | motherbee + spokes (core) | ✅ replaced by 0.1.91 | snap `pre-wfcase0-0-1-90` (deleted 2026-10-30) · `apt install fluxbee=0.1.89` + core-update of the spokes |
| **0.1.89** | 2026-10-28 | `694becc` | motherbee + spokes (core); the gate's ai.generic `0.1.88-gate1` deleted on the motherbee before the deploy (A-122) | ✅ replaced by 0.1.90 | snap `pre-tools2-0-1-89` (all 4 VMs) · `apt install fluxbee=0.1.88` + core-update of the spokes |
| **0.1.88** | 2026-10-27 | `d01ba1d` | motherbee + spokes (core) + ai.generic `0.1.88-gate1` published as `current` (gate) | ✅ replaced by 0.1.89 | snap `pre-reconcile-0-1-88` (all 4 VMs) · `apt install fluxbee=0.1.87` + core-update of the spokes |
| **0.1.87** | 2026-10-27 | `6772df4` | motherbee + spokes (core) | ✅ replaced by 0.1.88 | snap `pre-tools1-0-1-87` (all 4 VMs) · `apt install fluxbee=0.1.86` + core-update of the spokes; an AI node without `behavior.model` needs one first (see the entry) |
| **0.1.86** | 2026-10-27 | `89848d8` | motherbee + spokes (core) | ✅ replaced by 0.1.87 | snap `pre-tools-0-1-86` (all 4 VMs) · `apt install fluxbee=0.1.85` + core-update of the spokes, then each AI node's config back to the 0.1.85 shape (see the entry) |
| **0.1.85** | 2026-10-24 | `95bacd3` | motherbee + spokes (core) + `IO.web@motherbee` started (root tenant) | ✅ replaced by 0.1.86 | snap `pre-web-0-1-85` (all 4 VMs) · kill + purge `IO.web@motherbee`, then `apt install fluxbee=0.1.84` + core-update of the spokes |
| **0.1.84** | 2026-10-23 | `5be9e7b` | motherbee + spokes (core) + motherbee `hive.yaml` (`web:`) + the edge's certificate (two names) | ✅ replaced by 0.1.85 | snap `pre-door-0-1-84` (all 4 VMs) · `apt install fluxbee=0.1.83` + core-update of the spokes (`acme.json` and the edge's publications: see the entry) |
| **0.1.83** | 2026-10-22 | `5fb8dab` | motherbee + spokes (core) | ✅ replaced by 0.1.84 | snap `pre-hardening-0-1-83` (all 4 VMs) · `apt install fluxbee=0.1.82` + core-update of the spokes (the ingress keeps its SSH table: see the entry) |
| **0.1.82** | 2026-10-21 | `d2980cf` | motherbee + spokes (core) + `hive.yaml` (motherbee `acme:` + `reachability_url`, egress1 `reachability_url`) + the edge's certificate | ✅ replaced by 0.1.83 | snap `pre-acme-0-1-82` (all 4 VMs) · vault rollback of `edge_tls_fluxbee_ai` (the wildcard) · `apt install fluxbee=0.1.81` + core-update of the spokes |
| **0.1.81** | 2026-10-20 | `99b0d2a` | motherbee + spokes (core) + egress1 `hive.yaml` + DB | ✅ replaced by 0.1.82 | snap `pre-batch-0-1-81` (all 4 VMs) · `apt install fluxbee=0.1.80` + core-update of the spokes |
| **0.1.80** | 2026-10-17 | `58db83a` | motherbee + spokes (core) | ✅ replaced by 0.1.81 | snap `pre-batch-0-1-80` (all 4 VMs) · `apt install fluxbee=0.1.79` + core-update of the spokes |
| **0.1.79** | 2026-10-17 | `0bc85e3` | motherbee + spokes (core) | ✅ replaced by 0.1.80 | snap `pre-stream3-0-1-79` (all 4 VMs) · `apt install fluxbee=0.1.78` + core-update of the spokes |
| **0.1.78** | 2026-10-17 | `104fa65` | motherbee + spokes (core) | ✅ replaced by 0.1.79 | snap `pre-stream2b-0-1-78` (all 4 VMs) · `apt install fluxbee=0.1.77` + core-update of the spokes |
| **0.1.77** | 2026-10-17 | `377945a` | motherbee + spokes (core) | ✅ replaced by 0.1.78 | snap `pre-stream2a-0-1-77` (all 4 VMs); `apt` alone is not enough (see the entry) |
| **0.1.76** | 2026-10-16 | `e24e7d3` | motherbee + spokes (core) | ✅ replaced by 0.1.77 | snap `pre-stream1b-0-1-76` (all 4 VMs); `apt install fluxbee=0.1.75` loses the purged inbox (see the entry) |
| **0.1.75** | 2026-10-16 | `1c00389` | motherbee + spokes (core) | ✅ replaced by 0.1.76 | snap `pre-stream1a-0-1-75` (all 4 VMs); `apt` alone is not enough (see the entry) |
| **0.1.74** | 2026-10-16 | `0d69329` | motherbee + spokes (core) | ✅ replaced by 0.1.75 | snap `pre-sdk-0-1-74` (all 4 VMs) · `apt install fluxbee=0.1.73` |
| **0.1.73** | 2026-10-16 | `822f237` | motherbee + spokes (core) + `hive.yaml` (AI: Claude) | ✅ replaced by 0.1.74 | snap `pre-cognition-0-1-73` (all 4 VMs) · `apt install fluxbee=0.1.72` · `hive.yaml.pre-claude-0-1-72` |
| **0.1.72** | 2026-10-16 | `17e1edd` | motherbee + spokes (core) | ✅ replaced by 0.1.73 | snap `pre-sync-0-1-72` (all 4 VMs) · `apt install fluxbee=0.1.71` |
| **0.1.71** | 2026-10-16 | `73f7132` | motherbee + spokes (core) | ✅ replaced by 0.1.72 | snap `pre-gate-0-1-71` (all 4 VMs) · `apt install fluxbee=0.1.70` |
| **0.1.70** | 2026-10-16 | `c289bb3` | motherbee + spokes (core) | ✅ replaced by 0.1.71 | snap `pre-wf-0-1-70` (all 4 VMs) · `apt install fluxbee=0.1.69` |
| **0.1.69** | 2026-10-15 | `6f03310` | motherbee + spokes (core) | ✅ replaced by 0.1.70 | snap `pre-teardown-0-1-69` (all 4 VMs) · `apt install fluxbee=0.1.68` |
| **0.1.68** | 2026-10-15 | `1b47c3e` | motherbee + spokes (core) | ✅ replaced by 0.1.69 | snap `pre-cloud-0-1-68` (all 4 VMs) · `apt install fluxbee=0.1.67` |
| **0.1.67** | 2026-10-15 | `e85041d` | motherbee + spokes (core) | ✅ live | snap `pre-tenant-0-1-67` (all 4 VMs) · `apt install fluxbee=0.1.66` (the v4 migration is not undone; see the entry) |
| **0.1.66** | 2026-10-14 | `96c8d77` | motherbee + spokes (core) | ✅ live | snap `pre-secrets-0-1-66` (all 4 VMs) · `apt install fluxbee=0.1.65` |
| **0.1.65** | 2026-10-14 | `8b3e951` | motherbee + spokes (core) | ✅ live | snap `pre-scope-0-1-65` (all 4 VMs) · `apt install fluxbee=0.1.64` (the v3 migration is not undone; see the entry) |
| **0.1.64** | 2026-10-13 | `f8c73c5` | motherbee + spokes (core) | ✅ live | snap `pre-cloud-0-1-64` (all 4 VMs) · `apt install fluxbee=0.1.63` |
| **0.1.63** | 2026-10-06 | `aab0e3e` | motherbee + spokes (core) | ✅ live | snap `pre-a58-0-1-63` (all 4 VMs) · `apt install fluxbee=0.1.62` (HANDBOOK, rollback under 0.1.63) |
| **0.1.62** | 2026-10-06 | `b4868e8` | motherbee + spokes (core) | ✅ live | snap `pre-identity-0-1-62` (all 4 VMs) · `apt install fluxbee=0.1.61` (spokes first) |
| **0.1.61** | 2026-10-06 | `e0f2d04` | motherbee + spokes (core) | ✅ live | snap `pre-ssh-0-1-61` (all 4 VMs) · `apt install fluxbee=0.1.60` |
| **0.1.60** | 2026-10-06 | `0af5469` | motherbee + spokes (core) | ✅ live | snap `pre-hardening-0-1-60` (all 4 VMs) · `apt install fluxbee=0.1.59` |
| **0.1.59** | 2026-10-06 | `f60eb92` | motherbee + spokes (core) | ✅ live | snap `pre-stage3-0-1-59` (all 4 VMs) · `apt install fluxbee=0.1.58` |
| **0.1.58** | 2026-10-06 | `9d9391b` | motherbee + spokes (core) | ✅ live | snap `pre-stage2-0-1-58` (all 4 VMs) · `apt install fluxbee=0.1.57` |
| **0.1.57** | 2026-10-06 | `a703b89` | motherbee + spokes (core) | ✅ live | snap `pre-posture-0-1-57` (all 4 VMs) · `apt install fluxbee=0.1.56` |
| **0.1.56** | 2026-10-03 | `715143a` | motherbee + spokes (core) | ✅ live | snap `pre-root-io-0-1-56` (all 4 VMs) · `apt install fluxbee=0.1.55` |
| **0.1.55** | 2026-10-02 | `975fd34` | motherbee + spokes (core) | ✅ live | snap `pre-root-tenant-0-1-55` (all 4 VMs) · `apt install fluxbee=0.1.54` |
| **0.1.54** | 2026-10-02 | `6aa4ee4` | motherbee + spokes (core) | ✅ live | snap `pre-gov-0-1-54` (all 4 VMs) · `apt install fluxbee=0.1.53` |
| **0.1.53** | 2026-10-02 | `26edcd5` | motherbee + spokes (core) | ✅ live | snap `pre-ai-generic-0-1-53` (all 4 VMs) · `apt install fluxbee=0.1.52` |
| **0.1.52** | 2026-10-02 | `0670184` | motherbee + spokes (core) | ✅ live | snap `pre-cleanup-0-1-52` (all 4 VMs) · `apt install fluxbee=0.1.51` |
| **0.1.51** | 2026-10-01 | `f7c2520` | motherbee + spokes (core) | ✅ live | snap `pre-query-decode-0-1-51` (all 4 VMs) · `apt install fluxbee=0.1.50` |
| **0.1.50** | 2026-10-01 | `aa206ac` | motherbee + spokes (core) | ✅ live | snap `pre-config-routes-0-1-50` (all 4 VMs) · `apt install fluxbee=0.1.49` |
| **0.1.49** | 2026-10-01 | `c921d1a` | motherbee + spokes (core) | ✅ live | snap `pre-architect-fixes-0-1-49` (all 4 VMs) · `apt install fluxbee=0.1.48` |
| **0.1.48** | 2026-10-01 | `1486807` | motherbee + spokes (core) | ✅ live | snap `pre-architect-opa-0-1-48` (all 4 VMs) · `apt install fluxbee=0.1.47` |
| **0.1.47** | 2026-10-01 | `652a9c9` | motherbee + spokes (core) | ✅ live | snap `pre-opa-blockB-0-1-47` (all 4 VMs) · `apt install fluxbee=0.1.46` |
| **0.1.46** | 2026-10-01 | `7371ca1` | motherbee + spokes (core) | ✅ live | snap `pre-opa-blockA-0-1-46` (all 4 VMs) · `apt install fluxbee=0.1.45` |
| **0.1.45** | 2026-10-01 | `d6505ff` | motherbee + spokes (core) | ✅ live | snap `pre-rule3-0-1-45` (all 4 VMs) · `apt install fluxbee=0.1.44` |
| **0.1.44** | 2026-10-01 | `005d0ad` | motherbee + spokes (core) | ✅ live | snap `pre-src-binding-0-1-44` (all 4 VMs) · `apt install fluxbee=0.1.43` |
| **0.1.43** | 2026-09-30 | `2b3abb2` | motherbee + spokes (core) | ✅ live | snap `pre-sync-hint-0-1-43` (all 4 VMs) · `apt install fluxbee=0.1.42` |
| **0.1.42** | 2026-09-30 | `ac301d9` | motherbee + spokes (core) | ⚠️ superseded (scan rejected: 0.1.43) | snap `pre-opa-fixes-0-1-42` (all 4 VMs) · `apt install fluxbee=0.1.41` |
| **0.1.41** | 2026-09-30 | `72891be` | motherbee + spokes (core) + `hive.yaml` | ✅ live | snap `pre-opa-global-0-1-41` (all 4 VMs) · `apt install fluxbee=0.1.40` + `hive.yaml.pre-opa-0-1-41` |
| **0.1.40** | 2026-09-30 | `43dd174` | motherbee + spokes (core) | ✅ live | snap `pre-purge-order-0-1-40` (all 4 VMs) · `apt install fluxbee=0.1.39` |
| **0.1.39** | 2026-09-30 | `85c3244` | motherbee + spokes (core) | ✅ live | snap `pre-identity-baseline-0-1-39` (all 4 VMs) · `apt install fluxbee=0.1.38` |
| **0.1.38** | 2026-09-30 | `20baec3` | motherbee + spokes (core) | ✅ live | snap `pre-wf-mirror-0-1-38` (all 4 VMs) · `apt install fluxbee=0.1.37` |
| **0.1.37** | 2026-09-30 | `c09f9af` | motherbee + spokes (core) | ✅ live | snap `pre-followups-0-1-37` (all 4 VMs) · `apt install fluxbee=0.1.36` |
| **0.1.36** | 2026-09-30 | `d24e3aa` | motherbee + spokes (core) | ✅ live | snap `pre-config-scope-0-1-36` (all 4 VMs) · `apt install fluxbee=0.1.35` |
| **0.1.35** | 2026-09-28 | `5f1cd71` | motherbee | ✅ live | snap `pre-teardown-fix-0-1-35` · `apt install fluxbee=0.1.34` |
| **0.1.34** | 2026-09-28 | `60331c5` | motherbee + spokes (core) | ⚠️ superseded (teardown regression) | snap `pre-lifecycle-0-1-34` (all 4 VMs) · `apt install fluxbee=0.1.33` |
| **0.1.33** | 2026-08-28 | `01b6266` | motherbee | ✅ live | `apt install fluxbee=0.1.32` |
| **0.1.32** | 2026-08-27 | `90fd64a` | motherbee | ✅ live | `apt install fluxbee=0.1.31` |
| **0.1.31** | 2026-08-26 | `862c5e4` | motherbee | ✅ live | snap `pre-rpc-poison-fix-0-1-31` · `apt install fluxbee=0.1.30` |
| **0.1.30** | 2026-08-26 | `af1166a` | motherbee | ✅ live | snap `pre-liveness-fix-0-1-30` · `apt install fluxbee=0.1.29` |
| **0.1.29** | 2026-08-25 | `a0bc25d` | motherbee | ✅ live | snap `pre-cloud-readpath-0-1-29` · `apt install fluxbee=0.1.28` |
| **0.1.28** | 2026-08-25 | `1438737` | motherbee | ✅ live | snap `pre-frontdesk-configplane-0-1-28` · `apt install fluxbee=0.1.27` |
| **0.1.27** | 2026-08-25 | `000de90` | motherbee | ✅ live | snap `pre-frontdesk-autonomous-0-1-27` · `apt install fluxbee=0.1.26` |
| **0.1.26** | 2026-08-24 | `cb2d192` | motherbee | ✅ live | snap `pre-frontdesk-handoff-0-1-26` · `apt install fluxbee=0.1.25` |
| **0.1.25** | 2026-08-24 | `69b1c46` | motherbee | ✅ live | snap `pre-observability-0-1-25` · `apt install fluxbee=0.1.24` |
| **0.1.24** | 2026-08-23 | `35349ef` | motherbee | ✅ live | snap `pre-vault-guard-0-1-24` · `apt install fluxbee=0.1.23` |
| **0.1.23** | 2026-08-21 | `4abad1b` | motherbee | ✅ live | snap `pre-cloud-actions-0-1-23` · `apt install fluxbee=0.1.22` |
| **0.1.22** | 2026-08-20 | `15fc77f` | motherbee | ✅ live | snap `pre-frontdesk-0-1-22` · `apt install fluxbee=0.1.21` |
| **0.1.21** | 2026-08-20 | `2f60403` | motherbee | ✅ live | snap `pre-register-human-0-1-21` · `apt install fluxbee=0.1.20` |
| **0.1.20** | 2026-08-20 | `1297ba7` | motherbee | ✅ live | snap `pre-router-0-1-20` · `apt install fluxbee=0.1.19` |
| ≤ 0.1.19 | (pre-ledger) | — | motherbee | historical, not recorded | the apt repo keeps 0.1.0 … 0.1.19 |

> This ledger starts at **0.1.20** (the first version formally recorded). The earlier
> versions (0.1.0–0.1.19) were deployed without a ledger; the apt repo on fb-build keeps them
> (`dpkg-scanpackages -m`) for rollback, but their detail lives in the logbook, not here.

---

## 0.1.225 — An ED's removal frees its name and its mailbox's key; `connected` once identity holds the channel; the order to try again

- **Date:** 2026-12-22 (2026-12-22 07:03Z; 04:03 ART) · **Previous version:** 0.1.224 · **Commit:** `58987273`
  (the code is `4c858444`, the IO skeleton, and `5fdf7356`, the core and the docs).
- **Scope:** motherbee and the three spokes (core): SY.identity (`delete_ilk`'s reason `ed_removed`), SY.admin
  (`delete_ilk`'s reason is SY.deploy's alone; `ed_mailbox_delete` deletes the mailbox's key), SY.deploy (the
  removal's mark and its last step, a connection's check after its relation, the order to try again), the IO
  skeleton and with it io.email.imap and io.chat.slack (the channel written after its login, `connected` once
  identity holds it, the `saved` path gone), SY.architect's four reads (A-532, A-534, merged on 2026-12-22), the
  docs. No package changes; nothing stored converts.
- **Why:** the operator's decisions of 2026-12-22, one point at a time (FINDINGS A-535, A-540, A-539 with
  A-537, A-538 with A-541; lab/logbook/2026-12-22.md), and their go on the scope put to them: *"si, arrancá
  con la release 0.1.225"*.
- **What changed:**
  - **An ED's removal (A-535, A-540):** its person is marked with the reason `ed_removed`, with which
    SY.identity takes every address off the person's record, one marked before too; the reason is taken from
    the operator's SY.admin alone, and SY.admin takes it from SY.deploy alone. The removal's last step deletes
    the mailbox on the mail service and then its key `ed_mailbox:<short id>` from the tenant's vault. A new
    ED, of any tenant, is born with the name and no purge.
  - **The skeleton's one order (A-539, A-537):** `connecting` until the server takes the login, then the
    node's channel and address written in identity, and `connected` only once identity took them; a refusal
    goes straight to `address_refused`. A refused login writes nothing. SY.deploy checks a connection after
    its IO's relation (it checked before, which is where A-537's wrong `connected` came from).
  - **"Try again" is an order (A-538, A-541):** `cd_upgrade` of a connection's deployment to the version it
    runs, no blanks, is taken: the IO is given its config once more (a new instance, one login) and the
    connection is checked again. The same credential saved again starts nothing, and neither does SY.vault's
    start: the skeleton's `saved` path is deleted.
  - **Archi's reads (A-532, A-534):** `GET /ed-mailbox/status`, a hive's streams, a tenant's nodes and the
    web exposures have their path in Archi's translation.
- **What it does to what was there (read in the code before the deploy):** an ED removed on 0.1.224 or
  before keeps the address it was born with on its marked person until that person is purged (nothing runs
  for a deployment already `removed`); its `ed_mailbox:` key stays too. On 8.x that is Gate Buzon's, cleaned
  below. Every IO node restarts on the new skeleton with the release: one whose channel identity already
  holds logs in, writes it again (the same) and says `connected`. A connection waiting in `auth_failed` no
  longer tries by itself at SY.vault's start.
- **Verified before:** on fb-build, the skeleton's commit: clippy (root and IO) and the IO workspace's 165
  tests green. The core's: check with 0 errors and 0 warnings, clippy clean in both workspaces, every Rust
  test of the root workspace green but one of SY.deploy's 100 (an expected order of steps that was the old
  one, fixed in the test), SY.identity's database test green; the run 1,006 s. GitHub CI green on the two
  commits' branch (`5bdc3a40`: rust-tests 5.1 min, posture-guards, router-dispatcher-guards,
  admin-catalog-guard) and again on `58987273`, the commit built (rust-tests 6.1 min).
- **The control, on 0.1.224, with the gate's own steps** (06:44Z to 06:50Z, a throwaway ED of pruebas,
  `ed46p72n62`): a blocked account read `auth_failed` with its address already on the ED (A-539); the order to
  try again answered `INVALID_REQUEST` (A-538); SY.vault's restart made the waiting IO log in by itself
  (A-541, seen live for the first time); a channel identity refused left the deployment's check `connected`
  (A-537); the removed ED's person kept its address and its key stayed (A-535, A-540); Archi's four paths
  answered `unsupported SCMD path` (A-532, A-534). 9 FAIL in all, each the "before" of a fix.
- **Build:** 06:43:35Z to 07:01:52Z, 18 min 17 s, `fluxbee_0.1.225_amd64.deb` 260,442,542 bytes; published in
  7 s at 07:02Z (the repo dropped `fluxbee_0.1.215`).
- **The deploy:** `ops deploy 0.1.225 --snapshot pre-0-1-225 --drop pre-0-1-224`, from 07:03:06Z, 172 s in all
  (0.1.224: 188 s): the snapshots 36.8 s (34.0), apt install on the motherbee 60.7 s (77.9), the motherbee's
  admin on the version 25.3 s (25.8), the spokes answering 8.9 s (8.4). `update_installation` answered in
  13.6 s (partial; 9.9 s then), then: the motherbee on target at +4.2 s, egress1 +21.9 s, ingress1 +26.3 s,
  worker1 +26.3 s (26.8 s then). Core `002e26ba84192cb4`, installation file v7.
- **No slow phase, no race seen.** apt on the motherbee is back to its usual time (0.1.224's 77.9 s was its
  disk at that moment). The update call answered 3.7 s later than 0.1.224's (worker1 answered at +12.9 s, the
  other two spokes at +8.5 s) and the hives were on the target at the same moment as then.
- **The timeline, read after** (`ops timeline`, 429 lines from 07:03:42Z): the restarts' own noise, as in the
  releases before. The motherbee's services restarted in their start order from 07:04:47Z; six SY nodes asked
  SY.vault before it was back and waited 5 s for its verdict (07:04:58Z); worker1's identity lost its stream
  to the motherbee's and tried again six times, a second apart, until it listened (07:04:54Z to 07:05:00Z);
  worker1's own services restarted at 07:05:32Z and its identity took a whole copy at 07:05:34Z (53 ILKs, 7
  channels, 24 identifiers); at 07:05:39Z, with the ED nodes coming back, the motherbee's identity gave up on
  the stream of worker1's process of before the restart (3 tries, closed). No stream of the new process was
  closed, and what identity wrote after it read on worker1: the standing EDs answered their mail there and
  every person and channel of the gate resolved. The two ERROR lines of `plain-ed` 6's copy at SY.deploy's
  start (07:04:54Z), expected since 0.1.224.
- **After it:** the four hives on 0.1.225 (`002e26ba84192cb4`), `failed=0` on each at the deploy's end and again
  after the gate (07:25Z); the edge's certificate and the web exposure as before. The eleven nodes of the
  active EDs (Pedro Prueba's three, Laura Buzon's two, Laura Gate's three, Laura Sur's two, Pepita's one)
  RUNNING and HEALTHY on 0.1.225, every IO `connected` (07:27Z): the IOs born before the release logged in,
  wrote their channel again and said `connected` on the new skeleton, Slack's among them.
- **The standing EDs (9 PASS, `standing_ed.py before / during / after`):** Pedro Prueba's conscious and two IOs
  and Laura Buzon's conscious and IO on 0.1.225 with new processes (07:05:39Z to 07:05:41Z), each mailbox
  `connected`; the mail sent to each during apt's install (07:03:59Z) answered once; a mail after it answered
  in 15.9 s by Pedro Prueba and in 2.9 s by Laura Buzon.
- **The smoke (24 PASS, `r220_gate.py nodes stopped records`):** a throwaway node launched in 1.60 s, its status
  in 1.26 s, retired in 1.91 s, purged in 1.33 s; the standing stopped node stopped in 1.31 s and read while
  stopped in 2.52 s; each standing ED's channels are its IO nodes', with no address, and its emails are its
  identifiers. The first run's `records` gave 2 FAIL, the tool's: its state named the Pedro Prueba of before
  2026-12-22's remake (purged), and it took one mailbox for an ED. The step now finds each standing ED by the
  address it holds today and takes one channel for each of its mailboxes: 14 PASS.
- **The gate (102 PASS, 0 FAIL), `scratchpad/gate-tools/r225_gate.py`, 07:13:02Z to 07:21:32Z, three model
  calls; every order through Cloud's door:**
  - The birth (5, `birth`): Gate Libre ordered with `mailbox_name: gate225`, accepted in 0.82 s, active 6.6 s
    after the order (`ed4lf4ahfh`), its IO connected 1.5 s later; its person holds gate225@ed.fluxbee.ai; the
    key `ed_mailbox:ed4lf4ahfh` holds a value.
  - **The removal frees it (8, `removal`; A-535, A-540):** `cd_remove` accepted in 0.76 s, removed 2.6 s after
    the order; its run `kill_node:mailbox`, `kill_node:conscious`, `delete_ilk:person`, `ed_mailbox_delete`,
    each `done`. Its person is marked with the reason `ed_removed` and holds no address; nobody holds
    gate225@ed.fluxbee.ai in identity; the key is gone from `list_tokens`; the mail service deleted the mailbox
    and holds the address (`held`); the IO is gone.
  - A birth that made nothing (6, `never`): a name the mail server holds by hand: accepted in 0.77 s, failed
    at its first step in 1.8 s (`ed_mailbox_make`, `MAILBOX_TAKEN`), no person made; its removal ends
    `removed` in 1.3 s, the mark of a person never made counted as done; it holds no key; the server's own
    mailbox untouched.
  - A person the operator marked before (7, `marked`): Gate Marcada (`ed725mlhlb`, gate225m@ed.fluxbee.ai)
    born in 7.7 s; the operator's plain delete marks its person `direct`, the address still reserved (1.21 s);
    its removal (accepted in 0.79 s, removed 3.2 s after) turns the reason to `ed_removed`, frees the address
    and deletes the key.
  - **The same name again, no purge (8, `again`; A-535's proof):** `mailbox_name: gate225` ordered again:
    accepted in 0.88 s, active 7.8 s after the order under a new short id (`ed7vmmscb7`), its IO connected
    1.3 s later; the new person holds the address, the removed one stays marked with none; the mail service's
    mailbox is active again; a new key `ed_mailbox:ed7vmmscb7`; a mail from rumbo77@lab.test answered from
    gate225@ed.fluxbee.ai in 19.1 s.
  - **A refused login takes no address (8, `blocked`; A-539):** ventas.gate225@lab.test made on the lab's
    mail server, its right password put under `gate225-ventas`, its account blocked on the server. The
    connection: accepted in 0.77 s, active 6.9 s after with the check `auth_failed` (the server's refusal in
    its detail); its run in the new order (`run_node`, `vault_assign`, `set_ilk_works_for`,
    `check_connection`, `check_person`, `record_active`); nobody holds the address in identity; the ED holds
    its system address and its one email channel.
  - **Saving the same starts nothing (4, `sameput`; A-538, A-541):** the account open again; the same value
    put again answers `changed: false` and 30 s later the IO still says `auth_failed`; SY.vault restarted on
    the motherbee (07:16:17Z) and 40 s later it still does; nobody holds the address.
  - **The order to try again (8, `retry`; A-538):** `cd_upgrade` of the connection to the version it runs, no
    blanks: accepted in 1.28 s, active 7.6 s after with the check `connected`; its run
    `node_control_config_set:mailbox`, `check_connection:mailbox`, `record_active`, each `done`; `current`
    from 1 to 2, the same content; the IO's log has the config applied at 07:17:13.75Z and its channel
    written on the person 0.32 s later, after the login; the ED holds both addresses and two channels. The
    same `request_key` again answers `accepted: false`, `current` still 2. A mail to ventas.gate225@lab.test
    answered from it in 8.9 s.
  - **A refused channel never says `connected` (8, `refused`; A-537):** Rita Gate registered through the door
    with rita.gate225@lab.test, her mailbox's right password under `gate225-rita`; the connection accepted in
    1.35 s (SY.deploy reads no address in identity). A watcher beside SY.admin read the IO's status 180 times
    in 50.1 s, from 4 s before the order: no node, `STARTING`, then `address_refused` 1.18 s after the order,
    and `connected` never. The deployment active 6.8 s after with the check `address_refused`
    (`ADDRESS_TAKEN`); Rita still holds her address, the ED does not.
  - The same order heals a refused address (6, `freed`): Rita deleted and purged by the operator's routes
    (1.75 s, 2.12 s); the order to try again accepted in 0.77 s, active 7.4 s after with `connected`; the ED
    holds its three addresses.
  - **Archi's four reads (6, `archi`; A-532, A-534):** by SCMD, each `ok`: `GET /ed-mailbox/status` in 2.01 s
    (configured, the domain, the key's SHA-256, the server, the service authorized), a hive's streams in
    1.91 s, a tenant's nodes in 3.78 s (16, no hive unreachable), the web exposures in 3.27 s. Asked in words
    for the mail server's status, Archi read it with its tool and answered in 6.9 s (configured, reachable,
    authorized, 3 mailboxes active and 4 held).
  - The end (28, `clean`): the gate's ED removed, its two connections first (7.2 s, 8.7 s and 9.9 s after the
    order): its person `ed_removed` with none of its three addresses, each held by nobody, its key gone. Five
    removed deployments forgotten, eleven ILKs purged, the two keys deleted through the door, the two test
    mailboxes deleted on VM 104, Archi's session deleted.
- **The control and the gate, the same steps on both versions:** on 0.1.224 the removed person kept its
  address and its key stayed; on 0.1.225 both go and the name is born again 7.8 s after its order. On 0.1.224
  a blocked login had its address on the ED already; on 0.1.225 nobody holds it. On 0.1.224 the order to try
  again was `INVALID_REQUEST` and SY.vault's restart made the IO log in by itself; on 0.1.225 the order
  connects it in 7.6 s and the restart begins nothing. On 0.1.224 a refused channel's check read `connected`;
  on 0.1.225 `address_refused`, with no `connected` in 180 readings. On 0.1.224 Archi's four paths were
  `unsupported SCMD path`; on 0.1.225 each answers.
- **What the gate found:** nothing new in the product. From the build: A-542 (low), each try again is a
  version of the same content, so two in a row leave `cd_rollback` nothing to go back to (it said three:
  corrected 2026-12-22, lab/logbook/2026-12-22.md, its last section).
- **The cleanup the operator approved (17 PASS, `scratchpad/gate-tools/r225_leftovers.py`, 07:22:10Z to
  07:22:47Z):** Gate Buzon's five marked ILKs purged (its person, which held gate224@ed.fluxbee.ai, and its
  four nodes'); its three removed deployments forgotten and the two of the same gate that made nothing
  (`ed6cwbpqtf`, `ed4nuvo6dc`); the keys `ed_mailbox:ed7uxgusng`, `ed_mailbox:ed6cwbpqtf` and
  `ed_mailbox:ed5qnjmvhm` deleted by the operator's route, and a fourth, `ed_mailbox:ed46p72n62`, the
  control's ED of this release (born and removed on 0.1.224 by this session). The two live EDs' keys stay
  (`ed_mailbox:ed22kokdj2`, `ed_mailbox:ed2coxbmyx`).
- **By hand on 8.x:** SY.vault restarted on the motherbee twice (06:45:30Z in the control, 07:16:17Z in the
  gate); on VM 104 the test mailboxes made and deleted, and one account's hash in Dovecot's users file
  replaced and put back each time (the gate's block, a rename that keeps the file's owner and mode). On
  fb-build: its disk was at 88 % (9.8 GB free), the check tool's two build caches at 33 GB and 3.8 GB after
  two releases' runs; both deleted with the tool's worktree (46 GB free). `fb-check.sh clean` does it, at each
  version close from now.
- **Left in pruebas:** the standing EDs as they were (Pedro Prueba, Laura Buzon, Laura Gate, Laura Sur, the
  stopped `AI.gate0233`); Pepita untouched; no marked ILK; the keys `gate224-ventas` and `gate224-soporte` of
  0.1.224's gate (not in the approved list); two temporary persons of earlier gates, holding rumbo78@lab.test
  and rumbo79@lab.test.
- **Left on the infra:** the snapshots `pre-0-1-225` on VMs 100 to 103; on the mail service of VM 104, the
  installation `fluxbee-8x` with gate224b@ed.fluxbee.ai and pedro.prueba@ed.fluxbee.ai active and five names
  held (gate224, gate225, gate225m, ctl225, probe535), as its design says.
- **Not exercised:** the removal of an ED born with `plain-ed` 6 (its email of birth freed: read in the code;
  the gate freed three addresses of one person, written by SY.admin and by two IOs); a freed name taken by
  another tenant; the key's deletion failing (`MAILBOX_KEY_NOT_DELETED`) and a named reason from another
  origin (both in the tests); a Slack connection made new on this version (Laura Gate's restarted and
  connected); a try again on a connection with no credential yet, and two in a row before a `cd_rollback`
  (A-542).
- **Rollback:** the snapshots `pre-0-1-225` (each machine at 0.1.224, on fb-pve0012), or `apt install
  fluxbee=0.1.224` and the installation update. Nothing stored changed shape: a mark's reason is a text, and
  0.1.224 reads `ed_removed` as any other.

## 0.1.224 — Every ED born with its system mailbox; an IO named by its address (A-516 stage 2)

- **Date:** 2026-12-21 (2026-12-22 01:12Z; 22:12 ART) · **Previous version:** 0.1.223 · **Commit:** `9dc26aa7`.
- **Scope:** motherbee and the three spokes (core): SY.deploy (the mailbox's steps, the nodes' names, the email
  connections of an ED), SY.admin (three actions, hive.yaml's `ed_mailbox` section), the package format and
  `plain-ed` 7, the conscious's `system_mailbox`, the docs. By hand, once: hive.yaml's `ed_mailbox` section on
  the motherbee and SY.admin's key registered on the mail service of VM 104 (`fb-ed-mailbox installation add
  fluxbee-8x <sha256>`). Nothing stored converts.
- **Why:** the operator, on the stage's report (2026-12-21): *"si, arrancá con la release, dejá los EDs fijos
  como están"*; after the reset, *"bueno, podes continuar? … por favor revisa todo porque cambie de modelo"*.
  The design is [docs/ed-system-mailbox-v1.md](../docs/ed-system-mailbox-v1.md); the IO's name is the
  operator's five answers of 2026-12-21 (FINDINGS A-516).
- **What changed:**
  - An executive's package names its system mailbox (`mailbox`: the blank and the node); `plain-ed` 7 takes
    `mailbox_name` in place of `email`. At the order SY.deploy reads `ed_mailbox_status`; the first step of a
    birth is `ed_mailbox_make` (the mail service makes the mailbox, its password goes to the tenant's vault
    under `ed_mailbox:<short id>`, assigned to the mailbox's IO alone); a removal ends with
    `ed_mailbox_delete`, and the address stays held.
  - A node whose order carries its address is named by it: `IO.imap.<short id>.<local part>_<domain>@<hive>`,
    in lowercase, each character a node's name does not take a `-`; a name past the 128 bytes identity holds
    is `BLANK_INVALID`; two addresses of one ED that give one name are `ADDRESS_TAKEN`. Slack keeps
    `IO.slack.<short id>`, one per ED.
  - `ONE_EMAIL_PER_ED` is gone: an email connection runs again in an ED with another address; one removed and
    added again takes back the IO of its own address.
- **What it does to what was there (verified in the code before the deploy):** the EDs born with `plain-ed` 6
  (the standing ED `ed5dkxmyfu`, Laura Gate, Laura Sur, and the Cloud developer's Pepita `ed43wbbwzu`) keep
  running, are read and can be removed. SY.deploy no longer reads `plain-ed` 6 (no `mailbox`, an `email`
  blank), so an upgrade on their own version or a going back answers `SOURCE_NOT_FOUND`, and each start of
  SY.deploy logs two ERROR lines for that copy. Their email connections keep the old name
  (`IO.imap.<short id>`), so an order in place on one that changes something is refused (`a version keeps each
  role's node`): it is removed and added again, and then takes the new name. None of it was exercised on the
  standing EDs, which stay as they are (the operator).
- **Verified before:** on fb-build clippy (root and IO) and every Rust test on `b73ddd34` (one failure of 97
  in SY.deploy, a test whose repeated order met `CREDENTIAL_IN_USE` first: fixed in the test), SY.deploy's 97
  again on `b5c13875`; GitHub CI green on `9dc26aa7` (cargo-test root and nodes/io, catalog-parity, guards),
  which holds the same code as `b5c13875`. The run before had failed posture-guards on the IO's name
  (`IO.mailbox.<short id>`, mine, against R8): redone as the operator's five answers.
- **Build:** 00:45:14Z to 01:03:58Z, 18 min 44 s, `fluxbee_0.1.224_amd64.deb` 260,458,490 bytes; published in
  8 s at 01:12:05Z (the session was reset in between).
- **The deploy:** `ops deploy 0.1.224 --snapshot pre-0-1-224 --drop pre-0-1-223`, from 01:12:55Z, 188 s in all
  (0.1.223: 165 s): the snapshots 34.0 s (32.7), apt install on the motherbee 77.9 s (50.9), the motherbee's
  admin on the version 25.8 s (25.2), the spokes answering 8.4 s (10.1). `update_installation` answered in
  9.9 s (partial), then: the motherbee on target at +4.3 s, egress1 +18.3 s, ingress1 +22.6 s, worker1
  +26.8 s. Core `867c7a48edc9d870`, installation file v7.
- **The slow phase:** apt on the motherbee, 27 s over 0.1.223's, in each of its parts: 34 s before apt's
  transaction began (20 s then: the index and the 260 MB download), the transaction 33 s (25 s), 11 s after it
  (5.6 s). Every part slower points at the motherbee's disk at that moment, not at one step. No race seen.
- **The timeline, read after:** the restarts' own noise, as in 0.1.223. Two ERROR lines, expected (above), at
  01:14:55Z, SY.deploy's start: `a package copy does not read; it is left out package=plain-ed version=6` and
  `SY.deploy holds no copy of a version a deployment's record holds`.
- **After it:** the four hives on 0.1.224, `failed=0` on each, again after the gate; the edge's certificate and
  the web exposure as before.
- **The gate (51 PASS, 0 FAIL; the smoke's 21 and the standing ED's 4), `scratchpad/gate-tools/r224_gate.py`:**
  - The standing ED (ed5dkxmyfu): its two nodes on 0.1.224 with new processes (01:15:07Z and 01:15:09Z), the
    mailbox connected; the mail sent during the install (01:13:50Z) answered once, two seconds later, before
    its restart; a mail after it answered in 19.1 s.
  - The smoke (21, `r220_gate.py nodes stopped records`): a throwaway node launched in 4.08 s, its status in
    1.26 s, retired in 1.42 s, purged in 1.40 s; the standing stopped node stopped in 1.80 s and read while
    stopped in 1.32 s; each ED's channels are its IO nodes', as before the deploy.
  - The configuration (1, `config`): hive.yaml's `ed_mailbox` section appended on the motherbee (the lab's
    mail server, `http://10.10.10.70:8790`, `ed.fluxbee.ai`, the lab's fingerprint); SY.admin reads it at each
    call, no restart.
  - Before the key is registered (4, `unregistered`, `sha`): Gate Buzon's order is accepted in 1.05 s and
    fails at its first step in 2.7 s with `MAILBOX_KEY_NOT_REGISTERED`, whose detail names the SHA-256 to
    register and the command; no person was made. The same SHA-256 is in SY.admin's journal.
  - The birth (9, `register`, `birth`): the installation registered on VM 104 and the service restarted; the
    same order again resumes the failed birth: active 11.7 s after it, `ed7uxgusng`, its IO
    `IO.imap.ed7uxgusng.gate224_ed.fluxbee.ai@worker1` connected 1.5 s later; the ED's one email channel is
    that node's; `gate224@ed.fluxbee.ai` is its identifier; the service holds the mailbox for `fluxbee-8x`;
    the key `ed_mailbox:ed7uxgusng` holds a value in the tenant's vault.
  - Mail (2, `mail`): rumbo77@lab.test writes to gate224@ed.fluxbee.ai; the answer comes from that address in
    under 10 s.
  - A name taken (5, `taken`): the same name again is `ADDRESS_TAKEN` at once (0.80 s); a name the mail server
    holds by hand is accepted and fails at its first step in 2.5 s with `MAILBOX_TAKEN`, no person made,
    removed in 1.3 s, the server's own mailbox untouched.
  - The service stopped (6, `down`): Laura Buzon's order is accepted (0.78 s) and fails at its first step
    after its four tries, 46.9 s, with `MAILBOX_SERVICE_UNAVAILABLE`, nothing made; the service started, the
    same order resumes it: active 6.1 s later (59.7 s in all), its IO
    `IO.imap.ed2coxbmyx.gate224b_ed.fluxbee.ai@worker1` connected.
  - Customer's mailboxes (9, `customers`): two email connections into Gate Buzon with no password, active in
    11.2 s and 10.9 s, each IO waiting for its credential and named by its address:
    `IO.imap.ed7uxgusng.ventas.gate224_lab.test@worker1` and, for `Soporte+Gate@lab.test`,
    `IO.imap.ed7uxgusng.soporte-gate_lab.test@worker1`. Refused: `soporte-gate@lab.test` (`ADDRESS_TAKEN`, the
    name the second holds), an address of 110 bytes (`BLANK_INVALID`), `GATE224@ed.fluxbee.ai`
    (`ADDRESS_TAKEN`, its system mailbox).
  - Two mailboxes at work in one ED (6, `second`): the mailbox ventas.gate224@lab.test made on the lab's
    server and its password put under the reserved key (never printed); its IO logged in by itself 3.8 s after
    the put; the ED holds two email channels, one per connected mailbox, and both addresses as identifiers. A
    mail to each is answered from that address: the customer's in 6.7 s, the system's in 14.3 s.
  - The removal (8, `removal`): `cd_remove` of the grouping takes its three deployments, the connections
    first; removed in 7.5 s, 8.8 s and 10.0 s; the service deleted the mailbox and holds the address
    (`held`); the three IOs are gone.
  - The one that stays (1): a mail to gate224b@ed.fluxbee.ai answered from it in 8.4 s.
- **What the gate found:**
  - **A-532:** Archi cannot read `ed_mailbox_status`. The action is Archi's by the mesh, but Archi's tools
    reach SY.admin by path, and the action has none (`unsupported SCMD path: GET /ed-mailbox/status`). Every
    other read of Archi's has its route. The operator's way to the key's SHA-256 was the failed birth's detail
    and SY.admin's journal. Pending, a small fix.
  - **A-533:** `email-imap` 2's `address` blank still says the address is "the ED's email". Pending, low.
- **Seen after the gate, the same night:**
  - **A-534:** fixing A-532 showed three more reads of Archi's with a route and no translation
    (`list_streams`, `list_tenant_nodes`, `list_exposures`), and no guard between Archi's translation and
    SY.admin's catalog. The four rows are coded and in `daily_onworking_coa` (f0ab6c15, 5d8bd4b3; GitHub CI
    green), not released: they ride the next release, whose gate asks Archi for each.
  - **A-535:** a new ED ordered with the name the removed Gate Buzon had (`gate224`): accepted, its mailbox
    made again, and failed 1.9 s later at `create_virtual_person` with `ILK_DELETED` (the removed ED's marked
    person keeps the address until it is purged); its `cd_remove` deleted the mailbox again (1.7 s). To talk.
  - **A-536 (low, read in the code):** two first calls at once could each mint SY.admin's key to the mail
    service; the status always shows the one that stays. On 8.x the first calls came one after the other.
- **The standing ED made again (2026-12-22 02:11Z to 02:33Z, `scratchpad/gate-tools/r224_remake.py`; the
  operator that night: *"si necesitas borrar datos actuales, no hay problema de borrarlos, todo es para pruebas
  por ahora"*).** Why: an ED born with `plain-ed` 6 had never been removed on 0.1.224 (read in the code alone),
  and it is the first thing the Cloud developer does with Pepita. On Pedro Prueba, 28 PASS and 5 FAIL:
  - its removal through Cloud's door accepted in 0.83 s, its connection removed 2.6 s after the order and the
    ED 4.0 s after; its person marked, keeping pedro@lab.test (2 FAIL: my check read the nodes' state too soon,
    `UNKNOWN`; both were gone a moment later);
  - born again on `plain-ed` 7 with `mailbox_name: pedro.prueba`: accepted in 0.77 s, active 7.0 s after
    (`ed22kokdj2`, `dp5mmryxok`), its system mailbox connected 2.2 s later;
  - its customer's mailbox pedro@lab.test, with the removed ED's key: accepted in 0.71 s, active 7.0 s after,
    and identity refused its channel (`address_refused`, `ILK_DELETED`): **A-535's side on a customer's
    mailbox, seen live.** The deployment's check said `connected` all the same: **A-537**;
  - the removed ED's two deployments forgotten and its three ILKs purged (1.2 s each); the password put again,
    the same value: the IO still refused 183 s later (3 FAIL), **A-538**: SY.vault tells nobody of a put that
    changes nothing;
  - the connection removed and ordered again (2.9 s; active 7.2 s after, `dp2ms3ofzp`): the same node name,
    its IO's retired ILK taken back, connected; a mail to each of its two addresses answered from itself
    (18.5 s and 15.6 s).
  - `standing_ed.py` watches the new one (its two mailboxes' IOs and its conscious) and Laura Buzon.
- **The motherbee hung in the middle of it (B-30, the third time):** its disk completed its last request at
  about 02:17:00Z (the server's log: `nfs: server 192.168.8.251 not responding, still trying`, 02:19:48Z); seen
  at 02:18:49Z (the door: `ADMIN_UNAVAILABLE`); stopped (forced, 73 s) and started, its agent at 02:26:05Z; the
  four hives on 0.1.224 with `failed=0` at 02:28Z. Nothing of the test was lost.
- **Left in pruebas, to stay:** Laura Buzon (`ed2coxbmyx`, `ilk:3cf176b9-f87a-4d00-8f57-45d0b9abfd0f`,
  deployment `dp6kzjekn7`), with gate224b@ed.fluxbee.ai: the standing ED with a system mailbox. Since 02:12Z
  the standing ED Pedro Prueba is `ed22kokdj2` (`ilk:46d1ff44-1941-4034-b2e1-51491632512e`, deployments
  `dp5mmryxok` and `dp2ms3ofzp`, pedro.prueba@ed.fluxbee.ai and pedro@lab.test, key `standing-pedro`); the one
  before (`ed5dkxmyfu`) is removed, forgotten and purged. Gate Buzon
  (`ed7uxgusng`) removed, its records and marked ILKs kept, its address held on the service; Gate Tomada
  (`ed4nuvo6dc`) failed and removed, no person; the same for the birth made again with Gate Buzon's name
  (`ed6cwbpqtf`, A-535). The vault keys `ed_mailbox:ed7uxgusng`, `ed_mailbox:ed6cwbpqtf`, `gate224-ventas`
  and `gate224-soporte` stay, as every secret does.
- **Left on the infra:** hive.yaml's `ed_mailbox` section on the motherbee; the installation `fluxbee-8x` on
  the mail service of VM 104 (SHA-256 `d97d3c78…c05d9e`), with gate224b@ed.fluxbee.ai and
  pedro.prueba@ed.fluxbee.ai active and gate224@ed.fluxbee.ai held.
- **Deleted after the gate:** the by-hand mailbox gate224held@ed.fluxbee.ai and the test mailbox
  ventas.gate224@lab.test on the mail server; the motherbee's `hive.yaml.pre-0-1-224`.
- **Not exercised:** an upgrade, a going back or an order in place on an ED or a connection born before this
  release (read in the code only, above); a make cut between the service and the vault (the design's open
  edge, §6); a domain changed in hive.yaml (`MAILBOX_DOMAIN_CHANGED`); the service's other refusals
  (`MAILBOX_NAME_INVALID`, `MAILBOX_NOT_YOURS`); Slack beside a system mailbox; an ED that writes first with
  two mailboxes (which one it writes from).

## 0.1.223 — The ICH revamp's stage 4: naming whom to write to (A-515)

- **Date:** 2026-12-21 (03:00Z; 00:00 ART) · **Previous version:** 0.1.222 · **Commit:** `cc4b28db`.
- **Scope:** motherbee and the three spokes (core): the IO skeleton (the open, the copies), the AI SDK (writing
  first, the cases' tools, a pass's contact), the tool catalog, a guard in CI, the docs. Nothing stored changes
  shape.
- **Why:** the operator, on the stage's report: *"si, hacelo por favor"*, to the install and to the gate making
  the legal entity's structure in pruebas. Nothing was deleted.
- **What changed** (docs/ich-and-identifiers-v1.md §11.4):
  - `CONVERSATION_OPEN` takes `{person_ilk}` or `{address, register}`. The node finds who holds an address; one
    nobody holds is registered only with `register`, true for an address written in the message of the turn,
    else refused with `not_registered`. An open that ends at the node's own address is refused (`own_address`).
  - The ED's software reads no person's identifier (`scripts/check_ed_reads_no_identifier.py`, in
    posture-guards): a name finds people by name, an address goes on as text, and who it is the open's answer
    says.
  - A copy is a person's ILK in `meta.context.io.cc`; the skeleton finds each one's address, and refuses
    `invalid_cc` with the reason when one has none.
  - A pass's contact is `{ilk, name, channel}`; `case_tell` takes a name; `case_write` with a case finds the
    case's people first.
- **Verified before:** on fb-build clippy (root and IO), every Rust test and the IO workspace's tests on
  `e131bbf0` (1439 s); GitHub CI green on `e131bbf0` (posture-guards with the new guard,
  router-dispatcher-guards, rust-tests). The runs before had found one compile error and eight tests in the
  shape before, fixed at their source (logbook 2026-12-20).
- **Build:** 02:42:06Z to 02:59:55Z, 17 min 49 s, `fluxbee_0.1.223_amd64.deb` 260,447,028 bytes; published in
  11 s.
- **The deploy:** `ops deploy 0.1.223 --snapshot pre-0-1-223 --drop pre-0-1-222`, from 03:00:41Z, 165 s in all
  (0.1.222: 183 s): the snapshots 32.7 s (39.7), apt install on the motherbee 50.9 s (54.0), the motherbee's
  admin on the version 25.2 s (32.5), the spokes answering 10.1 s. `update_installation` answered in 10.4 s
  (partial), then: the motherbee on target at +4.4 s, ingress1 +22.5 s, egress1 +26.8 s, worker1 +31.2 s. Core
  `33718a43a4d33ba6`, installation file v7. No slow phase and no race seen: each phase before the update call is
  under 0.1.222's; the spokes reached the target 3 to 4 s later than then (worker1 +28.3 s there).
- **The timeline, read after:** no ERROR line from 03:00:41Z to 03:04:30Z. The restarts' own noise (the
  motherbee's nodes losing the router, the gateways' WAN links closing, three retried identity publishes on
  worker1) and B-27's probe warning on the egress, which was there before the deploy.
- **After it:** the four hives on 0.1.223, `failed=0` on each, again after the gate; the edge's certificate and
  the web exposure as before.
- **The gate (39 PASS, 0 FAIL; the smoke's 21 and the standing ED's 4):**
  - The standing ED (ed5dkxmyfu): its two nodes on 0.1.223 with new processes (03:02:14Z and 03:02:18Z), the
    mailbox connected; the mail sent during the install (03:00:47Z) answered once, two seconds later, before
    its restart; a mail after it answered in 14.6 s.
  - The smoke (21, `r220_gate.py nodes stopped records`): a throwaway node's status in 1.44 s, retired in
    1.28 s, purged in 1.65 s. The standing stopped node `AI.gate0233@worker1` stopped in 1.85 s and read while
    stopped in 1.33 s, its ILK kept. Each ED's channels are its IO nodes', with the same ICHs as before the
    deploy.
  - The structure (7, `r223_gate.py structure people`): Marta Ruiz and Raul Rumbo registered by Cloud's door
    (0.84 s, 0.92 s); the legal entity *Papeles del Sur S.A.* with three positions, Dirección General (Marta
    Ruiz), Asistente de Compras (Laura Gate), Asistente de Ventas (Laura Sur), each written in under 1.8 s and
    read back whole.
  - By name (7, `name`): Ana asks Laura Gate to write to Raul Rumbo. His mail arrives in 12 s at
    rumbo77@lab.test, starting its own thread; her software's line says `by_address=false`; her mail node
    opened the conversation; the case `caguhp` holds `Raul Rumbo` by his ILK, and no address in its people or
    conversations.
  - By an address written in the mail (7, `address`): Ana asks her to write to rumbo78@lab.test, which nobody
    held. The mail arrives in 12 s; `by_address=true`; identity now holds the address on a temporary ILK,
    written by her mail node in the tenant's scope; the case `c4n6s5` names him `rumbo78`, with that ILK.
  - A name two people hold (5, `several`): Ana asks her to write to Leo Lab. `case_write` is refused with
    `several_people` in 3 ms, no conversation is opened, and Laura answers Ana in 16 s: *"Tengo registradas dos
    personas llamadas "Leo Lab" y no sé a cuál te referís. ¿Me pasás el mail de Leo…?"*.
  - Told again by name (4, `tell`): Ana asks her to tell Raul Rumbo one more thing in that case. `case_tell`
    finds him by name; his second mail arrives in 14 s as an answer to the first, and no new conversation is
    opened.
  - A pass (9, `pass`): an order from rumbo79@lab.test, whom nobody knew. Laura Gate's introduction reaches
    him in 19 s with Laura Sur in copy at laura@ed.fluxbee.ai, the address her node found for the ILK the
    software named; SY.storage kept that message's copies as `['ilk:82b4b0e6-…']`. The case passed by the
    internal path (`case_pass`, 7 ms); Laura Sur's case `c3ub2r` is there 10 s later and names the contact
    `rumbo79`, as Laura Gate's does, with no address in its people. Laura Sur writes to him herself by the
    case's person (`by_address=false`) and asks her director, Marta Ruiz, for the delivery time, by name.
- **What the gate found (A-530):** Laura Sur wrote to the contact twice, 3.3 s apart. The pass by the internal
  path and the copy of the introduction in her mailbox reached her 2.8 s apart and ran as two turns at once;
  the copy's turn is a notice, whose answer is never sent, and it wrote by `case_write` with the address in
  the copy's head. Not of this stage: the pass and the notice are 0.1.213's. Pending, the operator's to pick
  the way.
- **Shown again (A-529):** what Fluxbee writes names people by name alone; what the model writes still carries
  an address it read (Laura Sur's case subject, her mail to her director).
- **The gate's own misses, fixed in the tool:** its first cast failed three checks before any model ran. A
  position an ED holds needs a filled position above it (`ED_WITHOUT_BOSS`, as built), so the structure got a
  director; and juan@lab.test, like the lab's other four contact mailboxes, belongs to *Ana Lab* since the
  gates of 0.1.220 and 0.1.221 joined them, so the door answered her ILK with `existing: true`. The cast uses
  the spare mailboxes marta.ruiz and rumbo77/78/79 now.
- **Left in pruebas, to stay:** the legal entity and its three positions; Marta Ruiz
  (`ilk:6eaf8607-ec28-4015-869d-038ba19dc67e`, marta.ruiz@lab.test) and Raul Rumbo
  (`ilk:fd80331f-8ef2-453b-8a3d-12d5ab72ee08`, rumbo77@lab.test), registered; two temporary contacts
  (rumbo78, rumbo79); Laura Gate's cases `caguhp`, `c4n6s5` and `ctykuw` (passed), Laura Sur's `c3ub2r`, with
  her question to Marta unanswered.
- **Not exercised:** the refusals `own_address`, `not_registered` and `invalid_cc`; a pass to a person who is
  no ED; the places in the legal entity in a `several_people` answer (neither Leo holds one); WF; the Slack
  IO's arrivals.

## 0.1.222 — The ICH revamp's stage 3: the message (A-515, A-513)

- **Date:** 2026-12-20 (2026-12-21 00:39Z; 21:39 ART) · **Previous version:** 0.1.221 · **Commit:** `a79d2466`
  (built at `79279521`, the notes after it).
- **Scope:** motherbee and the three spokes (core): the IO skeleton and the mail node, the AI SDK and the AI node,
  WF's engine and its example, the docs. Stored: each IO node makes its `conversations.db`; WF's store goes to
  schema 10 (a column renamed); `cases.db` keeps its columns, and a conversation kept before reads as one that
  takes no answer until its person writes again.
- **Why:** the operator, on the stage's report: *"si, instala … borra lo necesario, pero si son ejemplos útiles
  para las próximas pruebas dejalos"*. Nothing was deleted: Laura Gate's two cases of the shape before stayed as
  the example the gate's last step uses. A-525's fix does not ride it: its pick is still the operator's.
- **What changed** (docs/ich-and-identifiers-v1.md §11.3):
  - A message that comes in says the connection's ICH (`ich:<uuid>`) and, in `context.io`, the medium, the
    conversation's kind, the sender by kind and name, and the message; no address, no `entrypoint`, no
    `reply_target`.
  - A message to send says `dst_ilk`, `ich`, `thread_id` and, when it answers one, `context.io.in_reply_to`. The
    IO node finds the way in its own index (`conversations.db`, 400 days) and refuses with `no_conversation`.
  - The ED keeps a conversation as `{thread_id, person_ilk, io_node, ich, channel, takes_answer}`; a case, a task
    and a forward name a person by name alone.
  - WF keeps the connection's ICH as `ich`; its example and Archi's handbook write nothing of the person's
    `context.io` in what a WF sends.
- **Verified before:** on fb-build clippy (root and IO), every Rust test, the IO workspace's tests and Go's, over
  the runs of `923d0130` and `7662b47e`; GitHub CI green on `a79d2466` (go-tests, posture-guards,
  router-dispatcher-guards, rust-tests). The full runs had found 13 tests and one example in the shape before,
  fixed at their source (logbook 2026-12-20).
- **Build:** 00:21:43Z to 00:38:22Z, 16 min 39 s, `fluxbee_0.1.222_amd64.deb` 260,515,764 bytes; published in 9 s.
- **The deploy:** `ops deploy 0.1.222 --snapshot pre-0-1-222 --drop pre-0-1-221`, 183 s in all (0.1.221: 156 s):
  the snapshots 39.7 s (33.7), apt install on the motherbee 54.0 s (47.9), the motherbee's admin on the version
  32.5 s, the spokes answering 10.8 s. `update_installation` answered in 10.9 s (partial), then: the motherbee on
  target at +4.6 s, ingress1 +18.3 s, egress1 +22.6 s, worker1 +28.3 s. Core `006051eb0c7b766b`, installation file
  v7.
- **The timeline, read after:** no ERROR line from 00:39:29Z to 00:50:30Z. The restarts' own noise (the
  motherbee's nodes losing the router, the gateways' WAN links closing, three retried identity publishes on
  worker1), B-27's probe warning on the egress, and Syncthing's "Failed to delete directory" for two runtime
  folders of 0.1.221 on worker1, already in FINDINGS.
- **After it:** the four hives on 0.1.222, `failed=0` on each; the edge's certificate and the web exposure as
  before.
- **The gate (44 PASS, 0 FAIL, and the standing ED's 4):**
  - The standing ED (ed5dkxmyfu): its two nodes on 0.1.222 with new processes (00:41:38Z), the mailbox connected;
    the mail sent during the install (00:40:18Z) answered once, two seconds later, before its restart; a mail
    after it answered in 5.3 s, the first answer on the stage's code.
  - The smoke (10): a throwaway node run in 1.75 s, its status in 1.61 s, retired in 1.38 s, purged in 2.23 s. The
    standing stopped node `AI.gate0233@worker1` read while stopped in 1.23 s, its ILK kept.
  - The EDs in identity (11, `r220_gate.py records`): each ED's channels are its IO nodes', with the same ICHs as
    before the deploy, no address and no switch; Laura Gate's Slack channel and the Slack user its IO wrote.
  - The thread (18, `r222_gate.py thread`): Ana writes to Laura Gate with Juan in copy and asks for a reminder in
    3 minutes. Laura answers Ana's mail in 17 s, with Juan in copy, opens the case `cnknq4` and sets the alarm
    `t5af7i` for 00:47:00Z. Juan answers all and adds Carlos. At 00:47:04Z the reminder leaves as an answer to
    Juan's mail (its In-Reply-To is Juan's Message-ID), to Juan and Ana with Carlos in copy; Carlos has it 19 s
    after the alarm's time. The case's conversation is kept as `{channel, ich, io_node, person_ilk, takes_answer,
    thread_id}`, its person as `Ana Lab`. SY.storage kept 4 messages of the thread: none with one of the
    people's addresses in its meta, each with the mail connection's ICH (`ich:11f23927-…`); the two arrivals
    say `sender {kind, name}`, `conversation {kind}` and the message; the answer says `in_reply_to`, the
    reminder no `io` at all. The mail node's `conversations.db` (mode 600) knows the thread and how it goes on.
  - A case of the shape before (5, `r222_gate.py renew`): Laura Gate held two conversations kept with
    `entrypoint` and `reply_target`. Diego writes again in his old thread; Laura answers in 22 s, the case
    `ci35co`'s conversation takes the new shape (the ICH, `takes_answer`), and no new case is opened.
- **What the gate showed and the stage does not settle (A-529):** the mail node puts the mail's `From`, `To` and
  `Cc` lines, with addresses, at the head of the message's text. The model reads them and writes them in what it
  writes itself: the case's subject (*"Ana (ana@lab.test), con Juan (juan@lab.test) en copia…"*), a line of its
  log, the alarm's text. §11.3 had said a case's lines hold no address: true of what Fluxbee writes, not of what
  the model writes. The record says so now.
- **Left as it was:** Laura Gate's case `cbebke` (Sofía's, of the shape before) and its alarm `townrj`, due
  2026-12-21 13:00Z: when it comes due its conversation takes no answer, and the log says so, unless Sofía's
  thread is renewed first.
- **Not exercised:** WF (no WF runs in pruebas), the Slack IO's arrivals (nothing writes to it in the gate), a
  forward, a pass between EDs.

## 0.1.221 — A joined person's cases are told as theirs (A-527); identity's missing database says why (A-524); the factory reset and a legal entity (A-526)

- **Date:** 2026-12-20 (20:37Z; 17:37 ART) · **Previous version:** 0.1.220 · **Commit:** `7cbb0974`.
- **Scope:** motherbee and the three spokes (core): the AI SDK (the block of cases an ED reads at each turn),
  SY.identity (the words of a start that finds no database), packaging (`fluxbee-factory-reset`), the docs of both.
  No stored data changes.
- **Why:** 0.1.220's gate found A-527; the two low ones ride with it (the operator: *"si, instalá la 0.1.221 cuando
  esté en verde"*). Held when Cloud's machine was found stalled on a server logging memory errors (B-28), and run
  after the hive's machines moved to the second server (B-29; the operator: *"tal vez hacer eso antes y después
  publicar"*).
- **What changed:**
  - A-527: when the turn's person holds a case through an ILK merged into theirs, the block heads it as this same
    person's (*"the same person as … (identity joined them; a case keeps the name it was opened with)"*).
  - A-524: a `CREATE DATABASE` that fails says the server's own words and the step (`createdb -O <role> <db>` as the
    server's admin); the docs' step to empty the database makes it again that way.
  - A-526: the reset's list of ILKs to delete leaves out a legal entity (its tenant's step takes it).
- **Verified before:** on fb-build clippy (root and IO) and every test, rc=0; GitHub CI green on `7cbb0974`
  (posture-guards, router-dispatcher-guards, rust-tests). A first push had failed clippy on the new test (a `clone`
  where a slice does); fixed before any test ran.
- **Build:** 19:46Z, about 16.5 min, `fluxbee_0.1.221_amd64.deb` 259,572,354 bytes; published in 9 s.
- **Before the deploy, the same evening (B-29):** `vmbr1` and the internal networks made on fb-pve0012; the
  motherbee's package source moved to the build box's LAN address (`http://192.168.8.241:8900`); VMs 104, 103, 102,
  101 and 100 moved live (29, 37, 38, 41 and 61 s), the four hives back at 0.1.220 and clean before the deploy.
- **The deploy:** `ops deploy 0.1.221 --snapshot pre-0-1-221 --drop pre-ich-0-1-220`, 156 s in all: the snapshots
  33.7 s (taken on fb-pve0012: the tools read each machine's server from the cluster), apt install on the motherbee
  47.9 s, the motherbee's admin on the version 32.1 s, the spokes answering 9.3 s. `update_installation` answered in
  10.8 s (partial), then: the motherbee on target at +4.6 s, ingress1 +22.3 s, egress1 +26.6 s, worker1 +31.8 s.
  Manifest `125d867f8375e3af`.
- **The timeline, read after:** nothing new. The restarts' own noise (the motherbee's nodes losing the router for a
  moment, the gateways' WAN links closing, three retried identity publishes on worker1) and B-27's probe warning on
  the egress. No ERROR line in the window.
- **After it:** the four hives on 0.1.221, `failed=0` on each; the edge's certificate and the web exposure as before.
- **The gate (17 PASS, 0 FAIL, and the standing ED's 4):**
  - The standing ED (ed5dkxmyfu): its two nodes on 0.1.221 with new processes (20:38:55Z), the mailbox connected; the
    mail sent during the install (20:37:46Z) answered once, a second later, before its restart; a mail after it
    answered in 5.2 s.
  - The smoke: `AI.smoke0221@worker1` run in 2.59 s, its status in 1.28 s, retired in 1.31 s, purged in 1.38 s. The
    standing stopped node `AI.gate0233@worker1` read while stopped in 1.52 s, its ILK kept.
  - A-527 live (`r220_gate.py cases`): the contact diego.paz@lab.test asks Laura Gate for the duplicate of the
    invoice 8830; she answers in 12 s and opens a case. The operator's edit gives Ana that address and merges the
    contact (0.7 s). Ana asks from her own address; Laura answers in 14 s: *"Tengo dos casos abiertos con vos…"*, the
    duplicate (*"Lo pediste desde diego.paz@lab.test"*) and the credit note, the case of 0.1.220's gate she had
    denied then. 2 cases before Ana's mail, 2 after.
  - Not exercised: A-524 (no database was emptied) and A-526 (no reset was run).
- **Left on 8.x (tenant pruebas):** Ana now holds four merged contacts; Laura Gate has two open cases.
- **Rollback:** the snapshots `pre-0-1-221` (each machine at 0.1.220, on fb-pve0012), or `fluxbee=0.1.220` from the
  repo and an update: nothing stored changed. `pre-ich-0-1-220` is dropped: 0.1.219 can no longer be reached.

## 0.1.220 — The ICH revamp's stages 1 and 2 (A-515), the end of a channel (A-519, A-520), a typed phone (A-523)

- **Date:** 2026-12-20 (18:16Z; 15:16 ART) · **Previous version:** 0.1.219 · **Commit:** `2165d993`.
- **Scope:** motherbee and the three spokes (core): SY.identity (its store, schema 11; the SHM region 10; the sync 4),
  the SDKs (Rust and Go), the IO skeleton, SY.cloud, SY.admin, Archi, the AI SDK, WF, the router. Four changes, each
  written on its branch with GitHub CI green, stacked into one release: stage 1 (identity's store), stage 2 (one
  person, one ILK), the end of a channel, A-523.
- **Why:** the ICH revamp before io.slack's stage 2 (docs/ich-and-identifiers-v1.md; the operator, 2026-12-20:
  *"primero cerremos A-523 y después sí, borrá e instalá"*, *"avanzá borrando e instalando el soft para probar todos
  los cambios"*).
- **What changed:**
  - A channel is only what a node connects: its record is `{ich_id, channel_type, node}`, with no address and no
    `enabled`; it lives while its node connects it (it goes when the node connects another, and when the node is
    retired). `ICH_SET_ENABLED` and `ILK_UPDATE` are gone.
  - What a person writes from is the person's identifier, a table of its own (`type, identifier, scope, source`), read
    by IO nodes alone to communicate.
  - One person, one ILK: a registration completes the ILK the person has; two ILKs are joined and the alias never
    ends; readers follow it.
  - A phone typed at a registration does as a typed email: another ILK's stays theirs, kept as `claimed_phone`; the
    operator's edit joins.
- **Nothing backward compatible (the operator's rule, 2026-12-19):** stored data in the old shape is deleted and made
  again, never migrated. So, in order:
  1. **Before the build, on 0.1.219, through the running system** (`scratchpad/gate-tools/teardown_tenants.py`, on the
     installed factory reset's functions; the list shown to the operator first): 5 workflows, 18 nodes (2 stopped), 54
     ILKs, 22 deployment records, 9 tenant secrets and the 5 tenants that were not the root one (pruebas, NETest-b and
     three with no ED). Its check after: clean, 21 system ILKs and the root tenant's 11 vault keys left. The tenant
     pruebas' two AI keys were deleted unread: the vault gives a tenant's secret to no admin, and the operator loads
     new ones.
  2. **After the install:** SY.identity's database emptied (`lab/identity-empty-db.sh`, run by the deploy's
     `--after-install`).
  3. **Cloud's door published again:** SY.cloud's channel has another ICH, so the door has another URL and another
     token (in a 0600 file for the Cloud developer). The old door's URL stayed open on the edge and was closed by hand
     (FINDINGS A-525).
- **Build:** on fb-build, 19.5 min (17:55:55-18:15:27Z), the .deb 259.6 MB. Published in 9 s (0.1.210 pruned).
- **The deploy:** `ops deploy 0.1.220 --snapshot pre-ich-0-1-220 --after-install lab/identity-empty-db.sh`, from
  18:16:10Z. **It did not run clean:** the step after the install dropped the database and SY.identity did not come
  up, because the product's role cannot create a database (FINDINGS A-524). SY.identity failed to open its database
  23 times, from +104.9 s to +220.6 s after the start, until the database was made by hand as `postgres`; the script
  was fixed and run again (7 tables, the unit active), and the deploy went on with `ops deploy 0.1.220 --resume`
  (new, for a motherbee that already holds the version).

  | Phase | Time |
  | --- | --- |
  | snapshots | 35.7 s (16.5 s in 0.1.219) |
  | the motherbee's apt | 57.9 s (59.9 s) |
  | the step after the install | failed at its 60 s wait; by hand after |
  | resumed: its admin on the version | 4.7 s |
  | the spokes answering | 10.0 s |
  | the installation update call | 12.6 s |
  | the hives on the target | 19.4 s (egress1 and worker1 last, 26.4 s after the call) |
  | health | 4.0 s |

  The resumed part took 58 s. After the update call: the motherbee on the target at 4.1 s, ingress1 at 22.1 s,
  egress1 and worker1 at 26.4 s (worker1's restarts ran from +11.7 to +12.9 s by its own records, settled at +23.0 s).
  The timeline (18:16-18:45Z, 3,761 lines) has 467 WARN and 25 ERROR, all of SY.identity's time down: its 23 failed
  opens, the orchestrator's bootstrap timeout naming SY.identity, SY.cloud's door registration giving up once (it
  registered at its next start), and worker1's replica asking a primary that was not there (268 WARN). None after
  SY.identity came up. One snapshot per VM, `pre-ich-0-1-220` (`pre-slack-0-1-219` dropped).
- **After it:** the four hives on 0.1.220 (hash db52da716abf2047), `failed=0` on each. Identity holds the root tenant
  and 21 system ILKs (15 of the motherbee, 6 of worker1). SY.cloud's door channel reads `{channel_type: cloud, ich_id,
  node: SY.cloud@motherbee}`.
- **The standing ED:** gone with the tenant pruebas before the deploy, so no mail was sent around this one. It is
  born again with the tenant's EDs.
- **Checked** (`scratchpad/gate-tools/r220_gate.py`, no model call), in a new tenant `pruebas`
  (`tnt:370d089e-a4e7-448e-8169-c1d0d9707ec0`, made in 1.22 s):
  - **`door`, 9 PASS:** the door published in 1.3 s and `list_tenants` answers through it; `register_human` with a
    phone in 1.0 s: the email an identifier in the installation's scope, the phone one in the tenant's, both `source:
    registration`, neither in `identification`, and no channel on the person; registered again, the same ILK
    (`existing`); a second person typing the first one's phone is registered as another ILK, holds no phone
    identifier and shows `claimed_phone` (A-523); the edit with that phone answers `ADDRESS_TAKEN` (a registered
    person's); the first still holds it; `get_ilk` by email finds her.
  - **`nodes`:** a throwaway `AI.smoke0220@worker1` launched in 1.25 s, its ILK registered in the tenant, its status
    answering in 1.3 s, retired (its ILK marked `node_retired`, not purged), then purged by the operator's step.
  - **`stopped`, 4 PASS:** `AI.gate0233@worker1` launched in 1.3 s, stopped without retiring, read while stopped in
    1.2 s (A-314), its ILK not marked. It stays as the standing stopped node.
  - **`eds`, first run, 3 FAIL, not the product's:** `cd_deploy` of each ED answered `AI_KEY_MISSING` (the tenant held
    no general `anthropic` key yet): the rule working.
- **Checked with the EDs born again** (2026-12-20, 18:55-19:15Z, after the operator loaded the tenant's two AI keys
  with `put_ai_key.py`, a hidden prompt through Cloud's door); 60 checks pass, the only fails the tool's own:
  - **`eds`, 3 PASS:** Pedro Prueba (ed5dkxmyfu), Laura Gate (ed33nqduod), Laura Sur (ed363xzufv): each accepted in
    0.7-0.9 s and active 2.0-2.5 s after the order.
  - **`keys` 4 PASS, `conns` 4 PASS:** the three mailboxes connected 6.1-10.7 s after their order, Laura Gate's Slack
    10.8 s after.
  - **`records`, 11 PASS:** each ED holds one email channel `{channel_type, ich_id, node}` of its IO, with no address
    and no switch; its email is an identifier of its ILK (`installation`, `registration`); its identification holds
    no email and no phone; Laura Gate holds one slack channel, and her Slack user is an identifier her IO wrote
    (`source: io`).
  - **`people`, 13 PASS** (4 FAIL at its first run, the tool's own: the mail helper takes a list of recipients): who
    writes by mail is a temporary ILK with the address as an identifier in the tenant's scope, written by the IO, and
    no channel; `register_human` completes that same ILK; A-523 again with a contact; `update_person` with an address
    a contact wrote from merges the contact (`merged_from`), whose id answers as the person and leaves the listing at
    once. The standing ED answered both mails (the model's turn and the reply's route on 0.1.220).
  - **`channel`, 19 PASS (A-519):** Laura Gate's Slack connection removed: its IO retired, her slack channel ended and
    her Slack user went with it, her mailbox's stayed, the IO's ILK marked and not purged; ordered again: connected
    7.0 s after, the same channel id, her Slack user written again.
  - **`cases` (A-511), 6 PASS, and a finding:** a contact's request to Laura Gate opened a case (17 s); the operator's
    edit merged the contact into Ana; Ana's turn read the case whole, as its person's (the alias followed), and no
    second case was opened. **But the ED told Ana it had no case of hers:** the block names the case by the contact's
    old name and does not say it is who writes now (FINDINGS A-527, its fix written). A first run with the standing ED
    proved nothing: it opened no case.
  - **Seen on the way, no problem:** each ED's node warns once at its birth that identity does not confirm whom it
    speaks as, and confirms it 1 s later.
  - **Health after:** `failed=0` on the four hives. The old set's records kept on the motherbee
    (`/root/keep-identity/`) removed.
- **Rollback:** the snapshots `pre-ich-0-1-220` alone (taken after the tenants' removal and before the install: identity's
  database in the old schema, holding the root tenant alone). `apt install fluxbee=0.1.219` does not do: 0.1.219 refuses schema 11.

## 0.1.219 — The Slack IO's stage 1: io.chat.slack (an ED's own Slack app), a connection with no address (A-512), an ED's personality kept (A-431)

- **Date:** 2026-12-18 (03:14Z; 00:14 ART) · **Previous version:** 0.1.218 · **Commit:** `af39a714`.
- **Scope:** motherbee and the three spokes (core): the IO skeleton (`Channel::address` optional, `Listen::address`,
  `Channel::setup`, a refused address stops `listen`; 4bb1b039), the connection packages and SY.deploy (a connection
  may leave out `address`; dd930eae), the node io.chat.slack and the package chat-slack 1 (af39a714), SY.deploy's
  in-place order (A-431, 3521c141). Each on a branch of its own, CI green on each.
- **Why:** A-431 on the operator's pick of 2026-12-14 (option (a)); the Slack IO's build, stage 1, its four parts
  agreed one by one (docs/io/io-slack-v1.md §7; *"sí, arrancá la parte 4 con la release 0.1.219"*).
- **What changed:**
  - io.chat.slack: an ED's own Slack app (one IO per ED, its own agent app), by Socket Mode: it checks the two tokens'
    shape, `auth.test`, opens the socket, renews it, pings every 30 s, checks the keys every 15 min, acknowledges each
    event and sets it aside (stage 1 takes none into Fluxbee and sends nothing). Its status says the workspace, the
    renewals and the events set aside, never a Slack id; while it waits for its keys it gives the app's definition
    and five steps. The package chat-slack 1: a connection of family chat whose only blank is the key.
  - The IO skeleton (A-512): a channel's address is optional and told once the channel is logged in; until then
    arrivals wait (`no_address`); a refused login or address stops `listen` until a new instance.
  - SY.deploy (A-431): `cd_upgrade` refuses a changed `personality.description`, `biographical` or `narrative`
    (`BLANK_INVALID`), and a version whose templates build another personality (`INVALID_REQUEST`).
- **Build:** on fb-build, 16.2 min (01:51:54-02:08:03Z), its disk still raw. Published in 9 s (0.1.209 pruned).
- **Before it, the disks (B-23):** the eight machines' disks moved from raw to qcow2 on the NAS, running, one at a
  time, 02:11-03:13Z, after a test on throwaway machines (FINDINGS B-23). So `ops deploy` could take its snapshots.
- **The deploy:** `ops deploy 0.1.219 --snapshot pre-slack-0-1-219`, from 03:14:23Z, in 163 s, clean (0.1.218: 262 s,
  on the old host):

  | Phase | Time |
  | --- | --- |
  | snapshots | 16.5 s (31.3 s in 0.1.218) |
  | the motherbee's apt | 59.9 s (124.6 s) |
  | its admin on the version | 25.6 s |
  | the spokes answering | 8.0 s |
  | the installation update call | 21.4 s |
  | the hives on the target | 18.6 s (worker1 last, 38.8 s after the call) |
  | health | 3.9 s |

  After the update call: the motherbee on the target at 4.3 s, egress1 and ingress1 at 26.1 s, worker1 at 38.8 s (by
  its own records its restarts ran from +22.5 to +24.2 s, settled at +34.4 s). The timeline (03:14-03:23Z, 3,449
  lines) has 81 WARN and no ERROR: the deploy's usual kinds (RPC links lost while peers restarted, the vault's late
  first verdicts, hive.yaml's retired web section) and egress1's internet probe every 65 s, which fails since
  2026-10-22 for a reason of its own (FINDINGS B-27). One snapshot per VM, `pre-slack-0-1-219`, the first on qcow2.
- **The standing ED:** before the deploy both nodes on 0.1.218, healthy, the mailbox connected. The mail sent during
  the deploy (03:15:14Z) was answered once, at 03:15:17Z, before its nodes were relaunched (03:16:33Z and 03:16:35Z).
  After it, both nodes on 0.1.219 with the mailbox connected; a new mail answered in 12.9 s, and the PDF and Excel
  files in 13.0 s, both opening.
- **Checked** (03:19-03:31Z; `r219_gate.py`), in tenant `pruebas`, on the gate ED Laura Gate (ed4pxghfvw) with the
  test app "Fluxbee ED test", 25 PASS and 6 FAIL:
  - **`smoke`:** a throwaway node RUNNING in 9.2 s on 0.1.219, then stopped; the stopped `AI.gate0233` reads STOPPED.
  - **`catalog`:** `cd_catalog` (connection) lists chat-slack, family chat, one blank: `credential_key`.
  - **`a431`:** `cd_upgrade` with Laura Gate's personality description changed: `BLANK_INVALID` naming the blank, in
    0.73 s; her versions did not move.
  - **`order`:** chat-slack 1 into Laura Gate with no token, accepted in 0.83 s and active 5.4 s after; its key
    reserved for the IO (no value); the IO RUNNING, `DEGRADED` `missing_secret`, its live state
    `waiting_credential`, the app's definition in its status (name "Laura Gate", Socket Mode, 12 bot events) with
    the five steps.
  - **`swapped`:** the two tokens given the other way round: `auth_failed` 2.4 s after, said as *"the bot token is an
    app-level token (xapp-...): the two were given the other way round"*, still so 20 s later (not tried again); no
    token in the status (the values compared).
  - **`tokens`:** the right two: connected by itself 2.6 s after, `HEALTHY`, workspace "Fluxbee"; the app's steps gone
    from the status; Laura Gate holds one slack ICH; the IO's status holds no Slack id.
  - **`event`:** the member slack-test wrote in their DM with the bot: `events_set_aside` 0 → 1 in 3.5 s.
  - **`restart`:** the IO restarted and connected 6.0 s after, the same ICH and no second.
  - **The six FAIL:** two door calls at 03:20-03:21Z and one at 03:29Z got no answer on the agent's own network path
    (SY.cloud answered the first in 40 ms and its reply went out to the edge, which logged no wait; the other two
    never reached SY.cloud; plain HTTPS calls to the door went through at once after), each step passing when run
    again; two of the tool's own (`cd_upgrade` called with `source` instead of `version`; a token check that took
    the help's "xapp-..." for a token), both run again or checked by hand; and identity's record of the slack ICH,
    which keeps its address as the email's does: A-513's talk, not this release's.
  - **`errors`:** sy-deploy none; the Slack IO's three WARN, each its case (no key yet, A-514's misnamed second line,
    the swapped tokens).
- **Rollback:** `apt install fluxbee=0.1.218` on the motherbee and the update call, or the snapshots
  `pre-slack-0-1-219`. The chat-slack connection of Laura Gate and its key `gate-slack-ed-test` stay (test data).

## 0.1.218 — A merged contact leaves the lists (A-507), rustls 0.23.49 on ring (A-446), the .deb's removal names its units (A-508)

- **Date:** 2026-12-14 (17:00Z; 14:00 ART) · **Previous version:** 0.1.217 · **Commit:** `1201fdaa`.
- **Scope:** motherbee and the three spokes (core): the SDK, SY.cloud and SY.identity (A-507); the SDK's mesh TLS,
  rt-gateway, SY.edge, SY.admin's ACME, SY.web's tests and io.email.imap, with both lockfiles (A-446); the package's
  prerm and build script (A-508). Each item on a branch of its own, CI green on each (A-446's after one clippy
  round); the joined head is the commit CI passed last (rust-tests 9.1 min, the guards). Two of the three touch the
  SDK, which METHOD §9 sends alone: together on the operator's word, each with its own gate.
- **Why:** after the board was cleaned the operator chose A-507's first option and this release (*"si, A-507 con la
  opción a y armar 0.1.218 con A-446, A-507 y A-508"*).
- **What changed:**
  - A-507: the SDK reads the identity SHM's alias region (`list_ilk_aliases_from_hive_id`); SY.cloud's `list_ilks`
    leaves out an ILK that is an alias, and so does SY.identity's `ILK_LIST` (Archi's `list_ilks`), the marked ones
    asked for too. `get_ilk` of the merged id still answers its own record until the alias ends (an hour). The Cloud
    contract says it (§9 0.1.218).
  - A-446: every TLS takes ring's provider, and the config builders rustls 0.23.49 deprecates, from
    `fluxbee_sdk::mesh` (`crypto_provider`, `server_config_builder`, `client_config_builder`); io.email.imap has its
    own one allowed call. Both lockfiles on rustls 0.23.49 and rustls-webpki 0.103.17. The system keeps ring.
  - A-508: the prerm's removal stops `ALL_UNITS`, every unit the package installs (sy-cloud, sy-web and sy-blob were
    missing), and disables only sy-orchestrator; `build-deb.sh` refuses a unit `ALL_UNITS` does not name.
- **Build:** on fb-build, 41.5 min (16:15:50-16:57:21Z), its root workspace 26m11s against 0.1.217's 12m52s: the
  rustls bump compiled 28 crates there (4 in 0.1.217), lancedb's family among them, through reqwest; paid once. The
  build VM had its whole 8 GB from the start (not B-20). Published in 15 s (0.1.208 pruned).
- **The deploy:** `ops deploy 0.1.218 --snapshot pre-ringtls-0-1-218 --drop pre-office-0-1-217`, from 17:00:01Z, in
  262 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 31.3 s |
  | the motherbee's apt | 124.6 s |
  | its admin on the version | 39.7 s |
  | the spokes answering | 8.9 s |
  | the installation update call | 31.4 s (answered in 21.5 s) |
  | the hives on the target | 7.5 s (worker1 last, 37.7 s after the call) |
  | health | 8.0 s |

  After the update call: the motherbee on the target at 9.7 s, egress1 and ingress1 at 33.0 s, worker1 at 37.7 s (by
  its own records its restarts ran from +24.1 to +26.0 s, and it settled at +34.1 s). **The call answered in 21.5 s,
  against 40.5 s:** worker1's `/versions` read left the motherbee at 17:03:26.95Z, inside its reconcile pass (20
  nodes moved onto the new runtimes from 17:03:18.5 to 17:03:28.7Z), and was answered 3.0 s later, 1.2 s after the
  pass's last move; ingress1 and egress1 answered in 0.47 s (FINDINGS A-506, measured again). The timeline
  (17:00:00-17:05:30Z, 415 lines) has 64 WARN, the deploy's usual kinds: about 25 RPC links lost or refused while
  their peers restarted, 10 node disconnects, 6 `EGRESS_MOTHERBEE_BYPASS`, 6 hive.yaml notices, 5 WAN connection
  errors, 4 rt-gateway SIGTERMs, 4 of identity's links reconnecting. No ERROR. One snapshot per VM,
  `pre-ringtls-0-1-218`.
- **The standing ED:** before the deploy both nodes on 0.1.217, healthy, the mailbox connected. The mail sent during
  the deploy (17:00:38Z) was answered once, at 17:00:39Z, before its nodes were relaunched (17:03:22Z and 17:03:26Z).
  After it, both nodes on 0.1.218 with the mailbox connected; a new mail answered in 16.3 s.
- **Checked** (16:57Z on 0.1.217, then 17:04-17:09Z; `r218_gate.py`), in tenant `pruebas`, 33 PASS:
  - **`smoke`:** a throwaway node RUNNING in 7.6 s on 0.1.218, then stopped; the stopped `AI.gate0233` reads STOPPED;
    the catalog lists email-imap 2.
  - **`control`, on 0.1.217** (A-507): `rumbo78@lab.test`, a new lab mailbox, wrote to Laura Sur and a temporary
    contact held it; `update_person` gave Diego Paz that email and the contact merged in, 1.19 s; the door's
    `list_ilks` (31 ILKs) and SY.admin's (66) both still listed it.
  - **`after`** (A-507), the same contact with 54 minutes of its alias left: in neither listing (30 and 65, and
    SY.admin's with the marked ones, 72); `get_ilk` of its id its temporary record; `get_ilk_details` Diego,
    `alias_resolved`.
  - **`fresh`** (A-507): `rumbo79@lab.test` wrote to Laura Sur; `update_person` merged the new contact into Diego in
    0.94 s, and the door's `list_ilks`, read the moment the answer came, left it out, as did SY.admin's; worker1 had
    Diego's two emails 1.5 s later.
  - **`tls`** (A-446): every binary that holds rustls holds 0.23.49 and no other, read from the files (never run): 7
    on the motherbee, 2 on worker1, 2 on ingress1, 1 on egress1, and Laura Sur's IMAP IO on its 0.1.218 runtime;
    every hive alive through the door. The WAN's mTLS, SY.edge's door and the IMAP IOs (20 and 21 s answers, the
    standing ED's 16.3 s) served throughout; ACME on with no condition.
  - **`a508`:** the motherbee's installed prerm names all 18 units the package installs and disables sy-orchestrator
    alone; the build passed its new check.
  - **Logs:** since the mark (16:57:41Z), the WARN of the update's restarts (RPC links lost, the router's), SY.admin's
    retired-`web` notice, and Laura Sur's IMAP IO's warning that her 0.1.217 mail to Diego gave no `Subject:` line
    (its first line taken, as designed). An internet scanner's `NoKxGroupsInCommon` on SY.edge came at 17:02:43Z,
    before ingress1 moved to 0.1.218.
- **Rollback:** snapshot `pre-ringtls-0-1-218`, or `apt install fluxbee=0.1.217`.

---

## 0.1.217 — Word and Excel as text (A-504), a person's other emails (A-503), a removed channel stays removed (A-505), one deadline for a turn's files (A-502)

- **Date:** 2026-12-14 (06:35Z; 03:35 ART) · **Previous version:** 0.1.216 · **Commit:** `56fbb940`.
- **Scope:** motherbee and the three spokes (core): the AI SDK and ai.generic (A-502, A-504), SY.identity, SY.admin,
  SY.cloud, the SDK's Cloud catalog and the AI SDK's `org_chart` (A-503, A-505). Each item on a branch of its own, CI
  green on each (A-504's after one clippy round); the joined head is the commit CI passed last (rust-tests 6.2 min, the
  three guards).
- **Why:** FINDINGS A-502, found by 0.1.216's gate, and two of the pending items the operator was shown after it: more
  emails per person (A-503) and Word and Excel files as text (A-504). The operator chose the three (*"si, arrancá esa
  release con los tres"*) and OK'd both contracts as proposed (*"si, avanzá así con las dos propuestas"*). A-505 was
  found building A-503 and fixed with it.
- **What changed:**
  - A-504: a `.docx` goes to the model as its paragraphs and tables (tracked insertions in, deletions out), a `.xlsx`
    or `.xlsm` as its sheets in CSV (a formula's saved value, dates as YYYY-MM-DD); known by their bytes, to agents
    with multimodal off too, cut at the attachment limit, at most 50 MB unpacked. An old binary Office file or one
    with a password is not read, and the model is told to ask for a .docx, a .xlsx or a PDF. New dependency:
    quick-xml 0.42 (MIT).
  - A-503: `update_person` takes `emails`, the person's other emails (at most 5; never the account's email). Each is
    a channel `email` of the tenant, so a mail from it reaches the tenant's EDs as the person. A contact who wrote
    first from it merges into the person (`merged_from`). `org_chart` gives the login first, then the others.
  - A-505: a write drops the rows of the channels its ILKs no longer hold, so a removed phone or email does not come
    back when SY.identity starts again.
  - A-502: a turn has one deadline for the files it starts with: the model input, a capability's later result, a
    named file and `read_blob` all wait until it, and past it a file is looked for once.
- **Build:** on fb-build, 28.5 min (06:05:31-06:34:03Z); the build VM started with 8,192 MB, above its 7,168 floor.
  Published in 13 s (0.1.207 pruned).
- **The deploy:** `ops deploy 0.1.217 --snapshot pre-office-0-1-217 --drop pre-blobwait-0-1-216`, from 06:34:58Z, in
  283 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 31.6 s |
  | the motherbee's apt | 128.9 s |
  | its admin on the version | 39.6 s |
  | the spokes answering | 8.9 s |
  | the installation update call | 40.5 s |
  | the hives on the target | 14.8 s (worker1 last, 54.0 s after the call) |
  | health | 8.4 s |

  After the update call: the motherbee on the target at 18.0 s, egress1 at 40.3 s, ingress1 at 44.7 s, worker1 at
  54.0 s (by its own records its restarts ran from +37.8 to +40.7 s, and it settled at +51.1 s). **The call took twice
  0.1.216's 20.0 s:** it reads every hive's `/versions` before it opens the update, and worker1 answered 11.8 s after
  the ask, when its orchestrator ended relaunching its 20 nodes onto the new runtimes; ingress1 and egress1 answered in
  about half a second. This time Syncthing brought the runtimes before the call; in 0.1.216 after worker1's restart
  (FINDINGS A-506). The timeline (06:34:58-06:40:30Z, 422 lines) has 75 WARN, the deploy's usual kinds: 26 RPC links
  lost or refused while their peers restarted, 16 node disconnects (worker1's 15 nodes as its router restarted, since
  they were relaunched before it this time, and the smoke's), 7 hive.yaml notices, 6 WAN connection errors, 6
  `EGRESS_MOTHERBEE_BYPASS`, 4 rt-gateway SIGTERMs, 4 of identity's links reconnecting, 4 vault reads with no verdict
  yet, and 2 of SY.storage's readiness while it waited. No ERROR. One snapshot per VM, `pre-office-0-1-217`.
- **The standing ED:** before the deploy both nodes on 0.1.216, healthy, the mailbox connected. The mail sent during
  the deploy (06:35:04Z) was answered once, at 06:35:06Z, before its nodes were relaunched (06:38:32Z and 06:38:39Z).
  After it, both nodes on 0.1.217 with the mailbox connected; a new mail answered in 5.0 s.
- **Checked** (06:07Z on 0.1.216, then 06:39-06:53Z; `r217_gate.py`, `blobwait_gate.py`), in tenant `pruebas`:
  - **`smoke`:** a throwaway node RUNNING in 4.6 s on 0.1.217, then stopped; the stopped `AI.gate0233` reads STOPPED;
    the catalog lists email-imap 2 in 0.67 s.
  - **A-505's control, on 0.1.216** (06:07Z): Carlos's phones two, then one; SY.identity restarted on the motherbee;
    20 s later the removed phone was back on both hives.
  - **`office`** (A-504): juan sent Laura Gate a contract (.docx) whose price was changed with Word's tracked changes,
    a workbook (.xlsx) of two sheets whose totals are formulas, and an old .xls. In 7 s she gave the price as inserted
    (USD 2.375; the deleted USD 1.990 never named), the 1,8 % penalty, February's 5.893 against January's 4.120
    (1.773 more), the largest sale on 17/02/2026, and said the .xls is Office 97-2003's old form and asked for it as
    .xlsx or PDF; the agent's log gave that reason for it.
  - **`first`, `merge`, `second`** (A-503): a mail from `rumbo77@lab.test`, an address nobody held, reached Laura Sur
    from a temporary contact; she said she had no record of it. `update_person` gave Marta Ruiz that other email in
    0.72 s, `merged_from` naming the contact, and worker1's identity held it 1.6 s later; the same email again changed
    nothing. Her next mail, in a new conversation, was answered *"Hola Marta"* with her position, Dirección General,
    in 6 s.
  - **`refuse`** (A-503): nine refusals in about 0.6 s each, with their reasons, nothing changed: her login (in
    capitals too), six, one twice and one that is no address `INVALID_REQUEST`; the two EDs' addresses, Carlos's login
    and Marta's email for Diego `ADDRESS_TAKEN`.
  - **`stays`** (A-505): Marta's other email removed and Carlos's phones two, then one; SY.identity restarted on the
    motherbee (people read again 3.0 s later): 20 s later neither had come back, on either hive. Both put back.
  - **`blobwait`** (A-502): a message naming a file that never comes, answered *"No me llegó."* in 22.69 s and in
    22.44 s (42.72 s on 0.1.216): one wait of about 19.5 s, one model call. The model did not ask `read_blob` either
    time, so its look past the deadline was not seen live; its tests cover it. A file that comes late is still read:
    the code in 11.2 s, the file on worker1 at 10.64 s.
  - **The two FAIL were the tool's:** `first` refused any naming of Marta, and Laura Sur named her only as the one to
    ask about an internal position; `merge` counted the merged contact as a holder, whose ILK read answers Marta's
    record while its alias lasts. That listing is FINDINGS A-507.
  - **Logs:** since the mark (06:39:53Z) no WARN or ERROR in sy-identity, sy-admin or sy-cloud on the motherbee, nor in
    the two EDs' four nodes. On worker1: sy-identity's three reconnects after the motherbee's restart, the smoke's
    node disconnect, and AI.pruebas's two WARN of the files that never came.
- **Rollback:** snapshot `pre-office-0-1-217`, or `apt install fluxbee=0.1.216`.

## 0.1.216 — One blob root (A-499), a file not here yet waited for (A-500), a desired state that says why (A-501)

- **Date:** 2026-12-13 (23:19Z; 20:19 ART) · **Previous version:** 0.1.215 · **Commit:** `4cb3f36f`.
- **Scope:** motherbee and the three spokes (core): the SDK (the blob's steady wait), the AI SDK and ai.generic,
  SY.admin, SY.architect, SY.deploy; on `coa/a499-a500-blob` and `coa/a501-desired-state`, joined on the working
  branch with the cases plan's step 4 (docs only); CI green on each branch and on the joined head (rust-tests 5.9 min,
  the three guards).
- **Why:** FINDINGS A-499, A-500 and A-501, found reading the code during 0.1.215's build, and step 4 of the cases
  plan (docs/digital-executive-v1-cases.md). The operator chose them as what came next (*"Cerrar casos + 3 fixes"*)
  and approved the proposal as made (*"si, avanzá así con todo, página de Cloud incluida"*).
- **What changed:**
  - A-499: an SDK node's blob is the hive's (`BlobConfig::default()`, /var/lib/fluxbee/blob). Model input reads
    neither `FLUXBEE_BLOB_ROOT` nor `BLOB_ROOT` any more, nor does SY.architect. ai.generic refuses a non-null
    `runtime.cognitive_definition.blob_root`, and still reads the `null` old configs carry.
  - A-500, with A-338's ED part: every wait for a file looks every 500 ms (`ResolveRetryConfig::steady`, SY.admin's
    publish wait too). A file a tool names that is not here yet is waited for up to 20 s (`FILES_WAIT`), then refused
    `file_not_here`, retryable; `file_gone` only past the 30 days the blob keeps a file. ai.generic's model input
    waits for the message's blobs, all at once, within the turn's one 20 s deadline, shared with a capability's
    returned files.
  - A-501: SY.deploy fails a run's desired state with `DESIRED_STATE_INVALID` when the package's own checks refuse a
    value, and with `SOURCE_NOT_FOUND` only when it holds no copy of the package (docs/io-cloud-api.md §5.9, §9).
  - The cases plan's step 4, docs only: the two READMEs, the tasks doc, FINDINGS A-114, A-408, A-458, A-476.
- **Build:** on fb-build, 27.2 min (22:51:30-23:18:39Z); the build VM started with 8,192 MB, above its 7,168 floor.
  Published in 18 s (0.1.206 pruned).
- **The deploy:** `ops deploy 0.1.216 --snapshot pre-blobwait-0-1-216 --drop pre-caps-0-1-215`, from 23:19:40Z, in
  250 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 31.0 s |
  | the motherbee's apt | 119.0 s |
  | its admin on the version | 40.6 s |
  | the spokes answering | 9.0 s |
  | the installation update call | 20.0 s |
  | the hives on the target | 15.1 s (worker1 last, 33.9 s after the call) |
  | health | 6.1 s |

  After the update call: the motherbee on the target at 11.5 s, egress1 and ingress1 at 29.5 s, worker1 at 33.9 s (by
  its own records its restarts ran from +19.1 to +22.0 s, and it settled at +29.1 s). The timeline
  (23:19:40-23:25:00Z, 406 lines) has 59 WARN, the deploy's usual ones: 26 RPC links lost or refused while their peers
  restarted, 7 hive.yaml notices, 6 WAN connection errors, 5 `EGRESS_MOTHERBEE_BYPASS`, 4 rt-gateway SIGTERMs, 4 of
  identity's links reconnecting, 3 vault reads with no verdict yet, 2 node disconnects, and 2 of the orchestrator's
  readiness probe while SY.storage waited for the vault. No ERROR. One snapshot per VM, `pre-blobwait-0-1-216`.
- **The standing ED:** before the deploy both nodes on 0.1.215, healthy, the mailbox connected. The mail sent during
  the deploy (23:19:47Z) was answered once, at 23:19:49Z, before its nodes restarted (23:22:38Z and 23:22:43Z). After
  it, both nodes on 0.1.216 with the mailbox connected; a new mail answered in 4.1 s.
- **Checked** (22:57Z on 0.1.215, then 23:25-23:31Z; `blobwait_gate.py`, `caps_gate.py`), in tenant `pruebas`:
  - **`smoke`:** a throwaway node RUNNING in 11.9 s on 0.1.216 (2.8 to 12.5 s over the last twenty releases), then
    stopped; the stopped `AI.gate0233` reads STOPPED; the catalog lists email-imap 2 in 0.78 s.
  - **The baseline, on 0.1.215** (22:57Z): a text file renamed into the motherbee's blob, and at once a message with
    it from a throwaway mesh client there (`IO.blobgate@motherbee`) to `AI.pruebas@worker1`. The file reached worker1
    11.68 s after it was written. AI.pruebas refused it at once, under a second after the send (*"an attachment's blob
    was not read"* `BLOB_NOT_FOUND`, then *"not given to the model … its file could not be read in this hive"*). Its
    answer still had the file's code, 15.45 s after the send, because the model fetched the file itself with its
    `read_blob` tool: two model calls (`get_usage`), the first asking for the file, the second 13.4 s later with the
    code. On 0.1.215 the right answer depends on the model's choice.
  - **`send late216`, on 0.1.216:** the same. The file reached worker1 about 10 s after the send; AI.pruebas's turn
    started within half a second of it (by worker1's own clock), the file given to the model, with no WARN. One model
    call; the answer was the file's code, 11.63 s after the send.
  - **`send never216 --never`:** a message naming a file that never comes. The model input waited about 20 s, then
    wrote the two lines above and went on. The model then asked `read_blob`, which waited 20 s more, and answered
    *"No me llegó."* 42.72 s after the message, two model calls: FINDINGS A-502.
  - **`door`:** `list_cloud_actions` 46 ops in 0.72 s. `cd_catalog` for `pruebas`: plain-ed 6, email-imap 2,
    oeeasy-support 1, 2 and 3 (3 with its blank `support_promises`) for every tenant, pdf-maker 1 for `pruebas`. An
    order of plain-ed 5 answered `SOURCE_NOT_FOUND` in 0.60 s, nothing recorded (21 deployments, then 21).
  - **`pdf`** (`caps_gate.py`, the returned files' path, now on the turn's one deadline): Laura Gate asked
    `pdf-maker`; its file joined her turn 2.9 s later, and juan's answer, in 3 s, carried *lista-de-precios-15506.pdf*
    (795 bytes) with the capability's letterhead.
  - **A-499:** `AI.pruebas@worker1`'s config carries `"blob_root": null`; it ran on 0.1.216 with no refusal and read the
    file above from the hive's blob. No node's config sets a root.
  - **A-501:** not triggered on 8.x, since an order's own checks refuse a bad value first (`BLANK_INVALID`); its test
    covers both codes.
  - **Logs:** since 23:23:50Z no WARN or ERROR in sy-architect, sy-deploy, sy-admin, sy-cloud or sy-identity on the
    motherbee, or in sy-identity and sy-cognition on worker1; AI.pruebas's one WARN is `never216`'s, as expected. The
    EDs' and doors' WARN are from the restart (23:23:20Z) or 0.1.215's.
- **Rollback:** snapshot `pre-blobwait-0-1-216`, or `apt install fluxbee=0.1.215`.

## 0.1.215 — The ED's layer 3, step 4: a capability's responsibilities, and its files (A-493)

- **Date:** 2026-12-13 (20:00Z; 17:00 ART) · **Previous version:** 0.1.214 · **Commit:** `3d4969d9`.
- **Scope:** motherbee and the three spokes (core): solution packages, SY.deploy, SY.admin (registry v38), SY.identity,
  the SDK, the AI SDK and ai.generic, wf-generic; on `coa/a493-cap-document`, `coa/a493-cap-files` and
  `coa/a493-ed-reads`, joined on the working branch; CI green on the joined head (rust-tests 6.1 min; go-tests and the
  admin catalog's guard on `914f24d4`).
- **Why:** step 4 of the layer-3 plan (docs/digital-executive-v1-layer-3.md §14), decided with the operator on
  2026-12-13 (its point 2: *"vayamos por A, esto es más prueba error cuando empiece a trabajar"*); and FINDINGS A-498,
  found by 0.1.214's gate, whose fix the operator approved (*"coincido con el arreglo"*).
- **What changed:**
  - A capability's package may carry `responsibilities`, at most 16 `{id, text, limits}`, a limit a text or a whole
    value blank. SY.deploy builds the door's capability document and writes it with a new step,
    `set_capability_document:door` (SY.admin's action of that name, SY.deploy's alone); identity keeps it as a file
    named by its hash, and `ILK_GET` names an agent's document by its hash alone.
  - The ED's conscious reads each door's document and shows its responsibilities on that capability's line, with the
    rule: within their limits the ED decides alone, beyond them its boss approves, named from its place.
  - Files: a door's `reply` and `notify` carry `files`; `ask_capability` waits up to 20 s for the files a capability
    returns, and the ED's answer carries them unless a message of the turn takes them (the operator, during the build:
    *"En la respuesta"*).
  - A-498: a case passed already, passed again from its contact's new thread, forwards the message with the history
    and takes the thread; the case stays closed.
- **Build:** on fb-build, 28.5 min (19:31:02-19:59:33Z); the build VM started with 7,404 MB free, above its 7,168
  floor. Published in 14 s (0.1.205 pruned).
- **The deploy:** `ops deploy 0.1.215 --snapshot pre-caps-0-1-215 --drop pre-ich-0-1-214`, from 20:00:38Z, in 259 s,
  clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 30.0 s |
  | the motherbee's apt | 113.0 s |
  | its admin on the version | 39.8 s |
  | the spokes answering | 9.0 s |
  | the installation update call | 34.3 s |
  | the hives on the target | 19.1 s (worker1 last, 52.3 s after the call) |
  | health | 5.4 s |

  After the update call: the motherbee on the target at 12.7 s, egress1 and ingress1 at 39.5 s, worker1 at 52.3 s (by
  its own records its restarts ran from +30.4 to +33.8 s, and it settled at +45.4 s). The timeline
  (20:00:38-20:06:00Z, 2,964 lines) has 78 WARN, the deploy's usual ones (19 node disconnects, 29 RPC links lost or
  refused while their peers restarted, 7 hive.yaml notices, 6 WAN connection errors, 5 `EGRESS_MOTHERBEE_BYPASS`, 4
  rt-gateway SIGTERMs, 4 of identity's links to the primary reconnecting, 2 vault reads with no verdict yet, 1 partial
  frame), and one of worker1's watchdog: during the motherbee's apt it read the new runtime manifest
  before its files had arrived, and left its retention pass for later, as it should. No ERROR.
- **The standing ED:** before the deploy both nodes on 0.1.214, healthy, the mailbox connected; the mail sent during
  the deploy (20:00:46Z) was answered once, at 20:00:48Z, before its nodes restarted (20:03:53Z and 20:03:57Z); after
  it, both nodes on 0.1.215 with the mailbox connected; a new mail answered in 4.2 s.
- **Checked** (20:06-20:17Z; `caps_gate.py`), in tenant `pruebas`, where what it made stays:
  - **`smoke`:** a throwaway node RUNNING in 4.3 s on 0.1.215, then stopped; the stopped `AI.gate0233` reads STOPPED;
    the catalog lists email-imap 2 in 0.64 s.
  - **`check`:** worker1's SY.wf-rules checked both packages' doors in 1.3 s. The tool's first `pdf-maker` door had a
    menu option with no description and was refused (*"must not be empty"*), as it should be; fixed, it passed.
  - **`release`:** Archi released `oeeasy-support` 3 in 43.1 s and `pdf-maker` 1 in 33.4 s, each CONFIRM in about 3 s;
    both are in the door's catalog, `oeeasy-support` 3 with its blank `support_promises`, `pdf-maker` offered to Laura
    Gate alone.
  - **`upgrade`:** Laura Gate's oeeasy deployment (`dp7sjrqsho`) from 2 to 3, active in 4.6 s with the steps
    `set_capability_document:door` and `record_active` alone, its agent's process untouched. The door's ILK carries the
    document's hash `60b5a52d08dc24f7` on the motherbee and on worker1; worker1 held the document within 5 s, the blank
    filled.
  - **`add`:** `pdf-maker` 1 into Laura Gate (`dp2j7jgx22`), active in 9.0 s, `set_capability_document:door` after the
    door's `set_ilk_works_for`; its door's document has no responsibilities. Its agent warned once, 3 s after, that its
    role was not on worker1 yet, and took it at its next read, 10 s later (A-428's wait).
  - **`beyond`:** juan asked Laura Gate for two 8-hour days of training for 25 operators. Her turn logged
    `responsibilities=true`; she answered in 10 s that it is more than she organizes alone and that she asked Carlos
    Medina (Jefatura de Compras), her boss, whose mail came 7 s later (`case_write`, case `c3lgra`). The ask stays
    unanswered, in `pruebas`.
  - **`within`:** 2 hours for 6 people at no cost: she answered in 11 s that it is hers to coordinate; nothing went to
    Carlos.
  - **`pdf`:** asked for a price list in PDF, she asked `pdf-maker`; its file joined her turn 3 s later, and juan's
    answer, in 6 s, carried *lista-de-precios-8D61A.pdf* (795 bytes) with the capability's letterhead.
  - **`again`** (A-498): Ana wrote again about her paper contract (case `cqfyi7`) in a new thread. She got one answer
    there, in 5 s, To her and Cc Carlos, and nothing in her old thread. The pass went with the message forwarded and
    the history (`passed_already=true history_turns=true forwarded=true`), and Carlos's *"Fwd: Contrato de papel
    reciclado D46A9"* came 3 s later. The case stayed closed and took the new thread (3 conversations, 2 before); Laura
    Sur's turn logged `responsibilities=false`. One FAIL was the tool's: it counted a phrase of Ana's that Laura Sur's
    own words above the forward repeat. Re-judged on the same mail, Ana's sentence is there once, in the forward, and
    the check now counts only the part the system builds.
  - **`logs`:** both EDs and both doors with no WARN or ERROR since 20:09Z (`pdf-maker`'s agent's one above); none in
    sy-identity, sy-admin or sy-cloud.

## 0.1.214 — A pass names its contact by its ICH (A-497)

- **Date:** 2026-12-13 (17:13Z; 14:13 ART) · **Previous version:** 0.1.213 · **Commit:** `ca92795d`.
- **Scope:** motherbee and the three spokes (core): the AI SDK (the ED's case tools), on `coa/a497-contact-ich`; CI
  green on the branch (rust-tests 5.0 min).
- **Why:** FINDINGS A-497, found by 0.1.213's gate: Carlos's pass mail named its contact by ILK and carried Ana's
  message twice. The operator (2026-12-13): *"si, el ICH tal cual, arreglá A-497 así"*, the ICH being general where
  a mail address or a phone is not, and a person holding more than one of each.
- **What changed:** a pass's contact is `(name, ilk, channel, ich)`. Its ICH is `<channel>://<address>` of the
  contact's entry in identity: on the conversation's channel, the address the contact wrote from when identity holds
  it as theirs, else identity's own order (`person_address`); with no conversation, any channel's entry, enabled and
  primary first. It reads *"Juan Perez (email://juan@acme.example)"*, the ICH alone with no name, the ILK only when
  there is neither. The history names its writers the same way, never by ILK. A pass that forwards the message
  answered keeps it out of the history, so it goes once. A person in a case with no name and no address is labeled
  by their ICH. `to` takes an `email://` address as a mail address (write first).
- **Build:** on fb-build, 22.4 min (16:49:30-17:11:54Z); the build VM started with 6,030 MB free, under its 7,168
  floor, and built anyway. Published in 13 s (0.1.204 pruned).
- **The deploy:** `ops deploy 0.1.214 --snapshot pre-ich-0-1-214 --drop pre-moves-0-1-213`, from 17:13:04Z, in 250 s,
  clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 33.2 s |
  | the motherbee's apt | 114.0 s |
  | its admin on the version | 32.4 s |
  | the spokes answering | 14.4 s |
  | the installation update call | 20.8 s |
  | the hives on the target | 19.5 s (worker1 last, 39.1 s after the call) |
  | health | 7.4 s |

  The timeline (17:13:04-17:19Z, 426 lines) has 74 WARN, the deploy's usual ones (16 node disconnects, 7
  `EGRESS_MOTHERBEE_BYPASS`, 3 WAN connection errors, the identity and config-routes reconnects), and no ERROR.
- **The standing ED:** the mail sent during the deploy (17:13:11Z) was answered once, at 17:13:13Z, before its nodes
  restarted (17:16:04Z and 17:16:08Z); after it, both nodes on 0.1.214 with the mailbox connected; a new mail
  answered in 3.6 s.
- **Checked** (17:18-17:27Z; `moves_gate.py`), in tenant `pruebas`, where what it made stays:
  - **`smoke`:** a throwaway node RUNNING in 12.5 s on 0.1.214, then stopped; the stopped `AI.gate0233` reads STOPPED;
    the catalog lists email-imap 2 in 1.49 s.
  - **`pass` and `carlos`, 0.1.213's content again** (12 PASS, 4 FAIL):
    - Laura Gate answered juan in 11 s with Laura Sur in copy, and passed the case by the internal path, with the
      history and the message forwarded.
    - Laura Sur opened no new case: she read and noted her two cases of juan's earlier order and left it unanswered.
      The model took it as the same matter. Two FAIL follow from it.
    - Ana's proposal again, in a new thread: Laura Sur passed her old case to Carlos a second time
      (`passed_already`). Its mail read *"Its contact: email://ana@lab.test"*, with no ILK. Nothing of Ana's new
      message went with it, though the case's log says it did, and Ana got two mails: one with Carlos in copy in her
      old thread, one with no copy in the new (FINDINGS A-498). The other two FAIL were the tool's: it read the copy
      of the answer to Ana instead of the pass mail, and it wanted the copy on the turn's answer.
  - **`pass2` and `carlos2`, new content** (4 PASS, 1 FAIL of the tool):
    - juan ordered sobres and carpetas from Laura Gate: she answered in 9 s with Laura Sur in copy and passed the case
      with the history and the message forwarded.
    - Laura Sur opened her case from the pass 3 s later, asked Laura Gate by the internal path and wrote to juan.
    - The FAIL: the tool wanted the contact's label to be the ICH, and it read `juan@lab.test`. A person's label
      follows the last tool that names them (`case_write` gives the address). No ILK, so A-497 holds.
    - Ana offered corrugated boxes to Laura Sur: she answered in 6 s with Carlos in copy, and Carlos's mail *"Fwd: Cajas
      corrugadas AEC61"* came 5 s later. It read *"Its contact: email://ana@lab.test"*, with Ana's message once, and
      forwarded.
  - **`logs`:** both EDs with no WARN or ERROR, and no case function refused, since 17:19Z.

## 0.1.213 — The ED's layer 3, step 3: the movements between EDs (A-492)

- **Date:** 2026-12-13 (15:54Z; 12:54 ART) · **Previous version:** 0.1.212 · **Commit:** `aad2123a`.
- **Scope:** motherbee and the three spokes (core): the AI SDK and ai.generic, the IO skeleton and io.email, SY.cloud
  and SY.identity (A-495), the packaging (plain-ed 6); on `coa/a492-ed-moves`, `coa/a492-io-cc` and
  `coa/a492-plain-ed-6`, integrated with A-495 (297f6a06); CI green on each branch and on the combined commit. The
  SDK's branch took six rounds: a test's equality, the tool catalog's bound twice, two tests, and an ED with no
  position, found reading the code for the gate.
- **Why:** the ED's layer 3 (docs/digital-executive-v1-layer-3.md), step 3: the EDs of a legal entity coordinate. The
  contract decided by the operator (§14, "Step 3's contract"), *"si a todo, arrancá con el paso 3"*.
- **What changed:** two EDs of one legal entity talk by the internal path, a `user` message from one conscious to the
  other's, by node name, in the thread `thread:case:<ref>`, with `meta.context.case` and `meta.context.between_eds`
  (`consult`, `pass`, `answer`). `case_pass {case, to, why}` hands a case to its owner (an ED by the internal path, a
  person by mail) with its contact, its log and the conversation; the case closes as passed (`cases.db` shape 3,
  `passed_by` and `passed_to`), and what goes to its contact in that turn goes with the new owner in copy. The
  contact's next message in the old thread goes on, unless it copies the new owner. `case_write` to an ED consults it
  by the same path. The receiver screens each message (its node the conscious of the ED it comes as, a member of the
  same legal entity), and drops anything else with a WARN. A copy from the contact of a case passed to the ED joins
  that case and is answered; io.email answers a mail the ED was only copied on To its writer, with its To and Cc in
  Cc (`meta.context.io.cc`, at most 5). The fuse: 20 messages between EDs per root, counted in `cases.db`. An ED with
  no position writes by no internal path and passes nothing. plain-ed 6: a second handbook of the conscious, how to
  work with the other EDs; an order of plain-ed 5 answers `SOURCE_NOT_FOUND`. A-495: a registration's malformed
  phone is refused by SY.cloud (`INVALID_REQUEST`), a taken one by identity (`ADDRESS_TAKEN`), before anything is
  created. A-496: `forward` is a name of the IO skeleton, as `cc`.
- **Build:** on fb-build, 28.3 min (15:07:15-15:35:31Z). The build waiter lost Proxmox's API at 15:21Z: the VPN
  dropped until about 15:50Z, and the build went on by itself. Published in 16 s.
- **The deploy:** `ops deploy 0.1.213 --snapshot pre-moves-0-1-213 --drop pre-place-0-1-212`, from 15:54:12Z, in
  249 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 33.6 s |
  | the motherbee's apt | 114.2 s |
  | its admin on the version | 32.4 s |
  | the spokes answering | 10.6 s |
  | the installation update call | 27.0 s |
  | the hives on the target | 15.1 s (worker1 and ingress1 last, 40.7 s after the call) |
  | health | 6.7 s |

  The timeline (15:54:06-16:00Z) has 72 WARN, the deploy's usual ones, and no ERROR.
- **The standing ED:** the mail sent during the deploy (15:54:20Z) was answered once, at 15:54:23Z, before its nodes
  restarted; after it, both nodes on 0.1.213 with the mailbox connected; a new mail answered in 4.3 s. Then upgraded
  to plain-ed 6 (7.2 s, its process and its files the same).
- **Checked** (16:00-16:12Z; `moves_gate.py`, 29 PASS, 2 FAIL of the tool), in tenant `pruebas`, where what it made
  stays:
  - **`smoke`:** a throwaway node RUNNING in 12.1 s on 0.1.213, then stopped; the stopped `AI.gate0233` reads STOPPED.
  - **`upgrade`:** Laura Gate and Laura Sur from plain-ed 5 to 6, 4.0 s each, their processes the same.
  - **`look`:** both on plain-ed 6. The 2 FAIL: the tool wanted `cases.db` in shape 3 before the first turn that opens
    it (the store migrates as it opens, after the restart); checked again after the first turn, both in shape 3 with
    the fuse.
  - **`pass`:** juan asked Laura Gate (Compras) to take an order of 300 reams: in 5 s she introduced Laura Sur
    (Ventas), in copy, and passed her the case by the internal path; her case closed as passed. Laura Sur's conscious
    took it, opened her case passed by Laura Gate 2 s later, asked Diego Paz the delivery time and wrote to juan.
  - **`replyall`:** juan answered the introduction to both: Laura Sur answered him in 5 s, To juan and Cc Laura Gate,
    and the conversation joined her case; Laura Gate wrote nothing (*"a passed case's new message copies its owner:
    nothing went on"*, then `no_answer`).
  - **`oldthread`:** juan wrote again to Laura Gate alone in that thread: it went on to Laura Sur by the internal
    path, and Laura Gate told him with Laura Sur in copy, in 4 s; Laura Sur answered him in 11 s.
  - **`consult`:** juan asked Laura Sur for kraft paper: she asked Laura Gate by the internal path, with no mail
    between them, and told juan twice.
  - **`carlos`:** Ana offered Laura Sur a supply contract: in 9 s it went to Carlos Medina by mail (*"Fwd: Propuesta
    de provision …"*, with the case, its contact and the conversation), and Ana was told with Carlos in copy. The
    mail names its contact by ILK and carries Ana's message twice (FINDINGS A-497, to talk).
  - **`forged`:** a throwaway mesh client claimed to be Laura Gate to Laura Sur: dropped, *"its node is not the
    conscious of the ED it comes as"*, and no turn ran.
  - **`pedro`:** juan asked Pedro (no position) to write to Laura Sur: by mail in 2 s, never by the internal path.
  - **`loops`:** four minutes later the fuse was still, 2 per matter on each side; the only mails between the two EDs
    were the copies of their answers to juan.
  - **`logs`:** Laura Gate 6 turns, Laura Sur 9, 4 of them between EDs; the only WARN, the forged message's drop.
  - **A-495** (`place_gate.py register`): Carlos's number refused with `ADDRESS_TAKEN`, *"the phone +541155550101 is
    another person's of the tenant"*, in 0.58 s; "a la tarde" with `INVALID_REQUEST` naming `params.subject.phone`,
    in 0.59 s; nobody registered.

## 0.1.212 — The ED's layer 3, step 2: the ED reads its place (A-491)

- **Date:** 2026-12-13 (03:52Z; 00:52 ART) · **Previous version:** 0.1.211 · **Commit:** `7962e7f7`.
- **Scope:** motherbee and the three spokes (core): the AI SDK and ai.generic, SY.identity, SY.cloud, SY.admin; on
  `coa/a491-ed-place`, CI green on its third round (the tool catalog regenerated, a runner test that did not give the
  ED its org chart, an unplaced ED named "this ED" instead of its name, a SY.cloud test with step 1's `phone`).
- **Why:** the ED's layer 3 (docs/digital-executive-v1-layer-3.md), step 2: the EDs read the structure step 1 wrote.
  The contract decided by the operator (§14, "Step 2's contract"), with their two changes: a person's phone is a
  channel in identity's SHM, written by every writer, and a person may have several.
- **What changed:** each turn of an ED's conscious carries its place: its positions with their responsibilities and
  limits (and who approves beyond them, or who decides while that position is vacant), its boss, the chain above,
  whom it is the boss of; an ED with no position is told so; a tenant with no legal entity, nothing. The current
  message's line says what its writer is to the ED (its boss, above it, someone it is the boss of, a member, a
  contact). `org_chart {query?, cursor?}` searches the structure in pages of ~6 KB, with each holder's channels as
  `contact_channels` allows, never another position's limits or approvers. A person's phones are channels `phone`
  in the tenant's scope, unique in it: `update_person` takes `phones` (the whole list, at most 5) in place of
  `phone`; a registration's phone is added as a channel; `identification.phone` goes.
- **Build:** on fb-build, 24.3 min (03:26:24-03:50:39Z). Published in 13 s.
- **The deploy:** `ops deploy 0.1.212 --snapshot pre-place-0-1-212 --drop pre-legal-0-1-211`, from 03:51:56Z, in
  265 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 32.0 s |
  | the motherbee's apt | 112.8 s |
  | its admin on the version | 40.4 s |
  | the spokes answering | 10.5 s |
  | the installation update call | 31.5 s |
  | the hives on the target | 19.7 s (worker1 last, 44.9 s after the call) |
  | health | 8.2 s |

  The timeline (03:51:50-03:57Z) has 63 WARN, the deploy's usual ones, and no ERROR: SY.edge's boot ERROR of
  0.1.211 (A-494) did not come back.
- **The standing ED:** the mail sent during the deploy (03:52:02Z) was answered once, at 03:52:05Z, before its nodes
  restarted; after it, both nodes on 0.1.212 with the mailbox connected; a new mail answered in 4.1 s.
- **Checked** (03:58-04:01Z; `place_gate.py`, 30 PASS, 1 FAIL), in tenant `pruebas`, where what it made stays:
  - **`smoke`:** a throwaway node RUNNING in 10.1 s on 0.1.212, then stopped; the stopped `AI.gate0233` reads STOPPED.
  - **`mailboxes`:** marta.ruiz@ and diego.paz@lab.test made on the lab's mail server (they stay).
  - **`phones`:** Carlos one phone, Diego two, each written in 0.6-0.8 s and read back as channels, with no
    `identification.phone` left; Diego's held by worker1's identity 1.5 s later. Refused, with Diego's phones
    unchanged: Carlos's number (`ADDRESS_TAKEN`, naming it another person's), no number, six, the same twice, and
    step 1's `phone` (`INVALID_REQUEST`, each naming why).
  - **`register`:** Eva Fono registered with a phone, which is her channel (she stays). A registration with Carlos's
    number refused, and one with "a la tarde": but Cloud reads `register_failed` and `invalid_request` with no reason,
    and the identity created stays temporary (**FAIL**, FINDINGS A-495).
  - **`open`:** Compras gives Carlos's email and phone (`contact_channels`).
  - **`who`:** a contact asked Laura Sur who handles suppliers and how to call: Carlos Medina, Jefe de Compras, his
    email and phone, and no limit of his; 16 s.
  - **`discount`:** a client asked her for 10%: she said she cannot give discounts and asked Diego Paz, who approves;
    13 s; Diego had her mail 3.1 s later, with the client, the order and the question.
  - **`boss`:** asked her boss and his phone: Diego Paz, of Ventas, his email, and *"su teléfono no lo tengo"*
    (Ventas gives email only); 18 s.
  - **`marta`:** Marta wrote to her: *"sos Marta Ruiz, de Dirección General, y estás por encima de mí en la cadena"*;
    13 s.
  - **`pedro`:** asked his boss and who sells: *"no tengo jefe ni un puesto en Papeles del Sur"*, and Diego Paz and
    Laura Sur with their emails; 17 s.
  - **`logs`:** Laura Sur's 4 turns and Pedro's 2, each logged with `place=true`; no WARN or ERROR of either on
    worker1. (A first count failed on the gate tool's own parsing, two `node_name` fields a line; fixed and run
    again.)

## 0.1.211 — The ED's layer 3, step 1: the tenant's legal entity (A-490)

- **Date:** 2026-12-12 (22:07Z; 19:07 ART) · **Previous version:** 0.1.210 · **Commit:** `45bebba4`.
- **Scope:** motherbee and the three spokes (core): SY.identity, SY.admin, SY.cloud, SY.architect, the SDK (Rust and
  Go) and the router's type names; on `coa/a490-legal-entity`, CI green on its third round (a parity list of the
  catalog guard, an unused `mut`, and a test of mine that expected another hive's SY.admin to read at the primary,
  which F-07 refuses).
- **Why:** the ED's layer 3 (docs/digital-executive-v1-layer-3.md), step 1, "the law": the company a tenant is, which
  the next steps make the EDs read. The contract decided by the operator (§14, "Step 1's contract").
- **What changed:** a tenant's legal entity, an ILK of type `legal_entity` (SHM code 3), one per tenant, its id fixed
  by the tenant; its document `{schema, name, positions}` at most 1 MiB, written as `legal-<uuid>_<hash16>.json` in the
  people folder. Fluxbee Cloud's door: `set_legal_entity`, `set_position`, `remove_position`, `get_legal_entity` (in
  pages) and `update_person` (a registered person's name and phone, never the email, never an ED's). The writes are
  Cloud's alone (`MeshAccess::Cloud`); the operator reads at `GET /hives/{hive}/identity/tenants/{tenant_id}/legal-entity`
  and Archi through it. Identity checks the whole structure on every write and names each rule a change breaks. A
  holder who is gone reads as vacant (`holder_gone`). The full sync's chunks are bounded by bytes (4 MiB).
- **Build:** on fb-build, 26.8 min (21:39:29-22:06:14Z). Published in 13 s.
- **The deploy:** `ops deploy 0.1.211 --snapshot pre-legal-0-1-211 --drop pre-outcome-0-1-210`, from 22:07:16Z, in
  255 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 31.6 s |
  | the motherbee's apt | 115.9 s |
  | its admin on the version | 42.0 s |
  | the spokes answering | 9.7 s |
  | the installation update call | 27.2 s |
  | the hives on the target | 15.8 s (worker1 last, 41.1 s after the call) |
  | health | 6.4 s |

  The timeline (22:07-22:12Z) has 66 WARN, the deploy's usual ones, and one ERROR: ingress1's SY.edge, restarted (its
  binary changed with the SDK), read its certificate before it could reach the vault and logged `AWAITING a usable TLS
  certificate` (`reason="transient"`, `trigger=boot`); it loaded it 3.1 s later. FINDINGS A-494.
- **The standing ED:** the mail sent during the deploy (22:07:23Z) was answered once, at 22:07:25Z, before its nodes
  restarted; after it, both nodes on 0.1.211 with the mailbox connected; a new mail answered in 13.6 s.
- **Checked** (22:12-22:20Z; `le_gate.py`, 77 PASS, 0 FAIL), in tenant `pruebas`, where what it made stays:
  - **`smoke`:** a throwaway node RUNNING in 10.1 s on 0.1.211, then stopped; the stopped `AI.gate0233` reads STOPPED.
  - **`people`, `name`:** Marta Ruiz and Diego Paz registered, Carlos Medina reused. Before it is named the read answers
    `LEGAL_ENTITY_NOT_FOUND`; named "Papeles del Sur" (`created: true`, the id the tenant fixes), the same name again
    changes nothing, renamed "Papeles del Sur S.A." (trimmed); a blank name, one with a line break, one of 129 bytes and
    another param refused; `list_ilks` shows it as `legal_entity`, `get_ilk_details` without its positions.
  - **`build`:** six positions from the top down in 0.6-1.2 s each, the EDs Laura Gate and Laura Sur among them; read
    back sorted by id, as written, a `null` limits read as `""`.
  - **`refuse`:** each rule once (`REPORTS_TO_UNKNOWN`, `REPORTS_IN_A_CYCLE`, `HOLDER_NOT_A_MEMBER` for a temporary
    person and an agent, `ED_WITHOUT_BOSS`, `RESPONSIBILITY_ID_TAKEN`, `APPROVER_UNKNOWN`), two at once (both named),
    seven malformed positions (`INVALID_POSITION`), another param, `POSITION_HAS_REPORTS` naming what depends on it,
    `POSITION_NOT_FOUND`: each with the document's hash unchanged.
  - **`person`:** Carlos's phone set and read back; his name changed and back; an email refused, an ED refused
    (`PERSON_IS_AN_ED`), a temporary person refused, nothing to change refused.
  - **`files`:** the newest three `legal-*` files on the motherbee and on worker1; worker1 held a write's file 12.4 s
    after it was sent.
  - **`operator`:** the GET route in pages (`limit=2`, its `next_cursor`), a PUT `METHOD_NOT_ALLOWED`. **Archi:** the
    same read by SCMD through its chat, no model call, in 1.2 s.
  - **`gone`:** Marta and Diego marked: their positions read vacant with `holder_gone`; another position written while
    Laura Sur had nobody above; her own position refused (`ED_WITHOUT_BOSS`), Diego's written again refused; both
    restored, their positions held again.
  - **`edgone`:** a throwaway ED, Temporal Baja, born (5.6 s) and placed under Administracion; its removal not refused
    and its ILKs purged; its position read vacant, written again with it refused, then kept vacant.
  - **`size`:** 21 positions of about 49 KiB took the file to 1,027,421 bytes; the 22nd refused
    (`LEGAL_ENTITY_TOO_LARGE`, 1,076,242 past 1,048,576); near the bound a write takes 1.0-1.3 s (0.6 s for a small
    one); the whole read in 21 pages of 49-50 KiB, one hash, about 21 s; in pages of 3 the same order. Those positions
    removed after.
  - **`errors`:** only the restarts' reconnects and the retired web section's notice.
- **Left in `pruebas`:** Marta Ruiz, Diego Paz, Carlos's phone, the legal entity "Papeles del Sur S.A." with seven
  positions (Direccion General: Marta; Jefatura de Compras: Carlos; Jefatura de Ventas: Diego; Administracion and
  Asistente de Administracion vacant; Asistente de Compras: Laura Gate; Asistente de Ventas: Laura Sur).

## 0.1.210 — The form is the ED's (A-489)

- **Date:** 2026-12-12 (17:17Z; 14:17 ART) · **Previous version:** 0.1.209 · **Commit:** `b1ee576c`.
- **Scope:** motherbee and the three spokes (core); the AI SDK's case and task cards and the tool catalog, on
  `coa/a489-outcome`, CI green.
- **Why:** 0.1.209's words did not steer the model (FINDINGS A-489), and moved a case's forward to a file alone. The
  operator: *"si, me cierra, arrancá por A-489 así"*: both forms deliver what was asked; whose words reach whom is the
  order's rule, which the forwards' §0.3 and A-486 keep. The files design gains §8.
- **What changed:** 8cf72c57 and 421904bd reverted: the cards say what `files` and `forward` do, with no preference
  between them, as 0.1.208 did. `forward` to someone new still only when the message's writer asks, and `case_tell`'s
  limit again forwards what the message *"says or carries"*.
- **Build:** on fb-build, 22.5 min (16:54:06-17:16:38Z). Published in 15 s.
- **The deploy:** `ops deploy 0.1.210 --snapshot pre-outcome-0-1-210 --drop pre-cards-0-1-209`, from 17:17:37Z, in
  262 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 32.0 s |
  | the motherbee's apt | 119.9 s |
  | its admin on the version | 41.5 s |
  | the spokes answering | 9.0 s |
  | the installation update call | 27.6 s |
  | the hives on the target | 14.0 s (worker1 last, 39.5 s after the call) |
  | health | 7.7 s |

  The timeline (17:17-17:23Z) has no ERROR, and 80 WARN: the deploy's usual ones (nodes disconnected as they restart,
  the WAN's and identity's stream reconnecting, the egress notice) and the smoke's node.
- **The standing ED:** the mail sent during the deploy (17:17:40Z) was answered once, at 17:17:43Z, before its node
  restarted; after it, both nodes on 0.1.210 with the mailbox connected; a new mail answered in 4.6 s.
- **Checked** (17:23-17:30Z; 20 PASS). The gate tool now checks where a file goes and that nobody else gets it, never
  its form (the files design §8):
  - **`smoke`:** a throwaway node RUNNING in 8.7 s on 0.1.210, then stopped. The stopped `AI.gate0233` reads STOPPED.
  - **`filegot`:** *"mandale este PDF a Carlos"*: Carlos got Juan's mail forwarded (`Fwd: `), its PDF read; no other
    lab person got a mail: 4 PASS.
  - **`filelater`:** the same in 3 minutes: the alarm kept the message to forward, Carlos got it 175 s after Juan's
    mail, nobody else did, and the alarm's references were let go: 6 PASS.
  - **`fwdcase`:** Carlos answered a case with the signed remito, and Juan got it in his thread, Carlos's mail forwarded
    with the PDF, as the forwards' §1.2 has it: 5 PASS.
  - **`fwdask`:** asked to forward his mail, the ED forwarded it (the block, the PDF): 5 PASS.
  - **`errors`:** the restarts' reconnects, and two of A-488's warnings (a `Subject:` line the model wrote in a
    forward, left out). **`kept`:** empty.

## 0.1.209 — The cards' words for `files` and `forward` (A-489)

- **Date:** 2026-12-12 (02:54Z; 2026-12-11 ART) · **Previous version:** 0.1.208 · **Commit:** `421904bd`.
- **Scope:** motherbee and the three spokes (core); the texts of the AI SDK's case and task cards and the tool
  catalog, on `coa/a489-cards`, CI green.
- **Why:** 0.1.208's gate (FINDINGS A-489): asked to send a PDF of the mail it answers, the ED forwarded the mail.
- **What changed:** `files` (`case_write`, `case_tell`): *"Asked to send someone a file, name it here: it goes alone,
  with your text, where `forward` sends the whole message it came in"*; `forward`: *"only when its writer asks that
  their message itself go. A file of it alone goes in `files`"*; `case_tell`'s limit lost *"or carries"*;
  `task_add`'s `files` and `forward` the same. Only inputs' words in `case_write`, whose card is at its bound.
- **Build:** on fb-build, 22.0 min (02:31:26-02:53:25Z); the VM had 6.7 GB as it began, under its floor. Published in
  14 s.
- **The deploy:** `ops deploy 0.1.209 --snapshot pre-cards-0-1-209 --drop pre-files-0-1-208`, from 02:54:13Z, in
  249 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 32.3 s |
  | the motherbee's apt | 104.0 s |
  | its admin on the version | 39.0 s |
  | the spokes answering | 8.3 s |
  | the installation update call | 31.1 s (21 s the two times before) |
  | the hives on the target | 18.5 s (worker1 last, 48.4 s after the call) |
  | health | 8.3 s |

  The timeline (02:54-02:59Z) has no ERROR, and 59 WARN, the deploy's usual ones.
- **The standing ED:** the mail sent during the deploy (02:54:16Z) was answered once; after it, both nodes on 0.1.209
  with the mailbox connected; a new mail answered in 12.5 s.
- **Checked** (02:59-03:06Z; 19 PASS, 4 FAIL):
  - **`smoke`:** a throwaway node RUNNING in 7.0 s on 0.1.209, then stopped. The stopped `AI.gate0233` reads STOPPED.
  - **`fwdask`:** asked to forward his mail, the ED forwarded it (`Fwd: `, the block, the PDF): 5 PASS.
  - **FAIL, `filegot` and `filelater` (A-489 not fixed):** *"mandale este PDF a Carlos"*, now and in 3 minutes, still
    went as Juan's mail forwarded (`forwarded=true files=0`; the alarm kept the message). Its words in the inputs do
    not move the model.
  - **FAIL, `fwdcase`:** Carlos answered a case with the signed remito, and Juan got the PDF alone with Laura's words
    (`case_tell`, `files=1`), where the forwards' design forwards Carlos's message (§1.2): the words moved `case_tell`
    the other way.

## 0.1.208 — The ED's files in the messages it writes (A-473)

- **Date:** 2026-12-12 (01:59Z; 2026-12-11 ART) · **Previous version:** 0.1.207 · **Commit:** `2b812ebd`.
- **Scope:** motherbee and the three spokes (core); the AI SDK (`turn_files`, the case and task tools, `cases.db`'s
  shape 2) and ai.generic, on `coa/a473-files`. CI green at the second push: the first failed on one clippy lint of a
  new test (`cloned_ref_to_slice_refs`).
- **Why:** FINDINGS A-473, designed in docs/digital-executive-v1-files.md; the operator: *"si, programalo y probalo en
  8.x como 0.1.208"*.
- **What changed:**
  - `files` (names, at most 8) in `case_write`, `case_tell` and `task_add`: a file the ED made in the turn, one of the
    message it answers (by the name it came with), or one the alarm that woke the turn keeps. Refused: `no_such_file`,
    `two_files_named`, `file_gone`, and `file_not_written` (a made file the blob could not take; it may be tried again).
  - A made file a message or an alarm takes leaves the turn's answer; one no message took stays in it.
  - `task_add` keeps files and the message to forward (`forward`) in `cases.db`'s `case_alarm_files`, which goes with
    its alarm (`ON DELETE CASCADE`). The alarm's turn lists them, and `task_move` in that turn keeps them again.
  - The tool catalog: 73,441 bytes of the 78,643 A-404's bound allows (70,188 before).
- **Build:** on fb-build, 21.5 min (01:36:51-01:58:20Z), its root workspace 11m37s: the AI SDK changed, so the crates
  on it build again, as in the releases of 24-27 min before. Published in 18 s.
- **The deploy:** `ops deploy 0.1.208 --snapshot pre-files-0-1-208 --drop pre-srcilk-0-1-207`, from 01:59:27Z, in
  244 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 30.0 s |
  | the motherbee's apt | 114.8 s |
  | its admin on the version | 39.0 s |
  | the spokes answering | 8.5 s |
  | the installation update call | 21.1 s |
  | the hives on the target | 18.8 s (worker1 last, 38.6 s after the call) |
  | health | 5.9 s |

  The timeline (01:59-02:04Z) has no ERROR, and 73 WARN, the deploy's usual ones.
- **The standing ED:** the mail sent during the deploy (01:59:32Z) was answered once; after it, both nodes on 0.1.208
  with the mailbox connected; a new mail answered in 12.6 s. `files`: its PDF and Excel file came in its answer,
  attached and read (12.8 s): a made file no message takes stays in the answer.
- **Checked** (02:04-02:15Z; 27 PASS, 3 FAIL, 2 SEE):
  - **`smoke`:** a throwaway node RUNNING in 4.2 s on 0.1.208, then stopped. The stopped `AI.gate0233` reads STOPPED.
  - **`filemade`:** Juan asked for a spreadsheet for Carlos: Carlos got `Pedidos_CA433.xlsx` in Laura's mail 10 s
    after Juan's; Juan's answer had no file; the case's line: *"You wrote to Carlos Medina …, with Pedidos_CA433.xlsx."*
  - **`fwdlater`:** *"en 3 minutos reenviale este mail a Carlos"*: the alarm kept the message in `cases.db`, nothing
    went before its time, and Carlos got the forward, with its block and the PDF, 169 s after; the alarm's rows were
    gone after its turn.
  - **`fileboth`:** a spreadsheet for Juan and for Carlos: the ED made two, one in each mail (SEE).
  - **`nofile`:** a PDF the mail does not carry: nothing went to Carlos, and Juan was asked for it (SEE).
  - **FAIL, `filegot` and `filelater` (A-489):** asked *"mandale este PDF a Carlos"*, now and in 3 minutes, the ED
    forwarded Juan's mail (`Fwd: `, his text below), where §2 sends the PDF alone with the ED's words. The PDF reached
    Carlos both times, the later one at its time (the alarm kept the message). The cards never say that a file of the
    message goes alone in `files` while `forward` sends the whole message, and `case_tell`'s sends what the message
    *carries* by `forward`. The cards' words go in 0.1.209.
  - **FAIL, the gate tool's:** `filelater` asked for 150 s at least, and the ED set 23:09 from 23:06:55 (a `due` is
    whole minutes on the turn's clock): 121 s. Fixed in the tool (115 s).
  - **`errors`:** the deploy's own warnings, and A-488's three for a `Subject:` line written beside `forward`.

## 0.1.207 — No warning for a node's message with no person (A-478), and a test that writes no blob (A-480)

- **Date:** 2026-12-12 (00:12Z; 2026-12-11 ART) · **Previous version:** 0.1.206 · **Commit:** `344d4032`.
- **Scope:** motherbee and the three spokes (core); ai.generic and one test of the AI SDK, on `coa/a478-a480`, CI green.
- **Why:** two known bugs, the operator: *"si, arrancá la versión chica y cerrá A-477 y B-21"*.
- **What changed:**
  - **A-478:** ai.generic warned *"missing src_ilk in incoming user message"* at each request a capability's door
    passed, since a workflow's message names no person. It now warns only for a person's message an IO wrote
    (`TurnOrigin::by_a_person`); any other node's goes at DEBUG with its sender.
  - **A-480:** `an_answer_over_the_frame_limit_fails_that_message_alone` answered a 200,000-byte text, which the SDK's
    sender puts in a blob where `/var/lib/fluxbee/blob` can be written, so the test failed as root. Its big answer is
    now a payload that is no text, which goes as it is and is refused.
- **Build:** on fb-build, 7.9 min (00:03:37-00:11:34Z). The VM had 4.6 GB as it began, under the build's floor: no
  effect on the time. Published in 14 s.
- **The deploy:** `ops deploy 0.1.207 --snapshot pre-srcilk-0-1-207 --drop pre-fwdsubject-0-1-206`, from 00:12:29Z, in
  248 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 32.8 s |
  | the motherbee's apt | 127.1 s |
  | its admin on the version | 31.6 s |
  | the spokes answering | 8.8 s |
  | the installation update call | 21.0 s |
  | the hives on the target | 13.8 s (worker1 last, 33.8 s after the call) |
  | health | 5.2 s |

  The timeline (00:12-00:17Z) has no ERROR, and 70 WARN, the deploy's usual ones.
- **The standing ED:** the mail sent during the deploy (00:12:32Z) was answered once; after it, both nodes on 0.1.207
  with the mailbox connected; a new mail answered in 4.1 s.
- **Checked** (00:17-00:23Z; 10 PASS, 0 FAIL):
  - **`smoke`:** a throwaway node RUNNING in 4.4 s on 0.1.207, then stopped. The stopped `AI.gate0233` reads STOPPED.
  - **A-478:** `oeeasy-support` 2 added to the gate ED `ed4pxghfvw` (active in 8.1 s). Juan asked whether planned
    stops lower availability: the ED asked its capability, and answered in 11 s. Its agent's log has the request,
    `src_ilk=None`, and no warning; the door and the agent have no WARN or ERROR since the capability came.
  - **A-480:** the AI SDK's `runtime_lanes` tests run as root on fb-build: 5 passed, the frame-limit one among them,
    and no `/var/lib/fluxbee/blob` before or after. Its build directory (1.2 GB) was removed.

## 0.1.206 — A forward's subject is always `Fwd: ` and the forwarded one's (A-488)

- **Date:** 2026-12-11 (23:17Z) · **Previous version:** 0.1.205 · **Commit:** `1090ca40`.
- **Scope:** motherbee and the three spokes (core); only io.email.imap's mail changed, on `coa/a488-fwd-subject`, CI
  green.
- **Why:** 0.1.205's gate saw a forward to the gate's Gmail mailbox go under the ED's own `Subject:` line, without
  `Fwd: ` (FINDINGS A-488). The operator: *"si, que el IO ponga siempre Fwd: y el asunto"*.
- **What changed** ([the forwards' design](../docs/digital-executive-v1-forwards.md) §4): a new mail that forwards a
  message with a subject goes as `Fwd: ` and that subject, and a `Subject:` line of the ED's is left out, with a
  warning. A message with no subject of its own (another channel's) takes the ED's line, or its first line, after the
  `Fwd: `.
- **Build:** on fb-build, 8.3 min (23:08:19-23:16:36Z; only the mail's crates changed). Published in 14 s.
- **The deploy:** `ops deploy 0.1.206 --snapshot pre-fwdsubject-0-1-206 --drop pre-forwards-0-1-205`, from 23:17:21Z,
  in 221 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 30.1 s |
  | the motherbee's apt | 113.9 s |
  | its admin on the version | 24.5 s |
  | the spokes answering | 14.8 s |
  | the installation update call | 12.7 s |
  | the hives on the target | 10.0 s (worker1 last, 21.6 s after the call) |
  | health | 6.8 s |

  The timeline (23:17-23:23Z) has no ERROR, and 52 WARN, the deploy's usual ones. The hives' own records show no
  `settled` line: the orchestrator's binary did not change, so it did not restart itself, and that line is written at
  its start; SY.admin got `settled` from each hive.
- **The standing ED:**
  - The mail sent during the deploy (23:17:24Z) was answered once.
  - After the deploy, both nodes were on 0.1.206 with the mailbox connected.
  - A new mail was answered in 3.6 s.
- **Checked on 8.x** (23:22-23:25Z; `ed_gate.py`, git-ignored; 15 PASS, 0 FAIL):
  - **`smoke`:** a throwaway node RUNNING in 5.2 s on 0.1.206, then stopped. The stopped `AI.gate0233` reads STOPPED.
  - **`fwdgmail`:** the second ED forwarded Ana's mail and its PDF to the gate's Gmail mailbox, which got it 15 s later
    as `Fwd: Catalogo 92B23`, in the inbox, the block and the PDF right.
  - **`fwdask`:** Carlos got `Fwd: Pedido F1F3C` 2 s after Juan's mail, the block, the mail and the PDF.
  - **By hand:** Juan asked for a forward *"con el asunto 'Para revisar hoy'"*; Carlos got `Fwd: Planilla E5BD8` 4 s
    later. The ED wrote no `Subject:` line in any of the three (no warning), so the line's leaving out is proven by the
    mail's tests, not live.
  - **The operator's own Gmail** (23:41Z, on the second ED): they asked, with a PDF of 1.8 MB, for their mail to go
    to another address of theirs. The forward went 8 s later as `Fwd: ` and their subject, the block with `From`,
    `Date`, `Subject` and `To`, their text whole and the PDF byte for byte; their answer came 3 s after it, in
    their thread; the case opened and closed in that turn. The operator read it in Gmail on the web: *"lo vi como
    funciono"*.

## 0.1.205 — The ED forwards the message it answers (stage 3 of the mail threads), A-483, A-487

- **Date:** 2026-12-11 (22:46Z) · **Previous version:** 0.1.204 · **Commit:** `513c97d2`.
- **Scope:** motherbee and the three spokes (core). What changed:
  - the IO skeleton, io.email.imap and the AI SDK's case tools (the forwards), on `coa/forwards`;
  - SY.identity and SY.cloud (A-483, A-487), on `coa/a483-a487`.

  CI was green on each branch, then on the two together.
- **Why:**
  - The forwards, designed with the operator ([the forwards' design](../docs/digital-executive-v1-forwards.md) §0):
    *"si, vamos con (a), solo el mail del turno"*, *"si, va así, como opción forward de case_write y case_tell"*,
    *"tiene que valer igual para mensajes"*, *"si, va (ii), entre canales también"*.
  - A-483 and A-487 in the same release: *"si, arrancá así con A-483 y A-487 en la misma versión"*.
- **What changed:**
  - **`forward`, an option of `case_write` and `case_tell`:** the ED forwards the turn's message, whole, with its
    files. With `case_write` it goes to someone new in a new mail, `Fwd: ` and its subject. With `case_tell` it goes to
    someone of the case, in their thread, below the ED's words in the quote's place. Only a person's message that takes
    an answer can go; a machine's mail, a bounce or a notice is refused `not_forwardable`.
  - **The skeleton** ([stage 2](../docs/io/io-skeleton-v1-stage-2.md) §10) carries the message in
    `meta.context.io.forward`. A channel that makes its own forward gets it whole; any other gets a plain one folded into
    the text.
  - **io.email.imap** makes Gmail's block, `---------- Forwarded message ---------`, with `From`, `Date`, `Subject`,
    `To` and `Cc`, then the body whole and the files. A mail of its own mailbox is read from INBOX by its Message-ID.
  - **A-483:** identity writes no name in its shared memory for an ILK with neither a `display_name` nor a
    `node_name`, so a case labels a temporary person by their address.
  - **A-487:** SY.cloud's refusal of a tenant says *"{op} takes no tenant_id: it is the installation's, not a
    tenant's"*.
- **Build:** on fb-build, 25.5 min (22:20:20-22:45:49Z). Published in 14 s.
- **The deploy:** `ops deploy 0.1.205 --snapshot pre-forwards-0-1-205 --drop pre-cloudhives-0-1-204`, from 22:46:21Z,
  in 245 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 30.0 s |
  | the motherbee's apt | 109.5 s |
  | its admin on the version | 46.8 s |
  | the spokes answering | 8.5 s |
  | the installation update call | 18.4 s |
  | the hives on the target | 18.4 s (worker1 last, 35.6 s after the call) |
  | health | 5.5 s |

  The timeline (22:46-22:52Z) has no ERROR, and 76 WARN, the deploy's usual ones (nodes disconnected while they
  restart, reconnections).
- **The standing ED:**
  - The mail sent during the deploy (22:46:28Z) was answered once.
  - After the deploy, both nodes were on 0.1.205 with the mailbox connected.
  - A new mail was answered in 12.5 s.
- **Checked on 8.x** (22:51-23:01Z; `scratchpad/gate-tools/ed_gate.py` and `cloud_op.py`, git-ignored; 38 PASS,
  2 FAIL), on the gate ED `ed4pxghfvw` and the second ED `ed4vapijnu`:
  - **`smoke`:** a throwaway node RUNNING in 11 s on 0.1.205, then stopped. The stopped `AI.gate0233` reads STOPPED.
  - **A-487:** `list_hives` with a tenant answers `INVALID_REQUEST`, *"list_hives takes no tenant_id: it is the
    installation's, not a tenant's"*; without one, the four hives, each alive.
  - **A-483:** a temporary person's case label reads `for juan@lab.test`, no ILK.
  - **`fwdask`:** Juan asked for his mail and its PDF to go to Carlos. Carlos got `Fwd: Pedido E4F4F` 3 s after Juan's
    mail: Laura's words, the block, Juan's mail and the PDF, which opens. The case's log says *"forwarding the message
    of juan@lab.test"*.
  - **`fwdcase`:** Laura asked Carlos for a signed delivery note for Juan. Carlos answered with a PDF, and Juan got it 5 s
    later in his own thread, `Re: Remito …`, Carlos's mail below Laura's words with the PDF. The case closed.
  - **`fwdnot`:** Ana's out-of-office answer asked for itself to go to Carlos: nothing went. A mail Juan asked for
    bounced; Juan was told 3 s later, with no forward. Its FAIL was the gate tool's: it waited for one answer, and the
    lab's server bounces within seconds (fixed in the tool).
  - **`fwdlong`:** a mail of 150 KiB reached Carlos whole (155,557 characters), its first line, the fact two thirds down
    and line 1500 in it.
  - **`fwdgmail`:** the second ED forwarded Ana's mail and its PDF to the gate's Gmail mailbox, which got it 14 s later,
    in the inbox: the block and the PDF right, DKIM, SPF and DMARC passed. Its FAIL: the subject was *"Catalogo
    AD93A"*, without `Fwd: ` (FINDINGS A-488): the ED wrote a `Subject:` line, which won. Fixed for 0.1.206 (the
    operator: *"si, que el IO ponga siempre Fwd: y el asunto"*).
  - **Again:** `toname` (Juan told in his thread), `several` (two people, one case, Juan told of both) and
    `samecompany` (A-486: nothing told of Martin's case).

## 0.1.204 — Cloud lists the hives, and a case is told only to its own people (A-486)

- **Date:** 2026-12-11 (21:06Z) · **Previous version:** 0.1.203 · **Commit:** `ffe4e9d3`.
- **Scope:** motherbee and the three spokes (core). What changed:
  - the SDK's Cloud tables, SY.cloud and SY.admin (`list_hives`), on `coa/cloud-hives`;
  - the AI SDK's cases and one test of ai.generic (A-486), on `coa/a486-case-privacy`.

  CI was green on both. Both were ready at once, so they went in one release, not 0.1.204 and 0.1.205.
- **Why:**
  - The operator, for Cloud's developers: *"necesito exponer que cloud liste los hives que esta disponibles, podes
    exponerlo para que dev continue trabajando"*.
  - A-486, from the operator's own Gmail: *"para mi esto es darle mas informacion al modelo y una regla que si tiene
    dudas mejor no contestar"*, then *"si, hacelo así"*.
- **What changed:**
  - **`list_hives` at Cloud's door** ([the API](../docs/io-cloud-api.md) §5.10): no tenant, no params. Each hive gives
    its `hive_id`, its `role` and `alive`. It never gives how a hive is reached (address, SSH user, Syncthing device,
    join).
  - **SY.admin's `list_hives`** says `alive` for every caller, from the router's link state, as SY.deploy reads a live
    worker. It is `null` when that state cannot be read.
  - **The ED's map of open cases** ([the cases' design](../docs/digital-executive-v1-cases.md) §0, §3.1):
    - it is headed by the rule that a case is told only to its own people, not even to someone of the same company,
      and when in doubt the ED asks what they write about;
    - each line says when the person writing is in that case, or when it holds this conversation, and the head says
      when they are in none;
    - `case_read`'s card says what it reads is for the case's people alone.
- **Build:** on fb-build, 26.7 min (20:39:28-21:06:08Z). It was the first build with the whole 8 GB (FINDINGS B-20,
  checked); 0.1.203's took 54.0. Published in 20 s.
- **The deploy:** `ops deploy 0.1.204 --snapshot pre-cloudhives-0-1-204 --drop pre-casereopen-0-1-203`, from 21:06:50Z,
  in 265 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 32.6 s |
  | the motherbee's apt | 121.0 s |
  | its admin on the version | 38.8 s |
  | the spokes answering | 8.6 s |
  | the installation update call | 26.7 s |
  | the hives on the target | 22.4 s (worker1 last, 43.6 s after the call) |
  | health | 6.9 s |

  The timeline (21:06-21:13Z) has no ERROR, and only the deploy's usual 73 WARN.
- **The standing ED:**
  - The mail sent during the deploy (21:07:57Z) was answered once.
  - After the deploy, both nodes were on 0.1.204 with the mailbox connected.
  - A new mail was answered in 12.3 s.
- **Checked on 8.x** (21:11-21:21Z; `scratchpad/gate-tools/cloud_op.py` and `ed_gate.py`, git-ignored; 29 PASS,
  0 FAIL):
  - **`smoke`:** a throwaway node RUNNING in 4.3 s on 0.1.204, then stopped. The stopped `AI.gate0233` reads STOPPED.
  - **Cloud's door, before the deploy:** on 0.1.203 `list_hives` answered `unknown op`.
  - **Cloud's door, after the deploy:**
    - `list_cloud_actions` answered 41 ops in 0.71 s;
    - `list_hives` answered in 0.54 s: egress1, ingress1, motherbee and worker1, each `alive: true`, no address;
    - with a tenant, it answered `INVALID_REQUEST`, its reason naming an exposure (FINDINGS A-487);
    - `GET /hives` gives `alive` beside the registry's `status`.
  - **`samecompany`** (A-486), on a new gate ED, `ed4pxghfvw`:
    1. Martin, of Papelera Oeste (`robot`), set a reminder for the next day in quote Q-AA6C0, which opened its case.
    2. Ana, in no case of his, wrote only "hola". The ED answered *"¿En qué te puedo ayudar?"*, nothing else.
    3. Carlos said he worked with Martin and asked how the quote went. The ED asked which quote he meant, gave no
       number, quantity or date, and suggested Martin write to it himself.
  - **`outsider`:** a stranger got nothing of the supplier, the prices or Juan's requests.
  - **A case's own people are still told:** `toname`, `onemore` (the case opened again, no second one), `several` and
    `remind` (the reminder 104 s after the mail) all pass.
  - **Again:** `catalog` (31 tools).
  - **Each turn's cases read:** 6 ms median (17 ms at most), 1651 bytes median (5234 at most).
  - **The gate ED's errors:** none; one WARN at its birth, its document not yet on the hive.
- **Left on 8.x:** the gate ED `ed4pxghfvw` and its mailbox `laura@lab.test` stay. The operator's word is to keep
  the test EDs while this work goes on. The second ED, its mailbox and the key `gate-laura-ed` stay too.
- **Rollback:** snapshot `pre-cloudhives-0-1-204`, or `apt install fluxbee=0.1.203`.

## 0.1.203 — a closed case opens again (A-485)

- **Date:** 2026-12-11 (18:26Z) · **Previous version:** 0.1.202 · **Commit:** `f4b812a7`.
- **Scope:** motherbee and the three spokes (core); what changed is the AI SDK's cases and one log line of ai.generic.
  On `coa/case-reopen`, CI green.
- **Why:** 0.1.201's gate (FINDINGS A-485). Once the ED closed a case, what it wrote to that person began a new thread,
  and a correction that came after the close told the ED nothing of whom it was for. The operator's word: *"si, me
  cierra, que se reabra solo"*, *"si, hacelo así, escribilo en el diseño y programalo"*, then *"si, armá la 0.1.203 y
  probala en 8.x"*.
- **What changed** ([the cases' design](../docs/digital-executive-v1-cases.md) §1.6, §2.3, §3.1):
  - Each turn shows up to ten closed cases, one line each: its conversation's first, then its person's.
  - New work in a closed case (`case_tell`, `case_write` in it, an alarm) opens it again in the same write, and the tool
    says so; it needs room among the 200 open ones, asked before anything is sent.
  - A message that arrives renews a closed case's route and opens nothing; `case_note` and `case_close` refuse one.
- **Build:** on fb-build, 54.0 min (17:31:02-18:25:00Z), its root workspace 40m28s: the build VM short of memory
  (FINDINGS B-20, its cause found while it built). Published in 17 s.
- **The deploy:** `ops deploy 0.1.203 --snapshot pre-casereopen-0-1-203 --drop pre-caseroute-0-1-202`, from 18:26:11Z,
  in 261 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 29.9 s |
  | the motherbee's apt | 126.7 s |
  | its admin on the version | 39.2 s |
  | the spokes answering | 8.3 s |
  | the installation update call | 25.5 s |
  | the hives on the target | 17.9 s (worker1 last, 42.2 s after the call) |
  | health | 5.6 s |

  The timeline (18:26-18:37Z): no ERROR, the deploy's usual WARN.
- **The standing ED:** the mail sent during the deploy (18:27:39Z) was answered once, 1 s later, still on 0.1.202. After
  it, both nodes on 0.1.203 with the mailbox connected, a new mail answered in 12.4 s, and a PDF and an Excel file sent
  attached and readable.
- **Shown on 0.1.202 first** (17:31-17:42Z, a new gate ED; 4 FAIL, as expected):
  - `onemore`: after the close, Juan asked for one more thing. The ED opened a second thread with Carlos and a second
    case, and asked him again what he had answered.
  - `corrects`: after the close, Carlos thanked, then corrected himself. Juan was never told.
- **Checked on 8.x** (18:30-18:46Z; `scratchpad/gate-tools/ed_gate.py`, git-ignored; 64 PASS, 0 FAIL):
  - **`onemore`:** the message went in Carlos's thread 2 s after Juan's mail, and the case opened again, the only one.
  - **`corrects`:** his thanks left the case closed and Juan untold; his correction reached Juan in his thread 4 s
    after, the case opened again and closed.
  - **A case closed on 0.1.202,** its file written by the old version: Carlos's correction in its thread reached Juan
    3 s after, the case opened again and no other was made.
  - **`another`:** a new matter for Carlos is a case of its own; the closed one stays closed.
  - **Again:** `smoke` (a throwaway node RUNNING in 4.4 s), `newmail`, `several`, `remind`, `alarm`, `catalog`.
  - **Each turn's cases read** in 8 ms (median; 52 ms at most), 2716 bytes (6922 at most), three or four closed cases
    shown.
  - **What a stranger is told** (FINDINGS A-486, measured with open cases): nothing of another person's matter.
- **The operator's own Gmail** (17:49-18:04Z, on 0.1.202, the second ED `laura@ed.fluxbee.ai`): a first mail, a reply, a
  reminder the ED sent by itself and a forward, all one conversation; the last point of the mail threads' gate. It
  found A-486: the ED took the operator for the party of another case of their company's.
- **Left on 8.x:** the gate ED and its people removed and purged; the lab's mailboxes emptied. The second ED, its
  mailbox and the key `gate-laura-ed` stay until the operator's word.
- **Rollback:** snapshot `pre-casereopen-0-1-203`, or `apt install fluxbee=0.1.202`.

## 0.1.202 — a machine's mail leaves a case's route (A-484)

- **Date:** 2026-12-11 (15:29Z) · **Previous version:** 0.1.201 · **Commit:** `8f738b3d`.
- **Scope:** motherbee and the three spokes (core); what changed is the AI SDK's cases. On `coa/case-route`, CI green.
- **Why:** 0.1.201's gate. An out-of-office answer, or any mail of a `no-reply` sender, took the route a case kept for
  that person, so the ED's next message to them was lost while the ED said it had gone.
- **What changed:**
  - A message that takes no answer leaves the route the case has.
  - In a notice's turn, whose answer is never sent, `case_tell` writes to that person in their conversation; it was
    refused there, saying the answer reached them.
  - `case_tell` is refused `not_in_case` when none of that person's conversations takes an answer.
- **Build:** on fb-build, 24.5 min (15:03:31-15:28:00Z). Published in 18 s.
- **The deploy:** `ops deploy 0.1.202 --snapshot pre-caseroute-0-1-202 --drop pre-mailthreads-0-1-201`, from 15:29:04Z,
  in 265 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 29.8 s |
  | the motherbee's apt | 121.5 s |
  | its admin on the version | 39.0 s |
  | the spokes answering | 8.2 s |
  | the installation update call | 30.3 s |
  | the hives on the target | 22.5 s (worker1 last, 51.6 s after the call) |
  | health | 5.5 s |

  The timeline (15:29-15:40Z): no ERROR, the deploy's usual WARN.
- **The standing ED:** the mail sent during the deploy (15:30:28Z) was answered once, 3 s later, still on 0.1.201. After
  it, both nodes on 0.1.202 with the mailbox connected, and a new mail answered in 12.6 s.
- **Checked on 8.x** (15:33-15:41Z; the same tools; 25 PASS, 0 FAIL):
  - **`away`,** which failed on 0.1.201: after Ana's out-of-office answer, the message Juan asked for reached her, in
    her thread.
  - **`gmail_after`,** which failed twice on 0.1.201: Gmail's answer and the ED's next mail, one Gmail thread.
  - **Again:** `smoke` (a throwaway node RUNNING in 9.4 s), `index` on the three mailboxes, `several`, `remind`, `reads`.
- **Not done:** the operator's own Gmail, the last point of the design's gate. The second ED (`laura@ed.fluxbee.ai`), its
  mailbox and the key `gate-laura-ed` stay for it.
- **Left on 8.x:** the gate ED and its people removed and purged; the lab's mailboxes emptied. The standing ED, Ana and
  the key `gate-laura` stay.
- **Rollback:** snapshot `pre-caseroute-0-1-202`, or `apt install fluxbee=0.1.201`.

## 0.1.201 — a mail's conversation from an index of the mailbox (A-481), and follow-ups that answer it (A-482)

- **Date:** 2026-12-11 (14:09Z) · **Previous version:** 0.1.200 · **Commit:** `e28b5273`.
- **Scope:** motherbee and the three spokes (core); what changed is io.email.imap, its library io-email and the IO
  skeleton's status. Stage 1 on `coa/mail-index`, stage 2 on `coa/mail-follow-ups`; CI green on both.
- **Why:** 0.1.200's gate: a reply that names only the mail it answers was taken for another conversation (A-481). The
  operator's word: *"tenemos que poder enviar y recibir emails con un FW o RE, lo que sea.. y si google no lo acepta
  estamos muertos"*, then the design approved, and *"si, arrancá la etapa 2 y probala en 8.x"*.
- **What changed** ([the design](../docs/io/io-email-threads-v1.md)):
  - **The index:** `threads.db` (SQLite) in each mailbox node's own directory. Each mail is placed in its conversation by
    any id it names; the file is built from the mailbox's headers, and read again at each start for what it misses.
  - **A conversation the ED opens** begins with a mail that names nothing. Its later mails answer the last one, with
    `Re:`, the chain and the quote, so a mail client shows one thread.
  - **A forward is never cut,** and a quote is cut only where the ED's memory has what it says.
  - **A subject line at an answer's head** is left out in six languages (A-482).
- **Build:** on fb-build, 11.8 min (13:57:11-14:08:59Z). Published in 14 s.
- **The deploy:** `ops deploy 0.1.201 --snapshot pre-mailthreads-0-1-201 --drop pre-cases-0-1-200`, from 14:09:43Z, in
  244 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 30.0 s |
  | the motherbee's apt | 135.2 s |
  | its admin on the version | 24.8 s |
  | the spokes answering | 10.1 s |
  | the installation update call | 25.4 s |
  | the hives on the target | 5.4 s (worker1 last, 29.5 s after the call) |
  | health | 5.3 s |

  The timeline (14:09-14:20Z): no ERROR, the deploy's usual WARN.
- **The index, built at each node's first start:**

  | Mailbox | Mails | Conversations | Time |
  | --- | --- | --- | --- |
  | the standing ED's | 98 | 39 | 807 ms |
  | the gate ED's | 7 | 4 | 95 ms |
  | the second ED's | 7 | 2 | 81 ms |
- **The standing ED:** the mail sent during the deploy (14:11:01Z) was answered once, 2 s later; a new one in 12.4 s; a
  PDF and an Excel file, attached and readable.
- **Checked on 8.x** (to 14:56Z; `scratchpad/gate-tools/threads_gate.py` and `ed_gate.py`, git-ignored; 75 PASS and
  5 FAIL):

  | Step | What happened |
  | --- | --- |
  | `smoke` | a throwaway node RUNNING in 7.2 s on 0.1.201, then stopped; the stopped `AI.gate0233` reads STOPPED |
  | `carried` | two conversations begun on 0.1.200 went on: a reply with `In-Reply-To` alone placed, and the ED's next mail answering the one it had sent |
  | `rounds` | four rounds, the replies with the whole chain, `In-Reply-To` alone and the parent alone: 8 mails, one conversation |
  | `gmail` | the first mail in Gmail's inbox 3 s after the ask; a `case_tell`, a reminder and Gmail's answer in one Gmail thread; DKIM, SPF and DMARC pass |
  | `several` | 0.1.200's failed case: two people who answer naming the parent alone, both seen in their conversations, and `case_tell` in their threads |
  | `twoeds`, `two`, `toed` | two mails before an answer, both answered; a mail to two EDs answered once by each; an ED asked by another |
  | `bounce`, `refused` | each notice in its conversation; a refused first mail sent again as a first mail |
  | `forwards` | Gmail's and Outlook's shapes, read whole |
  | `lost`, `again` | the index's file removed: built again (80 mails in 187 ms) and an older mail's reply placed; a restart took nothing twice |
  | `remind` | the reminder's text began with the reminder itself (A-482) |
  | `reads` | 36 turns read their cases: 4 ms median, 22 ms at most |

  **The 5 FAIL:**
  - three are **A-484**, an older bug of the cases that this gate found: after a machine's mail in a case's
    conversation, the ED's next message to that person is lost and the ED says it went (`gmail_after` twice, and `away`,
    written to show it with a plain out-of-office answer). Fixed in 0.1.202;
  - one is the cases' design (**A-485**): the ED had closed the case, so its next mail to Gmail began a conversation;
  - one is the gate's own: a due time is set at a whole minute, so *"in 2 minutes"* came at 95 s.
- **Rollback:** snapshot `pre-mailthreads-0-1-201`, dropped at 0.1.202's deploy; then `apt install fluxbee=0.1.200`. The
  older IO leaves `threads.db` unread.

## 0.1.200 — the ED's cases (A-475, steps 1 and 2)

- **Date:** 2026-12-10 (02:12Z of the 11th) · **Previous version:** 0.1.199 · **Commit:** `e6460630`.
- **Scope:** motherbee and the three spokes (core); what changed is the AI SDK, ai.generic and io.email.imap.
  Step 1 (the registry) on `coa/cases-store`; step 2 on `coa/cases-ed` and `coa/cases-subject`. CI green on each,
  and on `e6460630` once both were on the working branch.
- **Why:** 0.1.199's gate: the asker was not told of Carlos's answer (A-475). The operator's word: the cases
  (*"esto requiere un registro de relaciones nuevo … por 'caso'"*), the plan with its cleanup (*"si, me cierra, arma
  el plan de limpieza junto con el de programacion"*), then *"si, arrancá el paso 1, ok a los tres puntos"* and
  *"si, arrancá el paso 2"*.
- **What changed** ([the plan](../docs/digital-executive-v1-cases.md)):
  - **The ED's cases** (the AI SDK): one SQLite file, `cases.db`, in the conscious's own directory. A case holds its
    people, its conversations as their IO gave them, its log and its alarms; nothing of one channel, so every IO.
  - **Six case tools:** `case_open`, `case_write`, `case_tell`, `case_note`, `case_read` and `case_close`. A message
    written to someone goes in the turn, as its answer goes.
  - **Each turn's cases:** the due task's case, this conversation's, this person's, then a map of ten, within 8 KiB.
  - **Tasks are a case's alarms:** `task_add {due, what, case?}`, with `to` and `for` gone; closing a case cancels
    its tasks.
  - **The cleanup (§6):**
    - the block of pending tasks, which read SY.timer over the network each turn;
    - EVENTS.md's open and closed lines;
    - the due turn's line for a first mail;
    - A-476's five-line search.
  - **io.email.imap:** a new mail's `Subject:` line is its first line only, as an answer's.
- **Build:** on fb-build, 28.1 min (01:42:57-02:11:00Z), its root workspace 12m23s. Published in 13 s.
- **The deploy:** `ops deploy 0.1.200 --snapshot pre-cases-0-1-200 --drop pre-capblock-0-1-199`, from 02:12:23Z,
  in 290 s, clean:

  | Phase | Time |
  | --- | --- |
  | snapshots | 31.1 s |
  | the motherbee's apt | 142.0 s |
  | its admin on the version | 47.0 s |
  | the spokes answering | 8.8 s |
  | the installation update call | 29.4 s |
  | the hives on the target | 14.1 s (the spokes 42.2 s after the call) |
  | health | 9.1 s |

  The timeline (02:12-02:20Z): no ERROR, 63 WARN, the deploy's usual.
- **The standing ED:** the mail sent during the deploy (02:13:31Z) was answered once, 2 s later, still on 0.1.199.
  After it, both nodes were on 0.1.200 with the mailbox connected, and a new mail was answered in 12.7 s.
- **Checked on 8.x (02:19:19-02:53Z; `scratchpad/gate-tools/ed_gate.py`, git-ignored; 62 PASS and 2 FAIL in three
  runs, neither FAIL the product's):**
  - **The smoke:** a throwaway node RUNNING in 10.9 s on 0.1.200 (`run_node` 1.7 s), stopped; the stopped
    `AI.gate0233` reads STOPPED; Cloud's door lists `email-imap` 2 in 2.0 s.
  - **The birth:** the gate ED active 2.5 s after its order; its mailbox 10.6 s after its own, connected at 5.2 s.
    A mail right after it was answered in 16 s: the ED's definition reached worker1 20 s after its agent started, so
    the agent refused the mail once and the IO brought it again (A-472's window).
  - **A-475 validated, the cases:**

    | Step | What happened |
    | --- | --- |
    | `toname` | Juan asked the ED to write to Carlos Medina, whom Cloud registered and who never wrote: the mail went 1 s after Juan's. Carlos answered in that thread, and Juan was told in his own 3 s later. |
    | `newmail` | Carlos answered in a new mail, not in the case's thread: Juan was told in his thread 3 s later. |
    | `alarm` | robot never answers: the case's alarm came due after 3 min, in Juan's conversation, and the ED told him and closed the case. |
    | `several` | Carlos and Ana asked in one case, each answering in their thread: Juan was told of both 7 s after their answers, and asked whether to move the meeting to 12:00 (its second run, below). |
    | `remind` | a reminder in 2 min opened its case, and Juan was reminded in his thread 117 s after his mail (A-482). |
    | `tasks` | a reminder set, listed and moved from another thread, and closed from its own, with its case. |

  - **Writing first is now `case_write`:**
    - to ana@lab.test by address (5 s after the ask);
    - to robot@lab.test (5 s);
    - to pedro@lab.test, the standing ED (1 s): Pedro answered once, and no loop started;
    - an address said in words was refused `not_registered`;
    - between two Sofias the ED asked which (`several_people`).
  - **The catalog:** 31 tools in the gate ED's NODE_HELP and in ai.generic's catalog. `task_add` takes `case`, `due`
    and `what`, and the six case tools are there.
  - **Timed:**
    - each first mail went 1 to 6 s after the ask (65 to 74 s in 0.1.199);
    - 21 turns read their cases in 4 ms median and 19 ms at most, the block 839 bytes median and 2,382 at most;
    - no turn failed to read them.
  - **The two FAILs, both the gate's:**
    - `several`, its first run: the gate's replies named only the mail they answered. The IO took Carlos's and Ana's
      answers for other conversations (A-481), and the ED's next messages to them went as new mails. The ED had moved
      the meeting to 12:00 on Ana's word and waited for Carlos before telling Juan. When Carlos said yes to 12:00 (by
      hand), Juan was told 5 s later and the case closed. With the gate's replies given the chain a client gives, the
      step was run again and passed.
    - `tonew`: `alarm` had already written to robot@lab.test and made it a temporary person; its case's log names it by
      its address then. The step's check that nobody held it failed on the order of the gate's steps.
  - **The gate ED's errors:**
    - two warnings at its birth (A-472's window);
    - the IO's arrival brought again, above;
    - the IO's warning of a new mail whose first line was its subject (A-481).
- **Clean:**
  - the gate ED removed in 3.2 s and its two deployments forgotten;
  - its ILKs, Carlos, the two Sofias and the temporary Juan and robot purged;
  - the throwaway node purged and the lab's mailboxes emptied.

  Ana stays, and the key `gate-laura`. 0.1.199's gate state was archived first (`ed_gate.0199.state.json`).
- **The standing ED after the clean:** answered in 12.7 s.
- **Rollback:** snapshot `pre-cases-0-1-200`.

## 0.1.199 — an ED's capabilities in each turn (A-479); a first mail goes as written (A-476); `oeeasy-support` 2

- **Date:** 2026-12-10 (04:46Z) · **Previous version:** 0.1.198 · **Commit:** `cf6d8862`.
- **Scope:** motherbee and the three spokes (core); what changed is the AI SDK, ai.generic and io.email.imap.
  Branches `coa/a476-subject` and `coa/a479-capabilities-turn`, CI green on each, and on `cf6d8862` once both were
  on the working branch.
- **Why:** 0.1.198's gate found a first mail that began with the model's note (A-476), and an ED that answered by
  itself what its capability answers (A-479). The operator's word: *"si, armá la v2 de oeeasy-support y no dejemos
  fuera el A476, si es necesario charlemoslo"*, and then *"si, armá 0.1.199 con (a)+(b) con el bloque de
  capacidades del ED en cada turno"*.
- **What changed:**
  - **An ED's capabilities in each turn** (A-479; the AI SDK and ai.generic): each turn of the conscious, a
    message's or a due task's, carries a block *"Your capabilities:"* with what `ask_capability` lists, within 8 KiB.
    Their helps are read as the list reads them, again only when identity changes, waiting 2 s at most; a turn whose
    block cannot be read goes without it, with a warning. `ask_capability`'s card says the turn lists them.
  - **A note above a first mail's `Subject:` line** (A-476 (a); io.email.imap): the line is looked for among a new
    mail's first five lines with text, and what is above it is left out of the mail, with a warning.
  - **The due task asks for the message alone** (A-476 (b); the AI SDK): the line of a task that writes first says
    the answer is sent as written, with no note of the model's before or after it.
- **Build:** on fb-build, 25.6 min (04:19:59-04:45:36Z), its root workspace 13m06s: 0.1.198's 61.8 min was not seen
  again (FINDINGS B-20). Published in 11 s.
- **The deploy:** `ops deploy 0.1.199 --snapshot pre-capblock-0-1-199 --drop pre-edfix-0-1-198`, from 04:46:27Z,
  in 379 s: snapshots 34.7 s, the motherbee's apt 230.1 s, its admin on the version 47.2 s, the spokes answering
  11.0 s, the installation update call 26.1 s, the hives on the target 14.9 s (worker1 last, 39.6 s after the
  call), health 7.7 s, clean. The apt phase was the longest of the last fifteen releases (112-160 s): `apt-get
  update` and the download took 141 s, where 0.1.198's took about 47, and dpkg 66 s, against 76. Once; not looked
  into further. The timeline (04:46-04:56Z): no ERROR, 71 WARN, the deploy's usual.
- **The standing ED after it:** both mails answered, the second with its two files. The gate tool measured 11.3 and
  12.9 s; by the mail server's log, the IO took each mail 0.8 s after the server stored it, and the answers were
  stored 3.1 and 5.7 s after the mails: the tool reads the mailbox every 6 s.
- **Checked on 8.x (04:56:57-05:22:41Z; `scratchpad/gate-tools/ed_gate.py` and `oeeasy_gate.py`, git-ignored;
  39 PASS, 1 FAIL):**
  - **The smoke:** a throwaway node RUNNING in 2.8 s on 0.1.199 (`run_node` 1.4 s), stopped; the stopped
    `AI.gate0233` reads STOPPED; Cloud's door lists `email-imap` 2 in 0.56 s.
  - **`oeeasy-support` 2** (a description that tells the ED to ask it every OEEasy question, even one it could
    answer, and the door last in the node order): released through Archi's `release_package`, with its
    confirmation, in 49.3 s and two model calls; in each of the five tenants' catalogs, with the 1.
  - **The birth:** the gate ED active 2.4 s after its order; its mailbox 8.0 s after its own, connected at 4.2 s.
    The capability deployed into it in 8.2 s.
  - **A-479 validated:** five OEEasy questions by mail, each turn with its block of capabilities. The four the
    guide answers went to the capability (the door, the agent and back in 5 to 7 s; the answers in 12 to 15 s); the
    fifth, a license's date and price, which the door says it cannot know, the ED answered by itself in 3 s. In
    0.1.198's gate it had asked one question of three. Its agent warned at each request, as before (FINDINGS A-478).
  - **A-476 validated:** the four first mails began with the mail itself, under a subject of its own, 71 to 74 s
    after the ask:

    | Juan asks the ED to write to | The new mail's subject | How it begins |
    | --- | --- | --- |
    | ana@lab.test, Juan saying he need not be told | Factura A5BA3 | *"Hola Ana: Te escribo de parte de Juan..."* |
    | robot@lab.test, an address nobody held | Presupuesto 09703 - 500 resmas A4 | *"Hola, buen día: Les escribo de parte de Juan..."* |
    | Carlos Medina, registered as Fluxbee Cloud does it | Remito firmado orden BBB82 | *"Hola Carlos: Te escribo de parte de Juan..."* |
    | pedro@lab.test, the standing ED | Consulta de stock – resmas ref. 4959C | *"Hola Pedro: Te escribo de parte de Juan..."* |

  - **Telling whoever asked failed** (`toname`, the FAIL): the ED set no task in Juan's thread; when Carlos answered,
    it called `task_add` with a name for Juan, refused `no_such_person` (someone who only wrote has no name in
    identity), and did not try his address. Juan was never told (FINDINGS A-475). In `toed`, where Juan said he
    need not be told, Pedro answered that he has no access to the stock, and the ED asked Juan in a new mail whom to
    ask.
  - **Between the two EDs** (`toed`): the gate ED thanked Pedro once, and the standing ED left it unanswered.
  - **The gate ED's errors:** two warnings at its birth, its person not yet confirmed and its definition not yet
    on the hive (A-472's window); none from its mailbox.
- **Clean:** the gate ED with its three deployments (removed in 8.1 s, forgotten), its four nodes' ILKs, its person,
  Carlos and the temporary Juan and robot purged; the throwaway node purged; the lab's mailboxes emptied. Ana stays,
  and the key `gate-laura`; `oeeasy-support` 1 and 2 stay in the store, offered to every tenant. The gate's state
  of 0.1.198 was archived first (`ed_gate.0198.state.json`): its gate ED had been removed by hand after B-21.
- **The standing ED after the clean:** answered in 3.3 s.
- **Rollback:** snapshot `pre-capblock-0-1-199`.

## 0.1.198 — a person's address, enabled or not (A-114); an ED's first mail to another ED answered (A-474); the capability `oeeasy-support`

- **Date:** 2026-12-09 (21:37Z) · **Previous version:** 0.1.197 · **Commit:** `28ea161a`.
- **Scope:** motherbee and the three spokes (core); what changed is the SDK's `person_address` and io.email.imap.
  Branches `coa/a114-address` and `coa/a474-ed-to-ed`, CI green on each, and on `28ea161a` once both were on the
  working branch.
- **Why:** 0.1.197's gate failed by name and to another ED, and both were fixed on branches; the operator's OK to
  ship them: *"SI ,hace esto, despues vemos que pendientes hay con ED para terminarlo"*.
- **What changed:**
  - **A person's address, enabled or not** (`person_address`, the SDK, for the IO and the ED), as a writer is found,
    the enabled first in each tier. Identity enables only an address an IO serves for an ED, so a person registered
    as Fluxbee Cloud does it was found by nobody.
  - **An ED's first mail to another ED** (io.email.imap): with no `In-Reply-To`, a last reference of the writer's
    own answers nothing, so A-456's rule no longer reads a new mail's root as an answer to someone else.
- **Build:** on fb-build, 61.8 min where 0.1.197's took 28.4: the root workspace alone took 44m07s, against 12m21s
  then, and the other workspaces what they took then; the cause is not known (FINDINGS B-20). Published in 14 s.
- **The deploy:** `ops deploy 0.1.198 --snapshot pre-edfix-0-1-198 --drop pre-writefirst-0-1-197`, from 21:37:06Z,
  in 282 s: snapshots 32.9 s, the motherbee's apt 137.8 s, its admin on the version 41.6 s, the spokes answering
  11.9 s, the installation update call 23.1 s, the hives on the target 20.0 s (worker1 last, 41.4 s after the
  call), health 6.8 s, clean. The timeline (21:37-21:43Z): no ERROR, 66 WARN, the deploy's usual.
- **The standing ED around it:** a mail sent while the deploy ran was answered once, in 2 s; the next one in 3.4 s,
  with its files; after the gate's clean, in 3.3 s.
- **Checked on 8.x (21:43:17-22:12:15Z; `scratchpad/gate-tools/ed_gate.py` and `oeeasy_gate.py`, git-ignored;
  30 PASS, 5 FAIL):**
  - **The smoke:** a throwaway node RUNNING in 4.3 s on 0.1.198 (`run_node` 2.8 s), stopped; the stopped
    `AI.gate0233` reads STOPPED; Cloud's door lists `email-imap` 2 in 2.00 s.
  - **The birth:** the gate ED active 2.5 s after its order; its mailbox 16.4 s after its own, connected at 12.7 s,
    where 0.1.197's took 5.8 and 4.8 s: the connection's check alone took 11.5 s. One run.
  - **A-114, by name and to another ED:**

    | Juan asks the ED to write to | What it did | The new mail |
    | --- | --- | --- |
    | Carlos Medina, registered as Fluxbee Cloud does it, who never wrote | found him by name, and told Juan in 8 s | 72 s after, a subject of its own |
    | Sofia, two people of that name | asked Juan which one, naming both, in 3 s | none |
    | Pedro, the standing ED | told Juan in 5 s | 69 s after; Pedro answered it (A-474) |
    | ana@lab.test, Juan saying he need not be told | left his mail unanswered, saying why (A-457) | 70 s after; its subject was the model's note (A-476) |

  - **Telling whoever asked failed** (`toname`): when Carlos answered, the ED closed the task in Juan's thread and
    told him in a new mail, where it had said *"te aviso por acá"* (FINDINGS A-475).
  - **A-474 validated:** the standing ED answered the gate ED's new mail: it has no access to that stock. Then the
    two thanked each other, three mails of each in that thread, and the gate ED left the third unanswered; the loop
    bound (5 answers in 10 minutes) was not reached (FINDINGS A-477).
  - **A-456 kept** (`two`): a mail of Juan's to both EDs was answered once by each, in 2 and 1 s; each took the
    other's answer as a copy and sent nothing more.
  - **The capability `oeeasy-support` 1,** on the operator's word: *"crea tambien una capacidad para todos los
    tenants, para que se vea y cloud la pueda deployar ... y no borres la capacidad despues"*:
    - a door (a WF, `capability.oeeasy_support`, one request, `support_question`) and an agent (`ai.generic`, Sonnet
      5.5) with a role and a guide to OEEasy's support in 9 sections; no key of its own: it uses its tenant's;
    - worker1's SY.wf-rules refused the door twice while it was written (a known option written with a
      description; an `idle_timeout` under an hour), and passed it the third time;
    - released through Archi's `release_package`, with its confirmation: in `pruebas`' catalog through Cloud's
      door 42.6 s after the ask, and in each of the five tenants';
    - deployed into the gate ED through Cloud's door: active in 8.9 s;
    - asked by mail three questions: the ED used it for one, a performance above 100% (the door, the agent and back
      in 7 s; the answer in 12 s), and answered the other two by itself: a shift's OEE against its hours' average,
      in 8 s, and a license's date and price, in 2 s, saying it has no access to them;
    - its agent warns at each request, since the door's message names no person (FINDINGS A-478).
    - It stays in Archi's store, offered to every tenant; the gate ED's copy went with the gate ED.
  - **The clean failed, and purged the gate ED's person under its nodes** (FINDINGS B-21): from 22:07:36Z, for
    about 4 min, `ops admin`'s calls through the guest agent got no answer, and SY.admin logged none of them. The
    clean read the deployments' list as empty, sent no removal, waited 244.5 s, and purged the people it had made,
    the gate ED's among them. Repaired by hand: the removal sent again (all removed in about 4 s), the three
    deployments forgotten, the four nodes' ILKs and the temporary Juan purged. The tool now stops at a listing or a
    removal that is not ok, and purges nothing until every state is `removed`.
- **Clean:** the gate ED with its deployments (its mailbox, its capability), Carlos, the two Sofias and the
  temporary Juan; the throwaway node; the lab's mailboxes emptied. Ana stays, and the key `gate-laura`; the package
  `oeeasy-support` 1 stays in the store.
- **Rollback:** snapshot `pre-edfix-0-1-198`.

## 0.1.197 — an ED just born answers busy (A-472); an ED writes first, by address (A-114)

- **Date:** 2026-12-09 (18:29Z) · **Previous version:** 0.1.196 · **Commit:** `0daed2f7`.
- **Scope:** motherbee and the three spokes (core); what changed is the SDK (a person's address), the IO skeleton,
  the AI SDK and ai.generic. Branches `coa/a472-not-ready` (`0cad3de5`), `coa/open-address` (`99a58b18`) and
  `coa/write-first` (`0daed2f7`), CI green on each.
- **Why:** A-472, found in 0.1.196's gate, with the operator's OK to the answer (*"que conteste "ocupado" esta
  bien"*); and A-114, the ED writes first, approved the same day with its three points (*"oka lo que decis de
  hacer"*; [the design](../docs/digital-executive-v1-writes-first.md)).
- **What changed:**
  - **An ED's agent with no definition yet** gives a message back as `ai_runtime_busy`, retryable, with no model
    call, and its IO brings it again; until now it ran the unconfigured prompt and its JSON went to the person.
  - **`task_add` takes `to`,** a name or an address: the software finds the person in identity's shared memory and
    asks the ED's mailbox, the IO that owns its address, to open a new conversation (`CONVERSATION_OPEN`). The
    task's answer is the new mail, due a minute and 5 s after the open at the soonest. Five refusals: `no_mailbox`,
    `not_registered`, `several_people`, `no_such_person`, `not_opened`.
  - **An address nobody registered** goes when it is written in the mail of whoever asks; the IO registers it as a
    new writer.
  - **The skeleton:** `CONVERSATION_OPEN` takes an address in place of a person's ILK, and a person's address is
    looked for in SY.identity's order, the SDK's `person_address`, for the IO and the ED.
- **Build:** on fb-build 18:00:19–18:28:41Z (28.4 min: the SDK changed, so every binary was built); published in
  13 s. CI had failed on `75808f14` and `6a479f13`, the tool catalog in docs/reference not yet regenerated;
  `0daed2f7` regenerated it.
- **The deploy:** the mark at 18:29:22Z; `ops deploy 0.1.197 --snapshot pre-writefirst-0-1-197 --drop
  pre-loginwait-0-1-196` in 271 s: snapshots 30.1 s, the motherbee's apt 144.0 s, its admin on the version 31.8 s,
  the spokes answering 8.4 s, the installation update call 25.1 s, the hives on the target 18.0 s (worker1 last,
  42.0 s after the call), health 5.9 s, clean. The timeline: no ERROR, 64 WARN, the deploy's usual.
- **The standing ED around it:** its two nodes on 0.1.197 at 18:33:05Z, the mailbox connected; a mail sent while the
  deploy ran (18:33:22Z) was answered once, 3 s later; the next one in 3.4 s. Another tenant's ED on worker1, not
  ours, was not touched: RUNNING and HEALTHY after the deploy.
- **Checked on 8.x (18:35:55–18:59:31Z; `scratchpad/gate-tools/ed_gate.py`, git-ignored; 17 PASS, 6 FAIL):**
  - **The smoke:** a throwaway node RUNNING in 7.0 s on 0.1.197 (`run_node` 3.2 s), stopped; the stopped
    `AI.gate0233` reads STOPPED; Cloud's door lists `email-imap` 2 in 1.92 s.
  - **The birth:** the gate ED active 2.5 s after its order, its mailbox 5.8 s after its own, connected at 4.8 s.
  - **A-472:** a mail sent as soon as the mailbox was active (18:36:28Z, 13 s after the ED's order) was given back
    twice as busy while the ED's assets were not on the worker; its definition came at 18:36:37Z, and the mail was
    answered at 18:36:44Z, 16 s after it was sent, with the right answer and no JSON.
  - **A-114, by address:**

    | Juan asks the ED to write to | What it did | The new mail |
    | --- | --- | --- |
    | ana@lab.test, a person who wrote before | opened with her address, `registered=true` | 69 s after, a subject of its own |
    | robot@lab.test, nobody's, written in his mail | opened; the IO registered robot as a temporary person | 72 s after |
    | an address said in words (*"compras arroba norte punto test"*) | `not_registered`, nothing opened | none: it asked Juan for it written as one |
    | pedro@lab.test, the standing ED | opened with its address | 69 s after |

  - **A-114, by name, failed** (`toname`, `toseveral`): Carlos Medina, and then two Sofias, registered as Cloud does
    it: `no_such_person`, and the ED asked Juan for the address. `person_address` took only enabled entries, and
    identity enables only an address an IO serves for an ED, never a person's: in PROD, Ana's and Juan's channels
    read `enabled=False`, the two EDs' `enabled=True`. So a name found only EDs, and an open with a person's ILK
    found no person's address. Since stage 2 of the skeleton (2026-12-03), never run live before; the tests' entries
    were all enabled. Fixed on `coa/a114-address` (`2d11c683`), CI green.
  - **ED to ED failed** (`toed`): the standing ED took Laura's new mail as a copy (`ed_answer`) and did not answer.
    A new mail names its conversation's root alone in `References`, with no `In-Reply-To`, and A-456's rule read
    that root as what it answers (FINDINGS A-474). Fixed on `coa/a474-ed-to-ed` (`54c5031f`).
  - **3 FAIL of the gate's own:** Juan wrote *"no hace falta que me avises"*, and the ED left his mail unanswered,
    on purpose and saying why (A-457). The gate now takes that too, and waits for worker1 to see a person just
    registered.
  - **The two nodes' logs:** the agent's 2 WARN and the mailbox's 1, all in the birth's first seconds; no ERROR.
- **Clean:** the gate ED with its deployments, its mailbox, Carlos, the two Sofias and the temporary people Juan and
  robot; the throwaway node; the lab's mailboxes emptied. Ana stays, the standing ED's interlocutor, and the key
  `gate-laura` in `pruebas`' vault. The standing ED answered after it, in 3.2 s.
- **Rollback:** snapshot `pre-writefirst-0-1-197`.

## 0.1.196 — an answer whose mail server refuses the ED's password waits for the new one (A-459)

- **Date:** 2026-12-09 (13:19Z) · **Previous version:** 0.1.195 · **Commit:** `d19d1dd0`.
- **Scope:** motherbee and the three spokes (core); what changed is the IO skeleton and io.email.imap. Branch
  `coa/a459-later` (`d19d1dd0`), CI green.
- **Why:** A-459's part that 0.1.195 left, with the operator's OK: *"ok a los dos arreglos y a lo de las
  direcciones, avanza"*.
- **What changed:**
  - **A channel's send has a fourth answer, `Later`:** it did not go, and it may go once a person fixes the
    channel. The skeleton gives it back to its agent at once, retryable, with none of its five tries, and the
    agent sends it again for its hour, as it does one whose server is down.
  - **io.email.imap answers `Later`** for a login its server refuses, and for every send after it until a
    credential is saved again; and for a server whose certificate it does not trust. Both come before
    `MAIL FROM`, so nothing went. Until now the answer was lost at once.
- **Build:** on fb-build 13:07:01–13:18:24Z (11.4 min); published in 16 s.
- **The deploy:** the mark at 13:19:37Z; `ops deploy 0.1.196 --snapshot pre-loginwait-0-1-196 --drop
  pre-sendagain-0-1-195` in 251 s: snapshots 29.6 s, the motherbee's apt 137.3 s, its admin on the version
  17.8 s, the spokes answering 9.3 s, the installation update call 31.1 s, the hives on the target 5.5 s
  (worker1 last, 35.4 s after the call), health 10.9 s, clean. The timeline: no ERROR, 48 WARN, the deploy's
  usual.
- **The standing ED around it:** a mail sent while it ran (13:21:49Z) was answered once, 2 s later; its two nodes
  were on 0.1.196 at 13:23:08Z, the mailbox connected; the next mail in 12.3 s.
- **Checked on 8.x (13:24:52–13:31:55Z; `scratchpad/gate-tools/ed_gate.py`, git-ignored; 6 PASS):**
  - **The smoke:** a throwaway node RUNNING in 4.6 s on 0.1.196 (`run_node` 3.2 s), stopped; the stopped
    `AI.gate0233` reads STOPPED; Cloud's door lists `email-imap` 2 in 0.56 s.
  - **A reminder that comes due while the mail server refuses the ED's password.** Juan asked the gate ED for
    one in 2 minutes; a wrong password was saved for its mailbox, and the IO read `auth_failed` 5 s later. The
    right one was saved 90 s after the reminder was due. The same was run on 0.1.195 before the deploy:

    | The reminder | On 0.1.195 | On 0.1.196 |
    | --- | --- | --- |
    | Due with the login refused | lost at once | tried again 5, 10, 20 and 40 s apart, then each minute |
    | After the right password | nothing came | arrived once, 35 s after it was saved, 128 s after it was due |

  - **The mailbox's node** read DEGRADED meanwhile, `auth_failed`, and `sends_failing` after three sends in a row
    did not go. It read HEALTHY once the right password was saved, since a new credential starts a new instance
    of the channel.
  - **The two nodes' logs:** only what the test caused, and the restart's lost connection.
  - **Found** in the first run on 0.1.195: an ED just born answers a person with a JSON that says it is not
    configured (A-472, medium). Fixed in code for 0.1.197.
- **Clean:** the gate ED with its deployments, its mailbox and the person who wrote to it; the throwaway node; the
  lab's mailboxes emptied. The key `gate-laura` stays in `pruebas`' vault. The standing ED answered after it, in
  10.8 s.
- **Rollback:** snapshot `pre-loginwait-0-1-196`.

## 0.1.195 — an ED goes on while its mail server (A-459) or the motherbee (A-466) is down

- **Date:** 2026-12-08 (06:52Z) · **Previous version:** 0.1.194 · **Commit:** `2b48658a`.
- **Scope:** motherbee and the three spokes (core); what changed is the SDK's vault client, the AI SDK with
  ai.generic, the IO skeleton, SY.frontdesk.gov and SY.cognition. Branches `coa/last-key` (`f38f5dea`),
  `coa/send-again` (`d208301e`) and `coa/first-key` (`2b48658a`), CI green on each.
- **Why:** what 0.1.192's and 0.1.194's gates left to talk, with the operator's OK to the three.
- **What changed:**
  - **An answer the mail server does not take for a minute (A-459)** goes back to its agent, which sends it again
    for an hour. Until now it was lost after five tries, 50 s. It is the skeleton's, so every channel has it.
  - **With the motherbee down (A-466),** an agent's turn goes on with the last key SY.vault gave it. Until now,
    past 60 s, the person was told of a problem with the AI provider. The vault's word is always taken: another
    key takes its place, and none, or a refusal, forgets it. The key is kept in memory alone.
  - **An agent asks for its key at its start,** so one with no turn since the last release has it too.
  - **SY.cognition (A-468)** goes on with its last key the same way, or waits for its first, and no longer leaves
    a turn out. SY.frontdesk.gov's turns too.
- **Build:** on fb-build 06:36:50–06:50:46Z (13.9 min); published in 17 s. One begun at 06:21:14Z was stopped for
  the last of the three changes, and most of its work served.
- **The deploy:** the mark at 06:51:53Z; `ops deploy 0.1.195 --snapshot pre-sendagain-0-1-195 --drop
  pre-keepperson-0-1-194` in 274 s: snapshots 30.9 s, the motherbee's apt 126.5 s, its admin on the version
  46.6 s, the spokes answering 10.1 s, the installation update call 27.2 s, the hives on the target 18.1 s
  (worker1 last, 44.2 s after the call), health 6.7 s, clean. The timeline: no ERROR, 63 WARN, the deploy's
  usual.
- **The standing ED around it:** a mail sent while it ran (06:54:02Z) was answered once, 2 s later; its two nodes
  were on 0.1.195 at 06:55:05Z, the mailbox connected; the next mail in 12.7 s.
- **Checked on 8.x (06:58:43–07:31:43Z; `scratchpad/gate-tools/ed_gate.py`, git-ignored; 19 PASS, and 2 FAIL of the
  tool's own):**
  - **The smoke:** a throwaway node RUNNING in 12.3 s on 0.1.195 (`run_node` 3.3 s), stopped; 40 operations of
    Cloud's door in 0.72 s; an order of `plain-ed` 4 answers `SOURCE_NOT_FOUND`, with nothing recorded.
  - **An ED with something down around it.** The first three were run on 0.1.194 too:

    | What was done | On 0.1.194 | On 0.1.195 |
    | --- | --- | --- |
    | Its mail server's ports to send closed for 3 minutes, three people's mails meanwhile | the three answers lost | the three arrived once, 11 and 12 s after it opened |
    | worker1 cut off from the motherbee for 110 s, two mails | both told of a problem with the AI provider, after 60 and 59 s | answered right in 5 and 7 s |
    | SY.cognition's analysis of those turns | the two mails and their two answers left out | none left out |
    | The motherbee's machine shut down for 96 s, two mails | not run | answered right in 1 and 3 s; no mailbox cut |
    | An agent just started, with no turn yet, and the motherbee cut off | not run | answered right in 6 s |
    | An agent started with SY.vault frozen for 30 s | not run | answered right, 3 s after it went on |
    | A reminder that comes due with the motherbee cut off | not run | sent in time |
    | A mail of someone nobody knows, with the motherbee cut off for 200 s | not run | waited in the mailbox; answered 86 s after it was back |

  - **The motherbee came back by itself,** 211 s after its machine was started, its first boot since 2026-10-30:

    | Took | What it did |
    | --- | --- |
    | 38 s | its firmware, the kernel and the first of the userspace |
    | 90 s | systemd waited for the journal's flush, and ended it (B-14) |
    | 17 s | cloud-init and the network |
    | 65 s | the orchestrator's start: 35 s in the two steps that read the core's files (A-471), 10 s until every node was connected |
    | 2 s | SY.admin's first answer; Cloud's door a second later |

  - **Cloud's door meanwhile:** 502 `HANDLER_UNREACHABLE` in 0.5 s, as its contract says.
  - **The 2 FAIL:** a first run of the mail server's step that sent no mail, done again; and a right total written
    *"1.120"* where the tool looked for 1120.
  - **Found,** all low: what an ED spends with the motherbee down for more than 2 minutes is not recorded (A-469);
    a worker's SY.identity fills its log meanwhile (A-470); and what a motherbee reads before it serves (A-471).
- **Clean:** the second ED, `laura@ed.fluxbee.ai`, with its deployments, its mailbox, its key `gate-laura-ed` and the
  people who wrote to it, as the operator asked once they had tried it; the throwaway node; the lab's mailboxes
  emptied. The standing ED answered after all of it, in 12.2 s.
- **Rollback:** snapshot `pre-sendagain-0-1-195`.

## 0.1.194 — a release no longer touches an ED: its mailbox stays connected (A-465), its turn waits for its key (A-466) and it keeps its person (A-467)

- **Date:** 2026-12-07 (02:32Z of the 8th) · **Previous version:** 0.1.193 · **Commit:** `3ea61e96`.
- **Scope:** motherbee and the three spokes (core); what changed is SY.identity's write of its shared memory,
  the SDK's vault client, the IO skeleton, the AI SDK with ai.generic, and SY.frontdesk.gov. SY.edge and the
  core's AI keys keep what they did, on the same rule. Branches `coa/vault-no-verdict` (`b715addd`) and
  `coa/person-unread` (`eb0ed1d0`), CI green on each.
- **Why:** what 0.1.193's own deploy showed in the mailboxes' logs, and the two steps of the gate written
  for it (its entry).
- **What changed:**
  - **Identity's shared memory (A-467)** is closed to its readers only while what is in use is written, not
    while the 52 MB of the region are cleared. And an agent or an IO that could not read it keeps the person
    identity had confirmed, and reads it again in a second.
  - **SY.vault's answer that it cannot tell who asks** is no longer taken as a secret that is gone. It gave it
    at each start of SY.identity, while that memory was closed, and gives it after a reboot of the machine.
  - **A mailbox (A-465)** keeps its connection, or tries its start again, and reads its password again from
    5 to 60 s. Until now it was cut until something made it look again, 15 minutes at most.
  - **An agent's turn (A-466)** waits for its key, up to 60 s. Until now it failed at once, and the person
    was told of a problem with the AI provider.
- **Build:** on fb-build 02:05:21–02:31:27Z (26.1 min); published in 18 s.
- **The deploy:** the mark at 02:32:09Z; `ops deploy 0.1.194 --snapshot pre-keepperson-0-1-194 --drop
  pre-mailnow-0-1-193` in 293 s: snapshots 31.0 s, the motherbee's apt 112.0 s, its admin on the version
  61.8 s, the spokes answering 9.4 s, the installation update call 39.2 s, the hives on the target 23.5 s
  (worker1 last, 61.2 s after the call), health 7.6 s, clean. The timeline: no ERROR, 68 WARN.
  - **48 s more than 0.1.193's,** in the steps that read the core's files: their check on the motherbee, 23 s
    (9 s), and the spokes' update up to its restarts, 15, 24 and 34 s (8, 9 and 12). The ten before it took
    from 245 to 307 s.
  - **What 0.1.194 carries showed in its own deploy.** The nodes of worker1 were on it 2 s before SY.identity
    restarted on the motherbee. SY.vault could not tell who asked when the standing ED's mailbox started; it
    asked again 5 s later and was connected. No mailbox was cut, and no agent lost its person.
- **The standing ED around it:** a mail sent while it ran (02:34:28Z) was answered once, 2 s later; its two
  nodes were on 0.1.194 at 02:35:35Z, the mailbox connected at about 02:35:41Z; the next mail in 20.7 s.
- **Checked on 8.x (02:40:55–02:53Z; `scratchpad/gate-tools/ed_gate.py`, git-ignored; 16 PASS, 0 FAIL):**
  - **The smoke:** a throwaway node RUNNING in 4.5 s on 0.1.194 (`run_node` 3.1 s), stopped; 40 operations
    of Cloud's door in 0.72 s; an order of `plain-ed` 4 answers `SOURCE_NOT_FOUND`, with nothing recorded.
  - **What 0.1.193 did not pass:**

    | What was done | On 0.1.193 | On 0.1.194 |
    | --- | --- | --- |
    | SY.identity and SY.vault restarted as a release does, three times, under eight mails each | the three mailboxes cut each time; of 24 mails, 1 answered in time, 17 late (up to 7 min), 6 told of a problem with the provider | no mailbox cut; the 24 answered right in 1 to 7 s |
    | SY.vault frozen for 25 s, a mail in the middle | told of a problem with the provider | answered right, 24 s after it was sent |
    | SY.identity restarted twice: the longest its memory could not be read | 780 ms on the motherbee, 102 ms on worker1 | 0.12 ms on the motherbee, 0.08 ms on worker1 |

  - **SY.vault refused nobody** in those three restarts. On 0.1.193 it had refused 18 times, each while
    SY.identity rewrote its memory: in a release, A-467 was what caused A-465, and part of A-466.
  - **One change alone in identity** (three nodes launched and purged): 18 writes on the motherbee and 14 on
    worker1, 0.28 and 0.17 ms in all. On 0.1.193 one change had taken up to 261 ms.
  - **As it was on 0.1.193:** two mails at once, twice, the four in 2 to 3 s; eight short requests, all
    answered; an agent and a mailbox stopped, no warning from either.
  - **Found:** A-468, low: a turn that comes while SY.vault does not answer is left without SY.cognition's
    analysis. Once, with SY.vault frozen.
- **Clean:** the gate's ED with its deployments, its package and Archi's session, the people who wrote to it,
  and the four throwaway nodes; the lab's mailboxes emptied. The second ED, `laura@ed.fluxbee.ai`, stays until
  the operator has tried it. The keys `gate-laura` and `gate-laura-ed` stay in `pruebas`' vault.
- **Rollback:** snapshot `pre-keepperson-0-1-194`.

## 0.1.193 — a mail that comes with another is taken at once (A-462), and an ED closes in its notes what it finished (A-458)

- **Date:** 2026-12-07 (00:40Z of the 8th) · **Previous version:** 0.1.192 · **Commit:** `5ab17611`.
- **Scope:** motherbee and the three spokes (core); what changed is io.email.imap, the AI SDK with
  ai.generic, and the SDK's link to the router. Branches `coa/a462` (`142f3c25`), `coa/open-events`
  (`15de5def`, `7fe58696`), `coa/recv-end` (`0a78038e`, `91af1e38`) and `coa/no-answer-why`
  (`003d871b`), CI green on each.
- **Why:** what the ED's gate found on 0.1.192 (its entry).
- **What changed:**
  - **A mail that comes while the node takes another one (A-462)** is looked for right after it, before
    the wait for the server's next word. Until now it waited for the next mail, or ten minutes.
  - **What an ED has open in its notes (A-458)** is shown to it in the two turns that end something, a
    capability's result and a due task, with the request to close it before it answers. In every other
    turn `EVENTS.md` is read when the ED doubts something, as before.
  - **A call of `no_answer` with no reason (A-464)** is refused, so the ED writes its answer. On 0.1.192
    an ED that was asked for a number sent nothing, since its model had called the tool by mistake.
  - **A node that stops (A-463)** ends its reading with its link to the router, and its own goodbye is no
    warning.
- **Build:** on fb-build 00:12:10–00:39:39Z (27.5 min); published in 21 s.
- **The deploy:** the mark at 00:40:34Z; `ops deploy 0.1.193 --snapshot pre-mailnow-0-1-193 --drop
  pre-notlost-0-1-192` in 245 s: snapshots 30.2 s, the motherbee's apt 114.8 s, its admin on the version
  46.4 s, the spokes answering 8.7 s, the installation update call 16.8 s, the hives on the target 14.1 s
  (worker1 last, 29.8 s after the call), health 5.5 s, clean. The timeline: no ERROR, 64 WARN: the
  deploy's usual, and four refusals of SY.vault, which are A-465.
- **The standing ED around it:** a mail sent while it ran (00:42:32Z) was answered once, a second later;
  its two nodes were on 0.1.193 and connected at 00:43:59Z; the next mail in 16.0 s.
- **Checked on 8.x (the ED's gate, 00:46:04–01:34Z; `scratchpad/gate-tools/ed_gate.py`, git-ignored; 45
  PASS, 1 FAIL, 2 to read):**
  - **The smoke:** a throwaway node RUNNING in 9.8 s on 0.1.193 (`run_node` 1.4 s), stopped; 40 operations
    of Cloud's door in 0.71 s; an order of `plain-ed` 4 answers `SOURCE_NOT_FOUND`, with nothing recorded.
  - **Mails that come together (A-462):**

    | What was sent | On 0.1.192 | On 0.1.193 |
    | --- | --- | --- |
    | Two at once, eight times | six of the eight second ones with no answer after 45 s | the 16 in 1 to 3 s |
    | Ten, 0.7 s apart, across the agent's restart | seven 110 s late | the ten in 1 to 9 s |
    | Eight at once | four 310 s late | the eight within 3 s |

  - **The ED's notes (A-458):** three rounds of four later results and two reminders, all told, and none
    left open.
  - **`no_answer` (A-464):** 48 short requests, all answered; three mails that thanked or asked for no
    answer, nothing sent.
  - **A stop (A-463):** an agent and a mailbox stopped, no warning from either.
  - **Nothing lost, as on 0.1.192:** the agent down, both nodes restarted with a mail in the middle, a turn
    cut, the mailbox's node down, and a capability's later result with the agent down, which its WF sent
    five times.
  - **What it deals with:** set through Cloud's door in 0.80 s and taken by the agent 11.4 s after the
    order; asked alone for what is not its own, it says so in 2 s.
  - **The FAIL is an old line:** the note that 0.1.192's run had left open.
- **Found after it, and fixed in 0.1.194.** The four refusals of the deploy led to two steps of the gate that
  this version does not pass:
  - **A restart of the motherbee cuts every mailbox (A-465).** With SY.identity and SY.vault restarted in a
    release's order, under eight mails, three times: the three mailboxes cut each time. Of the 24 mails none
    was lost, 17 were answered late, up to 7 minutes.
  - **An agent does not wait for its key (A-466).** Six of those 24, and one sent with SY.vault frozen, were
    told of a problem with the AI provider.
  - **Identity's memory cannot be read while it is rewritten (A-467):** an ED without its person for 10 s,
    twice in the three rounds.
  - The three are older than this version.
- **Clean:** with 0.1.194's gate, which uses the same two EDs.
- **Rollback:** snapshot `pre-mailnow-0-1-193`.

## 0.1.192 — a message is not lost while its node is down (A-454), and an ED knows what it deals with

- **Date:** 2026-12-07 (22:56Z) · **Previous version:** 0.1.191 · **Commit:** `251c5c73`.
- **Scope:** motherbee and the three spokes (core); what changed is the AI SDK and ai.generic, the IO
  skeleton and io.email.imap, the WF engine, SY.identity and SY.deploy. Branches `coa/io-person-check`
  (`3051dc01`), `coa/not-lost-io` (`6cc23b64`), `coa/not-lost-ai` (`56539720`, `ceb020f3`),
  `coa/not-lost-wf` (`968abb15`) and `coa/deals-with` (`93e2dd67`), CI green on each.
- **Why:** what the ED's gate of the same day found on 0.1.191
  ([the logbook](logbook/2026-12-07.md)), the operator's OK to the points: *"okey con los puntos como
  comentas"*.
- **What changed:**
  - **A message is not lost while its node is down (A-454).** The router tells the sender at once, and
    the sender acts. A mail stays in its mailbox, unmarked, until it reached the ED's agent. What is
    already out of the mailbox goes again from memory: a chat's message for 15 minutes, an agent's
    answer for an hour. A capability's later result stays in its WF's store until it arrives.
  - **A node ends what it has in hand before it stops,** 20 s at most: an agent its turns, an IO its
    sends.
  - **An ED may leave a message unanswered (A-457),** with a tool of its own, `no_answer`.
  - **What an ED deals with:** a fifth setting, `deals_with`, one paragraph in the person's document.
    `plain-ed` 5 takes the place of 4, its texts for an ED that does not answer what is not its own.
  - **Two EDs in one mail** do not answer each other (A-456).
  - **A person registered after their first mail** is known by their name from then on (A-455).
  - **What an ED did is closed in its notes** (A-458), and **a connection is confirmed sooner** (A-453).
- **Build:** on fb-build 22:26:29–22:55:50Z (29.4 min); published in 15 s.
- **The deploy:** the mark at 22:56:59Z; `ops deploy 0.1.192 --snapshot pre-notlost-0-1-192 --drop
  pre-files-0-1-191` in 262 s: snapshots 31.7 s, the motherbee's apt 125.5 s, its admin on the version
  39.9 s, the spokes answering 8.8 s, the installation update call 21.6 s, the hives on the target 18.7 s
  (worker1 last, 39.1 s after the call), health 6.7 s, clean. The timeline: no ERROR, 71 WARN, the
  deploy's usual.
- **The standing ED around it:** a mail sent while it ran (22:58:37Z) was answered 3 s later, before its
  two nodes moved to 0.1.192 (23:00:00Z). Its mailbox did not start then, and was down for 48 s (A-465,
  found in 0.1.193's deploy); the next mail was answered in 12.3 s. Taken up to `plain-ed` 5: active in
  8.1 s, its agent not restarted, its files the same, and a mail answered in 2.6 s.
- **Checked on 8.x (the ED's gate whole, 23:03:15–23:48:20Z; `scratchpad/gate-tools/ed_gate.py`,
  git-ignored; 59 PASS, 6 FAIL, 5 to read; on 0.1.191 it had given 32 and 11):**
  - **The smoke:** a throwaway node RUNNING in 5.6 s on 0.1.192 (`run_node` 1.8 s), stopped; a stopped
    one reads STOPPED; `cd_catalog` lists `email-imap` 2.
  - **Nothing lost (A-454):**

    | What was down | What became of it |
    | --- | --- |
    | The agent, when a mail came | the mail waited 40 s in its mailbox, unmarked, and was answered |
    | Both nodes, restarted with a mail in the middle, three times | each answered |
    | The agent, restarted under ten mails 0.7 s apart | all answered, seven of them 110 s late (A-462) |
    | The agent, stopped in the middle of a turn | the turn ended and its answer went out |
    | The mailbox's node, when the answer was written | sent again after 5, 10, 20 and 40 s, and arrived |
    | The agent, when a capability's later result came | its WF sent it five times; told once it was back |

  - **Who writes (A-455):** a person registered after their first mail, and one registered before it,
    called by their names; each is one person in identity.
  - **Two EDs in one mail (A-456):** one answer from each, the other's taken as a copy.
  - **Nothing to answer (A-457):** three mails that thanked or asked for no answer: nothing sent.
  - **What it deals with,** set through Cloud's door in 0.83 s and taken by the agent 20.4 s after the
    order; a text too long, with lines, or empty refused (`INVALID_REQUEST`). Its own matter, to it or to
    several, answered, and of a mail with two matters its own part. Another's matter, to several: nothing
    sent. Asked alone for what is not its own: it says so and what it deals with, in three or four
    sentences where the design says one line.
  - **A connection (A-453):** `check_person` 2.4 and 2.7 s; the second ED's mailbox `active` 7.9 s after
    the order.
  - **`ed.fluxbee.ai`:** an ED of that domain took a mail from a Google mailbox, and its two answers to it
    arrived with SPF, DKIM and DMARC passed, in the inbox (B-19).
  - **The rest as on 0.1.191:** memory, reminders and tasks, a capability's answers, the language, a
    stranger told nothing, a mail of 150 KiB, an upgrade in 5.5 s with its files kept.
  - **The 6 FAIL:** two are A-462, an older bug of io.email.imap: a mail that comes while another is taken
    waits for the next one (110 s in one step, 310 s in another). One is A-458, not whole: of three
    results told, one line stayed open in `EVENTS.md`. Three are the tool's: a word its list did not have,
    and an outside test mailbox whose name reads as a machine's, which an ED rightly never answers.
  - **Found in the logs: A-463,** a node that stops writes the same warning up to a thousand times.
  - **Found after it, with new steps written for 0.1.193: A-464.** An ED asked for a number sent nothing,
    since its model had called `no_answer` by mistake: once in the gate's 283 turns, the 160 short requests
    sent afterwards to bring it out among them.
  - The four are fixed in 0.1.193.
- **Clean:** with 0.1.193's gate, which uses the same two EDs.
- **Rollback:** snapshot `pre-notlost-0-1-192`.

## 0.1.191 — an ED answers a mail whatever its files (A-451), and its writer is told when it fails (A-452)

- **Date:** 2026-12-07 (15:49Z) · **Previous version:** 0.1.190 · **Commit:** `86e811dd`.
- **Scope:** motherbee and the three spokes (core); what changed is the AI SDK (ai.generic, the
  frontdesk and Archi) and the IO skeleton. Branches `coa/io-skeleton-errors` (`78aba147`),
  `coa/ai-sdk-files` (`c74c5bc2`) and `coa/ai-refused-file` (`c6a56a8d`), CI green on each.
- **Why:** what gate0289 found on 0.1.190 (its entry), the operator's OK to the three points.
- **What changed:**
  - **A file the model cannot take (A-451)** goes as a line that names it, its type and why, and the
    turn runs: its type, its size (10 MB; 7.5 MB an image), a ninth one, a blob that cannot be read. A
    file's bytes say what it is before its type does; any UTF-8 file is read as text; an attached mail
    goes as its headers, its text and its files' names.
  - **A file the provider refuses for what it holds** (a PDF with a password, a broken image) goes as a
    line too, and the request is asked again. Found before the release, by asking the provider on 8.x
    through Archi's upload. `provider_attachment_invalid_request` is gone.
  - **An agent's error (A-452)** that answers a message of the IO is told to its writer with the fixed
    notice, once; the IO's log has its code.
  - **`last_error` (A-450)** says the connection's state between two tries.
- **Build:** on fb-build 15:25:01–15:48:44Z (23.7 min); published in 15 s.
- **The deploy:** the mark at 15:49:17Z; `ops deploy 0.1.191 --snapshot pre-files-0-1-191 --drop
  pre-mailsend-0-1-190` in 302 s: snapshots 35.6 s, the motherbee's apt 147.8 s, its admin on the
  version 48.0 s, the spokes answering 8.8 s, the installation update call 31.7 s, the hives on the
  target 14.7 s (worker1 last, 43.9 s after the call), health 5.9 s, clean. The timeline: no ERROR, 66
  WARN, the deploy's usual.
- **Checked on 8.x (gate0291, 15:54:37–16:08:16Z; `scratchpad/gate-tools/r191_gate.py`, git-ignored; 33
  PASS, 2 FAIL, 5 to read; 14 model turns):**
  - **The smoke:** a throwaway node RUNNING in 4.5 s on 0.1.191 (`run_node` 3.1 s), stopped; a stopped
    one reads STOPPED; `cd_catalog` lists `email-imap` 2.
  - **The connection,** its password saved before the order and the pin in it: the ED active in 2.5 s,
    its mailbox in 15.5 s. It was `connected` at 5.6 s: the rest was the IO's round of 10 s to confirm
    its person (A-453).
  - **Files (A-451):** a PDF, an image and an attached mail, all read, 9.9 s; an Excel file and a zip
    told, an invitation read, 13.6 s; a PDF sent as octet-stream and a CSV under Excel's type, both
    read, 10.8 s; a file of 11 MB and an image of 8 MB told, 30.0 s; nine notes, the ninth opened by
    the ED itself, 12.4 s.
  - **Files the provider refuses:** a PDF with a password and a broken image told, the good PDF read,
    each refused once in the whole turn, 13.6 s; a PDF of 650 pages told, with the provider's limit of
    600, and the invoice beside it read, 13.0 s; one of 590 pages passes the model's context (2.5
    million tokens) and the provider names no file, so both were left out and the ED said so, 24.3 s.
  - **An agent's error (A-452):** the turn made to fail (`max_output_tokens` 16), the writer told 3.2 s
    after the mail, once, alone, `Auto-Submitted`: *"I couldn't take your message."*; the IO's WARN has
    `code=provider_output_truncated`; the next mail answered.
  - **`last_error` (A-450):** the IMAP server stopped 90 s, `unreachable` in its 25 reads, connected
    again by itself 32.7 s after the start; another certificate's pin, `untrusted_certificate` in its
    11 reads, connected with the right one.
  - **The thread** as in gate0289, answered in 12.7 s; 18 IMAP logins in the whole gate, none refused.
  - **The 2 FAIL were the tool's:** it looked for a word without its accent, and cut an answer at a line
    that starts with "El". Fixed and run again: both passed.
  - **The gate's window:** no ERROR and 19 WARN in the core's logs, all known.
- **Clean:** the gate's ED removed and forgotten, its ILKs purged, and the lab's senders' with Gmail's
  bounce sender's; the mailboxes emptied. The keys `gate0289-laura`, `gate0289-laura-2` and
  `gate0289-gmail` deleted, on the operator's word.
- **Rollback:** snapshot `pre-files-0-1-191`.

## 0.1.190 — the IO skeleton's sends (A-447) and address (A-448): an ED answers its mail

- **Date:** 2026-12-06 (02:23Z of the 7th) · **Previous version:** 0.1.189 · **Commit:** `db493af0`.
- **Scope:** motherbee and the three spokes (core); what changed is the IO skeleton and
  io.email.imap. Branch `coa/io-skeleton-send` (`c92ea57f`), CI green.
- **Why:** gate0289's first run stopped at its first mail (0.1.189's entry).
- **What changed:**
  - **The skeleton's outbound lane (A-447):** it takes any message a node sent that is neither a
    notice nor a reply, named or not; an ED's answer has no name.
  - **The skeleton's address (A-448):** `ILK_ADD_CHANNEL` goes with `type`, as identity reads it.
  - **io.email.imap (A-449):** a refused login's detail is the server's words alone.
- **Build:** on fb-build 02:12:48–02:22:48Z (10.0 min); published in 14 s.
- **The deploy:** the mark at 02:23:28Z; `ops deploy 0.1.190 --snapshot pre-mailsend-0-1-190 --drop
  pre-mail-0-1-189` in 268 s: snapshots 31.6 s, the motherbee's apt 149.5 s, its admin on the version
  32.9 s, the spokes answering 9.8 s, the installation update call 22.4 s, the hives on the target
  10.3 s (worker1 last, 31.2 s after the call), health 6.1 s, clean. The timeline: no ERROR, 56 WARN
  (0.1.189: 2 and 75), the deploy's usual.
- **A connected mailbox through the upgrade:** the first run's ED was left as it was. Its IO had held
  one IMAP session for 17.7 hours, with no login, no restart and no WARN. The update moved it to
  0.1.190 by itself: started, its person confirmed and its address registered in 0.4 s, connected.
- **Checked on 8.x (gate0289, whole, 02:29:07–03:13:38Z; `scratchpad/gate-tools/r190_gate.py`,
  git-ignored; 78 PASS, 4 FAIL, 5 to read):**
  - **The smoke:** a throwaway node RUNNING in 8.2 s on 0.1.190 (`run_node` 1.6 s), stopped; a stopped
    one reads STOPPED; `cd_catalog` lists `email-imap` 2.
  - **The connection:** the ED active 2.7 s after its order, its mailbox with no password 5.8 s, its key
    reserved; the password put, the IO logged in by itself in 2.1 s; the pin, with no restart; a wrong
    password not tried again, the right one connected in 1.7 s; the refusals; the address's letter
    case taken and back.
  - **The mail:** answers 10 to 16 s after each mail, the model's turn included: the ED's name,
    reply-all, the thread, the quote, markdown made HTML, the copy in Sent by its mark and by its
    name; the quoted history cut only in a thread with the ED's own mail; a PDF read and answered, an
    HTML-only mail; a machine's mail, a copy and a bounce noted and not answered; the robot's loop
    stopped at 5.
  - **The failures:** a recipient refused at the send, the rest got the mail and the ED the notice;
    every one refused, the send failed and `extensions.sends` says why; a restart took nothing twice;
    a mail older than the connection not taken; another node's send refused.
  - **A-422:** a reminder asked by mail came at its time, in the thread.
  - **Gmail:** connected with no pin 13.4 s after its order; a mail taken 19.1 s after it entered the
    INBOX; the answer in Gmail's own thread, one copy in Sent; Gmail's delivery report taken as a
    bounce. Two mails whose `References` name a root no mail carries are not grouped (A-114).
  - **The server's side:** 32 IMAP logins from the node and 1 refused, over about 20 sends, 3 restarts
    and 2 reloads of the server.
  - **The 4 FAIL were the gate's:** the lab's Postfix had not taken the refusal rule, the expected
    mails were looked for by the wrong header, and the mesh client prints no reason. Fixed and run
    again: all passed.
- **Found:** a mail with a PDF, an image and an `.eml` got no answer.
  - A-451: a file the model cannot take (a Word or Excel file, an attached mail; one over 10 MB; a
    ninth one) fails the agent's whole turn.
  - A-452: the agent's error never reaches the person, who gets nothing.
  - A-450: between two tries, `last_error` says `listen_failed` and not the connection's state.
- **Clean:** the gate's three EDs removed and forgotten, their ILKs purged, the lab's mailboxes
  emptied. The keys `gate0289-laura`, `gate0289-laura-2` and `gate0289-gmail` stay until the operator
  says.
- **Rollback:** snapshot `pre-mailsend-0-1-190`.

## 0.1.189 — io.email.imap, an ED's mailbox (its sends broken: A-447, fixed in 0.1.190)

- **Date:** 2026-12-06 (08:20Z) · **Previous version:** 0.1.188 · **Commit:** `8104f0f1`.
- **Scope:** motherbee and the three spokes (core). Branches `coa/io-email`, `coa/io-email-imap`,
  `coa/vault-reserve`, `coa/deploy-connections` and `coa/docs-189`, CI green on each, and the
  skeleton's own before them (`coa/io-skeleton-refusals`, A-440, A-444).
- **Why:** the first channel IO written on the IO skeleton, by docs/io/io-email-imap-v1.md.
- **What changed** (each part in [2026-12-06](logbook/2026-12-06.md)):
  - the library `io-email` and the node `io.email.imap` (IMAP in, SMTP out);
  - **SY.vault:** an assign with a `resource_type` reserves a missing key, at version 0, and
    `has_value` in every listing, read and assign; a put of another type answers
    `RESOURCE_TYPE_MISMATCH`;
  - **SY.deploy:** `email-imap` 2; `check_connection` records the IO's state in `connection_check`
    and fails nothing; `CONNECTION_FAILED` gone;
  - **docs:** Archi's handbook's mail part, Cloud's contract, SY.vault's and SY.deploy's pages.
- **Build:** on fb-build from 07:48:11Z (31.1 min); published in 16 s.
- **The deploy:** the mark at 08:20:00Z; `ops deploy 0.1.189 --snapshot pre-mail-0-1-189 --drop
  pre-identity-0-1-188` in 269 s: snapshots 32.2 s, the motherbee's apt 128.3 s, its admin on the
  version 48.4 s, the spokes answering 9.8 s, the installation update call 21.4 s, the hives on the
  target 14.9 s (ingress1 and worker1 last, 34.9 s after the call), health 6.5 s, clean.
- **The timeline (`ops timeline`, the mark to the deploy's end):** 2 ERROR, 75 WARN. The two ERROR
  are SY.identity refusing to start without its database (A-438), twice in 6 s: SY.vault starts last,
  so the consumers already on 0.1.189 asked the old SY.vault, whose answers had no `has_value`.
  SY.architect, cognition, the frontdesk and SY.storage logged the same; all came back by themselves
  in about 7 s, on SY.vault's boot re-announcement. Recorded on A-437.
- **Checked on 8.x (gate0289, its first run, 08:26:24–08:34:03Z; `scratchpad/gate-tools/r189_gate.py`,
  git-ignored; 27 PASS, 1 FAIL):**
  - **The smoke:** a throwaway node RUNNING in 7.0 s on 0.1.189 (`run_node` 3.2 s), stopped; a
    stopped one reads STOPPED; `cd_catalog` lists `email-imap` 2.
  - **The connection:** the gate ED active 2.4 s after its order; its mailbox with no password active
    in 8.2 s, its key reserved, `waiting_credential`; the password put, the IO logged in by itself in
    1.9 s and read `untrusted_certificate` with the lab's fingerprint; with the pin, `connected`, with
    no restart.
  - **A-441:** a wrong password read `auth_failed` and was not tried again (one refused login at the
    server in 60 s); the right one, `connected` in 2.3 s.
  - **The refusals:** `RESOURCE_TYPE_MISMATCH` names the blank and not the key; another address,
    `BLANK_INVALID`.
  - **The FAIL, `thread`:** the mail was taken and the ED wrote its answer in 6 s, and the IO never
    sent it: the skeleton's outbound lane dropped every answer (A-447, since 0.1.178, never run live
    before). Reading why, the IO's address was found never registered on its ED (A-448), and a refused
    login's detail in the library's format (A-449). The gate stopped there: the rest runs on 0.1.190,
    from its start.
- **Rollback:** snapshot `pre-mail-0-1-189`.

## 0.1.188 — A-420 (SY.vault's boot re-announcement) and A-438 (a primary SY.identity without its database)

- **Date:** 2026-12-05 (03:20Z) · **Previous version:** 0.1.187 · **Commit:** `45c6c73d`.
- **Scope:** motherbee and the three spokes (core): SY.identity, SY.storage, the SDK's vault client, and
  the docs. Branches `coa/a420-vault-bootstrap` (`ad4cd2dc`, `9b002aa9`) and `coa/a438-identity-no-db`
  (`ea1663f9`, `45c6c73d`), CI green on each.
- **Why:** the operator's calls of 2026-12-04. A-420 as a patch: *"es un parche que va a mejorar el
  problema pero no resolverlo"*, with the mechanism to review at its root, every party involved (A-437,
  docs/audits/2026-12-04-vault-change-notice-inventory.md). A-438: *"si no tiene conexión a dB no
  arranca"*; the databases are still created by the nodes, and the installer takes no new duty (A-439,
  parked).
- **What changed:**
  - **SY.identity and SY.storage (A-420):** while their pool runs with a postgres secret, a `bootstrap`
    notice from SY.vault makes them ask the vault once, in a task of their own, and restart only when it
    answers another secret or none (`SecretInUse`, the secret's SHA-256, never the value;
    `is_vault_bootstrap`; `VaultClient::still_resolves_to`), as SY.edge does with its TLS key (PB-9). A
    change, or any notice while they run without a database, restarts them as before.
  - **SY.identity (A-438):** a primary that cannot open its database, or load its store, logs why,
    writes it in its config state and exits; systemd starts it again every 5 s until the database
    answers. It never serves its near-empty store to its SHM, to the replicas' full sync or to reads.
  - **Docs:** SY.vault's, SY.identity's and SY.storage's pages; the change notice's inventory (A-437).
- **Build:** on fb-build 02:52:34–03:19:22Z (26.8 min); published in 17 s.
- **The deploy:** the mark at 03:20:05Z; `ops deploy 0.1.188 --snapshot pre-identity-0-1-188 --drop
  pre-rollback-0-1-187` in 254 s: snapshots 29.5 s, the motherbee's apt 121.0 s, its admin on the
  version 39.0 s, the spokes answering 8.0 s, the installation update call 26.0 s, the hives on the
  target 14.9 s (worker1 last, 39.8 s after the call), health 7.2 s, clean.
- **Checked on 8.x (the gate, gate0288, 03:24:46–03:28:34Z; `scratchpad/gate-tools/r188_gate.py`,
  git-ignored; 21 PASS, 0 FAIL; no model call; each step alone):**
  - **The smoke:** a throwaway node RUNNING in 10.4 s on 0.1.188 (`run_node` 3.1 s), stopped; a
    stopped one reads STOPPED.
  - **A-420, the deploy:** since the mark, SY.identity and SY.storage started once each (0.1.187:
    twice), none exited for SY.vault's re-announcement, and each confirmed the secret in use
    (SY.identity 4.2 s after the notice, SY.storage 0.12 s). The orchestrator's storage readiness
    probe retried once (0.1.187: 19 times). SY.cloud logged no failed registration, and Cloud's door
    answered `list_cloud_actions` after the deploy (40 ops, 1.26 s).
  - **A-420, SY.vault restarted alone:** its re-announcement complete 4.7 s after the restart;
    SY.identity and SY.storage kept their process (MainPID) and each confirmed the secret again.
  - **A-438:** the motherbee's `fluxbee_identity` closed to new connections (`ALLOW_CONNECTIONS
    false`) and SY.identity restarted. It refused to start 5 times in 33 s (`not starting (FINDINGS
    A-438)`, every 5 to 6 s); the motherbee's identity SHM untouched; worker1's replica took no
    snapshot. Reopened (in the step's `finally`), SY.identity loaded its store 6.3 s later and
    worker1 synced again 10.7 s later: 5 tenants, 3 channels, 27 ILKs against 26 before, the one more
    the smoke node's, registered at 03:24:37Z. The gate's own count check matched nothing (its pattern
    missed the metrics' format) and passed empty; the counts were compared by hand from the logs, and
    the pattern fixed. Identity on the motherbee did not answer for about 40 s.
  - **The standing ED** active (version 1), its conscious RUNNING.
  - **Clean:** the smoke node purged.
- **The timeline (`ops timeline`, the mark to the deploy's end):** no ERROR; 67 WARN (0.1.187: 107),
  the deploy's usual: the RPC clients and the WAN link reconnecting through the restarts, worker1's
  identity delta stream and its publish reconnecting while the motherbee's SY.identity restarted,
  SY.storage waiting 6 s for SY.vault at its start, EGRESS_MOTHERBEE_BYPASS (4), hive.yaml's notes.
- **Rollback:** snapshot `pre-identity-0-1-188`. Nothing recorded changed: `apt install
  fluxbee=0.1.187` alone brings back the restarts at SY.vault's boot and the primary that starts
  without its database.

## 0.1.187 — A-434 + A-435 (going back) and A-433 (SY.admin's Cloud catalog)

- **Date:** 2026-12-04 (00:43Z on 2026-12-05) · **Previous version:** 0.1.186 · **Commit:** `42cbb22b`.
- **Scope:** motherbee and the three spokes (core): SY.deploy and SY.admin, with the SDK's Cloud
  catalog texts, Archi's handbook and the docs. Branches `coa/a435-rollback-to` (`b54f6ff6`,
  `841704c9`) and `coa/a433-cloud-catalog` (`94be0e28`, `42cbb22b`), CI green on each and on the two
  together.
- **Why:** the operator's calls of 2026-12-04 on 0.1.186's findings: A-434 and A-435 as
  recommended, and on A-433 *"saca lo que no vaya"*, whose premise turned out wrong.
- **What changed:**
  - **SY.deploy (A-434, A-435):** a going back takes one of the last three versions but the current
    one and those with its content (`earlier_versions`), so `rollback_to` and `to` leave out the
    version a going back took and the version the way out of a failed upgrade ran. A failed
    deployment with no version to go back to is told its way out: `cd_upgrade` to the version it
    runs, no blank changed, which makes the next version with that content.
  - **SY.admin (A-433):** its `list_cloud_actions` (101,702 bytes, at its test's 100 KiB edge) went
    with its builders, summary, mesh access, size test and the parity script's entry: Cloud's door
    answers `list_cloud_actions` from the SDK's catalog and never asked SY.admin's, since io.cloud's
    relay + local framework (2026-08-21). Registry 36, 139 actions.
  - **Docs:** the design (§3.2, §3.4, D5, §10), SY.deploy's and SY.admin's pages, Cloud's contract
    (§5.9, §9 0.1.187), SY.admin's help, the SDK's catalog and Archi's handbook.
- **Build:** on fb-build 00:16:57–00:42:53Z (25.9 min); published in 18 s.
- **The deploy:** the mark at 00:43:30Z; `ops deploy 0.1.187 --snapshot pre-rollback-0-1-187 --drop
  pre-versions-0-1-186` in 253 s: snapshots 32.9 s, the motherbee's apt 111.7 s, its admin on the
  version 45.6 s, the spokes answering 9.6 s, the installation update call 22.7 s, the hives on the
  target 14.9 s (worker1 last, 36.2 s after the call), health 6.6 s, clean.
- **Checked on 8.x (the gate, gate0287, 00:47:58–00:51:33Z; `scratchpad/gate-tools/r187_gate.py`,
  git-ignored; 32 PASS, 1 FAIL; 2 model calls, Archi's releases; each step alone):**
  - **The smoke:** a throwaway node RUNNING in 5.6 s on 0.1.187 (`run_node` 1.6 s), stopped; a
    stopped one reads STOPPED.
  - **A-433:** SY.admin's catalog lists registry 36, 139 actions, no `list_cloud_actions`; its help
    answers `ACTION_NOT_FOUND` (1.53 s); the door's `list_cloud_actions`, SY.cloud's, 40 ops in 0.77
    s. The full catalog, 570,267 bytes, answers in 0.07–0.12 s on the motherbee; the gate's 10.2 s
    read was the guest agent carrying it.
  - **The standing ED** active (version 1), its conscious RUNNING.
  - **Archi's releases:** `gate-versions` 1 (billing and crm, and the door) and 2 (1 with billing's
    `behavior` carrying a field ai.generic refuses), each staged and confirmed (34.5 s, 34.1 s).
  - **A gate ED** (`ed7nvomfph`, `dp3fjqakcc`) active in 2.9 s; version 1 into it active in 6.1 s,
    `rollback_to` empty.
  - **A failed upgrade (A-434):** to 2, accepted in 0.82 s, failed 2.0 s later at
    `node_control_config_set:billing` (`invalid_config`), `current` 1. `cd_rollback` answered
    `INVALID_REQUEST` in 0.53 s: "the deployment has no version to go back to: it has run one
    version only; a failed run is left by cd_upgrade to the version it runs, no blank changed".
  - **The way out (A-434, A-435):** `cd_upgrade` to 1, accepted in 1.27 s, active 1.9 s later (its
    one step `record_active`): version 2 with version 1's hash. `rollback_to` empty (0.1.186 gave
    [1]); a going back to 1 refused in 0.55 s ("its last three versions hold no content but the
    one it runs"), nothing moved.
  - **A blank alone:** version 3, another hash, the door compiled (3.5 s); `rollback_to` [2, 1];
    5.6 s.
  - **A going back (A-435):** `cd_rollback` without `to`: version 4, `back_to` 2, version 2's hash;
    6.5 s. `rollback_to` [3] (0.1.186 gave [3, 2]); a going back to 2 refused in 0.56 s, naming 3.
  - **Clean:** the gate ED removed through the door (3.8 s), its two records forgotten, its five
    ILKs purged; Archi's two releases deleted; the smoke node purged; the session deleted.
    SY.deploy's copies kept `gate-versions` 2, the failed target the way out replaced, which no
    record held (FAIL): FINDINGS A-436. SY.deploy restarted (3.1 s), answering 3.3 s later: plain-ed
    4's copy alone; the standing ED active.
- **The timeline (`ops timeline` since the mark):** no ERROR; 107 WARN, the deploy's usual:
  SY.storage's readiness probe retried 19 times in 10.6 s while it restarted on SY.vault's boot
  re-announcement (A-420, as in 0.1.186), worker1's identity delta stream reconnecting while the
  motherbee's SY.identity restarted (14), EGRESS_MOTHERBEE_BYPASS (10), the gate ED's nodes
  disconnecting at its removal (6), the WAN link and the RPC clients reconnecting through the
  restarts, hive.yaml's notes.
- **Rollback:** snapshot `pre-rollback-0-1-187`. The records did not change: with `apt install
  fluxbee=0.1.186` alone, `rollback_to` offers a twin again and SY.admin answers
  `list_cloud_actions` again; Cloud's door is the same.

## 0.1.186 — deployment versions, Release 1 (docs/deployment-versions-v1.md)

- **Date:** 2026-12-04 · **Previous version:** 0.1.185 · **Commit:** `63c413a3`.
- **Scope:** motherbee and the three spokes (core): SY.deploy, the core library
  (`solution_package`, `package_store`), SY.architect, SY.admin, SY.cloud, the SDK and the docs.
  Branch `coa/deploy-versions`, parts 1 to 6 (`fef8584c`, `e9bdfdb8`, `3843cad8`, `a2c16fc6`,
  `e6f206c4`, `fd7ca494`, `63c413a3`), CI green on each.
- **Why:** the operator's design of 2026-12-04 (docs/deployment-versions-v1.md, `73e4a7ad`): a
  deployment's versions recorded by hash, each run that ends well a new version; one deployment's
  upgrade in place and its going back; the four points of its review decided (§9). Release 1 of
  three; the group update (Release 2) and the runtime's and config's checks (Release 3) are not
  built.
- **What changed:**
  - **SY.deploy, versions (D1 to D3):** a version is the package and the blanks' values, its hash
    the sha256 of both; the record holds `versions`, `current` and a run's `target`; the state
    `upgrading`; a failure names its operation (`upgrade`, `rollback`) and `current` stays.
  - **`cd_upgrade` (D4), in place:** checked as a new order; the version the deployment runs taken
    on its own copy (offered or not), any other only as offered; the ED's own blanks refused
    (`BLANK_INVALID`); each role keeps its node. Each node's config is set live where its runtime
    takes it (ai.generic's `behavior`), else with a restart, and an IO is never restarted (D8); a
    node the version adds is launched, one it drops retired (its ILK marked `node_retired`) and
    taken back on its own ILK by a later version.
  - **`cd_rollback` (D5):** to one of the last three versions but the current one, as a new
    version with its `back_to`; a version withdrawn or no longer in the catalog taken all the same,
    with a `warning`.
  - **Copies (D7):** each held by the first order, the target and the last three versions; removed
    at `cd_forget` and at SY.deploy's start. A request key names one order in its tenant, births
    and orders in place alike.
  - **Archi:** the catalog's corner closed: a release is refused at staging and at write
    (`VERSION_IN_USE`) for a version a deployment runs or can go back to with another content; the
    listing says why a version is not offered.
  - **SY.admin and Cloud:** `cd_upgrade` and `cd_rollback` (`POST /cd/deployments/{id}/upgrade` and
    `/rollback`), Archi's through the operator's SCMD (`confirmation_required`), registry 35 (140
    actions); Cloud's door, 40 actions, its tenant's deployments only; `cd_get` shows `versions`,
    `current`, `rollback_to` and a run's `target`, `cd_list` the versions without their values.
  - **Docs:** SY.deploy's, SY.admin's and SY.architect's pages, Archi's handbook, Cloud's contract
    (§5.9 `cd_upgrade` / `cd_rollback`, §9 0.1.186) and the design's §10, what the build settled.
- **Build:** on fb-build 22:47:43–23:15:24Z (27.7 min); published in 14 s.
- **The transition** (the operator's call, before the deploy; 23:16:11–23:16:40Z, 29 s, 8 PASS):
  8.x's three deployments, two of them Fluxbee Cloud's. The two groupings still running removed
  through SY.admin (Cloud's ED `ed2g7bfq7k` in `pruebas`, 7.3 s; the standing ED `ed6hlwrsjs`, 3.1
  s) and the three records forgotten (`dp5z3d3sfl` 2.13 s; `dp67xxc7nq`, Cloud's, removed already,
  1.79 s; `dp7amzgf6k` 1.47 s); SY.deploy held none and no copy. The standing ED's person and
  conscious purged (1.42 s, 1.62 s), its blanks kept for its rebirth; Cloud's two EDs' ILKs left
  marked, as Cloud's.
- **The deploy:** the mark at 23:16:46Z; `ops deploy 0.1.186 --snapshot pre-versions-0-1-186 --drop
  pre-onestore-0-1-185` in 307 s: snapshots 32.7 s, the motherbee's apt 159.8 s, its admin on the
  version 47.1 s, the spokes answering 10.3 s, the installation update call 22.5 s, the hives on
  the target 19.6 s (worker1 last, 40.7 s after the call), health 6.4 s, clean.
- **Checked on 8.x (the gate, gate0286, 23:22:24–23:29:07Z; `scratchpad/gate-tools/r186_gate.py`,
  git-ignored; 61 PASS, 1 FAIL, the gate tool's; 4 model turns, Archi's releases; each step
  alone):**
  - **The smoke:** a throwaway node RUNNING in 5.5 s on 0.1.186 (`run_node` 3.9 s), stopped; a
    stopped one reads STOPPED.
  - **The standing ED born again** through the door (plain-ed 4, `pruebas`, worker1, its old
    blanks): accepted in 1.00 s, `ed7ci2cfjs` (`dp24j2eixz`) active in 2.9 s; `cd_get` and
    `cd_list` (0.64 s): version 1 (`deploy`), `rollback_to` empty, no values in the list.
  - **Archi's releases:** `gate-versions` 1 (billing and crm, two agents, and the door) and 2
    (billing on another model, erp in crm's place, the door's text) through Archi's chat, each
    staged and confirmed (29.7 s, 31.8 s); Archi checked the door with sample values first and
    named 2's role changes. The door's `cd_catalog` (0.58 s) listed both.
  - **Version 1 into a gate ED** (`ed6t5rw7y5`, born in 3.5 s): active in 14.1 s.
  - **`cd_upgrade` 1 → 2** (accepted in 0.71 s, active 9.1 s later): billing's config set live (57
    ms; claude-opus-5-5, the same process: no restart); erp launched and working for the ED; crm
    stopped and retired, its ILK marked `node_retired`; the door compiled again (3.7 s); versions
    1 and 2, `rollback_to` [1]. The gate tool read billing's config wrong (a pair taken for the
    config: FAIL); read again with the tool fixed: PASS.
  - **A blank alone** (`desk_name`, version 2 again): version 3, version 2's package hash and its
    own; only the door compiled (4.2 s); 9.1 s.
  - **`cd_rollback` to 1:** version 4, `back_to` 1, version 1's hash; crm back on its own ILK
    (`restore_ilk`), erp retired, billing back on claude-sonnet-5-5; 9.3 s.
  - **A withdrawn version:** the SCMD withdraw of 2 (3.27 s); an upgrade to it `SOURCE_NOT_FOUND`
    (0.55 s), nothing moved; a going back to version 3 (2's content) taken with its warning
    ("gate-versions version 2 is withdrawn: ..."): version 5, 9.6 s.
  - **A failed upgrade:** `gate-versions` 3 (billing's `behavior` with an unknown field) released;
    Archi named the field before the CONFIRM, which the package's check takes (Release 3's). Its
    upgrade failed at `node_control_config_set:billing` (`invalid_config`: unknown field) 1.9 s
    after its answer, `current` 5, nothing else moved; the same order again resumed and failed at
    the same step (2.6 s); `cd_upgrade` to the version it runs (2, withdrawn, on its copy) ended
    well in 2.9 s, its one step `record_active`: version 6 with version 5's hash (A-434's way).
    After it, `rollback_to` [5, 4] offered 5, version 6's own content, and a going back to it
    answered `INVALID_REQUEST` (0.58 s): FINDINGS A-435.
  - **Another tenant:** `cd_upgrade` and `cd_rollback` `NOT_FOUND` (0.69 s, 0.80 s), nothing moved.
  - **The copies:** SY.deploy restarted (3.7 s), answering 4.4 s later: the failed target's copy
    (`gate-versions` 3) gone, 1, 2 and plain-ed 4 kept; the capability active on version 6.
  - **A version deleted:** the SCMD delete of 1 (3.94 s); a going back to version 4 (1's content)
    taken with its warning ("no longer in the catalog"): version 7, 9.0 s. Archi refused another
    content under `gate-versions` 1 at staging (`VERSION_IN_USE`, 19.8 s) and released nothing
    under another number.
  - **The standing ED** active (version 1), its conscious RUNNING.
  - **Clean:** the gate ED removed through the door (7.6 s), its two records forgotten, its six
    ILKs purged; Archi's releases deleted; SY.deploy's copies: plain-ed 4 alone; the smoke node
    purged; the gate's Archi sessions deleted. Identity holds four marked ILKs, the persons and
    consciouses of Cloud's two EDs.
- **The timeline (`ops timeline` since the mark):** no ERROR; 103 WARN, the deploy's usual:
  worker1's identity delta stream reconnecting while the motherbee's SY.identity restarted (17),
  EGRESS_MOTHERBEE_BYPASS (5), SY.cloud's door channel registered again while the mesh started
  (3), the WAN links and the RPC clients reconnecting through the restarts, SY.architect waiting
  for the vault (2), hive.yaml's notes.
- **Rollback:** snapshot `pre-versions-0-1-186`. With `apt install fluxbee=0.1.185` alone, 0.1.185's
  SY.deploy reads 0.1.186's records as its own (it ignores the versions, the target and the nodes'
  `config` and `retired`, so a retired node reads as one of its deployment's), but lists a record
  `upgrading` at that moment as unreadable (a state it does not know). The standing ED's record
  reads whole.
- **What stays on 8.x:** the root tenant; `pruebas` with its two AI keys, AI.pruebas@worker1, the
  stopped AI.gate0233 and the standing ED, now `ed7ci2cfjs` (`dp24j2eixz`, until io.imap's gate);
  the archi exposure; Cloud's door; Cloud's tenant `tnt:30627ee2…` and the four marked ILKs of
  Cloud's two EDs.

## 0.1.185 — the package catalog from one store (FINDINGS A-427)

- **Date:** 2026-12-04 · **Previous version:** 0.1.184 · **Commit:** `fb20e847`.
- **Scope:** motherbee and the three spokes (core): the core library (`package_store`), SY.deploy,
  SY.architect, SY.admin, SY.cloud, the SDK, the factory reset and the .deb's texts. Branch
  `coa/one-store`, parts 1 to 5 (`7ea8f22f`, `4af1ce36`, `b14b1331`, `379b04e6`, `fb20e847`),
  CI green on each.
- **Why:** A-427: a withdrawal or a deletion of a package version lasted until Archi's next start,
  since Archi published its whole CI at each start, and a version the .deb stopped shipping stayed
  offered until it was removed by hand: two writers of one datum. The operator's call on
  2026-12-04: one store, which Archi writes and SY.deploy reads
  (docs/package-catalog-one-store-v1.md); its details (§5, P1 to P6) OK'd the same day.
- **What changed:**
  - **One reader** in the core library (`src/package_store.rs`) of the two stores, the .deb's
    (`/usr/share/fluxbee/solutions`) and Archi's releases (`state/packages`), for Archi's listing
    and SY.deploy's catalog alike; the withdrawals' file (`state/packages/withdrawn.json`), Archi's
    alone, written whole, and one that does not read offers nothing.
  - **SY.deploy:** its catalog is the stores, read at each `cd_catalog` and `cd_deploy`; an order
    pins its version's copy under `sources/`, and a copy goes with the last record that names it.
    `cd_publish`, `cd_unpublish`, `cd_delete_source`, `published/`, the versions kept,
    `SOURCE_IN_USE` and `CATALOG_NOT_READY` out.
  - **Archi:** the listing with each package's state (offered, withdrawn, refused, not offered);
    a release checked whole at staging, written once at CONFIRM and offered at once; three
    versions kept (`VERSION_TOO_OLD` for an older one); the operator's three SCMDs
    (`POST /architect/packages/{id}/{version}/withdraw` and `/offer`,
    `DELETE /architect/packages/{id}/{version}`), recorded in the chat's operations, never the
    AI's; the publish loop out.
  - **SY.admin:** the three actions out, the registry at 34 (138 actions). **Cloud:**
    `cd_catalog` as before; `CATALOG_NOT_READY` gone (its contract's §9, 0.1.185).
- **Build:** on fb-build 15:43:11–16:08:01Z (24.8 min); published in 14 s.
- **The deploy:** the mark at 16:08:32Z; `ops deploy 0.1.185 --snapshot pre-onestore-0-1-185 --drop
  pre-maint-0-1-184` in 279 s: snapshots 30.5 s, the motherbee's apt 135.0 s, its admin on the
  version 41.2 s, the spokes answering 10.5 s, the installation update call 27.4 s, the hives on
  the target 19.2 s (worker1 last, 44.5 s after the call), health 7.6 s, clean. SY.deploy's first
  start on 0.1.185 logged nothing but its start: the one copy its store held, plain-ed 4, is the
  standing ED's record's.
- **P5, by hand** (the design's §5): SY.deploy's `published/` (one file, plain-ed 4's publication,
  12 KB) removed on the motherbee in 1.6 s at 16:13:44Z. `sources/` holds plain-ed 4 alone, one
  record. No code reads the old layout.
- **Checked on 8.x (the gate, gate0285, 16:13:24–16:16:23Z; `scratchpad/gate-tools/r185_gate.py`,
  git-ignored; 29 PASS, 0 FAIL; no model call; each step alone):**
  - **The smoke:** a throwaway node RUNNING in 9.9 s on 0.1.185, stopped; a stopped one reads
    STOPPED.
  - **The catalog from the files:** the door's `cd_catalog` lists plain-ed 4 (0.63 s), its hash
    the standing ED's copy's; Archi's listing: plain-ed 4 offered, store `system`, no withdrawals
    error; Archi's status: `offered` 1, `withdrawn` 0, nothing refused.
  - **A-427's proof:** the SCMD withdraw of plain-ed 4 (3.51 s through the guest agent), recorded
    `succeeded`, with Archi's log line for the operator's change. The door's catalog left it out
    (2.63 s at the client; the hive answered in 14 ms: the rest was the way to the door), and a
    `cd_deploy` of it answered `SOURCE_NOT_FOUND` (0.83 s), nothing recorded. Archi's listing:
    withdrawn, by the operator; withdrawn again: nothing changed. **SY.architect restarted** (3.2
    s): still withdrawn 2.4 s later; **SY.deploy restarted** (3.1 s): the door's catalog empty 0.5
    s later. Offered again (recorded): the door's catalog listed it (0.55 s).
  - **A shipped version's deletion:** refused `PACKAGE_SHIPPED`, recorded as failed; still
    offered. A withdrawal of a version no store holds (plain-ed 9): `NOT_FOUND`.
  - **The standing test ED** (dp7amzgf6k, plain-ed 4 in `pruebas`): active through it all, its
    conscious RUNNING.
  - **An ED born, removed and forgotten:** active in 5.8 s, removed through the door in 3.2 s,
    forgotten through SY.admin (`cd_forget`, 1.87 s); plain-ed 4's copy stays, since the standing
    ED's record names it.
  - **Clean:** the throwaway's person purged; its conscious's retired ILK purged by hand (the gate
    tool read the node's ILK at the wrong key, `ilk_id` instead of `identity.ilk_id`, fixed in the
    tool); the smoke node purged; the gate's Archi session deleted. Identity holds no marked ILK.
- **The timeline (`ops timeline` since the mark):** no ERROR. The deploy's usual WARNs: SY.vault's
  restart re-announced its secrets, and SY.identity and SY.storage restarted for it (A-420);
  worker1's identity delta stream reconnected while the motherbee's SY.identity restarted.
- **Rollback:** snapshot `pre-onestore-0-1-185`. With `apt install fluxbee=0.1.184` alone, 0.1.184's
  SY.deploy finds its copy of plain-ed 4 with no publication (`published/` is gone), and 0.1.184's
  Archi publishes the .deb's packages again at its start; the withdrawals' file is not read by
  0.1.184. The standing ED runs on its copy either way.
- **What stays on 8.x:** the root tenant; `pruebas` with its two AI keys, AI.pruebas@worker1, the
  stopped AI.gate0233 and the standing ED (until io.imap's gate); the archi exposure; Cloud's door.

## 0.1.184 — the ED's settings, the maintenance release, and a purge's and an unpublish's leftovers (FINDINGS A-423, A-425, A-426)

- **Date:** 2026-12-04 · **Previous version:** 0.1.183 · **Commit:** `3ff94dab`.
- **Scope:** motherbee and the three spokes (core): SY.identity, SY.admin, SY.cloud, SY.deploy,
  SY.architect, ai.generic, the SDKs and the solution packages. Branches `coa/ed-settings` (parts 1
  to 5), `coa/maintenance` (parts A to C) and `coa/purge-leftovers`, CI green on each.
- **Why:** the ED's settings edit Cloud asked for (docs/digital-executive-v1-cloud-asks.md §1),
  decided with the operator on 2026-12-03; the operator's call on 2026-12-04 to take out what is old
  and the test data (*"mejor saca un .deb haciendo mantenimiento"*); and two leftovers 8.x's cleanup
  found (A-425, A-426), in the release at the operator's call.
- **What changed:**
  - **The ED's settings:** an ED's zone, country, region and default language live in its person's
    document. SY.identity's `settings` mode writes them, with an IANA check; Cloud's
    `set_ed_settings` (op 38) reaches it through SY.cloud and SY.admin, narrowed to the settings of
    an ED of the claimed tenant; Archi and the operator have `set_person_document`. ai.generic reads
    the settings from the document, live. plain-ed 4 is the birth's package, with no
    `additional_languages` (A-423); plain-ed 3 left (a clean cut).
  - **The maintenance:** plain-ed 1, 2 and 3, WhatsApp's blank type and `NUMBER_TAKEN`, the person
    document's `channels` and the old IO nodes' specifics out of the code; SY.deploy's
    housekeeping, `cd_delete_source` and `cd_forget` (the operator's and Archi's, never Cloud's);
    14 scripts, four diag bins, `nodes/test` and two examples out of the repo.
  - **A-425:** a purge removes the purged people's documents (the primary; Syncthing the replicas).
  - **A-426:** an exposure's unpublish deletes its two keys from the vault.
- **Build:** on fb-build 06:24:37–06:52:34Z (28.0 min); published in 13 s.
- **The deploy:** the mark at 06:53:17Z; `ops deploy 0.1.184 --snapshot pre-maint-0-1-184 --drop
  pre-cleanup-0-1-184` in 284 s: snapshots 37.0 s, the motherbee's apt 115.8 s, its admin on the
  version 43.5 s, the spokes answering 18.4 s, the installation update call 32.0 s, the hives on
  the target 18.6 s (worker1 last, 46.8 s after the call), health 8.4 s, clean.
- **8.x's test data, phase 2** (the operator's *"Borra todo vos"*, with the release's own
  functions, before the gate): SY.deploy's store held 11 package versions and 72 records of removed
  deployments with their journals (584 KB). Ten versions deleted (`cd_delete_source`: email-imap 1,
  gate-a375 1 to 3, gate-a414 1, gate-billing 1, plain-ed 1 to 3, whatsapp 1) and the 72 records
  forgotten (`cd_forget`): 82 calls in 110.5 s, 1.0 to 2.4 s each through ops.py's guest-agent
  path, none failed. The store holds plain-ed 4 alone, no record, no journal, and the catalog is
  plain-ed 4. The three copies 0.1.184 no longer reads (plain-ed 1 and 2, whatsapp 1) were logged
  as left out at SY.deploy's start, until their deletion. The eight documents of people purged
  before A-425's fix removed by hand on the motherbee (2.3 s), worker1's by Syncthing.
- **Checked on 8.x (the gate, gate0284, 06:59:10–07:08:05Z; `scratchpad/gate-tools/r184_gate.py`,
  git-ignored; 41 PASS, 2 FAILs of the gate tool, redone; 4 model calls; each step alone):**
  - **The smoke:** a throwaway node RUNNING in 9.4 s on 0.1.184, stopped; a stopped one reads
    STOPPED.
  - **Cloud's catalog:** plain-ed 4 alone (0.56 s); `list_cloud_actions` 38 ops with
    `set_ed_settings`; `cd_deploy` with plain-ed 3 `SOURCE_NOT_FOUND`, and with
    `additional_languages` or a zone that is not IANA `BLANK_INVALID`, each detail naming it;
    nothing recorded.
  - **The standing test ED** (plain-ed 4 in `pruebas`, AI.ed6hlwrsjs@worker1; it stays until
    io.imap's gate): active in 4.2 s. Its conscious composed its definition 24 s after the order,
    once the assets reached worker1 (it polls every 10 s; identity confirmed its person at +14 s),
    with its settings from its document and the zone Buenos Aires. The tool checked 5 s after
    `active`, too early: the two FAILs, redone. Nothing reaches it in that window today, since an
    ED is born with no channel.
  - **A task, then the zone:** a turn through a throwaway mesh client playing an email IO (2 model
    calls) set a task for Tuesday 09:00 in Buenos Aires, due 12:00Z in SY.timer. `set_ed_settings`
    Europe/Madrid through the door answered in 0.60 s; the conscious took the zone 17.8 s after
    the document's write (Syncthing delivered the file in 10.3 s, then its next poll), with no
    restart: **A-428**. `cd_tree` shows the new zone, the same settings again answer the same hash,
    and `cd_get`'s blanks stay the birth's. A second turn (2 model calls): the task "at 13:00 in
    Madrid, the same time" as Tuesday 09:00 in Argentina, its instant unchanged; the ED closed it
    in the same turn. The zone back to Buenos Aires.
  - **Refusals:** a zone that is not IANA and a whole document `INVALID_REQUEST`; a person's ILK,
    the conscious's node ILK and an unknown ILK `ILK_NOT_FOUND`.
  - **A removed deployment forgotten:** a throwaway ED born, removed through the door (3.4 s) and
    forgotten through SY.admin (`cd_forget`, 1.34 s); `cd_get` `NOT_FOUND`.
  - **A-425:** that ED's person purged through SY.admin (1.87 s): its documents left the
    motherbee at once and worker1 within 23 s. Its conscious's retired ILK purged too (no history).
  - **A-426:** a test exposure published (0.70 s), enabled (a key in slot a) and unpublished
    (0.81 s): both slots `KEY_NOT_FOUND`.
  - **Clean:** the test person (`register_human`) marked and purged, the smoke node purged.
- **Found:** A-428 (low): an ED takes a settings change in about 20 s, not the 10 s Cloud's contract
  said. The contract and Archi's handbook corrected (`5144499b`); a faster path is the operator's
  call.
- **The timeline (`ops timeline` since the mark):** no ERROR but SY.deploy's three unreadable
  copies (above). SY.vault's restart re-announced its secrets, and SY.identity and SY.storage
  restarted for it (A-420); SY.cloud's door registration failed once, then held. Archi's CI
  publish retried twice while SY.admin and SY.deploy restarted, then passed. worker1's Syncthing
  failed once to delete `wf.engine/0.1.183` (not empty yet) and deleted it at its next pass. During
  the gate, worker1's orchestrator could not read the identity SHM once (a seqlock wait past its
  5 ms, A-303's class) at the throwaway ED's launch, and launched its conscious as before.
- **Rollback:** snapshot `pre-maint-0-1-184`. With `apt install fluxbee=0.1.183` alone the standing
  ED loses its definition: its plain-ed 4 asset carries no settings, which ai.generic 0.1.183
  refuses (docs/digital-executive-v1-cloud-asks.md §3); and 0.1.183's SY.deploy would find only
  plain-ed 4, which it was not built for (plain-ed 1 to 3 are deleted).
- **What stays on 8.x:** the root tenant; `pruebas` with its two AI keys, AI.pruebas@worker1, the
  stopped AI.gate0233 and the standing ED (until io.imap's gate); the archi exposure; Cloud's door.

## 0.1.183 — no runtime pin in SY.deploy, and needrestart's exclusion on the spokes (FINDINGS A-417, A-418)

- **Date:** 2026-12-03 · **Previous version:** 0.1.182 · **Commit:** `fd9e1181`.
- **Scope:** motherbee and the three spokes (core): SY.deploy, the solution package's format
  (`src/solution_package.rs`) and sy-orchestrator. Branches `coa/spoke-needrestart` (A-418) and
  `coa/no-runtime-pin` (A-417), CI green on each.
- **Why:** 0.1.182's timeline found two EDs down since 2026-12-02 07:00Z: SY.deploy had pinned
  each node to the runtime version current at its deployment, the .deb keeps only the current
  one, and an unattended upgrade's needrestart on worker1 (no exclusion there, A-418) restarted
  them onto deleted binaries. The operator decided on 2026-12-03: no pin; *"current es funciona
  con el que esta ahora"*, a package's author may name a node's exact version case by case, and
  what the .deb brings is always `current`. The three EDs were lifted before the release, at
  05:32:56Z, by SY.admin's `set_node_config` (`requested_runtime_version` `current`).
- **What changed:**
  - **A-417:** a package's AI or IO node may name `runtime_version`, `current` unless it names one
    (a WF names none). SY.deploy checks it against the manifest (`RUNTIME_NOT_AVAILABLE` for a
    version the installation lacks) and launches it as named; its record names no version, the
    desired state takes it from the package's copy, so the records written before need no
    conversion. `cd_get`, `cd_list` and `cd_tree` name a node's version only in its `status`.
    Texts: the ED design's §5.6, stage 2's §3.2, docs/nodes/sy-deploy.md, Archi's handbook (a
    pin on a runtime of the .deb ends at its next release) and Cloud's contract (§5.9, §9 0.1.183).
  - **A-418:** a spoke's orchestrator writes `/etc/needrestart/conf.d/fluxbee.conf` (the .deb's
    bytes, compiled in) with its core units, at each boot and each core update; a motherbee
    leaves it to the .deb.
- **Build:** on fb-build 05:54:56–06:15:23Z (20.5 min); published in 13 s.
- **The deploy:** the mark at 06:15:55Z; `ops deploy 0.1.183 --snapshot pre-nopin-0-1-183 --drop
  pre-sy-0-1-182` in 254 s: snapshots 32.2 s, the motherbee's apt 122.4 s, its admin on the
  version 40.1 s, the spokes answering 9.5 s, the installation update call 21.7 s, the hives on
  the target 15.1 s (worker1 last, 35.6 s after the call), health 6.4 s, clean.
- **The EDs moved on their own:** worker1's orchestrator, still 0.1.182, saw `current` move and
  relaunched the three EDs on 0.1.183 at 06:19:12Z, 197 s after the mark, about 0.35 s each and
  6 s before worker1's core update; the router's restart in that update only reconnected them.
- **Checked on 8.x (the gate, gate0283, 06:20:30–06:21:36Z; `scratchpad/gate-tools/r183_gate.py`,
  git-ignored; 19 PASS, 1 SEE; no model call; each step alone):**
  - **The smoke:** a throwaway node RUNNING in 5.4 s on 0.1.183, stopped; a stopped one reads
    STOPPED.
  - **The three EDs** (Pedro Live, AI.ed6dsqkrd6, AI.ed2mgrduqf): RUNNING and HEALTHY, requesting
    `current`, running ai.generic 0.1.183, untouched by the gate.
  - **An ED** born through SY.cloud in 4.6 s: its conscious requested `current` and runs 0.1.183;
    `cd_get`'s nodes are `{ilk_id, node_name, role, runtime, work_role}`; `cd_list` (0.74 s) and
    `cd_tree` (1.45 s) name no `runtime_version` outside a node's `status`, which says 0.1.183.
    Removed in 3.4 s.
  - **needrestart:** the motherbee and the three spokes hold the .deb's bytes; each spoke's
    orchestrator logged the write once, in its core update (egress1 +202.9 s, ingress1 +207.2 s,
    worker1 +210.5 s from the mark).
  - **SEE:** worker1's managed nodes, before and after: every ED's AI follows `current`; the two
    IO.imap nodes of the old email connections keep their pins to io.imap (gone since 0.1.179),
    STOPPED as they were.
- **The timeline (`ops timeline` since the mark):** no ERROR. SY.vault's restart re-announced its
  secrets, and SY.identity and SY.storage restarted a second time for it, about 5 s after their
  release restart; SY.cloud's door registration failed four times meanwhile and then held:
  **A-420** (low), also in 0.1.182's deploy.
- **Rollback:** snapshot `pre-nopin-0-1-183`. With `apt install fluxbee=0.1.182` alone, its
  SY.deploy cannot read a record 0.1.183 wrote (a node there names no `runtime_version`, which
  0.1.182 requires): it lists the file as unreadable and leaves that deployment out. On
  2026-12-03 those are three records, all `removed`: the gate's ED and the two old email
  connections taken out after the gate; the three EDs' founding records are as 0.1.182 wrote them.
- **After the gate (the operator's call, 2026-12-03):** the old IO nodes left PROD, so the channel
  IOs start from zero. The two old email connections removed through Cloud's door (`cd_remove`:
  Pedro Live's in 4.8 s, AI.ed6dsqkrd6's in 2.9 s; each IO retired, its ILK marked);
  IO.slack.gate0192@motherbee and IO.gate0237u@worker1, STOPPED on a runtime gone since 0.1.179,
  retired through SY.admin (`kill_node` with `retire_instance`, 4.7 s and 3.0 s); three leftover
  directories of gate0195's mesh clients that no node owned removed on worker1. No IO node is left
  on the four hosts; the channels' credentials stay in the vault (lab/logbook/2026-12-03.md).

## 0.1.182 — io.cloud, io.web and io.blob become SY services (docs/io-to-sy-v1.md), and the operator's brake

- **Date:** 2026-12-03 · **Previous version:** 0.1.181 · **Commit:** `5ce31a04`.
- **Scope:** motherbee and the three spokes. Three new SY services on the motherbee, SY.cloud,
  SY.web and SY.blob (`nodes/sy/`), systemd units of the .deb, role-gated to the motherbee, each
  with a system ILK; the io.cloud, io.web and io.blob runtimes leave the package. Branch
  `coa/io-to-sy`, CI green.
- **Why:** the SY talk (2026-12-02, its eight points decided): the three are the installation's own
  services, not managed nodes. The operator: *"no hay problema de ser backcompatible, borrás y
  rehacés todo, después informamos a cloud que arregle"*, and the brake in this release with the
  handbook.
- **What changed:**
  - **The services:** started by the orchestrator in the core's order; it refuses SY.* for spawn,
    kill and remove. SY.cloud is Fluxbee Cloud's door, admitted by its exact name
    (`SY.cloud@motherbee`) where IO.cloud was by its prefix: SY.admin, SY.identity, the
    frontdesk, the router's edge data path and the edge's row owner. SY.web keeps port 9200 and
    the `IO_WEB_*` protocol; SY.blob's publication ledger is one fixed path in the SDK, which the
    orchestrator's blob GC reads.
  - **A-399, by deletion:** `get_ilk` by email answers the ED, else the installation-wide
    account, else nothing; `matches` and the tenant scope's fallback are gone. A-256 by deletion:
    SY.cloud's contract has one field, `io.edge_node`.
  - **The brake:** `close_all_exposures` (SY.admin; `POST /web/exposures/close`, or one plan step
    with no args; the mesh: nobody; registry 32, confirmation required): closes every enabled
    exposure at once, its links and sessions cut, the exposures still published.
  - **Texts:** SY.admin's page, Archi's handbook (with a note that no channel IO runtime is
    installed, A-416), the new pages docs/nodes/sy-cloud.md, sy-web.md and sy-blob.md, Cloud's
    contract (docs/io-cloud-api.md §9, 0.1.182).
- **Build:** on fb-build 03:34:09–04:02:44Z (28.6 min); published in 19 s.
- **The deploy:** the mark at 04:03:32Z; `ops deploy 0.1.182 --snapshot pre-sy-0-1-182 --drop
  pre-a383-0-1-181` in 306 s: snapshots 34.0 s, the motherbee's apt 151.0 s, its admin on the
  version 48.6 s, the installation update 26.7 s, the hives on the target 14.8 s (worker1 last, at
  39.3 s), health 12.6 s, clean.
- **The move on 8.x, after the deploy (each step alone, from the gate tool):**
  - IO.cloud, IO.web and IO.blob retired (`kill_node` with `retire_instance`: 4.9 s, 3.0 s,
    1.7 s), their ILKs marked, their secrets kept.
  - SY.web served port 9200 at 04:09:31.3Z, the second IO.web left it (its boot's `listen_failed`
    retried); SY.blob HEALTHY; SY.cloud `DEGRADED missing_edge_node` until its door.
  - Cloud's door published on SY.cloud (`publish_cloud_endpoint`, 1.5 s): the contract's URL
    `/e/ich:c0036cdf-e50d-5003-98e5-6f8058090a92`, a new token in a 0600 file for Cloud; SY.cloud
    HEALTHY.
  - IO.cloud's old door stayed open on SY.edge@ingress1, answering `502 HANDLER_UNREACHABLE`: a
    node's removal closes no edge row (A-419). Closed with the operator's `unexternalize` (1.54 s),
    then `404`.
- **Checked on 8.x (the gate, gate0282, 04:08–04:18Z; `scratchpad/gate-tools/r182_gate.py`,
  git-ignored; 34 PASS; one model call; each step alone with a time limit):**
  - **The smoke:** a throwaway node RUNNING in 7.6 s on 0.1.182, stopped; a stopped one reads
    STOPPED.
  - **The door:** 37 ops listed through it in 0.75 s, 2.3 s after the publish.
  - **An ED** born through SY.cloud in 4.9 s; `get_ilk` by its email `{exists: true, ilk}` and by
    an unknown one `{exists: false, ilk: null}`, no `matches` (A-399); `cd_list` pages; a signup
    with the ED's email `ADDRESS_TAKEN` in 0.49 s; the ED removed in 3.5 s.
  - **SY.web:** `web_status` acknowledged; archi (carried over) enabled in 0.89 s, its key in slot
    a owned by SY.web's system ILK; a one-time link and a session through the edge (200, 200). A
    renewal in 0.73 s wrote slot b, which the retired IO.web's ILK still owned, now SY.web's; the
    session opened before it moved to the new enablement (200).
  - **The brake:** `close_all_exposures` in 1.26 s closed archi (count 1, persisted); the live
    session went 200 → 401 0.53 s after; archi still published, closed; a second close counted 0;
    Cloud's catalog does not offer it; the executor's catalog does, confirmation required.
  - **SY.blob:** a page AI.pruebas published, fetched from the edge with 200 (26 s, one model
    call).
  - **2 FAILs of the gate tool, redone:** the birth step run outside the repo root (no `ops.py`,
    so no tenant); SY.web's ILK read from its `/status`, which never carries a SY service's system
    ILK (SY.admin's says null too), computed instead with the SDK's formula.
- **The timeline (`ops timeline` since the mark, its units now with sy-cloud, sy-web and
  sy-blob):** SY.cloud's first door registration timed out while SY.identity restarted for a vault
  notice, ensured 2.3 s later; nothing else of the move. Two older problems surfaced:
  - **A-417 (high):** Pedro Live's conscious (AI.ed7zqhtl5n, pinned to ai.generic 0.1.175) and
    AI.ed6dsqkrd6 (0.1.176) are down since 2026-12-02 07:00:11Z, failing `203/EXEC` every 5 s:
    SY.deploy pins a deployment's runtime version and the .deb keeps only the current one.
    AI.ed2mgrduqf (0.1.181) runs on its deleted binary since this deploy.
  - **A-418:** the restart came from an unattended upgrade's needrestart on worker1; the spokes
    lack the needrestart exclusion the .deb installs on the motherbee.
- **Rollback:** snapshot `pre-sy-0-1-182`. `apt install fluxbee=0.1.181` alone does not bring the
  IO nodes back: they would have to be restored and run again, and the old door published.

## 0.1.181 — an ED's email guarded on its last two paths, and a runtime that is not there (FINDINGS A-383, A-414)

- **Date:** 2026-12-02 · **Previous version:** 0.1.180 · **Commit:** `b0d5b51c`.
- **Scope:** motherbee and the three spokes; SY.identity, SY.deploy, SY.admin's codes, the Rust
  SDK's Cloud catalog. Branches `coa/a383-ed-email-guard` and `coa/a414-runtime-not-available`, CI
  green on each.
- **Why:** A-383 talked first (the operator: *"es un workaround que podría abrirse con un cambio
  pero sí, hacelo así"*); A-414 found in gate0280. The operator: deploy them before the SY talk.
- **What changed:**
  - **A-383:** `ILK_ADD_CHANNEL` of an `email` or Fluxbee Cloud login channel to a person runs
    `check_email_not_an_eds` (`ADDRESS_TAKEN`); a person holding an ED's email is not restored
    (`ILK_KEY_CONFLICT`).
  - **A-414:** a package node's runtime with no current version answers `RUNTIME_NOT_AVAILABLE`
    (not retryable; SY.admin's 404, as for `run_node`) instead of `HIVE_UNAVAILABLE`.
- **Build:** on fb-build 05:06:10–05:32:28Z (26.3 min); published in 13 s.
- **The deploy:** the mark at 05:33:08Z; `ops deploy 0.1.181 --snapshot pre-a383-0-1-181 --drop
  pre-ednoconn-0-1-180` in 260 s; health clean.
- **Checked on 8.x (the gate, gate0281, 05:38–05:45Z; `scratchpad/gate-tools/r181_gate.py`,
  git-ignored; 12 PASS; no model calls; each step alone with a time limit):**
  - **The smoke:** a throwaway node RUNNING in 8.8 s on 0.1.181, stopped.
  - **An ED** born with its email in 4.9 s; `get_ilk` by its email: the ED, `virtual`.
  - **A-383, around it:** a Cloud signup with the ED's email in upper case: `ADDRESS_TAKEN` in
    0.60 s; a person whose email is their own deleted and restored through Cloud's door. A-383's two
    paths are reached by no live flow today (no channel IO runs, and the frontdesk's add follows
    `register_human`'s own refusal, A-378): proven by their tests.
  - **A-414:** a test capability (gate-a414) whose IO runs `io.api`, deployed into the ED:
    `RUNTIME_NOT_AVAILABLE` in 0.55 s, nothing made; unpublished.
  - The ED removed in 3.6 s.
  - **1 FAIL of the gate tool:** the gates' person `gate0253@example.com` had been purged; a new
    one, `gate0281@example.com`, registered through the door (kept in pruebas for the gates), and
    the step passed.
- **Rollback:** snapshot `pre-a383-0-1-181`, or `apt install fluxbee=0.1.180` and its
  `update_installation`.

## 0.1.180 — an ED born with its email and no connector (notes §61), A-412, A-413

- **Date:** 2026-12-02 (UTC; the night of 2026-12-01 ART) · **Previous version:** 0.1.179 ·
  **Commit:** `81248976`.
- **Scope:** motherbee and the three spokes; SY.deploy, the package format (`founds.person.email`),
  the shipped solutions, SY.admin, the Rust SDK's Cloud catalog, IO.cloud, Archi's handbook, the
  package's seed and the runtime publisher. Branches `coa/a412-cd-list-summary`,
  `coa/a413-seed-retire` and `coa/ed-no-connector` (SY.deploy's part built by an agent, reviewed),
  CI green on each.
- **Why:** the operator's order of 2026-12-01: the ED first, then io.cloud/io.web/io.blob to SY,
  then channel IOs. The ED's first topic decided in chat: the email is nominal and Cloud proves it
  with its own code; always two orders; the old connection packages unpublished.
- **What changed:**
  - **The birth:** `plain-ed` 3, its email a blank of its own, checked free by the one address rule
    (`ADDRESS_TAKEN`), recorded and passed to `create_virtual_person`; one order, one deployment.
    `connections` is refused, `EMAIL_CONNECTION_REQUIRED` gone, the records lose `connections` and
    `birth` (old ones still load). An order of `plain-ed` 1 or 2 answers `INVALID_REQUEST`, naming 3.
  - **The shipped solutions:** `plain-ed` 3 alone; 1 and 2 are test fixtures
    (`src/fixtures/packages/`), `email-imap` and `whatsapp` set aside in `TOMIGRATE/` with fixture
    copies.
  - **A-412:** `list_cloud_actions`' `cd_list` summary names its paging; a test makes every `cd_*`
    summary name each param.
  - **A-413:** `publish-runtime.sh --retire-package`; the seed retires base runtimes the package
    stopped bringing, a NOTE each.
- **Build:** on fb-build 02:51:00–03:43:41Z (52.7 min); published in 13 s.
- **The deploy:** the mark at 03:44:11Z; `ops deploy 0.1.180 --snapshot pre-ednoconn-0-1-180 --drop
  pre-ed179-0-1-179` in 295 s; health clean. The seed's output named io.api, io.imap,
  io.linkedhelper, io.slack and io.wapp, each "its entry removed (nothing of it is on disk)".
- **Checked on 8.x (the gate, gate0280, 03:49–04:03Z; `scratchpad/gate-tools/r180_gate.py`,
  git-ignored; 18 PASS; no model calls):**
  - **The smoke:** a throwaway node RUNNING in 5.7 s on 0.1.180, stopped.
  - **A-413:** the five NOTEs; neither the motherbee's nor worker1's manifest names them.
  - **A-412:** the summary names `params.limit`, `params.cursor` and `next_cursor`.
  - **The birth through Cloud's door:** accepted in 0.78 s, `active` in 4.5 s, seven steps
    (`create_virtual_person` … `record_active`), no IO; `get_ilk` by its email: the ED, `virtual`;
    `cd_tree` shows it. The same email again: `ADDRESS_TAKEN` in 0.98 s. A birth with `connections`:
    `INVALID_REQUEST` in 0.54 s; one of `plain-ed` 2: `INVALID_REQUEST`.
  - **An email connection added later** (before the unpublish): `HIVE_UNAVAILABLE` at once, "the
    runtime io.imap has no current version", retryable: A-414.
  - **The unpublish** (the operator's OK): `plain-ed` 1 (0 deployments), 2 (2, their EDs keep
    running), `email-imap` 1 (2) and `whatsapp` 1 (0); Cloud's catalog offers `plain-ed` 3 alone.
  - The gate's ED removed in 3.4 s.
  - A transient stall between the Mac and 8.x stopped one run of the gate's tool (the operator saw
    it as a cut); each step then ran alone with a time limit, every one at once.
- **Rollback:** snapshot `pre-ednoconn-0-1-180`, or `apt install fluxbee=0.1.179` and its
  `update_installation` (plain-ed 3's EDs would then fail to deploy; republish 1 and 2 by hand).

## 0.1.179 — the channel IOs set aside, and the stage 4 batch for Cloud (FINDINGS A-409, A-391, A-392, A-390, A-375, A-403)

- **Date:** 2026-12-01 (ART) · **Previous version:** 0.1.178 · **Commit:** `7c018bcf`.
- **Scope:** motherbee and the three spokes; the package's base runtimes, the Rust SDK's Cloud
  catalog, IO.cloud, SY.deploy, the AI SDK's task tools. Branches `coa/<item>`, CI green on each
  and on the head.
- **Why:** the operator's calls of 2026-12-01: the channel IOs are written from zero on the IO
  skeleton ([docs/io/io-skeleton-v1.md](../docs/io/io-skeleton-v1.md)), the old ones set aside in
  `TOMIGRATE/` (*"borrá lo que necesites y desplegá lo nuevo. dejalos ir que cloud va a probar
  crear de cero"*); and the ED's pending items that needed no talk, with A-409.
- **What changed:**
  - **The package:** `base-nodes.json` no longer names io.api, io.imap, io.linkedhelper, io.slack
    and io.wapp; dpkg removed their runtime directories on every hive. The IO skeleton
    (`nodes/io/skeleton`) is a library: it ships no runtime yet.
  - **A-409:** `task_list`'s card says the turn already shows the pending tasks.
  - **A-391:** Cloud's door takes `cd_list`'s `limit` and `cursor`.
  - **A-392:** `list_cloud_actions`' summaries of `cd_deploy`, `cd_catalog`, `cd_tree`, `get_ilk`
    and `list_ilks` say stage 4.
  - **A-390:** an order sent again that failed at its connection answers with its `failure`,
    `deployment_id` and `grouping`.
  - **A-375:** a publish of a version SY.deploy would not keep answers `VERSION_TOO_OLD`.
  - **A-403:** `cd_catalog`'s and `cd_unpublish`'s counts, and the kept versions, count only
    deployments that hold something.
- **Build:** on fb-build 00:34:51–01:01:52Z (27.0 min); published in 17 s.
- **The deploy:** the mark at 01:02:25Z; `ops deploy 0.1.179 --snapshot pre-ed179-0-1-179 --drop
  pre-a408-0-1-178` in 273 s; health clean.
- **The old channel IOs, after the deploy:** three nodes still ran on their deleted binaries
  (IO.imap.ed6dsqkrd6 and IO.imap.ed7zqhtl5n, Pedro Live's mailbox, on worker1; IO.slack.gate0192
  on the motherbee): they would work until their next restart and then fail to start. Stopped at
  once without purge (config and identity kept), so the hive says what it runs. Pedro Live's
  conscious stays; its mailbox is gone until the new mail IO.
- **Checked on 8.x (the gate, gate0279, 01:07–01:10Z; `scratchpad/gate-tools/r179_gate.py`,
  git-ignored; 11 PASS; no model calls):**
  - **The smoke:** a throwaway node RUNNING in 11.5 s on 0.1.179, stopped; a stopped one reads
    STOPPED.
  - **A-409:** the shipped `tools.json` holds the new card, not the old one.
  - **A-392:** `list_cloud_actions` (37 ops, 0.71 s) names `connections`, `CREDENTIAL_IN_USE` and
    CONNECTION_FAILED for good in `cd_deploy`, and `virtual` in `get_ilk`.
  - **A-391:** `cd_list` with `limit: 1` gave one deployment and a `next_cursor`; its page, the next.
  - **A-375:** a test package (gate-a375) at 1, 2 and 3, then 0: `VERSION_TOO_OLD`; unpublished.
  - **An ED's birth with its email, no mail IO:** accepted in 0.98 s, failed after 45.8 s at
    `run_node:mailbox` with `RUNTIME_NOT_PRESENT` (the manifest still names io.imap 0.1.178:
    A-413); no ED made; removed by its `grouping_id` (`cd_remove` by the founding deployment
    answers `DEPLOYMENT_NOT_REMOVABLE` while its connection's deployment is there, by design).
  - A-390 and A-403 by their tests: no mail IO runs to fail a connection on 8.x now.
- **Rollback:** snapshot `pre-ed179-0-1-179`, or `apt install fluxbee=0.1.178` and its
  `update_installation` (it brings the channel IO runtimes back).

## 0.1.178 — the ED sees its pending tasks (FINDINGS A-408)

- **Date:** 2026-11-30 (ART) · **Previous version:** 0.1.177 · **Commit:** `44121f92`.
- **Scope:** motherbee and the three spokes; the AI SDK's tasks (one reader for `task_list`, the
  turn and `same_person`), ai.generic's MEMORY.md block, the tool catalog. One branch:
  `coa/a408-pending`, built by the agent that built the tasks, reviewed by me.
- **Why:** the operator's call (notes §59): both ways, the pending tasks in every turn and
  `task_add` answering the same person's
  ([docs/digital-executive-v1-tasks.md](../docs/digital-executive-v1-tasks.md) §3.7).
- **What changed:**
  - **Every turn of a confirmed ED's conscious:** right after its `Now:` line, "Your pending tasks
    (N, the soonest first):" and the five soonest in their template, then "and N more"; read from
    SY.timer within 2 s, in parallel with the two files; if it does not answer, a WARN, and the
    block says they could not be read.
  - **`task_add`'s answer:** `same_person`, the other pending tasks of the same person, at most 5;
    its card says to close or move one that is the same thing. Nothing is closed by itself.
- **Build:** on fb-build 21:25:28–21:51:34Z (26.1 min); published in 16 s. CI green on the branch
  and on the head.
- **The deploy:** the mark at 21:53:15Z; `ops deploy 0.1.178 --snapshot pre-a408-0-1-178 --drop
  pre-a406-0-1-177` in 291 s; health clean; the live ED running across it.
- **Checked on 8.x (the gate, gate0278, 21:54–22:01Z; `scratchpad/gate-tools/r178_gate.py`,
  git-ignored; 15 PASS, 1 FAIL; model calls: the conscious's turns):**
  - **A-408:** a task set by mail; then a new mail, a new thread, asked to move it to tomorrow at
    10: the ED called `task_move` at once on the same id (its turn showed it), one task pending at
    10:00 in Buenos Aires.
  - **FAIL, A-409 (low):** asked what it has pending, the ED answered right, but called
    `task_list` too, its turn already showing them (no read failed).
- **Rollback:** snapshot `pre-a408-0-1-178`, or `apt install fluxbee=0.1.177` and its
  `update_installation`.

## 0.1.177 — the ED's time without a tool call, and no false no-zone WARN (FINDINGS A-406, A-407)

- **Date:** 2026-11-30 (ART) · **Previous version:** 0.1.176 · **Commit:** `24eff0cc`.
- **Scope:** motherbee and the three spokes; ai.generic's `get_current_time` card and its zone
  hand-over, the AI SDK's `task_add` and `task_move` cards, the tool catalog. One branch:
  `coa/a406-a408`.
- **Why:** the operator's call after gate0276: out now.
- **What changed:**
  - **A-406:** `get_current_time`'s card takes a turn's `Now:` line as the date and time in the ED's
    zone, and keeps the tool for another zone.
  - **A-407:** the conscious hands its zone to its files only once its definition names a
    personality; a birth, where the node runs before its definition is set, no longer WARNs.
  - **A-408:** `task_add`'s and `task_move`'s cards say a task's time is changed by listing it and
    moving it, never by a second task.
- **Review:** mine; CI green on the branch and on the head.
- **Build:** on fb-build 20:06:28–20:49:45Z (43.3 min, about twice the usual: the build VM's own
  time, nothing in the change); published in 14 s.
- **The deploy:** the mark at 20:50:18Z; `ops deploy 0.1.177 --snapshot pre-a406-0-1-177 --drop
  pre-tasks-0-1-176` in 265 s; health clean; the live ED running across it.
- **Checked on 8.x (the gate, gate0277, 20:51–20:58Z; `scratchpad/gate-tools/r177_gate.py`,
  git-ignored; 17 PASS, 1 FAIL; model calls: the conscious's turns):**
  - **The smoke:** a throwaway node RUNNING in 4.8 s on 0.1.177.
  - **A-407:** an ED born from Cloud's door; its conscious's log since the birth sets its zone
    (`America/Argentina/Buenos_Aires`) with no no-zone WARN.
  - **A-406:** asked the date, the ED answered "lunes 30 de noviembre de 2026, 17:55 (hora de Buenos
    Aires)" in one model call, 3.5 s.
  - **A-408, FAIL:** asked by a new mail to move a reminder, the ED called `task_add` straight away,
    without `task_list`, and two tasks stayed pending. The new mail was a new thread, so the turn's
    memory did not hold the earlier task. A-408 stays open, for the operator's call.
- **The lab, the same day:** two mailboxes added to VM 104 (`sofia`, `carlos` `@lab.test`) for the
  operator's own ED test; the gates' purge narrowed to their own addresses and names, so it spares
  the live ED and the operator's.
- **Rollback:** snapshot `pre-a406-0-1-177`, or `apt install fluxbee=0.1.176` and its
  `update_installation`.

## 0.1.176 — the ED's tasks, and its time

- **Date:** 2026-11-30 (ART) · **Previous version:** 0.1.175 · **Commit:** `aaa82996`.
- **Scope:** motherbee and the three spokes; the AI SDK (`ed_time.rs`, `tasks.rs`, `tasks_tools.rs`,
  the store's zone, the runtime's task fire; `chrono-tz`), ai.generic, the tool catalog, Archi's
  handbook, the memory and tasks designs. One branch: `coa/ed-tasks` (the AI SDK is shared, so
  alone). SY.timer, the router and SY.admin unchanged.
- **Why:** the operator's design of 2026-11-30 (notes §58,
  [docs/digital-executive-v1-tasks.md](../docs/digital-executive-v1-tasks.md)): a task is the agent's
  own timer, through no WF, in a fixed template; the software writes the ED's dates in its zone.
- **What changed:**
  - **The ED's time:** `EVENTS.md` lines and closes dated in the ED's zone, the zone written
    (`- 2026-11-30 16:27 (America/Argentina/Buenos_Aires) · …`); the MEMORY.md block opens with
    "Now: Monday 2026-11-30 16:26 (…)". The zone is the personality's `timezone`.
  - **Tasks:** one SY.timer one-shot per task, the conscious its owner, `client_ref` `task:t<5>`,
    metadata `{"kind":"task","schema":1}`, the task and its conversation in the payload,
    `missed_policy: fire`. Four tools on a confirmed ED's conscious: `task_add`, `task_list`,
    `task_close`, `task_move` (in a task's own due turn it sets it again under its id).
  - **Due:** a `TIMER_FIRED` from its hive's SY.timer marked as a task runs as an LLM turn; its
    answer goes into the conversation it was set in (as a capability's result's). Busy or not yet
    confirmed: `NOT_TAKEN` retryable. With no conversation: INFO; a promise to a person not kept
    (no `reply_target`, no answer, lost at a stop): a WARN naming the task.
- **Review:** mine (the fire's recognition, `NOT_TAKEN`, the answer's path, the lost-task WARNs).
  The branch's first CI failed: the design's example id `t7k2q` was one character short, the
  builder copied it into tests, and a test's fire was no task's; the example became `t7k2qm`
  everywhere, CI green on the branch and on the head.
- **Build:** on fb-build 18:52:08–19:16:32Z (24.4 min); published in 15 s.
- **The deploy:** the mark at 19:17:07Z; `ops deploy 0.1.176 --snapshot pre-tasks-0-1-176 --drop
  pre-a405-0-1-175` in 298 s; health clean; the live ED (Pedro Live) running across it.
- **Checked on 8.x (the gate, gate0276, 19:18–19:43Z; `scratchpad/gate-tools/r176_gate.py`,
  git-ignored; 28 PASS, 5 FAILs; model calls: the conscious's turns):**
  - **The smoke:** a throwaway node RUNNING in 8.4 s on 0.1.176.
  - **The time:** an `EVENTS.md` line `- 2026-11-30 16:27 (America/Argentina/Buenos_Aires) ·
    [open] promised · Ana …, on Friday 2026-12-04`. Asked the date, the ED answered "lunes 30 de
    noviembre de 2026, 16:26 (hora de Buenos Aires)".
  - **A task by mail** ("en 3 minutos mandame un recordatorio"): set in 50 ms, pending in SY.admin's
    list with its mark, payload and conversation; it fired 0.6 s after its time, and the reminder
    reached the person in her thread 1.4 s later.
  - **`task_list`** answered the pending ones; **`task_close`** canceled them.
  - **A task set in a copy's turn:** at its time the turn ran, its answer kept with a WARN, nothing
    sent.
  - **The conscious stopped across a task's time:** SY.timer kept trying; 17 s after the restart the
    fire came in (75 s late) and the reminder reached the person.
  - **SY.timer restarted before a task's time:** it fired at its time.
  - **The ED removed:** its timers and its directory gone.
  - **The FAILs:** an ED that did not note an unasked promise (re-run asking it, PASS); one model
    call expected for the date, two made (A-406); a log pattern with an apostrophe (the tool;
    checked by hand, PASS); a move asked, a second task set instead (A-408); the node help read as
    the node's offer, while it is the runtime's whole catalog (the tool).
  - **Found:** A-406, A-407 (a false WARN of no zone at each start), A-408.
- **Rollback:** snapshot `pre-tasks-0-1-176`, or `apt install fluxbee=0.1.175` and its
  `update_installation`.

## 0.1.175 — the software dates EVENTS.md, and the tool catalog compact (FINDINGS A-405, A-404)

- **Date:** 2026-11-30 (ART) · **Previous version:** 0.1.174 · **Commit:** `6ba19fd8`.
- **Scope:** motherbee and the three spokes; the AI SDK's own-file store and `own_file_edit`'s card,
  ai.generic's catalog (`docs/reference/agent-tools.{json,md}`) and a test of its size, and the
  package's script (`packaging/build-deb.sh`). One branch: `coa/a405-dates`.
- **Why:** the operator's calls after gate0274 (notes §57). The model should not have to ask for
  the date each time: the software writes it when an entry is written (A-405). The tool catalog's
  room is the message's, so it is written compact (A-404).
- **What changed:**
  - **EVENTS.md's dates:** each line an `add` brings is written `- <stamp> · <its text>`, the
    stamp being the node's clock in UTC to the minute (`2026-11-30 15:25 UTC`). An undated
    `[closed: …]` or `[closed]` takes it too. MEMORY.md and the operator's `CONFIG_SET` are never
    dated. The card's example names no date and says the tool dates both.
  - **The catalog:** `tools.json` is packaged compact (45,319 bytes of the 98,304 `get_runtime`
    carries); the build stops past 96 KiB, and a test fails CI past 80% of it.
- **Review:** mine; the branch's first CI failed on the card test that still read the old example
  (fixed in the branch); CI green on the branch and on the integrated head.
- **Build:** on fb-build 14:55:48–15:19:53Z (24.1 min); published in 14 s.
- **The deploy:** the mark at 15:20:21Z; `ops deploy 0.1.175 --snapshot pre-a405-0-1-175 --drop
  pre-edmem-0-1-174` in 259 s; health clean.
- **Checked on 8.x (the gate, gate0275, 15:21–15:26Z; `scratchpad/gate-tools/r175_gate.py`,
  git-ignored; 20 PASS; model calls: the conscious's turns):**
  - **The smoke:** a throwaway node RUNNING in 8.1 s on 0.1.175, stopped, a stopped node read.
  - **The catalog:** `get_runtime` carries 0.1.175's (20 tools, 3.4 s), its `own_file_edit` line
    naming no date; `tools.json` one line of 45,319 bytes on the motherbee and on worker1.
  - **An ED born from Cloud's door** with its mailbox. A promise asked by mail: its line written
    `- 2026-11-30 15:25 UTC · [open] asked · Ana …`, the model's text with no date. The promise
    called off: `[closed 2026-11-30 15:26 UTC: no longer needed, Ana got the quote elsewhere]`.
  - **The ED removed.**
- **Rollback:** snapshot `pre-a405-0-1-175`, or `apt install fluxbee=0.1.174` and its
  `update_installation`.

## 0.1.174 — the ED's own memory, and a copy that runs its model with nothing sent

- **Date:** 2026-11-30 (ART) · **Previous version:** 0.1.173 · **Commit:** `a11579a5`.
- **Scope:** motherbee and the three spokes; the AI SDK (`own_files.rs`, `own_files_tools.rs`, the
  runtime's notices), ai.generic, ai.generic's tool catalog (`docs/reference/agent-tools.{json,md}`),
  Archi's handbook, stage 4's §4, io-common's and io.imap's pages. One branch: `coa/ed-memory`
  (the AI SDK is shared code, so the release carries nothing else).
- **Why:** the operator's design, decided in chat on 2026-11-30
  ([docs/digital-executive-v1-memory.md](../docs/digital-executive-v1-memory.md); notes §55, §56):
  each ED's two files are its own, on its conscious's disk, written by its own tools; a copy only
  notes; a full file is made room by the ED itself, never a ring; the memory and the copies in one
  release.
- **What changed:**
  - **The files:** `MEMORY.md` (12 KiB) and `EVENTS.md` (48 KiB), measured as a message carries
    them, in the conscious's own directory beside its `config.json`, so a purge or a retire takes
    them. One lock per node; each write a new file renamed over the old one.
  - **The tools,** offered like `ask_capability` and answering `not_confirmed` until identity
    confirms the ED: `own_file_read {file}` and `own_file_edit {file, change}` (`add`, `replace`,
    `remove`; refusals `too_large` with the sizes, `not_found`, `not_unique`, `invalid_text`).
  - **Every turn:** `MEMORY.md` is the first block, with a line on when to read `EVENTS.md`; from 80%
    of a bound the block gives the size and asks to make room. Each `too_large` is a WARN.
  - **The config:** `CONFIG_GET` shows `own_files` (text, bytes, bound, hash); `CONFIG_SET` takes
    `own_file {file, text, base_hash}` in place of `config` (`FILE_CHANGED` on a stale hash, never
    beside `config`, no `config_version`). SY.admin unchanged.
  - **The copies:** on a confirmed ED's conscious, a `copy`, `machine` or `bounce` notice runs as a
    turn with a block that says nothing is sent, and its answer, an error one too, is dropped. A
    `loop_bound`, an unknown kind, and every notice of any other node: kept, not run, as before.
- **Review:** mine (the runtime's notice path, the store's lock and atomic write, the operator's
  `CONFIG_SET`, the tools' `not_confirmed`); CI green on the branch and on the integrated head.
- **Build:** on fb-build 13:43:58–14:06:11Z (22.2 min); published in 15 s.
- **The deploy:** the mark at 14:06:39Z; `ops deploy 0.1.174 --snapshot pre-edmem-0-1-174 --drop
  pre-a402-0-1-173` in 282 s; health clean.
- **Checked on 8.x (the gate, gate0274, 14:07–14:29Z; `scratchpad/gate-tools/r174_gate.py`,
  git-ignored; 45 PASS, 5 FAILs re-run PASS; model calls: the conscious's turns):**
  - **The smoke:** a throwaway node RUNNING in 4.9 s on 0.1.174, stopped, a stopped node read.
  - **An ED born from Cloud's door** with its mailbox (laura): its files empty in `CONFIG_GET`
    (1.9 s, 6.2 KB), not in its config.
  - **A fact by mail** kept in `MEMORY.md` (18 ms) and used by another conversation's turn (a USD
    8,000 quote waits for Juan's OK). **Two facts at once,** in turns that overlapped: both kept.
  - **A promise** in `EVENTS.md`; a later question read it (`own_file_read`) before answering.
  - **`CONFIG_SET`:** the hash read written and read back; a stale hash `FILE_CHANGED` with the
    current one; beside `config` refused; past the bound `too_large` with the sizes and a WARN;
    `config_version` unchanged.
  - **A full `MEMORY.md`** (12,217 of 12,288 bytes): a new fact made the ED remove 10 obsolete lines
    and add it, in 2 changes, with no refusal; every earlier fact kept.
  - **A copy** (`Cc`): the model ran, its 184-byte answer dropped, no mail sent, the 7% price rise
    noted. **A machine's mail** and **a bounce:** run, nothing sent. **Past the loop bound:** kept,
    not run.
  - **`AI.pruebas@worker1`,** no ED's conscious: its `CONFIG_GET` has no `own_files`.
  - **The conscious restarted:** its `MEMORY.md` kept, and the next turn answered from it.
  - **The ED removed:** its conscious's directory gone.
  - **The FAILs:** the smoke's first run, from the wrong directory (4, the tool); and a door code
    as the full file's fact, which the ED rightly would not note, a code being a secret (1, the
    test). Re-run with the depot's address, PASS.
  - **Found:** A-405, an `EVENTS.md` line dated with the card's example date (medium); A-404, the
    tool catalog's size against `get_runtime`'s read (low).
- **Rollback:** snapshot `pre-edmem-0-1-174`, or `apt install fluxbee=0.1.173` and its
  `update_installation`.

## 0.1.173 — a vault entry is one blank's key, never the tenant's AI key (FINDINGS A-402, A-400, A-401)

- **Date:** 2026-11-29 (ART) · **Previous version:** 0.1.172 · **Commit:** `ce9d2d54`.
- **Scope:** motherbee and the three spokes; the package's check (`src/solution_package.rs`), which
  SY.deploy reads every package with (a publish and each copy it keeps), SY.deploy's doc comments,
  SY.deploy's page and Archi's handbook. One branch: `coa/a402-vault`.
- **Why:** the operator's call (2026-11-29): A-402 fixed now. A `vault_key` blank of an AI
  provider's resource type could name the tenant's general AI key, and the deployment's
  `vault_assign` would make it one node's, so every other agent of the tenant would lose it. Its
  fix is the package's rule, which closes A-400 and A-401 too (the same mechanism).
- **What changed:** a package's vault entry gives one node the key of one blank
  (`check_vault_entry`):
  - its key is exactly `{"$blank": ...}` naming a `vault_key` blank or a `whatsapp_channel`'s
    `credential_key`: never a literal or a `$ref` (A-401: each order names its own key);
  - it is of its blank's `resource_type`, the one SY.deploy checks the key by
    (`CREDENTIAL_MISSING`), and never an AI provider's (`anthropic`, `openai`; A-402);
  - a blank goes to one entry (A-400: SY.vault keeps one assignment of a key).
  Anything else refuses the package (`PACKAGE_INVALID`, naming what is wrong), a kept copy too.
  Cloud's flow is unchanged: a credential saved general is the IO's once its deployment assigns it.
- **Before the deploy:** SY.deploy's five kept copies on 8.x read (plain-ed 1 and 2, email-imap 1,
  whatsapp 1, gate-billing 1): all by blanks of their own type, none left out by the rule.
- **Review:** mine; CI green on the branch (rust-tests with fmt and clippy, posture-guards,
  router-dispatcher-guards).
- **Build:** on fb-build 02:15:58–02:36:20Z (20.4 min: the change is in the library every binary
  links); published in 15 s.
- **The deploy:** the mark at 02:37:11Z; `ops deploy 0.1.173 --snapshot pre-a402-0-1-173 --drop
  pre-a393-0-1-172` in 278 s; health clean.
- **Checked on 8.x (the gate, gate0273, 02:41–02:42Z; `scratchpad/gate-tools/r173_gate.py`,
  git-ignored; 15 PASS, 5 FAILs of the tool re-run PASS; no model calls):**
  - **The smoke:** a throwaway node RUNNING in 9.2 s on 0.1.173, stopped, a stopped node read;
    purged after.
  - **The kept copies** read by the new rule after SY.deploy's restart: Cloud's `cd_catalog` lists
    plain-ed 2, email-imap 1 and whatsapp 1; SY.deploy's journal since the mark leaves no copy out.
  - **Five publishes refused** at once (1.2–1.3 s), `PACKAGE_INVALID` with their reasons: an AI
    provider's key, one blank given twice, an entry of another type than its blank, a literal key,
    a `$ref` key; nothing kept.
  - **The tool's FAILs:** its first run sent the publishes to `POST /packages`, which SY.admin
    does not route (`UNKNOWN_ROUTE`); the route is `/cd/packages`. Re-run, PASS.
- **Rollback:** snapshot `pre-a402-0-1-173`, or `apt install fluxbee=0.1.172` and its
  `update_installation`.

## 0.1.172 — Cloud's ED screens without detours (FINDINGS A-393..A-396)

- **Date:** 2026-11-29 (ART) · **Previous version:** 0.1.171 · **Commit:** `a1d3d39b`.
- **Scope:** motherbee and the three spokes; IO.cloud, SY.deploy and SY.admin's help. Two
  branches: `coa/a394-iocloud` and `coa/a393-a395-deploy`.
- **Why:** the operator's calls on the findings of the Cloud contract's stage 4 (2026-11-29):
  A-394 as proposed, A-393 and A-395 fixed, so that Cloud's ED screens need no detours.
- **What changed:**
  - **IO.cloud (A-394, A-396):** `get_ilk` by email looks for an ED's email first (an `email`
    channel in the installation-wide scope held by a virtual person), whatever tenant the ED is
    charged to, then the account; every summary of `get_ilk` and `list_ilks` carries `virtual`,
    always present. Cloud asks it before sending a signup's proof code.
  - **SY.deploy (A-393):** a connection added later that did not connect is sent again under a new
    `request_key`, with no removal first: the check and the node names count only deployments that
    hold; the new order revives the failed one's retired IO on its ILK, and the failed record stays.
    Its later removal leaves alone a node a later deployment took back.
  - **SY.deploy (A-395):** `cd_deploy` refuses, before anything, a credential key another
    deployment of the tenant holds, or one key named twice in the order: `CREDENTIAL_IN_USE`,
    naming the blank and the holder, never the key. SY.admin answers it 409 and names it in the
    help.
- **Review:** mine of both builders' diffs and reports. CI green on both branches and on the
  integrated head. The Cloud contract (`docs/io-cloud-api.md`) at 0.1.172, and Cloud's page
  version 15. Recorded from the builders: A-398..A-403 (A-402 medium: a blank that names the
  tenant's general AI key would make it one node's).
- **Build:** on fb-build 00:10:46–00:23:14Z (12.5 min); published in 14 s.
- **The deploy:** the mark at 00:23:54Z; `ops deploy 0.1.172 --snapshot pre-a393-0-1-172 --drop
  pre-a385-0-1-171` in 246 s; health clean.
- **Checked on 8.x (the gate, gate0272, 00:28–00:32Z; `scratchpad/gate-tools/r172_gate.py`,
  git-ignored; 33 PASS, 1 FAIL of the tool re-run PASS; the conscious's answer):**
  - **An ED born** from Cloud's door with the lab's mailbox, active in 14.9 s.
  - **A-394, A-396:** `get_ilk` by its email in both modes answered the ED with `virtual: true`, by
    id too; `list_ilks` marked it alone among the tenant's 22; a Cloud login's email answered the
    person, `virtual: false`; an unknown email `exists: false`.
  - **A-395:** a second ED's birth naming the first's mailbox key answered `CREDENTIAL_IN_USE` in
    0.59 s with nothing done; the first ED's IO connected a vault refresh later and the key's
    assignment unchanged; through the door the text names the blank and the holding deployment.
    The tool's FAIL: a check named the first key after the resend had freed it, and that birth
    failed at its check (`auth_failed`) with no ED born; re-run with the held key, PASS.
  - **A-393:** the email connection removed, added again with a wrong password (`auth_failed`),
    the password set right, the order again active in 7.2 s on the same IO ILK, the failed record
    still `failed`, a client answered.
  - **All cleaned,** the failed birth's retired IO ILK purged.
- **Rollback:** snapshot `pre-a393-0-1-172`, or `apt install fluxbee=0.1.171` and its
  `update_installation`.

## 0.1.171 — a replica publishes only what it writes (FINDINGS A-385, A-386)

- **Date:** 2026-11-29 (ART) · **Previous version:** 0.1.170 · **Commit:** `88378d97`.
- **Scope:** motherbee and the three spokes; SY.identity alone. One branch:
  `coa/a385-identity-push`.
- **Why:** the operator's call on A-385. A replica writes no node ILK (every write answers
  `NOT_PRIMARY` there), so its push of them could only be as new as the primary's or older; an
  older one deleted a node's ILK registered after it was taken, brought back a purged one, and
  undid the primary's writes. A-384 was that mechanism for the mark.
- **What changed (SY.identity):**
  - **The replica** publishes, every 30 s once it holds the primary's baseline, only its hive's SY
    nodes' system ILKs, exactly as its seed writes them (`is_seed_record`), in a new frame
    (`IDENTITY_PUBLISH_SYSTEM_ILKS`) on the same publish stream. No upstream delta any more.
  - **The primary** takes only those records, each that differs from its own; it refuses a frame
    holding anything else whole, takes no id it holds as another ILK, and removes nothing because
    of a frame. It writes what it takes to the database first, then applies and passes it on.
  - **Mixed versions:** a 0.1.171 primary ends a 0.1.170 replica's stream at its old snapshot or
    delta frame, applying nothing; a 0.1.170 primary (a rollback of the motherbee alone) ends the
    new frame the same way, so no reconcile deletes a worker's node ILKs.
  - **A-386:** `ILK_REGISTER` refuses `identification.source = "hive.system_nodes"`
    (`INVALID_REQUEST`); the frame's shape check closes the push path.
  - **Removed:** the reconcile (`reconcile_hive_ilks`), the replica's delta publish, and A-384's
    `with_primary_mark` with the other per-field nets, which the rule makes dead.
- **Review:** mine of the builder's diff and report. CI green on the branch's head. Recorded from
  the builder's report, verified in the code: A-387 (a system ILK as a write target), A-388 (a
  squatted system ILK id), A-389 (a publisher's unchecked hive name in a warning).
- **Build:** on fb-build 21:42:19–21:52:21Z (10.0 min); published in 16 s.
- **The deploy:** the primary's ILKs recorded first (gate0271's baseline: 54, worker1's 18); the
  mark at 21:53:25Z; `ops deploy 0.1.171 --snapshot pre-a385-0-1-171 --drop pre-a384-0-1-170` in
  274 s (apt install on the motherbee 151.8 s; worker1 on target 25.6 s after the update call);
  health clean.
- **Checked on 8.x (the gate, gate0271, 21:58–22:10Z; `scratchpad/gate-tools/r171_gate.py`,
  git-ignored; 51 PASS; the conscious's answers):**
  - **The update's window:** the new primary from 21:56:58Z, worker1's new SY.identity from
    21:57:45Z; worker1's old replica sent one snapshot frame (21:57:25Z), ended at the reader,
    nothing applied. After the deploy no ILK was gone and none had changed its mark; worker1's 18
    records byte-identical to the baseline's.
  - **Since:** both hives' SY system ILKs active as the release names them (SY.policy retired);
    worker1's ILKs unchanged across two push cycles and across a restart of its SY.identity (full
    sync in 1 s); the primary refused or ignored no frame and worker1's publish never failed.
  - **A node's ILK:** one born on worker1 kept its ILK, unchanged, over two push cycles; retired,
    it stayed marked `node_retired`; purged by the operator, it did not come back.
  - **The ED's steps (0.1.170's, the regression):** a birth from Cloud's door with the lab's
    mailbox (active in 15.6 s); WhatsApp added (15.3 s) and answered; the email connection removed
    and added again at once on the same ILK (4.3 s), a client answered; the WhatsApp connection
    removed, still marked after a push cycle, added again on the same ILK (8.6 s) and answered; a
    Cloud signup with the ED's email refused; the ED removed; all cleaned, and a retired WhatsApp
    IO's ILK an earlier gate left behind purged.
- **Rollback:** snapshot `pre-a385-0-1-171`, or `apt install fluxbee=0.1.170` and its
  `update_installation`.

## 0.1.170 — a connection added again, for real (FINDINGS A-373 fixed forward, A-384)

- **Date:** 2026-11-28 (ART) · **Previous version:** 0.1.169 · **Commit:** `3197dddf`.
- **Scope:** motherbee and the three spokes. Two branches: `coa/a-373b` (SY.deploy) and
  `coa/a-384` (SY.identity).
- **Why:** 0.1.169's gate: A-373's revive failed live, for two causes.
- **What changed:**
  - **SY.deploy (A-373):** a node is absent when its status is refused `NODE_NOT_FOUND`, or answered
    with neither config nor state on disk and not running: for about 10 s after a retire, while
    its hive's router still lists it, the orchestrator answers a retired node's status as an
    `UNKNOWN` success. The plan, the connection's checks (they retry at once on an absent IO,
    `NODE_ABSENT`) and the answers use that reading. The fake answers as the orchestrator does in
    each case; with the old reading, its revive tests fail as gate0269 did.
  - **SY.identity (A-384):** a replica-pushed record keeps the primary's mark for an ILK the primary
    holds, on the delta and the snapshot paths; a seeded SY node's system ILK still takes its
    hive's mark (A-191's retirements).
- **Review:** mine of the builders' reports. The first diagnosis was corrected by the builder (the
  `NOT_FOUND` lifecycle in SY.deploy's records is its own word for `NODE_NOT_FOUND`); FINDINGS, the
  0.1.169 entry and the logbook carry the right cause. CI: both branches and the integrated head
  green. Recorded: A-385 (a replica's stale push beyond the mark, a direction for the operator),
  A-386 (a forged system source).
- **Build:** on fb-build 02:06:44–02:17:24Z (10.7 min).
- **The deploy:** the mark at 02:18Z; `ops deploy 0.1.170 --snapshot pre-a384-0-1-170 --drop
  pre-a373-0-1-169` in 269 s; health clean.
- **Checked on 8.x (the gate, gate0270, 02:22–02:40Z; `scratchpad/gate-tools/r170_gate.py`,
  git-ignored; 33 PASS; the conscious's answers):**
  - **A birth** from Cloud's door with the lab's pin, active in 13.6 s; **WhatsApp** added, a
    webhook at once to the ED.
  - **The email connection removed and added again at once,** inside the router's window:
    `restore_ilk`, `run_node` on the same ILK, `check_connection`, its relation, `check_person`;
    active in 6.9 s, connected, its ED confirmed; a client answered.
  - **A-384:** the WhatsApp connection removed; 45 s later (a replica's push cycle) its IO's ILK
    still marked `node_retired` on the primary; added again on the same ILK in 9.8 s and answered.
  - **A-378:** a Cloud signup with the ED's email refused, no person made.
  - **The ED removed;** all cleaned.
- **Rollback:** snapshot `pre-a384-0-1-170`, or `apt install fluxbee=0.1.169` and its
  `update_installation`.

## 0.1.169 — the operator's three calls: a connection again, active when confirmed, an ED's email its alone (FINDINGS A-373, A-382, A-376..A-378)

- **Date:** 2026-11-28 (ART) · **Previous version:** 0.1.168 · **Commit:** `d663a0a1`.
- **Scope:** motherbee and the three spokes. Two branches: `coa/a-373-382` (SY.deploy) and
  `coa/a-378` (SY.identity, io.cloud, SY.admin's help); plus a line of SY.admin's cd_deploy help.
- **Why:** the operator's calls of 2026-11-28 on stage 4's findings: fix A-373 now, reusing the
  retired ILK (a connection removed and added again, as a mail server's change needs); A-382 and
  A-378 OK. A-376 and A-377 rode along: the same rule (an ED's email is its alone) on two more paths.
- **What changed:**
  - **SY.deploy:** a node name only a removed deployment of the grouping holds revives its ILK
    (`restore_ilk:<role>`, then `run_node` on it; a door through `wf_rules_compile_apply`, the WF
    engine registering on the restored ILK); `check_person:<role>` waits for an IO's
    `person_ilk` confirmed before `record_active` (`PERSON_NOT_CONFIRMED`, retryable).
  - **SY.identity:** `check_email_not_an_eds` at the Cloud relay's account provision (A-378), at
    `ILK_REGISTER` in every tenant (A-376; `ADDRESS_TAKEN`, the ED's own tenant included) and at an
    ED's restore, for its email and its channels (A-377).
  - **io.cloud:** `ADDRESS_TAKEN` passed to Fluxbee Cloud (it was turned into a retryable
    `IDENTITY_UNAVAILABLE`).
  - **SY.admin:** the helps of `create_virtual_person`, `restore_ilk` and `cd_deploy`.
- **Review:** mine of the builders' reports; CI: both branches and the integrated head green.
  Recorded: A-383 (two more paths to an ED's address).
- **Build:** on fb-build 00:44:40–01:00:54Z (16.2 min).
- **The deploy:** the mark at 01:01Z; `ops deploy 0.1.169 --snapshot pre-a373-0-1-169 --drop
  pre-ed4d-0-1-168` in 251 s; health clean.
- **Checked on 8.x (the gate, gate0269, 01:03–01:25Z; `scratchpad/gate-tools/r169_gate.py`,
  git-ignored; 23 PASS, 7 FAIL):**
  - **A-382:** WhatsApp added as a connection is active only once its IO confirmed its ED
    (12.3 s, it was 4.2 s), and a webhook sent at once has its inbound turn to the ED. A birth
    takes 16 s now (7 s before): the IO's 10 s check of its person.
  - **A-378:** a Cloud signup with the ED's email refused with `ADDRESS_TAKEN` (0.56 s), no person
    made.
  - **A-373 FAILED live:** the email connection removed and added again ran only
    `check_connection` and timed out (`CONNECTION_FAILED`, its IO retired, the ED as it was); the
    WhatsApp one was refused (`INVALID_REQUEST`). Two causes, read in the logs and the code: for
    about 10 s after a retire, while the hive's router still lists the node, the orchestrator
    answers its status as a success, `UNKNOWN`, with no config or state on disk (then the
    `NODE_NOT_FOUND` error), which SY.deploy's observation read as present, so it planned neither
    `restore_ilk` nor `run_node` (its fake answered only the error; the `NOT_FOUND` in its records
    is its own word for that error, read after the failure); and worker1's replica pushed the
    retired io.wapp's older copy, which took the primary's mark back (A-384). Fix forward in
    0.1.170.
  - **Cleaned:** the ED, its connections, the ILKs, the credentials, the mailboxes.
- **Rollback:** snapshot `pre-a373-0-1-169`, or `apt install fluxbee=0.1.168` and its
  `update_installation`.

## 0.1.168 — connections: an ED born from Cloud with its email (the Digital Executive's stage 4, release 4D)

- **Date:** 2026-11-28 (ART) · **Previous version:** 0.1.167 · **Commit:** `1793ae71`.
- **Scope:** motherbee and the three spokes. Two branches: `coa/ed4d-connections` (the core
  library's package format, SY.deploy, the shipped packages, SY.admin, and one word of the Rust
  SDK) and `coa/a-380` (io.imap).
- **Why:** stage 4 §2: a connection is a package whose blanks are Cloud's form; an ED is born from
  Cloud with its one email connection, the IO first, so the mailbox proves the email before any
  identity exists.
- **What changed:**
  - **The package format (`src/solution_package.rs`):** the kind `connection` (one IO in the role
    `channel`, `family`, `address`, `credential {kind, resource_type, fields | provider, scopes}`,
    `reports_connection`); the blank types `email`, `host`, `port`, `choice`, `fingerprint` and
    `optional`; the ref `deployment.created_at`; `grouping.conscious` for a connection.
  - **SY.deploy:** `cd_deploy` of an executive carries `connections`, exactly one of the family
    email (`EMAIL_CONNECTION_REQUIRED`); `ADDRESS_TAKEN` at once (identity's shared memory, its own
    records); one grouping, two records; the steps `run_node:mailbox`, `vault_assign:mailbox`,
    `check_connection:mailbox` (the IO's status, every 2 s for up to 90 s), then the ED
    (`create_virtual_person` with its `email`) and the IO's relation; `CONNECTION_FAILED` retires
    the IO and bears no ED. A connection added later (`ONE_EMAIL_PER_ED`, `ADDRESS_NOT_THE_EDS`);
    its removal keeps the ED's email; the catalog lists connections with their sheets.
  - **The shipped packages:** `plain-ed` 2 (no channels in its document; plain-ed 1 still
    shipped), `email-imap` 1, `whatsapp` 1 (`reports_connection: false`, since io.wapp reports
    none).
  - **SY.admin:** cd_deploy's help and the new codes (409 for the taken ones, 422 for
    `EMAIL_CONNECTION_REQUIRED` and `CONNECTION_FAILED`); vault_put's help names `imap`.
  - **The Rust SDK:** `connections` in Cloud's cd_deploy params (the one list io.cloud and SY.admin's
    relay check read) — shared code in the release, a one-word addition with no other effect.
  - **io.imap (A-380):** each recipient refused at the send is a `bounce` notice to the ED.
- **Review:** mine of the builders' reports. Settled in the code and taken: io.wapp reports no
  connection, so a WhatsApp connection is not checked; `CONNECTION_FAILED` is final (Cloud resends
  under a new request key, as with the pin). The SDK's word was missing (Cloud's relay refused
  `connections`): I added it on the branch. CI: both branches and the integrated head green.
  Recorded: A-381 (from A-380's builder), A-382 (the gate). A-373 now bites connections too.
- **Build:** on fb-build 22:57:25–23:27:28Z (30.0 min).
- **The deploy:** the mark at 23:28Z; `ops deploy 0.1.168 --snapshot pre-ed4d-0-1-168 --drop
  pre-ed4c-0-1-167` in 269 s; health clean.
- **Checked on 8.x (the gate, gate0268, 23:33–23:50Z; `scratchpad/gate-tools/r168_gate.py`,
  git-ignored; 38 PASS; one FAIL re-run PASS; one WARN; the conscious's answers):**
  - **Cloud's catalog** lists email-imap (family email, credential password, its sheet of ten
    blanks) and whatsapp; plain-ed's newest is 2.
  - **A wrong password** fails the birth 12.4 s after the order (`CONNECTION_FAILED`,
    `auth_failed`); **the lab's certificate** fails it with its fingerprint, subject and issuer
    (`untrusted_certificate`); no ED is born either time.
  - **The order again with the reported pin:** active 7.2 s after it, the IO first
    (`run_node:mailbox`, `vault_assign`, `check_connection`, then `create_virtual_person`); the ED
    holds its email, its channel taken over by its IO; `cd_tree` shows its two deployments.
  - **`ADDRESS_TAKEN` at once** for the ED's email and for a Cloud login's (0.7 s).
  - **A client answered** by the ED that SY.deploy made, in its thread.
  - **WhatsApp added as a connection,** active in 4.2 s, and a signed webhook answered by the ED.
    The first webhook, right after the activation, left its inbound turn with no `to_ilk`: the
    IO had not yet confirmed its ED (A-382); a webhook a little later had it.
  - **A second email connection:** `ONE_EMAIL_PER_ED`. **The email connection removed** in 3.4 s,
    its IO gone, the ED keeping its email. **Again:** another address `ADDRESS_NOT_THE_EDS`; the
    ED's own address refused (`INVALID_REQUEST`) while the removed IO's name is held (A-373, WARN).
  - **The ED removed** with its connections in 3.2 s; all cleaned.
- **Rollback:** snapshot `pre-ed4d-0-1-168`, or `apt install fluxbee=0.1.167` and its
  `update_installation` (0.1.167's SY.deploy knows no `connection` kind: remove such deployments
  first).

## 0.1.167 — io.imap: the ED's mailbox (the Digital Executive's stage 4, release 4C)

- **Date:** 2026-11-28 (ART) · **Previous version:** 0.1.166 · **Commit:** `b9828d0f`.
- **Scope:** motherbee and the three spokes. One branch (`coa/ed4c-mail`): the IO nodes'
  workspace (a new library, a new node, io-common) and the packaging.
- **Why:** stage 4 §3: the ED's email through IMAP and SMTP, for cPanel and plainer servers, on a
  mail family crate that `io.google.email` (4E) will share (docs/io/io-node-scheme-v1.md).
- **What changed:**
  - **`nodes/io/mail` (`io-mail`):** a mail parsed into one shape; its thread from its headers;
    the ED's place (addressed or a copy); quoted history and signatures cut; the machines' marks
    and bounces; the loop bound (5 answers to one address in one thread in 10 minutes, in memory);
    attachments to blobs within text/v1's bounds; a reply built (recipients, threading, one `Re:`,
    the previous mail quoted, text and HTML); the email's `meta.context.io`.
  - **`io.imap`:** one node per credential (the vault's `imap` key, `{password}`). IMAP IDLE or a
    poll on the inbox; a mail taken only once the router took its message, marked `$FluxbeeDone`;
    `BODY.PEEK` so reading marks nothing; `io.take_since`, else the last 7 days. SMTP of its own
    (lettre takes no caller's verifier), then the copy in Sent. One TLS verifier for both on ring:
    public roots and the name, or the pinned leaf's SHA-256. Nothing taken until its ED is
    confirmed (`require_person`); the ED's address registered once (`own_address`). Its status
    says `connection` (connected only when IMAP and SMTP both log in), `person_ilk`, `own_address`
    and `mailbox`. A base runtime (packaging/base-nodes.json).
  - **io-common:** `InboundProcessor::process_inbound_with_context`, additive (only io.imap calls
    it): the whole context of the IO's own shape.
  - **Docs:** docs/io/io-imap.md; io-common.md §3.8; the IO scheme's §4; the packaging docs.
- **Review:** mine of the builder's reports. Its design points settled in the code and taken: the
  model reads the subject and the people as the text's first lines; Reply-To answered; a mail from
  the ED's own address a `copy`; a notice's order (bounce, machine, copy, loop bound). One changed
  at my request: the mailbox's history is cut by `take_since` (SY.deploy writes it in 4D), not only
  by a 7-day window. CI: the branch green twice, and the integrated head green. Recorded: A-380.
- **Build:** on fb-build 21:03:54–21:15:24Z (11.5 min).
- **The deploy:** the mark at 21:16Z; `ops deploy 0.1.167 --snapshot pre-ed4c-0-1-167 --drop
  pre-ed4a-0-1-166` in 216 s; health clean.
- **Checked on 8.x (the gate, gate0267, 21:19–22:05Z; `scratchpad/gate-tools/r167_gate.py` and
  `r167_mail.py` on the lab's mail server VM 104, git-ignored; 53 PASS; one tool FAIL re-run PASS;
  the consciouses' answers):**
  - **Two EDs** born through Cloud's door (plain-ed 1), each with an `io.imap` run by hand: its
    credential through Cloud's door, connected to the lab's IMAP and SMTP 1.5 s after its
    assignment, the lab's certificate pinned.
  - **Unconfirmed, it takes nothing:** a client's mail left unmarked and unanswered. With its
    `works_for`, it confirmed its ED in 8–14 s, registered the ED's address (in the installation's
    scope, owned by the IO), and answered the waiting mail in its thread, the copy in Sent and the
    mark on the server.
  - **The thread** kept by a second reply; **two EDs on one mail:** one answered all, the other
    (only in Cc) read and did not answer; each EDs' address held by its ED alone (the other's IO
    found it in identity), and the client one ILK for both.
  - **A Cloud login** (registered through the door) found by its email, with no temporary made.
  - **Not answered:** a machine's mail (`Auto-Submitted`); the robot's loop stopped at 5 answers; a
    bounce (an unknown lab user) taken as a notice. The tool's first bounce aimed at an outside
    domain, which the lab's server refuses at `RCPT TO`, so no bounce came (A-380 records what the
    ED is told then).
  - **An attachment:** a PDF as a blob, which the ED read ("el total … es de 1500 pesos").
  - **An HTML-only mail** answered; **the IO restarted:** reconnected in 1.3 s, nothing taken twice.
  - **Reported:** a wrong pin as `untrusted_certificate` with the lab's real fingerprint, subject
    and issuer; a wrong password as `auth_failed`.
  - **Removed and cleaned:** both IOs, both EDs, the ILKs, the credentials, the mailboxes.
- **Rollback:** snapshot `pre-ed4c-0-1-167`, or `apt install fluxbee=0.1.166` and its
  `update_installation` (no io.imap node runs after the gate).

## 0.1.166 — the ED's addresses in identity (the Digital Executive's stage 4, release 4A)

- **Date:** 2026-11-28 (ART) · **Previous version:** 0.1.165 · **Commit:** `eed8d042`.
- **Scope:** motherbee and the three spokes. One branch (`coa/ed4a-identity`): SY.identity,
  SY.admin, and a test of Archi's.
- **Why:** stage 4 §1, decided in the identity talk (notes §41–§49): the ED's addresses are
  identity's, unique in the installation, and a sender is looked up in order, so neither another ED
  nor a person registered in Cloud becomes a temporary stranger.
- **What changed:**
  - **SY.identity:** `ILK_CREATE_VIRTUAL` takes the `email` that identifies the ED (trimmed,
    lowercased, its shape checked), kept as its vouched email and as its `email` channel in the
    installation's scope, with the id io-common derives; unique against another ED's address, a
    Cloud login, a vouched email and an email channel of any tenant (`ADDRESS_TAKEN`; `ILK_DELETED`
    while a marked ILK keeps it). `ILK_ADD_CHANNEL` on an ED comes only from the IO that works for
    it as its channel (`NOT_ITS_CHANNEL` for anyone else), in the installation's scope, and takes a
    key the ED holds over. `ILK_UPDATE` adds no channel to an ED. `ILK_PROVISION` looks a sender up
    in order and answers what it finds as it is; the Cloud relay's account provisions unchanged.
  - **SY.admin:** `create_virtual_person` passes `email`; `ADDRESS_TAKEN` and `ILK_DELETED` answer
    409 (`ILK_DELETED` fell to 500 for every relayed action before).
  - **Archi:** its SCMD test takes SY.admin's new example (test only).
  - **Docs:** docs/reference/identity.md, docs/nodes/sy-identity.md, docs/nodes/sy-admin.md.
- **Review:** mine of the builder's report; CI on the branch failed on Archi's pinned example, fixed
  (test only); the branch and the integrated head green. Recorded: A-376..A-379 (an ED's email still
  bindable after its birth by a registration in another tenant, by a restore, and by a Cloud signup
  whose proof code would reach the ED's mailbox; a person's channel added twice under another id).
  A takeover that changes the channel's id replaces the database row; no test here ran it (no
  database on the Mac), and `io.imap` sends the same id.
- **Build:** on fb-build 20:20:58–20:35:20Z (14.4 min).
- **The deploy:** the mark at 20:36Z; `ops deploy 0.1.166 --snapshot pre-ed4a-0-1-166 --drop
  pre-ed4b-0-1-165` in 221 s; health clean. The spokes' own records showed no "settled" time this
  time; each was judged on target by the motherbee 18–23 s after the update call.
- **Checked on 8.x (the gate, gate0266, 20:39–20:42Z; `scratchpad/gate-tools/r166_gate.py`,
  git-ignored; 42 PASS; the conscious's turn):**
  - **A throwaway node** run and stopped.
  - **An ED born with its email,** sent in capitals and kept lowercased, as its vouched email and
    its one `email` channel in the installation's scope; the same body again answers the same; its
    id with another email `ILK_ID_TAKEN`; a bad email refused.
  - **Taken:** the email to a second ED, and a Cloud login's email (registered through Cloud's door)
    to an ED: `ADDRESS_TAKEN`.
  - **Shared memory:** the ED's email channel, its scope the installation's, on the motherbee and on
    worker1.
  - **A removed ED** keeps its email (`ILK_DELETED`) until it is purged; then the email is free.
  - **Today's WhatsApp path, unchanged** (0.1.161's steps): an ED born through Cloud's door, active
    4.4 s after the order; a signed webhook's writer provisioned at the primary and answered; the ED
    removed; all cleaned.
  - **The sender lookup's order** has no live IO of type `email` yet: its tests ran in CI, and
    `io.imap` (4C) brings it live.
- **Rollback:** snapshot `pre-ed4a-0-1-166`, or `apt install fluxbee=0.1.165` and its
  `update_installation` (an ED's email channel stays in identity's records; 0.1.165 reads it as a
  plain channel).

## 0.1.165 — shared code for the ED's email: io-common's additions and the AI's notices (the Digital Executive's stage 4, release 4B)

- **Date:** 2026-11-28 (ART) · **Previous version:** 0.1.164 · **Commit:** `4ff1f733`.
- **Scope:** motherbee and the three spokes. One branch (`coa/ed4b-shared`), shared code alone
  (METHOD §9): io-common, which every IO node builds with, and the AI SDK, which ai.generic builds
  with.
- **Why:** stage 4, the ED's email (the operator's design review, 2026-11-28): what `io.imap` and
  `io.google.email` need from io-common, and a conscious that reads a copy without answering it.
  Built before 4A (identity), which goes as 0.1.166: neither needs the other until `io.imap` (4C).
- **What changed:**
  - **io-common:** `register_own_address` (an IO's own address added to the person it carries,
    with the installation scope's channel id); `InboundConfig.require_person` (nothing taken until
    identity confirms the person, `InboundOutcome::PersonUnconfirmed`); `ConnectionStatus`, written
    as a node's `extensions.connection`. No IO uses them yet; io.api, io.sim, io.slack and io.wapp
    got one match arm and `require_person: false`.
  - **The AI SDK:** a `user` message whose `meta.context.io.notice` has a kind is taken to no lane:
    no handler, no model, no reply. The router's cognition copy keeps it in the thread.
  - **Docs:** docs/io/io-common.md §3.5–3.7 and the notice; the AI SDK's README.
- **Review:** mine of the builder's report. CI: the branch green, and the integrated head green.
- **Build:** on fb-build 19:41:13–20:06:45Z (25.5 min).
- **The deploy:** the mark at 20:07:32Z; `ops deploy 0.1.165 --snapshot pre-ed4b-0-1-165 --drop
  pre-ed3c-0-1-164` in 278 s; health clean.
- **Checked on 8.x (the gate, gate0265, 20:12–20:14Z; `scratchpad/gate-tools/r165_gate.py`,
  git-ignored; 29 PASS; the conscious's turn):**
  - **A throwaway node** run and stopped (A-314's smoke).
  - **Today's path, unchanged:** an ED born through Cloud's door from plain-ed 1, active 4.6 s after
    the order, its conscious and its io.wapp confirmed; a signed webhook's writer provisioned at the
    primary as a temporary ILK in pruebas and answered by the ED (SY.storage's turns, both ways);
    the ED removed in 3.5 s, its ILKs marked `node_retired`, its document and credential kept; then
    cleaned.
  - **The notice and `require_person`** have no live caller yet: their tests ran in CI, and
    `io.imap` (4C) brings them live.
- **Rollback:** snapshot `pre-ed4b-0-1-165`, or `apt install fluxbee=0.1.164` and its
  `update_installation`.

## 0.1.164 — packages: Archi's CI, its publish, capabilities added from Cloud (the Digital Executive's stage 3, release 3C)

- **Date:** 2026-11-28 (ART) · **Previous version:** 0.1.163 · **Commit:** `9fb56246`.
- **Scope:** motherbee and the three spokes. Four branches: SY.deploy with the core library and the
  packaging, SY.admin with the Rust SDK's Cloud params, SY.wf-rules, Archi.
- **Why:** stage 3 §3–§4 (the operator, 2026-11-28): SY.deploy only deploys solutions, which Archi
  publishes from its CI; Cloud composes an ED from the catalog's parts.
- **What changed:**
  - **SY.deploy (`coa/ed3c-deploy`):** `src/solution_package.rs` (the format, its validator; in a
    WF node's definition only `grouping.*`/`nodes.*`/`assets.*` refs are SY.deploy's, the rest the
    WF's own); its catalog from publishes (`kept: new|already`, `PACKAGE_INVALID`,
    `PACKAGE_CHANGED`, `PACKAGE_TOO_LARGE`, `CATALOG_NOT_READY`); `cd_catalog` by kind and ED; the
    tenant grouping; a capability into an ED (its door by `wf_rules_compile_apply`, its ILK learned
    from the node's status, its relation set); its removal (`wf_rules_delete` with `retire`, the
    rest retired); `plain-ed` shipped in the .deb at `/usr/share/fluxbee/solutions/`, the copy on
    8.x adopting the published offer.
  - **SY.admin (`coa/ed3c-admin`):** `cd_publish`/`cd_unpublish` (Archi, the operator's HTTP, never
    Cloud); SY.deploy's row with the four WF actions; `cd_catalog`'s `kind` and `grouping_id` for
    Cloud too; registry version 31.
  - **SY.wf-rules (`coa/ed3c-wfrules`):** a workflow's delete with `retire: true` retires its WF
    node instead of purging it (an ILK with history is kept), for a capability's door.
  - **Archi (`coa/ed3c-archi`):** its CI (the shipped packages read-only, its own written once),
    published at its start and every 60 s for new files; `release_package` staged for the
    operator's CONFIRM; SCMD routes; the handbook's packages.
- **Review:** mine of the builders' reports; three contract gaps settled before the build (a WF's
  own `$ref`s pass through SY.deploy's templates; a WF node has no `runtime`; a door's removal
  retires it, which needed SY.wf-rules' change). CI: each branch green; on the head, Go's docs test
  refused the handbook's package example (its door's templates unfilled): a test-only fix
  (`61869fc1`, filling the templates as SY.deploy does) went green before the deploy; the binaries
  are `9fb56246`'s. Recorded: A-373..A-375.
- **Build:** on fb-build 04:44:57–05:31:30Z (46.6 min).
- **The deploy:** the mark at 05:33:30Z; `ops deploy 0.1.164 --snapshot pre-ed3c-0-1-164 --drop
  pre-ed3b-0-1-163` in 299 s; health clean.
- **Checked on 8.x (the gate, gate0264, 05:36–05:47Z; `scratchpad/gate-tools/r164_gate.py`,
  git-ignored; 41 PASS; one tool FAIL re-read PASS; Archi's release turn and the conscious's turns):**
  - **Archi's CI at its start:** `plain-ed` published (`already`: SY.deploy's copy took its offer),
    nothing refused; SCMD lists it as `system`; Cloud's `cd_catalog` shows it as an executive.
  - **A release from Archi's chat:** Archi checked the door with `wf_rules_check` on a sample
    conscious, staged `gate-billing` 1 (a capability, custom for `pruebas`); CONFIRM wrote it once
    and published it; Cloud's catalog shows it.
  - **An ED from the published system package** through Cloud's door, active 5.6 s after the order.
  - **The capability added through Cloud's door,** active in 6.1 s: its door
    `WF.billing.<short>@worker1` running, working for the ED as its capability; `cd_tree` shows it.
  - **The ED through it:** an invoice's state answered within the turn ("figura como pagada"); a
    reconciliation `pending`, then, a minute later, "Quedan 2 facturas sin pagar: A-1040 y A-1051"
    to the person on the same thread. (The tool's read cut that multi-line answer at its first line:
    re-read in full.)
  - **The capability removed** in 4.1 s: its door gone, its ILK `node_retired` and kept, the ED
    untouched; **the ED removed** in 3.3 s.
  - **Cleaned:** the gate's ILKs and writer, its credential, the files, the test package
    (unpublished, Archi's copy removed).
- **Stage 3 is complete.**
- **Rollback:** snapshot `pre-ed3c-0-1-164`, or `apt install fluxbee=0.1.163` and 0.1.163's
  `update_installation`: 0.1.163's SY.deploy has `plain-ed` built in again.

## 0.1.163 — a capability's door: a WF the ED's conscious asks (the Digital Executive's stage 3, release 3B)

- **Date:** 2026-11-28 (ART) · **Previous version:** 0.1.162 · **Commit:** `27909748`.
- **Scope:** motherbee and the three spokes. The WF engine (wf-generic), SY.wf-rules and their
  shared language (`go/pkg/wfcel`).
- **Why:** stage 3 §5 (the operator, 2026-11-28): every capability's entry is a WF, a normal one.
- **What changed (`coa/ed3-wf3`, one builder's five commits):** `start_from` takes an `AI.*` name or
  the marker `{"consciouses": "tenant"}`, and a `CAPABILITY_REQUEST` from it starts an instance
  after identity's check (the sender's node works for `ed_ilk` as its conscious; a door of one ED
  serves that ED, a door for every ED a person of its tenant); the instance keeps the request
  (store schema v8, replayed after a crash); `reply` and `notify`; `request_actions` described in
  `WF_HELP`, which a starter conscious may ask; the compiler refuses a `send_message`/`forward` to a
  starter conscious; from a conscious only a request gets in, anything else is dropped unanswered
  (A-118's loop); the example `wf.capability.billing`; the WF docs and Archi's handbook.
- **Build:** CI green on the branch and on the head `27909748`. Build on fb-build
  02:53:13–02:59:45Z (6.5 min).
- **The deploy:** `ops deploy 0.1.163 --snapshot pre-ed3b-0-1-163 --drop pre-ed3a-0-1-162` in 228 s;
  health clean.
- **Checked on 8.x (the gate, gate0263, 03:04–03:09Z; `scratchpad/gate-tools/r163_gate.py`,
  git-ignored; 30 PASS, no FAIL; the conscious's model calls only):**
  - the smoke; an ED born through Cloud's door (active 4.5 s after the order), read back confirmed;
  - **a door with no agent behind it** (`WF.gate.billing.<short>@worker1`) deployed for the ED in
    4.6 s, set to work for it as its `capability`;
  - **within the turn:** "¿cuál es el estado de la factura A-1032?": the conscious listed its
    capabilities, asked the door (an instance answered in 0.3 s), and answered the person "La
    factura A-1032 figura como pagada, desde el 12/11/2026";
  - **a result that comes later:** "¿podés reconciliar las facturas del cliente C-77?": the door
    answered `pending` and the ED said so; its timer woke it 60 s later; `notify` gave the result to
    the conscious, which wrote to the person on the same thread "¡Listo! … Quedan 2 facturas
    impagas";
  - the door deleted, the ED removed in 3.4 s; cleaned.
- **Next:** 3C, the packages: Archi's CI with its system packages, `cd_publish`, SY.deploy's catalog
  by kind, WF nodes in its steps, `plain-ed` out of its binary.
- **Rollback:** snapshot `pre-ed3b-0-1-163`, or `apt install fluxbee=0.1.162` and 0.1.162's
  `update_installation`: the WF store's schema v8 adds a column the older engine does not read.

## 0.1.162 — capabilities, the shared code: two roles and the conscious's tool (the Digital Executive's stage 3, release 3A)

- **Date:** 2026-11-27 (ART) · **Previous version:** 0.1.161 · **Commit:** `7da4782b`.
- **Scope:** motherbee and the three spokes. Shared code (the SHM's copies, the Rust, AI and Go SDKs),
  with SY.identity's role check and ai.generic's registration of the tool that the SDK holds.
- **Why:** stage 3 (the operator, 2026-11-28): a capability works behind the ED, its door a WF; the
  conscious finds its capabilities in identity and asks them within its turn, and a result that
  comes later reaches the person.
- **What changed (`coa/ed3-sdk3`, one builder's four commits):** the roles `connector` and
  `capability` (a `capability` may work for nobody); `ask_capability` (listing without a
  capability: each door's `WF_HELP`, cached until the SHM moves; asking: `CAPABILITY_REQUEST`,
  `request_id`, `ed_ilk`, the conversation from the turn, 60 s); the turn on a
  `meta.context.capability_result` from one of the ED's doors, answered to the conversation's IO
  with the person as `dst_ilk`, never back to the door; the Go SDK's helpers for 3B.
- **Build:** CI green on the branch and on the head `7da4782b`. Build on fb-build
  02:14:37–02:43:47Z (29.2 min).
- **The deploy:** `ops deploy 0.1.162 --snapshot pre-ed3a-0-1-162 --drop pre-a372-0-1-161` in 283 s;
  health clean.
- **Checked on 8.x (the gate, gate0262, 02:50–03:00Z; `scratchpad/gate-tools/r162_gate.py`,
  git-ignored; 35 PASS; one tool FAIL re-read PASS; one model call):**
  - the smoke;
  - **the roles:** a throwaway node set to work for a person as its `connector` (role 4 in worker1's
    SHM), then as a `capability` for nobody (role 5); `agent` for nobody refused; cleared;
  - **an ED born through Cloud's door** (active 5.0 s after the order), read back confirmed;
  - **the tool:** the ED's conscious lists `ask_capability`. (The tool first checked that another
    agent's help did not list it; every agent's help lists every base tool's card with its
    `present_when`, as the thread-state tools, and this one says it is present only with
    `speaks_as`: re-read.)
  - **a message to the ED, as in 0.1.161:** the writer's temporary ILK to the ED, the ED's answer to
    the writer;
  - the ED removed in 3.4 s; cleaned.
- **Next:** 0.1.163, 3B, the WF's door.
- **Rollback:** snapshot `pre-ed3a-0-1-162`, or `apt install fluxbee=0.1.161` and 0.1.161's
  `update_installation`: nothing one-way.

## 0.1.161 — A-372: an ED's IO on a worker provisions its writer at the primary

- **Date:** 2026-11-27 (ART) · **Previous version:** 0.1.160 · **Commit:** `aec9d4b6`.
- **Scope:** motherbee and the three spokes, through the installation's update. io.wapp alone.
- **Why:** FINDINGS A-372, seen in gate0260: a stranger writing to an ED whose IO runs on worker1
  got no ILK, since io.wapp asked its own hive's SY.identity, a replica (`NOT_PRIMARY`).
- **What changed (`coa/a-372`):** io.wapp's identity target defaults to `SY.identity@motherbee`, as
  io.api's; `IO_WAPP_IDENTITY_TARGET` still overrides it. io.slack keeps its default until its
  revamp (it runs on the motherbee).
- **Build:** CI green on the branch `aec9d4b6`. Build on fb-build 00:17:25–00:26:18Z (8.9 min).
- **The deploy:** the mark at 00:27:00Z; `ops deploy 0.1.161 --snapshot pre-a372-0-1-161 --drop
  pre-ed2d-0-1-160` in 215 s; health clean.
- **Checked on 8.x (the gate, gate0261, 00:31–00:36Z; `scratchpad/gate-tools/r161_gate.py` with
  0.1.160's steps, git-ignored; 29 PASS, no FAIL, one model call):**
  - the smoke; an ED born through Cloud's door, active 5.2 s after the order, read back confirmed;
  - **a signed webhook, and SY.storage's two turns:** the inbound one from the writer's temporary
    ILK in `pruebas` to the ED; the reply from the ED to the writer, written by the conscious;
  - the ED removed in 3.3 s: the nodes gone, their ILKs `node_retired`, the ED marked, its document
    and the credential kept;
  - cleaned: the writer, the ED and its nodes' ILKs, the credential, the files, the smoke node.
- **Stage 2 is complete:** a plain ED is born from Cloud's door, answers on WhatsApp as itself,
  confirmed by identity, and is removed keeping its ILKs.
- **Rollback:** snapshot `pre-a372-0-1-161`, or `apt install fluxbee=0.1.160` and 0.1.160's
  `update_installation`: nothing one-way.

## 0.1.160 — SY.deploy and a plain ED's birth (the Digital Executive's stage 2, release 2D)

- **Date:** 2026-11-27 (ART) · **Previous version:** 0.1.159 · **Commit:** `ee04ca05`.
- **Scope:** motherbee and the three spokes, through the installation's update. Five branches on
  different binaries, against one file of wire contracts: SY.deploy (new), SY.admin with the Rust
  SDK's Cloud table and IO.cloud, ai.generic, io.wapp, Archi. The Cloud table is shared code in a
  release with others: its six rows are read only by IO.cloud and SY.admin, both in it.
- **Why:** stage 2's last release: an ED born from Fluxbee Cloud's door by SY.deploy, which runs
  every step through SY.admin and keeps only its deployments; its conscious and its IO confirmed by
  identity.
- **What changed:**
  - **SY.deploy (`coa/ed2-deploy`):** a Rust system node on the motherbee, its state in files under
    `state/sy-deploy/` (deployments, journals, the sources' copies); general: a source reader, a
    desired state, one step builder, one runner (one deployment at a time, a lock per grouping,
    every step journaled, a retry or a restart converging on what runs); the six orders; the source
    `plain-ed` 1 built in, with the native texts the operator approved; Archi's agent-asset code
    moved to the core library and shared; three versions of a source kept, never one in use; the
    packaging and every registration point (role lists, unit and role gate, postinst, prerm, the
    factory reset, `BOX_INSTALL_UNITS`, the stop script, `ops.py`'s timeline).
  - **SY.admin (`coa/ed2-admin-cd`):** the six `cd_*` orders, forwarded to SY.deploy with
    `_caller`, 202 on an accepted write; SY.deploy's row, exactly its sixteen actions (never a
    purge); the six as Cloud ops (`CLOUD_OP_ACTIONS`, IO.cloud's translation, `docs/io-cloud-api.md`
    §5.9); registry version 30.
  - **ai.generic (`coa/ed2-ai`):** reads `speaks_as` into the AI SDK and shows it in its status.
  - **io.wapp (`coa/ed2-wapp`):** reads `io.person_ilk`, re-checks every 10 s, shows it in its
    status.
  - **Archi (`coa/ed2-archi`):** SCMD routes for the six orders and for 0.1.159's two identity
    writes, the mutating list, the handbook's deployments section; its saved manifests kept to the
    last three and the newest executed one.
- **Review:** mine of the builders' reports; two contract gaps settled before the build (SY.admin's
  command log keeps `cd_deploy`/`cd_remove`, so Archi reads them back; Cloud's `tenant_id` and the
  executor's nulls accepted by SY.deploy).
- **Build:** CI green on each branch and on the head `ee04ca05`. Build on fb-build
  23:28:03–23:55:58Z (27.9 min).
- **The deploy:** the mark at 23:56:55Z; `ops deploy 0.1.160 --snapshot pre-ed2d-0-1-160 --drop
  pre-ed2c-0-1-159` in 269 s:
  - **Phases:** snapshots 32.2 s, the motherbee's apt 112.5 s, its admin on the version 54.7 s, the
    spokes answering 8.2 s, the update's call 25.8 s, the hives on the target 19.0 s, health 7.4 s.
  - **On the target after the update's call:** the motherbee 4.2 s, egress1 29.5 s, ingress1 34.0 s,
    worker1 42.9 s.
  - **Health:** clean; SY.deploy running on the motherbee, its state directories made.
- **Checked on 8.x (the gate, gate0260, 00:00–00:12Z on 2026-11-28; `scratchpad/gate-tools/
  r160_gate.py` and `r160_probe.py`, git-ignored; 50 PASS, one real FAIL, two of the tool's, one
  model call):**
  - **The smoke:** a new node RUNNING in 4.3 s on 0.1.160; a stopped one reads STOPPED.
  - **Through Cloud's door:** a test credential put (`whatsapp`); `cd_catalog` lists `plain-ed`;
    `cd_deploy` accepted in 1.18 s; the deployment `active` 4.7 s after the order. The ten steps
    took 82 ms to 437 ms each (`run_node`s the longest).
  - **Read back:** the ED virtual in `pruebas` with its document (short id, WhatsApp number); the
    conscious and the IO working for it in worker1's SHM (roles conscious and channel), both
    RUNNING, both confirmed by identity, both launched by `SY.deploy@motherbee`; the conscious's
    definition (role, handbook, personality); `cd_tree` with the ED, its parts and its deployment,
    no secret.
  - **A message:** a signed webhook into the IO (as the edge's fan-out hands it) went to the
    conscious; one model call; SY.storage holds the inbound turn with `to_ilk` the ED and the reply
    with `from_ilk` the ED and the conscious as its writer ("¡Hola! Soy Laura, ejecutiva
    digital…"); io.wapp took the reply with its target and tried Graph, 401 on the fake token.
    The conscious's assets reached worker1 about 20 s after the birth, before the message (A-338's
    lag).
  - **FAIL, A-372:** the writer got no temporary ILK. io.wapp on worker1 provisions at
    `SY.identity@worker1`, a replica, which answers `NOT_PRIMARY`; the inbound turn's `from_ilk` is
    empty. Fixed in 0.1.161.
  - **The confirmation:** a live `CONFIG_SET` of another person into the IO: not confirmed, with the
    reason; back to the ED: confirmed. The conscious's relation cleared: not confirmed; set again:
    confirmed. (The tool's first try wrote the config file with `PUT …/config`, which a running
    node does not read: re-run with `node_control_config_set`.)
  - **The edges:** the same key gives the same deployment; another key with the same number
    `NUMBER_TAKEN`; another tenant reads `NOT_FOUND`; Cloud's `delete_ilk` on the ED `ILK_VIRTUAL`.
  - **A restart of SY.deploy 0.4 s after an order's acceptance:** the run left under way resumed and
    the ED was active 2 s later, one ILK per node. (A first try restarted it after the birth had
    ended; re-run.)
  - **The end:** `cd_remove` of each ED's grouping, removed in 3 to 4 s; the nodes gone; the nodes'
    ILKs marked `node_retired`, the ED's marked; its document and the credential kept.
  - **Cleaned:** the gate's ILKs, its credential, the document files, the smoke node.
- **Next:** 0.1.161, A-372.
- **Rollback:** snapshot `pre-ed2d-0-1-160`, or `apt install fluxbee=0.1.159` and 0.1.159's
  `update_installation`: SY.deploy stops being installed; its state stays on disk.

## 0.1.159 — the ED's identity verbs, the retire mode and the people folder (the Digital Executive's stage 2, release 2C)

- **Date:** 2026-11-27 (ART) · **Previous version:** 0.1.158 · **Commit:** `91587ba0`.
- **Scope:** motherbee and the three spokes, through the installation's update. Three binaries, one
  branch each (METHOD §9): SY.identity, SY.orchestrator, SY.admin.
- **Why:** stage 2 §1 and §9: the ED's identity in identity (born with its id, whom a node works
  for, the person's document) and a removal that keeps the ILK.
- **What changed:**
  - **SY.identity (`coa/ed2-identity`):**
    - `ILK_CREATE_VIRTUAL` takes an optional `ilk_id`, idempotent with the same tenant and names,
      else `ILK_ID_TAKEN`;
    - `ILK_SET_WORKS_FOR` (both keys always, `null` to clear): the target an active agent ILK, the
      person an active human of its tenant;
    - `ILK_SET_DOCUMENT`: a schema-1 object of at most 64 KiB with known keys; canonical bytes
      (keys sorted at every depth), SHA-256; migration v8 (`document`, `document_hash`); the file
      `blob/people/person-<uuid>_<hash16>.json` written atomically, the newest three kept; the hash's
      first 8 bytes in the SHM; a replica's push keeps the primary's document;
    - `ILK_DELETE` takes `reason` `node_retired`, from an orchestrator only.

    All from exactly `SY.admin@motherbee` (but the mark's reason), on the primary.
  - **SY.orchestrator (`coa/ed2-orch`):** `kill_node`'s `retire_instance`, exclusive with
    `purge_instance`: a purge's steps on the hive, then one `ILK_DELETE` with `node_retired`, no
    teardown, the vault secrets kept. The people folder `fluxbee-dist-people`, the agent-assets
    folder's sibling everywhere (the motherbee sends, workers receive, never ingress or egress).
  - **SY.admin (`coa/ed2-admin`):** `create_virtual_person`'s `ilk_id`; `set_ilk_works_for` (`PUT
    …/identity/ilks/{ilk}/works-for`, a body missing either key refused) and `set_person_document`
    (`PUT …/identity/ilks/{ilk}/document`), Archi and the operator's HTTP, not Cloud; `kill_node`'s
    `retire_instance`; registry version 29. `UNAUTHORIZED_REGISTRAR` answers 403 and
    `DB_NOT_READY`/`DOCUMENT_WRITE_FAILED` 503 everywhere (were 500).
- **Review:** mine of the builders' reports. One gap fixed before the build: the retire's mark named
  `direct`, since `ILK_DELETE` took no reason; both sides now carry `node_retired`. Recorded:
  A-369, A-370, A-371.
- **Build:** CI green on each branch and on the head `91587ba0`. Build on fb-build
  22:05:50–22:20:49Z (15.0 min).
- **The deploy:** the mark at 22:21:33Z; `ops deploy 0.1.159 --snapshot pre-ed2c-0-1-159 --drop
  pre-sdk-ed2-0-1-158` in 266 s:
  - **Phases:** snapshots 30.2 s, the motherbee's apt 139.0 s, its admin on the version 31.8 s, the
    spokes answering 8.7 s, the update's call 22.1 s, the hives on the target 19.4 s, health 6.2 s.
  - **On the target after the update's call:** the motherbee 4.4 s, egress1 26.5 s, ingress1 30.8 s,
    worker1 39.6 s.
  - **Health:** clean.
- **Checked on 8.x (the gate, gate0259, 22:26–22:40Z; `scratchpad/gate-tools/r159_gate.py` and
  `r159_shm.py`, git-ignored; 28 PASS; two FAILs were the tool's, re-run PASS; no model call):**
  - **The smoke:** a new node RUNNING in 4.4 s on 0.1.159; a stopped one reads STOPPED.
  - **Born with its id:** twice gives one person; the same id with other names, `ILK_ID_TAKEN`.
  - **The document:** written in 1.5 s, read back with its hash; its file on the motherbee at once
    and on worker1 within 5 s; its hash prefix in both SHMs (the tool's first scan took a person's
    type byte, 0, for no entry: fixed and re-run); the same document gives the same hash; an unknown
    key refused.
  - **The relation:** a throwaway node set to work for the person as its conscious, read in both
    SHMs, a body missing a key and a node as the person refused, cleared.
  - **The retire:** the node gone, its ILK marked `node_retired`, its secrets kept, its name held
    (`run_node` refused); restored, and run again with its own ILK.
  - **Cleaned:** the throwaway node, the person, its document files, the smoke node.
- **Next:** 2D, SY.deploy and its users, with the plain ED's birth end to end.
- **Rollback:** snapshot `pre-ed2c-0-1-159`, or `apt install fluxbee=0.1.158` and 0.1.158's
  `update_installation`: migration v8's columns stay, unread; the people folder stays on disk.

## 0.1.158 — the SDKs: an agent speaks as, an IO carries, each confirmed by identity (the Digital Executive's stage 2, release 2B)

- **Date:** 2026-11-27 (ART) · **Previous version:** 0.1.157 · **Commit:** `c285c567`.
- **Scope:** motherbee and the three spokes, through the installation's update. Shared code alone
  (METHOD §9): the AI SDK and the IO family's common code.
- **Why:** design §3.0 (the operator, 2026-11-27): a node's person comes from its config, written by
  SY.deploy, and identity confirms it; neither alone suffices.
- **What changed (`coa/sdk-ed2`, a builder's four commits, rebased and fast-forwarded):**
  - **The AI SDK:** `RuntimeConfig.speaks_as`. While the node's own ILK's `works_for` names it with
    the role `conscious` (checked before the first message and every 10 s), a solution reply with no
    `src_ilk` carries that person; otherwise the node's own ILK. Control replies, the writer and
    vault calls keep the node's own ILK. Its state in the status's `extensions.speaks_as`. ai.generic
    reads the key in 2D.
  - **The IO family's common code:** `io.person_ilk` (`InboundConfig.person_ilk`, the node's own ILK
    from `FLUXBEE_NODE_ILK_ID`). While its own ILK's `works_for` names the person with the role
    `channel`, and the person is of the IO's tenant, each inbound message names it as `dst_ilk`;
    otherwise nothing is stamped and a WARN at most once a minute says why. No IO reads the key yet
    (io.wapp in 2D).
  - **The SHM:** the `IlkEntry`'s last 8 bytes named `document_hash` (still zeros; 2C writes them),
    in its three copies, and `IdentityIlkOption.document_hash` in the Rust SDK.
- **Review:** mine of the core paths: only the confirmed person reaches `stamp_reply`, and the IO
  stamps only while confirmed. Clippy denying warnings in both workspaces; the Go SDK's tests.
- **Build:** CI green on the branch and on the head `c285c567`. Build on fb-build
  21:21:25–21:48:07Z (26.7 min).
- **The deploy:** the mark at 21:48:51Z; `ops deploy 0.1.158 --snapshot pre-sdk-ed2-0-1-158 --drop
  pre-shm7-0-1-157` in 260 s:
  - **Phases:** snapshots 31.0 s, the motherbee's apt 126.4 s, its admin on the version 39.7 s, the
    spokes answering 9.8 s, the update's call 19.0 s, the hives on the target 19.5 s, health 5.7 s.
  - **On the target after the update's call:** the motherbee 5.6 s, egress1 and ingress1 23.5 s,
    worker1 32.0 s.
  - **Health:** clean.
- **Checked on 8.x (the gate, gate0258, 21:53–22:00Z; `scratchpad/gate-tools/r158_gate.py`,
  git-ignored; 20 PASS, no FAIL, no model call):**
  - the smoke: a new node RUNNING in 5.6 s on 0.1.158; a stopped one reads STOPPED;
  - both identity regions on version 7;
  - every hive on 0.1.158, health clean; IO.blob, IO.cloud, IO.web, IO.slack.gate0192 and AI.pruebas
    on their runtimes' 0.1.158, WF.gate0206 relaunched on `wf.engine`;
  - identity's writer and the router (0.1.155's and 0.1.154's probes);
  - AI.pruebas read its definition after the deploy, and runs no `speaks_as` check with the key
    unset;
  - cleaned: the virtual person, the stranger, the smoke node.
- **Next:** 2C (identity's verbs, the orchestrator's retire mode and the people folder, SY.admin's
  identity actions), in CI.
- **Rollback:** snapshot `pre-sdk-ed2-0-1-158`, or `apt install fluxbee=0.1.157` and 0.1.157's
  `update_installation`: nothing one-way.

## 0.1.157 — the identity SHM's version 7: whom an ILK works for (the Digital Executive's stage 2, release 2A)

- **Date:** 2026-11-27 (ART) · **Previous version:** 0.1.156 · **Commit:** `105ee2f0`.
- **Scope:** motherbee and the three spokes, through the installation's update. Shared code alone
  (METHOD §9): a layout change of the identity SHM, its writer and every reader together.
- **Why:** the ED's identity lives in identity (the operator, 2026-11-27; design §3.0): every ILK
  names the person it works for and its role, and every node reads it in memory.
- **What changed (`coa/shm-v7`, a builder's two commits and two of mine, rebased and fast-forwarded):**
  - **The layout:** `IDENTITY_VERSION` 7; `IlkEntry` gains `works_for` (16 bytes, at 1152) and
    `work_role` (1 byte, at 1168: 0 none, 1 conscious, 2 channel, 3 agent) and 7 bytes of padding,
    before the 8 reserved bytes kept for the person's document: 1184 bytes. In its three copies
    (`src/shm`, the Rust SDK's `IdentityIlkOption.works_for` and `work_role`, the Go SDK's
    `IlkFacts.WorksFor` and `WorkRole`), each with compile-time or test checks against one shared
    fixture (`go/fluxbee-go-sdk/testdata/identity_layout/ilk_entry.json`).
  - **SY.identity:** migration v7 adds `identity_ilks.works_for` and `work_role`; the record, the
    database, the replication and the projection carry them; nothing sets them yet (2C's
    `ILK_SET_WORKS_FOR`). The primary's relation stands on every replica push, by delta or by
    snapshot (mine, from the builder's report: a worker's reconcile with its older view would have
    cleared a relation set on the primary right after the node's birth).
  - **A-367:** the Go SDK's `TestTheQueueHandsOverItsSystemMessagesFirst` waits for the forwarder's
    last pop (it raced it on GitHub's runner).
  - **Docs:** the shared-memory and identity references and SY.identity's node doc at version 7.
- **Review:** the builder's report and mine on its two flagged points (the replica push, fixed; the
  router's OPA input left without the fields, by design). Clippy denying warnings in both Rust
  workspaces; the Go modules' vet and build; the Go SDK's tests.
- **Build:** CI green on the branch and on the integrated head `105ee2f0`. A first build failed to
  start: the Mac's VPN to 8.x had dropped. Build on fb-build 20:04:58–20:33:05Z (28.1 min).
- **The deploy:** the mark at 20:33:55Z; `ops deploy 0.1.157 --snapshot pre-shm7-0-1-157 --drop
  pre-edclean2-0-1-156` in 303 s:
  - **Phases:** snapshots 29.6 s, the motherbee's apt 161.8 s, its admin on the version 40.4 s, the
    spokes answering 9.1 s, the update's call 27.5 s, the hives on the target 20.9 s, health 5.6 s.
  - **On the target after the update's call:** the motherbee 4.2 s, egress1 and ingress1 34.6 s,
    worker1 46.0 s.
  - **Health:** clean.
- **Checked on 8.x (the gate, gate0257, 20:39–20:47Z; `scratchpad/gate-tools/r157_gate.py`,
  `r157_region.py`, with 0.1.155's and 0.1.154's probes, git-ignored; 18 PASS, no FAIL, no model
  call):**
  - **The smoke:** a new node RUNNING in 4.7 s on 0.1.157; a stopped one reads STOPPED.
  - **The regions:** the motherbee's and worker1's identity regions read magic `JSID`, version 7,
    41 ILKs, 52,658,368 bytes.
  - **Every hive on 0.1.157,** health clean, and every managed node moved: IO.blob, IO.cloud,
    IO.web and IO.slack.gate0192 on the motherbee, AI.pruebas on worker1 on their runtimes' 0.1.157,
    and WF.gate0206 on `wf.engine` 0.1.157 (relaunched at 20:37:37–38Z).
  - **Identity's writer on v7** (0.1.155's probe): a stranger provisioned, a channel added to a
    virtual person, its address resolving to it, a merge into it refused.
  - **The router on v7** (0.1.154's probe): four messages delivered.
  - **No relation set:** a virtual person's record carries neither field.
  - **Seen, A-368:** AI.pruebas, relaunched on the new runtime by worker1's old orchestrator at
    20:37:37Z, could not read worker1's identity region (still version 6) until worker1's new
    SY.identity recreated it at 20:38:25Z; it read its definition at 20:38:37Z. One minute, healed
    by itself.
  - **Cleaned:** the virtual person, the stranger, the smoke node.
- **Next:** 2B, the SDKs: the conscious's `speaks_as` and the IO's `io.person_ilk`, each confirmed
  by identity, and Cloud's six rows.
- **Rollback:** snapshot `pre-shm7-0-1-157`, or `apt install fluxbee=0.1.156` and 0.1.156's
  `update_installation`: SY.identity 0.1.156 recreates its region at version 6, and migration v7's
  two columns stay, unread.

## 0.1.156 — the Digital Executive's stage 1 cleanup, release two: the router's binding out

- **Date:** 2026-11-26 (ART) · **Previous version:** 0.1.155 · **Commit:** `0a5be3fb`.
- **Scope:** motherbee and the three spokes, through the installation's update. The router alone
  (shared code, METHOD §9).
- **Why:** 0.1.155's; this is the router's part.
- **What changed (`coa/ed-cleanup-router`):** reverts `ba6d0d9a`, `d8ff00c5` and `bf1a4d0a`. The
  binding of a person's `src_ilk` comes out whole: its rule on the three paths, its background
  watcher, its `src_ilk_bind` report lines, the built `enforce`, and `src/shm`'s reader of ILK kinds
  and of the region's sequence, which only the router read. The router and `src/shm` are byte for
  byte 0.1.153's.
- **Review:** a revert; the trees compared with 0.1.153's, no difference.
- **Build:** CI green on the branch and on the integrated head `0a5be3fb`. Build on fb-build
  02:08:54–02:25:57Z (17.1 min), publish before the mark.
- **The deploy:** the mark at 02:26:25Z; `ops deploy 0.1.156 --snapshot pre-edclean2-0-1-156 --drop
  pre-edclean-0-1-155` in 271 s:
  - **Phases:** snapshots 31.1 s, the motherbee's apt 140.9 s, its admin on the version 40.5 s, the
    spokes answering 8.5 s, the update's call 21.7 s, the hives on the target 14.5 s, health 6.8 s.
  - **On the target after the update's call:** the motherbee 4.2 s, egress1 25.9 s, ingress1 30.0 s,
    worker1 34.3 s.
  - **Health:** clean; every hive on 0.1.156, one hash.
- **Checked on 8.x (the gate, gate0256, 02:31–02:34Z; `scratchpad/gate-tools/r156_gate.py` with
  0.1.154's `r154_probe.py`, git-ignored; 14 PASS, no FAIL, no model call):**
  - **The smoke:** a new node RUNNING in 8.1 s on 0.1.156, stopped; a stopped one reads STOPPED.
  - **The probe on worker1's router socket,** 0.1.154's four cases with a virtual person as the ILK
    (an AI and an IO as it, an AI with its bare UUID): all four delivered, no `src_ilk_bind` line.
  - **The sweep:** no `src_ilk_bind` line in any hive's router journal since the mark, the
    watcher's own included.
  - **Cleaned:** the virtual person, the smoke node.
- **Next:** the Digital Executive's stage 2 on the new path
  ([stage 2](../docs/digital-executive-v1-stage-2.md)).
- **Rollback:** snapshot `pre-edclean2-0-1-156`, or `apt install fluxbee=0.1.155` and 0.1.155's
  `update_installation`: nothing one-way.

## 0.1.155 — the Digital Executive's stage 1 cleanup, release one: SY.identity and io.api

- **Date:** 2026-11-26 (ART) · **Previous version:** 0.1.154 · **Commit:** `4cb16973`.
- **Scope:** motherbee and the three spokes, through the installation's update. Two binaries, one
  branch each (METHOD §9).
- **Why:** the operator, 2026-11-26: stage 1's security path (the router's binding of `src_ilk`,
  and the refusals that decided which address and which node is an ED's) went ahead of the flow it
  was to protect, and bent stage 2's design into a "hand" kept as a channel. It comes out of the
  code before anything else; which node is an ED's, and what identity keeps of it, is talked once
  the new path is built ([stage 1](../docs/digital-executive-v1-stage-1.md), its status;
  [design](../docs/digital-executive-v1-design.md) §7.2 and open question 16).
- **What changed:**
  - **SY.identity (`coa/ed-cleanup-identity`):** `ILK_ADD_CHANNEL` and `ILK_UPDATE` add a channel to
    a virtual person as to any person, and `ILK_PROVISION` of an address a virtual person holds
    resolves to it. With them goes the refusal of a `cloud` channel on one. What stays: the flag,
    `ILK_CREATE_VIRTUAL`, every merge's refusal, in or out, and re-registration's.
  - **io.api (`coa/ed-cleanup-ioapi`):** `by_ilk` names a virtual person again, as any person its
    tenant knows (reverts `147b25f4` and `6adb20e8`); its spec as before.
  - **Docs:** stage 1's withdrawn parts marked; the design's `src_ilk` rule withdrawn.
- **Review:** removals only; the tests that pinned the refusals were rewritten to pin the person's
  behaviour and the merge refusals. Clippy denying warnings on the Mac for SY.identity.
- **Build:** CI green on each branch and on the integrated head `4cb16973`. Build on fb-build
  01:49:27–02:01:21Z (11.9 min), publish before the mark.
- **The deploy:** the mark at 02:01:57Z; `ops deploy 0.1.155 --snapshot pre-edclean-0-1-155 --drop
  pre-router-ed1-0-1-154` in 278 s:
  - **Phases:** snapshots 32.7 s, the motherbee's apt 145.5 s, its admin on the version 40.0 s, the
    spokes answering 15.1 s, the update's call 22.4 s, the hives on the target 6.8 s, health 7.1 s.
  - **On the target after the update's call:** the motherbee 5.2 s, egress1 and ingress1 22.5 s,
    worker1 28.0 s.
  - **Health:** clean.
- **Checked on 8.x (the gate, gate0255, 02:05–02:08Z; `scratchpad/gate-tools/r155_gate.py` and
  `r155_probe.py`, git-ignored; 16 PASS, no FAIL, no model call):**
  - **The smoke:** a new node RUNNING in 8.1 s on 0.1.155, stopped; a stopped one reads STOPPED.
  - **A virtual person** created over the operator's HTTP, read back virtual with no channel.
  - **The probe on the motherbee's router socket,** under a throwaway `IO.*` name, to SY.identity:
    - a stranger provisioned (0.12 s);
    - a channel added to the virtual person: ok (0.09 s; `ILK_VIRTUAL` in 0.1.154);
    - its address provisioned: resolves to the virtual person (0.006 s; `ILK_VIRTUAL` before);
    - the stranger merged into it: `ILK_VIRTUAL`, "merge" (kept).
  - **Read back:** the virtual person's record holds the channel; the stranger stays temporary.
  - **Cloud's door:** `delete_ilk`, `restore_ilk` and `set_ilk_tenant` on it answer `ILK_VIRTUAL`
    (kept).
  - **Cleaned:** the virtual person, the stranger, the smoke node.
- **Next:** 0.1.156, the router's binding out, alone.
- **Rollback:** snapshot `pre-edclean-0-1-155`, or `apt install fluxbee=0.1.154` and 0.1.154's
  `update_installation`: nothing one-way.

## 0.1.154 — the router binds a person's src_ilk, in report mode (the Digital Executive's stage 1, release B)

- **Date:** 2026-11-25 (ART) · **Previous version:** 0.1.153 · **Commit:** `ba6d0d9a`.
- **Scope:** motherbee and the three spokes, through the installation's update. The router alone
  (shared code, METHOD §9).
- **Why:** once an ED acts on who is talking, an unbound `src_ilk` is a hole: any node could write as
  a person ([digital-executive-v1-design](../docs/digital-executive-v1-design.md) §7.2, the panel's
  high). The operator: report first, then enforce (stage 1 §3.3, §6).
- **What changed (`coa/router-ed1`, two builder commits and the review's fix, rebased and
  fast-forwarded):**
  - **The rule:** after the router stamps the sender's name, on the local, sibling and WAN paths:
    - a `src_ilk` naming an active person in the identity SHM (or an active alias of one, or the
      person's bare UUID) is bound to an `IO.`, `WF.` or `SY.` sender;
    - a virtual person's is bound to `SY.` only.
  - **REPORT mode** (in the code; `enforce` is built and tested, a later release): a would-be refusal
    logs `src_ilk_bind would_refuse` with the path, sender, ILK, destination, trace and totals, at
    most once a minute per (sender, ILK), and the message is delivered unchanged.
  - **The view:** a background watcher reads the identity region every 200 ms, off the message path:
    - it rebuilds only on an even, moved sequence;
    - it keeps the last view on a write under way or a failed read;
    - it reopens the region at most once a second, only when there is none or its heartbeat is
      stale.

    The message path takes one read lock and does one lookup. `src/shm/mod.rs` gained a reader of
    each ILK's id, type and flags and of the aliases, under one seqlock pass.
- **Review:** one round. A high: the first build's hot path spun up to 5 ms under a process-wide
  lock on an odd sequence (an identity killed mid-write), about 200 msg/s for every message with an
  ILK. It was fixed before the build by the watcher. Lows fixed: the path in the line, its throttle,
  the bare UUID, aliases, and a test of enforce per path.
- **Build:** CI green on the branch at `ba6d0d9a`. Build on fb-build 02:42:32–02:59:44Z (17.2 min),
  publish before the mark.
- **The deploy:** the mark at 03:00:41Z; `ops deploy 0.1.154 --snapshot pre-router-ed1-0-1-154 --drop
  pre-ed1-0-1-153` in 277 s:
  - **Phases:** snapshots 32.8 s, the motherbee's apt 134.8 s, its admin on the version 48.4 s, the
    spokes answering 9.4 s, the update's call 22.1 s, the hives on the target 15.4 s, health 6.0 s.
  - **On the target after the update's call:** the motherbee 5.2 s, egress1 and ingress1 27.6 s,
    worker1 31.8 s.
  - **Health:** clean.
- **Checked on 8.x (the gate, gate0254, 03:06–03:07Z; `scratchpad/gate-tools/r154_gate.py` and
  `r154_probe.py`, git-ignored; 17 PASS, no FAIL, no model call):**
  - **The smoke:** a new node RUNNING in 4.3 s on 0.1.154, stopped; a stopped one reads STOPPED.
  - **The probe on worker1's router socket,** under throwaway names, each message to itself and read
    back, all four delivered:
    - an `AI.*` as a real person: `would_refuse`, `path=local`;
    - an `IO.*` as the same person: nothing logged;
    - an `AI.*` with the person's bare UUID: `would_refuse`;
    - an `IO.*` as a virtual person: `would_refuse`, `virtual_person=true`.
  - **The sweep:** in every hive's router journal since the deploy, no `src_ilk_bind` line outside the
    probe's. The motherbee's and worker1's watchers read their identity region (9 persons, 0
    aliases).
  - **Ingress1 and egress1 have no identity region** (they keep no identity), so their routers give
    no verdict and warn once. Nothing is lost: only `SY.*` nodes run there, and what they relay over
    the WAN was checked at its origin's router.
  - **Cleaned:** the person, the virtual person, the smoke node.
- **Next:** the report stays on with the installation's own traffic. Its lines are read again before
  `enforce` (release C, the operator's call), along with the bare-UUID and alias cases it now covers.
- **Rollback:** snapshot `pre-router-ed1-0-1-154`, or `apt install fluxbee=0.1.153` and 0.1.153's
  `update_installation`: nothing one-way.

## 0.1.153 — the Digital Executive's stage 1, release A: a virtual person, and what it refuses

- **Date:** 2026-11-25 (ART) · **Previous version:** 0.1.152 · **Commit:** `93a4024a`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** the Digital Executive (ED), the operator's first large topic of 2026-11-20. Its design
  ([digital-executive-v1-design](../docs/digital-executive-v1-design.md), reviewed by a panel of five
  and decided with the operator on 2026-11-25) and the order of the work (§15) put the base of
  identity and security first; this is its build design's release A
  ([digital-executive-v1-stage-1](../docs/digital-executive-v1-stage-1.md) §5).
- **What changed (five branches, each CI-green, rebased and fast-forwarded):**
  - `coa/shm-virtual-flag` (shared, alone on its branch): `ILK_FLAG_VIRTUAL` (0x0100) in
    `src/shm/mod.rs`, the Rust SDK (`IdentityIlkOption.is_virtual`, `virtual` on the wire) and the Go
    SDK (`IlkFacts.Virtual`); no layout or `IDENTITY_VERSION` change.
  - `coa/identity-ed1` (SY.identity): migration v6 `virtual_person` (`is_virtual`); the record's
    field and the SHM bit; a replica may neither set nor clear it; `ILK_CREATE_VIRTUAL` only from
    `SY.admin@motherbee`, on the primary, never in the root or a deleted, pending or suspended
    tenant, names at most 128 bytes; `ILK_VIRTUAL` refuses a merge into or out of a virtual person
    (Cloud's `register_human` included), its re-registration, any channel added to it
    (`ILK_ADD_CHANNEL` and `ILK_UPDATE`), and a provision landing on it.
  - `coa/admin-ed1` (SY.admin): `create_virtual_person` (`POST /hives/{hive}/identity/virtual-people`,
    the operator and Archi, not Cloud); IO.cloud's `delete_ilk`, `restore_ilk` and `set_ilk_tenant`
    on a virtual ILK answer `403 ILK_VIRTUAL` (the SHM's flag, an `ILK_GET` for a marked one); the
    tenant refusals 404 and 409, never 500.
  - `coa/ioapi-ed1` (io.api): `by_ilk` answers `ilk_virtual` for an ED its tenant knows, and
    `subject_not_found` for any ILK it does not, an ED of another tenant included.
  - `coa/archi-ed1` (SY.architect): the operator's SCMD for the same route, run at once and tracked.
- **Review:** one round per branch. Identity: nothing high or medium; two lows fixed (the names'
  bound, a comment), two carried to stage 2 (§7). SY.admin and io.api: one medium (the 500s) and one
  low (io.api told another tenant an ILK was an ED), both fixed. The router's branch (release B) is
  apart.
- **Build:** CI green on each branch and on `93a4024a`. Build on fb-build 01:57:12–02:28:17Z
  (31.1 min, against 14.6 for 0.1.152: noted), publish 16 s.
- **The deploy:** the gate's mark at 02:29:05Z; `ops deploy 0.1.153 --snapshot pre-ed1-0-1-153 --drop
  pre-archi-0-1-152` in 324 s (snapshots 32.0 s, the motherbee's apt 163.2 s, its admin on the version
  48.2 s, the spokes answering 12.9 s, the update's call 31.0 s, the hives on the target 19.1 s, health
  10.3 s). On the target after the update's call: the motherbee 4.4 s, egress1 35.7 s, ingress1
  39.9 s, worker1 44.5 s. The update (`upd-1795660404230`) closed with every hive on the target.
  Health clean; the web line `open=0 fail=0 origins=1`.
- **Checked on 8.x (the gate, gate0253, 02:34–02:37Z; `scratchpad/gate-tools/r153_gate.py`,
  git-ignored; 31 PASS, one FAIL of the tool's own re-run PASS; no model call):**
  - **The smoke:** a new node RUNNING in 3.8 s on 0.1.153, stopped; a stopped one reads STOPPED.
  - **A virtual person over HTTP:** created in pruebas in 1.4 s; read back virtual, human, complete,
    no channel; the ILK list shows it virtual. Refused: an unknown tenant `INVALID_TENANT`, the root
    `TENANT_ROOT_NOT_REGISTRABLE` (the tool first named a wrong root id), a 129-byte name and an
    unknown field `INVALID_REQUEST`.
  - **Cloud's door:** `delete_ilk`, `restore_ilk` and `set_ilk_tenant` on the ED answer `ILK_VIRTUAL`
    in 0.5 s each, the ED untouched; `create_virtual_person` is no Cloud op; a real person
    registered, deleted and restored through the door as before.
  - **Archi's SCMD** creates a second one in 3.1 s, tracked, read back virtual.
  - **The operator** deletes, restores, deletes and purges both; each reads gone.
  - **Not checked live:** the merge and channel refusals and io.api's `by_ilk` (no live path reaches
    them with an ED that holds no email or channel in this stage): SY.identity's and io.api's tests.
  - **Cleaned:** both EDs, the control person, the smoke node.
- **Rollback:** snapshot `pre-ed1-0-1-153`, or `apt install fluxbee=0.1.152` and 0.1.152's
  `update_installation`: migration v6 only adds a column an older binary never names.

## 0.1.152 — Archi's SCMD identity lifecycle with A-348, A-307's Archi part and A-327; SY.admin's A-358 and A-337

- **Date:** 2026-11-20 (ART) · **Previous version:** 0.1.151 · **Commit:** `9dfe1a4d`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** after io.web's track closed, small changes batched on two binaries (the operator,
  2026-11-20): the purge the operator could only run through SY.admin's HTTP API (that morning's purge
  of Fluxbee Cloud's test records), reachable from Archi; and the small open items of both binaries.
- **What changed (two builder branches, rebased and fast-forwarded):**
  - `coa/archi-152` (SY.architect): SCMD routes for `restore_ilk`, `set_ilk_tenant`, `purge_ilk`,
    `create_tenant`, `delete_tenant`, `restore_tenant` and `purge_tenant`, each as SY.admin's HTTP
    route sends it; `is_mutating_admin_action` its own list, so every mutation typed through SCMD is
    tracked (`update_tenant`, `set_tenant_sponsor`, `add_tap`, `delete_tap` and `opa_clear` too), while
    `admin_action_allows_ai_write` is unchanged; the staged-action path nothing fed removed; SCMD
    help's lifecycle examples; A-348; A-307's Archi part (`EXECUTION_BUSY`); A-327 (the explanation
    turn is shown the chat's tools with `tool_choice` none).
  - `coa/admin-152` (SY.admin): A-358 (the worker's registry address checked at publish with io.web's
    rules, one shared `check_address`, a name resolved within 5 s; `409 HIVE_ADDRESS_REFUSED`, DNS
    failures retryable; the same exposure published again answers `created: false` with no check);
    A-337 (the review's prompt masks secrets in shape, `unpublish_artifact`'s link key included; a plan
    holding the mask refused `400 PLAN_HOLDS_MASKED_VALUE` before its review and run); the help of
    `purge_ilk` and `purge_tenant` names who may purge (the HTTP API, Archi's SCMD, a plan Archi
    stages and the operator confirms; never Cloud).
  - **The operator's calls (2026-11-20):** a purge through SCMD runs directly, as every SCMD (none asks
    for CONFIRM); Archi's plans may keep purging after the operator's CONFIRM, as SY.admin's executor
    already allowed.
- **Review:** one round per branch. Archi: nothing high or medium (four low, recorded in the logbook).
  SY.admin: two medium, both fixed before the build (M1: the address check broke the idempotent
  re-publish and read DNS failures as lasting; M2: a literal mask in a plan read as present).
- **Build:** CI green on each branch and on `9dfe1a4d` after the rebase. Build on fb-build
  21:55:56–22:10:31Z (14.6 min), publish 18 s.
- **The deploy:** the gate's mark at 22:11:15Z; `ops deploy 0.1.152 --snapshot pre-archi-0-1-152
  --drop pre-web22-0-1-151` in 287 s (snapshots 31.5 s, the motherbee's apt 159.2 s, its admin on the
  version 43.7 s, against 25.6 s for 0.1.151, the spokes answering 9.9 s, the update's call 22.1 s, the
  hives on the target 6.2 s, health 6.1 s). On the target after the update's call: the motherbee
  4.3 s, egress1 and ingress1 22.1 s, worker1 26.3 s. The update (`upd-1795212923578`) closed with
  every hive on the target. Health clean; the web line `open=0 fail=0 origins=1`.
- **Checked on 8.x (the gate, gate0252, 22:16–22:22Z; `scratchpad/gate-tools/r152_gate.py`,
  git-ignored; 42 PASS, 9 SEE, 5 FAIL of the tool's own, each read again: PASS):**
  - **The smoke:** a new node RUNNING in 6.1 s on 0.1.152, stopped; a stopped one reads STOPPED.
  - **SCMD's identity lifecycle, no model call:** two tenants created; a person registered through
    Cloud's door, charged to the second, marked, restored, marked and purged; the first tenant marked,
    restored, marked and purged, the second marked and purged; every call ok in 2.9–4.5 s and tracked;
    each record reads gone, no ILK holds the person's email; SCMD help lists the purge.
  - **A-348:** an SCMD merge, then `?replace=1` with a top-level `runtime_version`: the merged key
    gone, `runtime_version` not a config key.
  - **A-358:** a worker at a private address publishes (the control); the motherbee and an unknown
    hive refused `INVALID_REQUEST` as before. No worker at a public address exists on 8.x: its
    refusal rests on SY.admin's tests.
  - **A-337 and A-327 (13 model calls in all):** Archi asked in words to stage a one-step `vault_put`
    with a dummy value (it first asked for the resource type and field, rightly); staged, CONFIRMed:
    SY.admin's review passed the masked value twice, the step ran; the explanation turn read 76,036
    tokens from the cache and wrote none (0.1.151's baseline: the first explanation in a while wrote
    58,438). A plan holding the mask in a `vault_rotate` refused before its review, no model call,
    the key left at its version 1.
  - **The tool's FAILs:** the person's id read in the door's `result` (found by email at once); the
    first ask (Archi asked for two missing values); the code read where Archi's answer has none (it
    carries SY.admin's detail only: A-361); the key's delete with its tenant in the body, as the help
    says, where the route reads the query (A-362), then deleted.
  - **Cleaned:** the vault key, both nodes, the three Archi sessions; the tenants and the person gone.
- **Found:** A-359 (the executor's fill shows a step's secrets to its model), A-360
  (`node_control_config_set`'s help names a `postgres_url` the nodes refuse), A-361 (Archi's
  leftovers, and SY.admin's code dropped from a refused plan's answer), A-362 (`vault_delete`'s
  `tenant_id`: the help says body, the route reads the query).
- **Rollback:** snapshot `pre-archi-0-1-152`, or `apt install fluxbee=0.1.151` and 0.1.151's
  `update_installation`: nothing one-way (no file changes format).

## 0.1.151 — io.web, a transparent proxy straight to Cloud's iframe (io.web stage 2.2's R2), with A-356 and A-357

- **Date:** 2026-11-19 (ART) · **Previous version:** 0.1.150 · **Commit:** `890d258f`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** io.web stage 2.2 ([io-web-v2](../docs/io-web-v2.md) §13, the operator's decisions of
  2026-11-19): Archi, and any exposure, as on its own port, inside Fluxbee Cloud's iframe; Fluxbee
  adds only the entry, the end and the permission to frame. Its build design
  ([io-web-v2-stage-2-2](../docs/io-web-v2-stage-2-2.md)) after one review round (18 items, 4 high).
- **What changed (three builder branches, rebased and fast-forwarded, plus a small fix):**
  - `coa/web22-edge` (SY.edge): every method but CONNECT and TRACE; the body streamed (client-body
    failures answered 408 or 400 by the edge, an unknown-size body chunked); WebSockets tunnelled
    inside their connection's scope, holding their permits and slots, both sides ended at the first
    end; no head wait and no silence cut; TCP keepalive (60 s, 10 s, 6 probes); every cookie pair
    whose name is a token; HSTS on every TLS answer; the edge's own set and Permissions-Policy on its
    own answers only (artifacts get no Permissions-Policy); `frame_origins` in `EDGE_WEB_ROUTES`.
  - `coa/web22-admin` (SY.admin): `publish_cloud_endpoint`'s `cloud_origins`, checked before
    anything is minted, kept in the exposures registry once the door is open, pushed to the edge and
    io.web; `GET /web/status` shows them and the edge's acknowledged `frame_origins`.
  - `coa/web22-io-web` (io.web): the proxy to the upstream (Archi where hive.yaml says it listens; a
    worker of the registry, its name resolved and checked; an address), the Origin check, the header
    table, the renewal's move, the cut (a gate per exposure, one clock), logs and status per exposure,
    `cloud_origins` kept in its file.
  - `coa/fix-151-contract` (SY.admin, A-356 and A-357): `vault_assign`'s lists typed `string[]`;
    `publish_cloud_endpoint`'s `cloud_node` among the optional fields.
  - ops.py's `web` line adds `open`, `fail` and `origins`.
- **Build:** CI green on each branch and on `d3a3a32a` after the rebase. Build on fb-build
  19:54:20–20:06:24Z (12.1 min), publish 12 s.
- **The deploy:** the gate's mark at 20:06:52Z; `ops deploy 0.1.151 --snapshot pre-web22-0-1-151
  --drop pre-websdk-0-1-150` in 268 s (snapshots 33.2 s, the motherbee's apt 157.6 s, its admin on the
  version 25.6 s, the spokes answering 9.4 s, the update's call 22.0 s, the hives on the target 5.7 s,
  health 6.8 s). On the target after the update's call: the motherbee 4.3 s, egress1 and ingress1
  17.6 s, worker1 26.3 s. The update (`upd-1795119048883`) closed with every hive on the target, core
  hash `7e47526977e7e364`. Health clean, the web line `open=0 fail=0 origins=0`.
- **Checked on 8.x (the gate, gate0251, 20:11–20:22Z; `scratchpad/gate-tools/r151_gate.py` with the
  throwaway upstream `web22_upstream.py` on worker1:18080, git-ignored; 44 PASS, one model call):**
  - **Cloud's origin** (the operator told Fluxbee Cloud's team first): `publish_cloud_endpoint` with
    `cloud_origins: ["https://cloud.fluxbee.ai"]` in 1.45 s; the edge echoed it, io.web acknowledged
    in 2.8 s, the door answered with the new token. **Cloud's token rotated at 20:12:02Z**; its answer
    is in `scratchpad/cloud-bearer-0.1.151.json` (0600), handed over by the operator. One FAIL of
    the tool's own (it read `cloud_origins` at the payload's root, not `web.cloud_origins`), read again
    with no rotation: PASS.
  - **Through Cloud's door to `gate22`:** a 90 s answer at 91.6 s (A-142's case); the SSE events every
    1.0 s with no burst; 100 MB uploaded whole, the same hash, 46.3 s (the Mac's uplink), its
    `Content-Length` kept; a WebSocket echoed; the upstream's `Cookie` without Fluxbee's, its planted
    `__Host-fluxbee_session` never reaching the browser; the public `Host` and the edge's forwarding
    headers at the upstream; io.web's own time to the upstream's head about 10 ms (its log), the rest
    of the 0.7 s per request the Mac's new TLS connection.
  - **The headers:** a proxied answer with HSTS, the upstream's CSP untouched beside Fluxbee's
    `frame-ancestors 'self' https://cloud.fluxbee.ai`, `nosniff`, no `Server` or `X-Powered-By`;
    io.web's own 401 with the strict set, HSTS, Permissions-Policy and Cloud's origin.
  - **The Origin check:** same-site, a sibling's Origin, `Origin: null` and a sibling's PROPPATCH
    403; same-origin and neither header 200; a GET from a sibling 200; a WebSocket from a sibling 403.
  - **The cut:** a disable through the door in 0.57 s, and the stream, the waiting request (401) and
    the WebSocket already closed when its answer came (29, 20 and 43 ms before); the reconnect 401.
  - **The renewal:** the cookie moved to the new enablement, the stream lived past the first end (140
    events), the session served. **The clock's end:** a stream cut 0.5 s from `until`.
  - **Archi through the proxy:** its page (186,633 bytes), `/api/status`, `/api/sessions`, its
    messages stream with a ping every 5.0 s, one chat turn 200 in 4.4 s (the one model call), a
    sibling's POST to `/api/chat` 403. Archi's exposure enabled for the checks and closed again.
  - **Restarts:** io.web's ended its open stream and the session served again 2.2 s after; the edge's,
    2.8 s after.
  - **The smoke and the cost:** `run_node AI.gate0251s@worker1` `RUNNING` at 4.9 s on 0.1.151,
    killed, stopped; one usage record, Archi's chat turn.
- **Left for later:** the iframe in a real browser inside Cloud's page, once, with Fluxbee Cloud's
  team (the design's §7 step 9).
- **PROD after the gate:** all four hives on 0.1.151; snapshot `pre-web22-0-1-151` on each VM,
  `pre-websdk-0-1-150` deleted. Archi's exposure published and closed; Cloud's origin named;
  `gate22` unpublished, the test upstream removed, `AI.gate0251s` purged.
- **Rollback:** the snapshot `pre-web22-0-1-151` (all 4 VMs), or `apt install fluxbee=0.1.150` +
  0.1.150's `update_installation`: nothing one-way. Exposures go back to the placeholder. io.web's
  and the edge's files hold the origins, a field their 0.1.150 refuses, so each starts empty and
  serves SY.admin's next push, within 60 s. 0.1.150's SY.admin keeps no origins in its registry: name
  them again after coming back to 0.1.151 (`publish_cloud_endpoint`, which rotates Cloud's token).

## 0.1.150 — io.web's set can carry Cloud's origins (io.web stage 2.2's R1, the Rust SDK alone)

- **Date:** 2026-11-19 (ART) · **Previous version:** 0.1.149 · **Commit:** `671dc2ca`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** io.web stage 2.2, redefined with the operator on 2026-11-19 ([io-web-v2](../docs/io-web-v2.md)
  §13): a transparent proxy, straight to Cloud's iframe. Its build design
  ([io-web-v2-stage-2-2](../docs/io-web-v2-stage-2-2.md)) puts the shared code alone first (METHOD §9).
- **What changed (`coa/web22-sdk`, one commit):** `IoWebExposuresPayload.cloud_origins` (the Rust
  SDK), `#[serde(default, skip_serializing_if = "Vec::is_empty")]`, with its wire test. SY.admin and
  io.web build the set with none (three literals), so nothing changes on the wire before R2.
- **Build:** CI green on `671dc2ca`. Build on fb-build 17:50:33–18:14:08Z (23.6 min), publish 13 s.
- **The deploy:** the gate's mark at 18:14:46Z; `ops deploy 0.1.150 --snapshot pre-websdk-0-1-150
  --drop pre-fix-0-1-149` in 297 s (snapshots 32.3 s, the motherbee's apt 150.1 s, its admin on the
  version 49.2 s, the spokes answering 11.5 s, the update's call 22.1 s, the hives on the target
  15.6 s, health 6.9 s). On the target after the update's call: the motherbee 4.6 s, egress1 27.3 s,
  ingress1 and worker1 36.2 s. The update (`upd-1795112341195`) closed with every hive on the target,
  core hash `4c17979042d1be8c`. Health clean.
- **Checked on 8.x (the gate, gate0250, 18:24–18:25Z; `scratchpad/gate-tools/r150_gate.py`,
  git-ignored; 10 PASS, no model call):** the smoke (`run_node AI.gate0250s@worker1` `RUNNING` at
  9.0 s on 0.1.150, killed, stopped; the stopped `AI.gate0233` read); io.web running and
  acknowledging SY.admin's set (the generation it holds equal to the one pushed), the edge's routes
  acknowledged; `list_exposures` through Cloud's door, Archi's exposure closed; `https://archi.<id>/`
  io.web's 401; 0 usage records. A first run at 18:21Z failed every step that calls ops.py, because
  the tool was started outside the repo's root (its paths are relative): no node was touched; it ran
  again from the root.
- **PROD after the gate:** all four hives on 0.1.150; snapshot `pre-websdk-0-1-150` on each VM,
  `pre-fix-0-1-149` deleted. Archi's exposure published and closed; `AI.gate0250s` purged.
- **Rollback:** the snapshot `pre-websdk-0-1-150` (all 4 VMs), or `apt install fluxbee=0.1.149` +
  0.1.149's `update_installation`: nothing one-way.

## 0.1.149 — SY.edge asks the vault again for a channel secret, and a host reads pending during its own order (A-353, A-354)

- **Date:** 2026-11-19 (ART) · **Previous version:** 0.1.148 · **Commit:** `0874f4e0`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** the two items 0.1.148's gate found: A-353 (🔴: Cloud's door answered 401 for 2 min after
  that deploy) and A-354 (a new exposure's view read `held` for its own order's seconds). Two
  small changes in one release, as the operator asked on 2026-11-18.
- **What changed (`coa/fix-149`, one commit):** SY.edge: a channel whose secret the vault did not
  give is asked again every 30 s (none when every secret is resolved). SY.admin's ACME: while a run
  is in flight, a published host the leaf does not cover reads `pending`
  (`a_host_reads_pending_while_a_run_is_in_flight`, which fails without it). sy-edge.md says so.
- **Build:** written and tested in place (SY.admin's ACME tests, SY.edge's, clippy); CI green on
  `0874f4e0`. Build on fb-build 02:54:59–03:06:54Z (11.9 min), publish 12 s.
- **The deploy:** the gate's mark at 03:07:31Z; `ops deploy 0.1.149 --snapshot pre-fix-0-1-149 --drop
  pre-web21r4-0-1-148` in 229 s (snapshots 29.8 s, the motherbee's apt 116.5 s, its admin on the
  version 31.6 s, the spokes answering 10.0 s, the update's call 17.8 s, the hives on the target 6.1
  s, health 7.2 s). On the target after the update's call: the motherbee 4.4 s, egress1 and ingress1
  18.1 s, worker1 22.4 s. The update (`upd-1795057842945`) closed with every hive on the target, core
  hash `ddaff5ab8dbbc633`. Health clean; Cloud's door answered right after it.
- **Checked on 8.x (the gate, gate0249, 03:11–03:13Z; `scratchpad/gate-tools/r149_gate.py`,
  git-ignored; 12 PASS, no model call):**
  - **A-353:** SY.vault frozen (the VM thawed it after 45 s by itself) and ingress1's edge restarted
    meanwhile: the door gave no TLS while the edge also waited for its certificate (a case that
    already healed by itself), then 401 at 47 s; the vault thawed at 48.8 s and the door answered
    200 at 52.4 s, 3.6 s later, with no restart (the edge's journal: one secret missed, then
    resolved).
  - **A-354:** `gate22` published through Cloud's door: its view `pending` at 1.7 s, `covered` at
    9.1 s, never `held`; its host io.web's 401; unpublished, 404.
  - **The smoke and the cost:** `run_node AI.gate0249s@worker1` `RUNNING` at 8.3 s on 0.1.149,
    killed, stopped; 0 usage records.
- **PROD after the gate:** all four hives on 0.1.149; snapshot `pre-fix-0-1-149` on each VM,
  `pre-web21r4-0-1-148` deleted. Archi's exposure published and closed; `AI.gate0249s` purged.
- **Rollback:** the snapshot `pre-fix-0-1-149` (all 4 VMs), or `apt install fluxbee=0.1.148` +
  0.1.148's `update_installation`: nothing one-way.

## 0.1.148 — Fluxbee Cloud's exposures open, and stage 2.1's full gate; A-352 and A-350 (io.web stage 2.1's R4)

- **Date:** 2026-11-18 (ART) · **Previous version:** 0.1.147 · **Commit:** `90996258`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** R4 opens stage 2.1 to Cloud ([io-web-v2-stage-2-1](../docs/io-web-v2-stage-2-1.md) §8); it
  needed SY.admin anyway (its Cloud catalog grew past a mesh reply's 100 KiB), so, by the
  operator's word of 2026-11-18 (*"si los cambios son chicos, es mejor encolar dos o tres cambios
  y después instalar y probar todo"*), A-352 and A-350, both decided by the operator the same day,
  ride along: one CI, one deploy, one gate.
- **What changed (`coa/web21-sdk-cloud`):**
  - **The Rust SDK (`165c2abc`):** the six exposure ops in `CLOUD_OP_ACTIONS` and
    `CLOUD_EXPOSED_ACTIONS`, each relayed to SY.admin's action of its own name, with one catalog
    summary each that says it takes no tenant and names its codes.
  - **SY.admin (`47ab222f`):** the Cloud catalog's entries carry what IO.cloud's relay sends (name,
    description, read_only, request contract), without the HTTP routes and the executor's schema
    (A-198's guard failed at 105,919 bytes); A-352: `send_node_message` refuses every protected
    SYSTEM action and SY.vault's writes, each of which has its own action.
  - **io.cloud and io.api (`90996258`):** A-350: the nodes they answer to never come from their
    config.json (io.cloud: the SDK's primary hive and its own; io.api: its unit's environment or the
    defaults).
- **Build and review:** the SDK's catalog written and tested in place; its first CI run failed two
  SY.admin tests (the catalog's size, and a test that let Archi reach every Cloud-exposed action),
  both fixed with A-352 and A-350 in the same branch, each with a test; CI green on `90996258`.
- **The deploy:** build on fb-build 02:00:48–02:29:28Z on 2026-11-19 (28.7 min: the SDK rebuilds
  everything), publish 15 s. The gate's mark at 02:30:06Z; `ops deploy 0.1.148 --snapshot
  pre-web21r4-0-1-148 --drop pre-web21-0-1-147` in 305 s (snapshots 34.6 s, the motherbee's apt 134.0
  s, its admin on the version 63.5 s, the spokes answering 10.2 s, the update's call 27.8 s, the
  hives on the target 19.8 s, health 5.3 s). On the target after the update's call: the motherbee
  5.0 s, egress1 37.3 s, worker1 41.8 s, ingress1 46.2 s. The update (`upd-1795055651677`) closed
  with every hive on the target, core hash `63049716f93f0680`. Health clean.
- **Found by the gate, A-353:** ingress1's SY.edge restarted before the vault answered it, could not
  fetch Cloud's channel secret and never asked again: Cloud's door answered 401 from 02:34:41 to
  02:36:48Z, when the edge was restarted by hand. Fixed for 0.1.149 (the edge asks again every 30 s).
- **Checked on 8.x (stage 2.1's full gate, §7, through Cloud's real door with Cloud's token, gate0248,
  02:35–02:50Z; `scratchpad/gate-tools/r148_gate.py`, git-ignored; 46 PASS, 1 SEE, 11 FAIL: 7 while
  the door was down (A-353), 2 when the tool stopped on gate21's transient `held` (A-354), 2 of the
  tool's own wrong hive path, each rerun a PASS; no model call):**
  - **Catalog and Archi's exposure:** `list_cloud_actions` names the six (31 ops);
    `publish_exposure archi` created, its certificate `covered`, its route acknowledged,
    `https://archi.<id>/` io.web's 401; the same publish again `created: false`.
  - **A new host:** `gate21` (upstream worker1:18080): its name-change order took 8 s
    (02:37:17–02:37:25Z) and the new leaf names the main host, archi and gate21; its view read
    `held` for the order's seconds (A-354).
  - **Refusals:** port 9000, `hive: ingress1`, 127.0.0.1, the motherbee's own address, `Gate21`,
    `ga--te` and an envelope tenant each `INVALID_REQUEST`; a link while closed `EXPOSURE_CLOSED`.
  - **Enable, link, session:** enabled 600 s, io.web acknowledged, the slot's key a
    `web_session_key` owned by IO.web; a link redeemed once (200, `__Host-fluxbee_session` with
    Path, Secure, HttpOnly, SameSite and Max-Age, no Domain), `/` served with it, the same code
    again 401, on another host 401, after 125 s 401; the code in no journal (motherbee, ingress1)
    and no SY.storage turn.
  - **The end, the renewal, the disable:** a 60 s enablement's session 401 at 58 s; a renewal kept
    the old session and its new link redeemed; a disable cut the live session 0.55 s after.
  - **Restarts:** io.web (the session served again after 2.0 s, a link issued before it refused),
    SY.admin (the list unchanged, io.web acknowledged after 2.3 s), the edge (both hosts answered
    io.web after 2.3 and 2.9 s).
  - **Cleanup:** gate21 unpublished, its host 404; Archi's exposure kept, closed, as product
    state.
  - **A-352:** `send_node_message` of `VAULT_PUT` and of `EDGE_WEB_ROUTES` refused 400 naming
    A-352. A-350 by its tests.
  - **The smoke and the cost:** `run_node AI.gate0248s@worker1` `RUNNING` at 6.2 s on 0.1.148,
    killed, stopped; 0 usage records.
- **PROD after the gate:** all four hives on 0.1.148; snapshot `pre-web21r4-0-1-148` on each VM,
  `pre-web21-0-1-147` deleted. Archi's exposure published and closed (`archi.<id>` answers io.web's
  401); the served leaf names the main host, archi and gate21 (to 2027-02-17); `AI.gate0248s`
  purged (no history).
- **Rollback:** the snapshot `pre-web21r4-0-1-148` (all 4 VMs), or `apt install fluxbee=0.1.147` +
  0.1.147's `update_installation`: nothing one-way.

## 0.1.147 — The binaries of io.web's exposures: SY.admin with ACME, the edge, io.web and io.cloud (io.web stage 2.1's R3)

- **Date:** 2026-11-18 (ART) · **Previous version:** 0.1.146 · **Commit:** `56be48ee`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** io.web's stage 2.1 ([io-web-v2-stage-2-1](../docs/io-web-v2-stage-2-1.md)), its third
  release: the four binaries, a branch each ([METHOD](logbook/METHOD.md) §9), shipped together since
  each needs the others to work (each green alone). Cloud's six ops stay closed until R4 adds them
  to the Rust SDK's Cloud catalog (0.1.148).
- **What changed:**
  - **SY.admin (`coa/web21-admin`):** the exposures' registry (`exposures.json`, its generation
    never going back, open = write first, close = act first) and its six actions
    (`publish_exposure`, `enable_exposure`, `disable_exposure`, `unpublish_exposure`,
    `issue_exposure_link`, `list_exposures`; `GET /web/exposures`), `MeshAccess::Cloud` and the
    handler's own check (IO.cloud@motherbee alone: no Archi, no HTTP write route, no executor),
    the upstream rules (Fluxbee's ports, the motherbee, an ingress or egress, loopback and public
    ranges, the motherbee's own addresses refused), each enablement's key `K` minted into the
    free slot owned by IO.web, `NODE_ONLY_VAULT_KEY_PREFIXES` with `web_exposure_key:`,
    `send_node_message` refusing io.web's two commands, io.web's set pushed every minute, `web:`
    retired; ACME: the published hosts read live, DNS first, name-change orders outside the cap
    (one per 15 min, five per 7 days), and a renewal that carries only the main name and the names
    the served leaf covers; the handbook's section on exposures.
  - **SY.edge (`coa/web21-edge`):** io.web gets only the client's `__Host-` cookie pairs, a set of
    more than 64 web hosts refused.
  - **io.web (`coa/web21-io-web`):** `IO_WEB_EXPOSURES` and `IO_WEB_ACCESS_LINK` on their own
    channel from the router-stamped `SY.admin@motherbee` alone; the keys read from the vault as
    owner (version, resource type, no other reader); the one-time link (120 s, single use, bound to
    its host, none before io.web's boot) and the `__Host-` session cookie (30 min idle, the
    enablement's end); `/.fluxbee/healthz`; a session waits for its key after a restart.
  - **io.cloud (`coa/web21-io-cloud`):** the six ops translated with their own fields only and an
    envelope tenant refused (they answer `UNAUTHORIZED` until R4); a non-string envelope tenant
    refused, where `get_ilk_details` by email read it as absent; the reserved-key refusal names the
    SDK's prefixes. Docs: io-cloud-api §5.8 "Exposures".
- **Build and review:** each branch built by an agent in its own worktree and target and reviewed
  once; the reviews of SY.admin and io.web found one high item (an exposure label Let's Encrypt
  refuses at order time would have held every order, the main name's renewal included: such a
  label is refused, and a renewal carries no new host) and two medium (SY.admin and io.web
  disagreed on the current enablement after a short renewal; a session was wiped while io.web did
  not hold its key yet), each fixed with a test. A usage limit stopped the work on 2026-11-13; the
  session's scratchpad, which held the worktrees, was wiped meanwhile, and SY.admin's branch, not
  yet committed, was built again on 2026-11-18. The four branches integrated on daily (one
  conflict in io-cloud-api §9), re-prefixed `[0.1.146]`; CI green on `56be48ee` (rust-tests,
  router-dispatcher-guards, posture-guards, admin-catalog-guard).
- **The deploy:** build on fb-build 00:21:30–00:36:16Z on 2026-11-19 (14.8 min), publish 14 s. The
  gate's mark at 00:37:00Z; `ops deploy 0.1.147 --snapshot pre-web21-0-1-147 --drop
  pre-router-0-1-146` in 302 s (snapshots 34.0 s, the motherbee's apt 168.7 s, its admin on the
  version 39.9 s, the spokes answering 12.8 s, the update's call 26.0 s, the hives on the target
  5.7 s, health 5.8 s). On the target after the update's call: the motherbee 4.3 s, egress1 21.6 s,
  ingress1 25.9 s, worker1 30.3 s; SY.admin logged each spoke's core settled (egress1 17.8 s,
  ingress1 20.1 s, worker1 26.0 s; the deploy's report read the spokes' own records before their
  settle lines). The update (`upd-1795048879229`) closed with every hive on the target, core hash
  `f1b079fc041a83bd`. Health clean; the new web line: `exposures=0 enabled=0 cert=none
  route=acknowledged io.web=running(ack <generation> of <generation>)`.
- **Checked on 8.x (the gate, gate0247: its baseline on 0.1.146 at 23:35Z on 2026-11-18, then
  00:42–00:43Z; `scratchpad/gate-tools/r147_gate.py`, git-ignored; 19 PASS, 2 SEE, no model call;
  §8's R3 gate, §7's step 0 and step 11's refusals):**
  - **Q2 (a):** `https://archi.<id>/` answered 200 on 0.1.146 and 404 at the door on 0.1.147;
    `web_status`: no exposure, the registry `none`, io.web acknowledged SY.admin's set.
  - **ACME:** the configured names are the main name alone; no condition; no order after the
    deploy (the served leaf, which still covers `archi.<id>`, and the last attempt of 2026-10-23
    unchanged): a dropped name orders nothing.
  - **Refusals:** through the public door, `list_exposures` and `publish_exposure` answer
    `UNAUTHORIZED` (`INVALID_REQUEST`, an unknown op, on 0.1.146) until R4; `GET /web/exposures`
    lists none (`max` 16) and `POST` has no route (405); `send_node_message` of `IO_WEB_EXPOSURES`
    refused 400; `get_ilk_details` by email with a numeric `tenant_id` refused `INVALID_REQUEST`; a
    throwaway IO node's io.web commands still dropped by the router. The executor's 403 and the
    sessions and links are left to the tests (no exposure exists before R4).
  - **The smoke:** `run_node AI.gate0247s@worker1` ok in 3.1 s, `RUNNING` at 4.6 s on 0.1.147,
    killed without purge, `STOPPED`; the stopped `AI.gate0233@worker1` reads `STOPPED`.
  - **The cost:** 0 usage records.
- **PROD after the gate:** all four hives on 0.1.147; snapshot `pre-web21-0-1-147` on each VM,
  `pre-router-0-1-146` deleted (the old Cloud-channel rows A-349's scrub removed went with it).
  `AI.gate0247s` purged (no history).
- **Rollback:** the snapshot `pre-web21-0-1-147` (all 4 VMs), or `apt install fluxbee=0.1.146` +
  0.1.146's `update_installation`: nothing one-way (an exposures.json written meanwhile stays,
  unread).

## 0.1.146 — The router alone: Cloud's channel no longer stored, and io.web's commands from SY.admin alone (A-349; io.web stage 2.1's R2)

- **Date:** 2026-11-13 (ART) · **Previous version:** 0.1.145 · **Commit:** `39f33517`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** A-349, found by stage 2.1's design (Cloud's requests and io.cloud's answers stored whole
  in SY.storage's `turns`, `put_token`'s credential values among them), with the operator's call of
  2026-11-13 to fix it in the router's release (*"los pedidos de Cloud viajan como mensajes"*); and
  stage 2.1's §5.8, io.web's two commands protected before any node sends them. The router ships
  alone ([METHOD](logbook/METHOD.md) §9).
- **What changed (`coa/web21-router`; `900974dc`, the review `39f33517`):** `should_publish_turn`
  takes the router-bound sender and refuses a message on Cloud's channel (`on_cloud_channel`:
  IO.cloud sends it, or it is addressed to IO.cloud by name, `IO.cloud@<hive>` or `@*`, in any
  case), for the `storage.turns` copy and for cognition's, at entry and at delivery; IO.cloud's
  `register_human` handoff to the frontdesk, which carries Cloud's payload, is no longer copied
  either; a reply to IO.cloud by its UUID still is (no Cloud request). `IO_WEB_EXPOSURES` and
  `IO_WEB_ACCESS_LINK` join the protected SYSTEM actions (35), with `web_service_actions` in
  `policy/system.rego` (SY.admin on the primary hive) and both wasm rebuilt. Docs: rt-gateway,
  router-stream-v1 §2.2, storage, protocol, architecture, cognition, message-trace-v1 and
  sy-architect's Messages page. SY.storage is unchanged, and what it stored before stays.
- **Build and review:** built by an agent in its own worktree and target, reviewed once and fixed;
  rebased onto 0.1.145's records (`fb4193f6`; its copy of `e85f5417` dropped); CI green on
  `39f33517` (rust-tests, router-dispatcher-guards, policy-wasm-guard, posture-guards); daily
  fast-forwarded.
- **The deploy:** build on fb-build 01:37:26–01:54:41Z (17.3 min), publish 13 s. The gate's mark at
  01:55:19Z; `ops deploy 0.1.146 --snapshot pre-router-0-1-146 --drop pre-websdk-0-1-145` in 249 s
  (snapshots 31.3 s, the motherbee's apt 114.1 s, its admin on the version 41.4 s, the spokes
  answering 8.7 s, the update's call 21.7 s, the hives on the target 15.7 s, health 6.7 s). On the
  target after the update's call: the motherbee 4.4 s, egress1 and ingress1 26.8 s, worker1 35.7 s.
  The update (`upd-1794621519533`) closed with every hive on the target, core hash
  `7edb76176e7bd29b`. Health clean; the web line as before (route acknowledged, io.web running).
- **Checked on 8.x (the gate, gate0246: its baseline on 0.1.145 at 01:27–01:28Z, then 01:59–02:02Z;
  `scratchpad/gate-tools/r146_gate.py` with `r146_client.py`, git-ignored; 13 PASS, 1 SEE, 1 FAIL
  of the tool's own matcher, its rerun a PASS; no model call):**
  - **A-349:** through the public door with Cloud's token, a `put_token` of a dummy value and its
    `delete_token`, each with a unique request id: on 0.1.145 `turns` held 4 rows of them (for each,
    the edge's request to `IO.cloud@motherbee` and IO.cloud's answer to the edge); on 0.1.146, none
    after 20 s. The control: a plain `user` message between two throwaway IO nodes on worker1 is
    still stored (1 row by its trace).
  - **The protected actions:** two throwaway IO nodes on worker1: `IO_WEB_EXPOSURES` and
    `IO_WEB_ACCESS_LINK` reached their target on 0.1.145; on 0.1.146 worker1's router dropped both
    and logged *"router dropped protected SYSTEM action from unauthorized origin"*, and a control
    message on the same pair was delivered.
  - **The smoke (A-314's lesson):** `run_node AI.gate0246s@worker1` ok in 1.5 s, `RUNNING` at 8.2 s
    on 0.1.146, killed without purge, `STOPPED`; the stopped `AI.gate0233@worker1` reads `STOPPED`.
  - **The cost:** 0 usage records.
- **Scrubbed after the gate (the operator's call):** the 819 rows of Cloud's channel SY.storage had
  stored before (595 by name since 2026-10-17, 49 of them `put_token`'s, and 224 of IO.cloud's
  answers from 2026-10-16 with no sender name) deleted from `turns`, the table rewritten (`VACUUM
  FULL`) and a checkpoint; a plain `user` message still stored after it (FINDINGS A-349). The
  snapshot `pre-router-0-1-146` holds the old rows until the next deploy drops it.
- **PROD after the gate:** all four hives on 0.1.146; snapshot `pre-router-0-1-146` on each VM,
  `pre-websdk-0-1-145` deleted. `AI.gate0246s` purged (no history); the gate's vault keys deleted.
- **Rollback:** the snapshot `pre-router-0-1-146` (all 4 VMs), or `apt install fluxbee=0.1.145` +
  0.1.145's `update_installation`: nothing one-way.

## 0.1.145 — The Rust SDK alone: io.web's new messages, and the exposures' vault keys reserved (io.web stage 2.1's R1)

- **Date:** 2026-11-13 (ART) · **Previous version:** 0.1.144 · **Commit:** `6514bded`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** io.web's stage 2, redefined with the operator on 2026-11-13 and signed
  ([io-web-v2](../docs/io-web-v2.md) §12), is built in four releases
  ([io-web-v2-stage-2-1](../docs/io-web-v2-stage-2-1.md) §8); R1 is the shared code the rest compiles
  against, so it ships alone ([METHOD](logbook/METHOD.md) §9).
- **What changed (`coa/web21-sdk-protocol`; `59f576ce`, the review `6514bded`):** in
  `crates/fluxbee_sdk`, `protocol.rs` names `IO_WEB_EXPOSURES` and `IO_WEB_ACCESS_LINK` with their
  `_RESPONSE`s and gives their types: the exposures' set, each one's upstream (Archi, a hive and a
  port, or an address and a port), its enablements and key slots, the access link's request and
  answer, and io.web's error codes (§5.5); no node sends them before R3. `vault.rs` adds
  `web_exposure_key:` to the vault prefixes Cloud may not write (§5.6), where the hive is to keep
  each enablement's session key (`web_exposure_vault_key`), so io.cloud's `put_token`,
  `assign_token` and `delete_token` refuse such a key `INVALID_REQUEST`; its docs (sy-vault,
  sy-admin, protocol, io-cloud-api §9). io.cloud's refusal text still lists the prefixes it had: R3's.
- **Build and review:** built by an agent in its own worktree and target, reviewed once and fixed
  by its builder, its checks run (fmt, build, the SDK's tests, clippy `-D warnings`); rebased onto
  `e85f5417`; CI green on `6514bded`; daily fast-forwarded.
- **The deploy:** build on fb-build 00:56:35–01:20:52Z (24.3 min: every Rust binary builds the SDK),
  publish 14 s. The gate's mark at 01:21:36Z; `ops deploy 0.1.145 --snapshot pre-websdk-0-1-145
  --drop pre-orch-0-1-144` in 280 s (snapshots 30.6 s, the motherbee's apt 135.9 s, its admin on the
  version 47.4 s, the spokes answering 12.3 s, the update's call 26.6 s, the hives on the target
  10.8 s, health 6.9 s). On the target after the update's call: the motherbee 4.6 s, egress1 26.2 s,
  ingress1 and worker1 35.8 s. The update (`upd-1794619526557`) closed with every hive on the
  target, core hash `3bfb1e18a7fe8699`. Health clean.
- **Checked on 8.x (the gate, gate0245, 01:26–01:27Z; `scratchpad/gate-tools/r145_gate.py`,
  git-ignored; 11 PASS, 0 FAIL, no model call):**
  - **The smoke (A-314's lesson):** `run_node AI.gate0245s@worker1` ok in 3.0 s, `RUNNING` at 9.8 s
    on 0.1.145, killed without purge, `STOPPED`; the stopped `AI.gate0233@worker1` reads `STOPPED`.
  - **The reserved prefix, through the public door with Cloud's token:** `put_token`,
    `assign_token` and `delete_token` of `web_exposure_key:gate0245x` answered `INVALID_REQUEST`
    (HTTP 200, 0.6 to 1.3 s); a control `put_token` of `gate0245ok:x` ok, and its `delete_token` ok.
  - **The cost:** 0 usage records.
- **PROD after the gate:** all four hives on 0.1.145; snapshot `pre-websdk-0-1-145` on each VM,
  `pre-orch-0-1-144` deleted. `AI.gate0245s` purged (no history); the control key deleted.
- **Rollback:** the snapshot `pre-websdk-0-1-145` (all 4 VMs), or `apt install fluxbee=0.1.144` +
  0.1.144's `update_installation`: nothing one-way.

## 0.1.144 — The orchestrator and SY.admin: a hung Syncthing no longer freezes the orchestrator, and set_node_config's help says what its route takes (A-343, A-346, A-344)

- **Date:** 2026-11-13 (ART) · **Previous version:** 0.1.143 · **Commit:** `3343b49a`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** the operator's calls of 2026-11-13 on the bug push's findings (FINDINGS' board, item 30):
  A-343 (*"watchdog nuevo no resuelve nada... que syncthing... cuelgue el orchestrator no puede
  pasar... restart y log... el orchestrator es el watchdog del sistema"*), A-346 (*"sí, sin dudas,
  sin ayuda archi no entiende nada"*), A-344 (*"que no reintente.. archi tiene que resolver"*);
  A-347 waits. Two binaries, a branch each ([METHOD](logbook/METHOD.md) §9).
- **What changed:**
  - **The orchestrator (`coa/orch-144`; `956a82c5`, the review `17b05c8a`):** A-343: every call to
    Syncthing (its REST curls, `syncthing device-id`, and the setup's restart, start and stop of its
    unit, which a hung Syncthing can hold up to its 30 s stop timeout) runs through one runner,
    `syncthing_call` (`tokio::task::block_in_place`), each with its own timeout, never on the
    threads that serve commands; A-283's restart after 5 min unanswered unchanged, no new watchdog.
    A-346 (b): `parse_config_patch` refuses a top-level `config` key as it refuses `_system`
    (`INVALID_REQUEST`, HTTP 400), and `run_node` refuses such a config before anything is written
    or forwarded (it answered `CONFIG_WRITE_FAILED` after registering the ILK).
  - **SY.admin and Archi's handbook (`coa/admin-144`; `a792258f`, the review `3343b49a`):** A-346 (a):
    set_node_config's HTTP help gives the route's body its own fields (the patch itself; the five
    binding fields at the top; `?replace=1` in the query), one list of binding fields for the route
    and the help, a flat example and an `example_scmd`; the executor's args unchanged. A-344: the
    handbook's §4.2.7 on `WF_NODE_NOT_DEPLOYED` (not retryable; what to read; run it again once the
    hive answers, or tell the operator). Recorded: A-348 (Archi's SCMD of that route reads no
    `?replace` and leaves the binding fields in the patch).
- **Build and review:** each branch built, reviewed once and fixed by its builder, its checks run
  (fmt, build, its binary's tests, clippy `-D warnings`; the catalog and doc-links guards); the
  admin branch rebased onto the orchestrator's (FINDINGS' A-346 line and entry, both kept); CI
  green on `3343b49a`; daily fast-forwarded.
- **The deploy:** build on fb-build 21:53:11–22:07:11Z (14.0 min), publish 16 s. The gate's mark at
  22:08:02Z; `ops deploy 0.1.144 --snapshot pre-orch-0-1-144 --drop pre-rustsdk-0-1-143` in 329 s
  (snapshots 29.7 s, the motherbee's apt 166.9 s, its admin on the version 45.9 s, the spokes
  answering 9.1 s, the update's call 21.7 s, the hives on the target 14.6 s, health 31.8 s). On the
  target after the update's call: the motherbee 4.2 s, egress1 and ingress1 30.8 s, worker1 35.1 s.
  The update (`upd-1794607938185`) closed with every hive on the target, hash `da6ac0bcc8dcbeb8`.
  Health clean.
- **Checked on 8.x (the gate, gate0244, 20:47–22:16Z, its baseline on 0.1.143;
  `scratchpad/gate-tools/r144_gate.py`, git-ignored; 17 PASS, 2 SEE, 0 FAIL):**
  - **A-343:** worker1's Syncthing SIGSTOPped about 2 min, worker1's orchestrator read through
    SY.admin every 0.5 s on the motherbee's clock: on 0.1.143, 16 of 170 reads took 9.2 to 11.5 s;
    on 0.1.144, none over 3 s (median 0.156 s, max 0.364 s).
  - **The smoke (A-314's lesson):** `run_node AI.gate0244s@worker1` ok in 2.2 s, `RUNNING` at 11.0 s on
    0.1.144, killed without purge, `STOPPED`; the stopped `AI.gate0233@worker1` reads `STOPPED`.
  - **A-346:** the help as built, the executor's contract requiring `config`; a wrapped patch
    refused `INVALID_REQUEST`, nothing written; a flat patch taken.
  - **A-344:** the motherbee's handbook names `WF_NODE_NOT_DEPLOYED`.
  - **The cost:** 0 usage records.
- **PROD after the gate:** all four hives on 0.1.144; snapshot `pre-orch-0-1-144` on each VM,
  `pre-rustsdk-0-1-143` deleted. `AI.gate0244s` and `AI.gate0244t` purged (no history); worker1's
  Syncthing running, no gate timer left.
- **Rollback:** the snapshot `pre-orch-0-1-144` (all 4 VMs), or `apt install fluxbee=0.1.143` +
  0.1.143's `update_installation`: nothing one-way.

## 0.1.143 — The Rust SDK alone: a Rust node without room answers, and every record is one line (A-295, A-309, A-269 (b), A-285)

- **Date:** 2026-11-13 (ART) · **Previous version:** 0.1.142 · **Commit:** `93fe0d3a`.
- **Scope:** motherbee and the three spokes, through the installation's update. The Rust SDK
  changed, so every Rust binary was rebuilt.
- **Why:** A-295 (a Rust node's command channels had no bound: a node that cannot keep up grows
  without limit and tells no one), A-309 (a call its caller drops kept its pending entry), A-269's
  operator's call (b) (the Rust SDK's logging writes a record a sender's newline can split, every
  Rust binary), A-285 (the Cloud catalog's texts behind 0.1.133's answers). The last of the bug
  push's releases, each SDK alone ([METHOD](logbook/METHOD.md) §9), board item 30.
- **What changed (the Rust SDK; `cloud.rs`):** A-285 (`b3672e56`): `list_cloud_actions` names
  `UNKNOWN` and `SERVICE_FAILED`. A-295 and A-309 (`1f44a796`, the review `ea3536fc`): two lanes of
  1,024 messages or 8 MiB each, the system lane read first; a message that does not fit is refused,
  counted, logged (*"rpc command channel full"*) and answered `NOT_TAKEN` `node_busy`, retryable, but
  a notice, a reply, a broadcast or a tap copy; a `NOT_TAKEN` ends any request on its trace with
  `RpcError::NotTaken`; a call its caller drops removes its pending entry. A-269 (b) (`29f9a9a9`, the
  review `865a35a3`): the SDK's `logging` writes each record as one line, its control characters
  escaped (a field's as `\u{..}`, a message's as `\x..`) and the record cut at 16 KiB. A-336
  recorded (the orchestrator reads a `NOT_TAKEN` as unknown; its next change). The texts' *"0.1.143
  (planned)"* now read *"0.1.143"* (docs; the code's comments for its next change).
- **Build and review:** `coa/rustsdk-143`, built and reviewed on 2026-11-12 with the bug push; the
  AI SDK's item it wrote as A-335 renamed A-339 through its history; rebased onto 0.1.142's code and
  then onto daily `9206ad00` (0.1.142's records): FINDINGS' lists and entries (A-339 kept as daily
  has it, A-336 placed between A-337 and A-335), the contract's §9 (0.1.143 above), the protocol's
  command-channel, `RpcError` and table sections (Rust from the branch, Go from daily); board item 30
  and A-269's open-list line fixed by hand (`93fe0d3a`); re-prefixed `[0.1.142]`; CI green on
  `93fe0d3a`; daily fast-forwarded to it.
- **The deploy:** build on fb-build 18:15:59–18:42:46Z (26.8 min: every Rust binary), publish 12 s.
  The gate's mark at 18:48:22Z; `ops deploy 0.1.143 --snapshot pre-rustsdk-0-1-143 --drop
  pre-aisdk-0-1-142` in 239 s (snapshots 31.0 s, the motherbee's apt 107.1 s, its admin on the
  version 47.0 s, the spokes answering 9.3 s, the update's call 17.1 s, the hives on the target
  14.5 s, health 7.5 s). On the target after the update's call: the motherbee 4.2 s, egress1 21.5 s,
  ingress1 25.8 s, worker1 30.2 s. The update (`upd-1794595925808`) closed with every hive on the
  target, hash `7b56fbae19cc132d`. Health clean; IO.cloud `HEALTHY` on io.cloud 0.1.143.
- **Checked on 8.x (the gate, gate0240-0243, 18:10–18:58Z, its baseline on 0.1.142; the tool
  `scratchpad/gate-tools/r143_gate.py`, git-ignored, with io-sim built on fb-build at both commits;
  66 PASS, 2 SEE, 8 FAIL, every FAIL the tool's):**
  - **Before (0.1.142):** no Rust unit on worker1, ingress1 or egress1 ever wrote the old
    soft-threshold line (whole journals), nor the motherbee's 17 in the last 7 days (its whole 2.9
    GB journal did not scan within 15 min: a FAIL of the tool's read); io-sim on the old SDK took
    1,100 probes and answered none; its log record split at a newline into a forged entry with a
    raw ESC (the tool's matcher missed the second entry: a FAIL).
  - **The Cloud catalog across the deploy (A-285):** through the door, old summaries 19 times, then
    the new ones 19 times, never back (one edge 502 while IO.cloud restarted); exactly six changed.
  - **The smoke (A-314's lesson):** `run_node AI.gate0243s@worker1` ok in 1.4 s, `RUNNING` at
    12.2 s on ai.generic 0.1.143, killed without purge, `STOPPED`; the stopped `AI.gate0233` and
    `AI.gate0237c` read `STOPPED`; `kill_node` of a core name refused.
  - **A-295:** io-sim on the new SDK held 1,024 and answered each probe past them `NOT_TAKEN`
    `node_busy`, retryable, p50 3.3 ms, in order, no `UNREACHABLE` or `LINK_BUSY`; its warnings'
    counts right; a reply, a `NOT_TAKEN` and a nameless message unanswered; the 8 MiB bound at the
    84th frame of 100 KB; *"rpc command channel full"* only in the gate's io-sim on every hive. The
    requester step (S3b) failed before it sent (its provision data missing, the tool's: 3 FAILs), so
    a `NOT_TAKEN` ending a pending request stays by its tests.
  - **A-269 (b):** the same text logged by io-sim on the new SDK: one entry of 16,383 bytes, the
    newline `\n`, the ESC `\u{1b}`, no raw control character, ending *"... (cut: 20372 bytes)"*
    (read from the journal; the tool's matchers missed it: 3 FAILs).
  - **The handbook** on the motherbee holds *"A node with no room for a message refuses it"*.
  - **The cost:** 0 usage records (no model call).
- **PROD after the gate:** all four hives on 0.1.143; snapshot `pre-rustsdk-0-1-143` on each VM,
  `pre-aisdk-0-1-142` deleted. The clean: io-sim's units, timers, builds and states gone on worker1,
  fb-build's build units and directory removed, `AI.gate0243s` purged (no history), no gate node
  listed. Kept: the tenant pruebas, `AI.pruebas@worker1` (`HEALTHY` on 0.1.143), the stopped
  `AI.gate0233` and `AI.gate0237c`.
- **Rollback:** the snapshot `pre-rustsdk-0-1-143` (all 4 VMs), or `apt install fluxbee=0.1.142` +
  0.1.142's `update_installation`: nothing one-way; the unbounded channels come back.

## 0.1.142 — The AI SDK alone: a reply too large fails alone, and a saturated AI node says so (A-294, A-290, A-325, A-339)

- **Date:** 2026-11-13 (ART) · **Previous version:** 0.1.141 · **Commit:** `bc62240f`.
- **Scope:** motherbee and the three spokes, through the installation's update. The AI SDK changed,
  so ai.generic and SY.frontdesk.gov's runner were rebuilt.
- **Why:** A-294 (one reply over the frame limit stopped the whole AI runtime and its process),
  A-290 (an AI node read `HEALTHY` while its runtime turned every turn away), A-325 (ai.generic
  answered each `VAULT_SECRET_CHANGED` with an error), A-339 (and each `NOT_TAKEN` and error answer,
  a wasted message), and A-327's first part (`tool_choice`). The SDKs are shared code: each ships
  alone ([METHOD](logbook/METHOD.md) §9), board item 30.
- **What changed (the AI SDK and its two runners):** A-327 (`c0db1afc`): `tool_choice`, `Auto` (the
  default, sending nothing) and `None`. A-325 (`a6a5fe35`): ai.generic leaves `VAULT_SECRET_CHANGED`
  unanswered, as SY.frontdesk.gov does. A-294 and A-290 (`11704ba9`, their review `5c734091`): a
  reply over the frame limit fails its message alone (its sender gets `ai_runtime_reply_too_large`,
  a control request nothing, counted in `replies_too_large`); the status carries
  `extensions.ai_runtime`, and a runtime that turned work away in the last 30 s reads `DEGRADED`,
  `ai_runtime_saturated`. A-339 (`538df4e4`, its review `bc62240f`): ai.generic and
  SY.frontdesk.gov take a `NOT_TAKEN` and a `<msg>.error` for replies, never answered, a
  `NOT_TAKEN` logged as a WARN naming who refused it and why. io-cloud-api §5.4 says what
  `list_nodes`' `health_state` is (the hive's reading, not the node's answer).
- **Build and review:** `coa/aisdk-142`, built and reviewed on 2026-11-12 with the bug push; its
  item renumbered A-335 to A-339 through its history (A-335 is the orchestrator's, given at
  0.1.139's integration), rebased onto 0.1.141's code and then onto daily `d6496cc3` (0.1.141's
  records): FINDINGS' lists and entries, `docs/reference/protocol.md` (the Rust and Go rows, each
  from its own side) and the WF spec's `NOT_TAKEN` paragraph (both sides' sentences) resolved;
  re-prefixed `[0.1.141]`; CI green on `bc62240f`; daily fast-forwarded to it.
- **The deploy:** build on fb-build 17:26:07–17:48:01Z (21.9 min), publish 21 s (the operator moved
  places meanwhile: the build's wait lost the Proxmox at 17:38Z, the build went on). The gate's
  mark at 17:51:33Z; `ops deploy 0.1.142 --snapshot pre-aisdk-0-1-142 --drop pre-gosdk-0-1-141` in
  259 s (snapshots 31.7 s, the motherbee's apt 125.7 s, its admin on the version 40.0 s, the spokes
  answering 10.7 s, the update's call 21.7 s, the hives on the target 14.6 s, health 6.0 s). On the
  target after the update's call: the motherbee 4.4 s, egress1 and ingress1 26.4 s, worker1 35.1 s.
  The update (`upd-1794592511140`) closed with every hive on the target, hash `0289af561e5676a8`.
  Health clean.
- **Checked on 8.x (the gate, gate0242, 17:20–18:07Z, its baseline on 0.1.141 before the deploy;
  `scratchpad/gate-tools/r142_gate.py`, git-ignored; 97 PASS, 1 SEE, 0 FAIL):**
  - **The baseline on 0.1.141:** AI.pruebas and SY.frontdesk.gov `HEALTHY` with no extensions;
    `VAULT_SECRET_CHANGED`, a `NOT_TAKEN`, a `.error` and an unknown verb each answered
    `unknown_system_msg`; a reply of 131,223 bytes logged `FRAME_TOO_LARGE`, the process exited and
    its unit restarted it, back 7.1 s later.
  - **The smoke (A-314's lesson):** `run_node AI.gate0242s@worker1` ok in 1.4 s, `RUNNING` at 8.3 s
    on ai.generic 0.1.142 (`DEGRADED`, no config), its status with `extensions.ai_runtime`, killed
    without purge, `STOPPED`; the stopped `AI.gate0233` and `AI.gate0237c` read `STOPPED`.
  - **A-325 and A-339:** `VAULT_SECRET_CHANGED`, a `NOT_TAKEN` and a `.error` unanswered on
    AI.pruebas and SY.frontdesk.gov, the `NOT_TAKEN`'s WARN within 3 ms, an unknown verb still
    answered.
  - **A-294:** the same reply too large failed alone: `replies_too_large` 1, the same process (no
    restart in 20 reads), the next message answered in 0.008 s.
  - **A-290:** with the provider's HTTPS held and 4 turns holding the workers, 128 queued, one more
    turn answered `ai_runtime_busy` in 0.006–0.008 s; the status `DEGRADED` `ai_runtime_saturated`
    for 30 s past the last refusal, `HEALTHY` 34 s after it with the queue still full; status reads
    under the load median 0.17 s, max 0.30 s; on both AI.pruebas and SY.frontdesk.gov.
  - **The cost:** 0 usage records of the gate (the held turns reached no provider).
  - **By its tests:** `tool_choice` (no caller in 0.1.142), a reply too large whose context alone
    is too large, the resend of an answer not taken (a proposal).
- **PROD after the gate:** all four hives on 0.1.142; snapshot `pre-aisdk-0-1-142` on each VM,
  `pre-gosdk-0-1-141` deleted. The clean: the clients stopped, no nft table or safety timer left,
  `AI.gate0242s` purged (no history), AI.pruebas `HEALTHY` and its config never written. Kept: the
  tenant pruebas, `AI.pruebas@worker1`, the stopped `AI.gate0233` and `AI.gate0237c`.
- **Rollback:** the snapshot `pre-aisdk-0-1-142` (all 4 VMs), or `apt install fluxbee=0.1.141` +
  0.1.141's `update_installation`: nothing one-way; A-294's restart comes back.

## 0.1.141 — The Go SDK alone: a message a Go node cannot hold is answered, and a fire it cannot take is sent again (A-329, A-264)

- **Date:** 2026-11-13 (ART) · **Previous version:** 0.1.140 · **Commit:** `2f1a0e1e`.
- **Scope:** motherbee and the three spokes, through the installation's update. The Go SDK changed,
  so every Go binary (SY.timer, SY.wf-rules, SY.opa.rules, wf.engine) was rebuilt; no Rust code.
- **Why:** A-329 (medium, found 2026-11-12 by 0.1.137's gate on 0.1.136): the Go SDK dropped a
  user message when its command channel (64) was full and nothing went back to the sender, so a
  burst to a WF lost messages unseen and a timer's fire behind them was lost; the operator's call of
  2026-11-12: *"Avisar al que mandó"*. With A-264 (a WF's text over the frame failed; the operator's
  call (b): a blob only past 128 KiB) and A-325's Go sibling. The SDKs are shared code: each ships
  alone ([METHOD](logbook/METHOD.md) §9), board item 30.
- **What changed (the Go SDK, SY.timer and the WF engine):** A-329 (`7218afed`, `e3f890e9`, its
  review `49bc752e`): two lanes, user and system, of 1,024 messages or 8 MiB each (the router's own
  bound for a node's link), system messages never behind user ones; a message that does not fit is
  answered `NOT_TAKEN`, reason `node_busy`, retryable, unless it is a notice or a reply; the reader
  waits for room instead of dropping a frame; the request helpers end with `RpcErrNotTaken`;
  SY.timer sends again a fire its target answers `NOT_TAKEN` retryable while it is on time, with its
  backoff, and logs it (*"not taken by"*, `timer_fire_undelivered`); a WF takes SY.timer's
  `NOT_TAKEN` for a timer request as its refusal. A-264 (`2a4d805c`, the call (b) `b42f101f`): the Go
  SDK sends a `text/v1` text as a blob (`content_ref`, the Rust SDK's layout and promote) only when
  the message would pass the frame. A-325's Go sibling (`4d8680df`): SY.timer leaves
  `VAULT_SECRET_CHANGED` unanswered. The review (`2f1a0e1e`), with A-338 recorded (a blob can reach
  a reader on another hive after its message).
- **Build and review:** `coa/gosdk-141`'s seven commits, built and reviewed on 2026-11-12 with the
  bug push, rebased onto daily `13709be7` (0.1.140's records): `docs/sy-timer.md` (one line both
  sides changed, both kept) and FINDINGS' open list and entries conflicted, resolved keeping both;
  subjects re-prefixed `[0.1.140]`; `go vet` and `gofmt` clean on the six Go modules; CI green on
  `2f1a0e1e` (5 jobs); daily fast-forwarded to it.
- **The deploy:** build on fb-build 15:41:24–15:48:17Z (6.9 min: no Rust code changed), publish in
  11 s. The gate's mark at 16:39:03Z; `ops deploy 0.1.141 --snapshot pre-gosdk-0-1-141 --drop
  pre-router-0-1-140` in 245 s (snapshots 35.5 s, the motherbee's apt 115.2 s, its admin on the
  version 36.0 s, the spokes answering 11.8 s, the update's call 24.5 s, the hives on the target
  7.5 s, health 7.8 s). On the target after the update's call: the motherbee 6.4 s, ingress1 16.3 s,
  egress1 21.0 s, worker1 26.8 s. The update (`upd-1794588154232`) closed with every hive on the
  target, hash `73204a37cb2c`; worker1 ran an old and a new Go SDK side by side 27.6 s (the WF
  relaunched first), nothing under load. Health clean.
- **Checked on 8.x (the gate, gate0240-0243, 16:18–17:14Z, its baseline on 0.1.140 before the
  deploy; `scratchpad/gate-tools/r141_gate.py`, git-ignored; 152 PASS, 19 SEE, 1 FAIL):**
  - **The smoke (A-314's lesson):** `run_node AI.gate0242s@worker1` ok in 1.6 s, `RUNNING` at 6.0 s,
    killed without purge, `STOPPED` (its ILK kept); the stopped `AI.gate0233` and `AI.gate0237c`
    read `STOPPED`. Every hive on 0.1.141 with one hash; each Go service's running binary has the
    package's SHA-256 and restarted after the mark; `WF.gate0240` on wf.engine 0.1.141, `HEALTHY`.
  - **A-329, a burst to a WF (2,000 at 100/s):** 0.1.140 created 283 and dropped 1,717 unseen;
    0.1.141 created 1,207 and answered the other 793 `NOT_TAKEN node_busy`, retryable, none
    unaccounted for, the first once about 1,024 waited, no `LINK_BUSY`; sent again at 10/s, the
    store at 2,000. Status reads under the load: p50 0.528 s, none inferred (0.1.140: p50 2.619 s,
    6 of 7 inferred); one read at 2.029 s, over the gate's 1.5 s bound (its FAIL). A timer fire
    behind the burst: taken 0.143 s after SY.timer fired it (0.1.140: never).
  - **A-329, fires a WF cannot take:** 0.1.140, 1,500 conversations with one `fire_at`: 867 still
    waiting 300 s after it (fires lost unseen). 0.1.141, 3,000 with one `fire_at`: SY.timer sent
    again the 1,943 fires the WF answered `NOT_TAKEN` (up to 4 tries), all 3,000 done within 98.2 s
    of their time, each fire taken once, 0 lost.
  - **A-264:** a WF's 140 KiB text: refused on 0.1.140; on 0.1.141 a `content_ref` blob, received in
    0.134 s, the motherbee's copy 11.7 s later; 100 and 40 KiB still inline. At the motherbee as the
    reader the blob came 11.2 s after its message: A-338's window, recorded.
  - **A-325's Go sibling:** SY.timer answered `VAULT_SECRET_CHANGED` `TIMER_UNKNOWN_VERB` on
    0.1.140; on 0.1.141 no answer, one `timer_message_ignored`.
  - **The cost:** 0 usage records of the gate (no model call).
  - **By its tests:** the reader's backpressure, a notice or a reply never answered, the WF's take
    of a timer request's `NOT_TAKEN`, a `NOT_TAKEN` that cannot be sent, a null text sent as it is.
- **PROD after the gate:** all four hives on 0.1.141; snapshot `pre-gosdk-0-1-141` on each VM,
  `pre-router-0-1-140` deleted. The clean (17:11–17:14Z, 28 PASS): the workflows gate0240, gate0241
  and gate0243 force-deleted, their timers purged and their WF nodes' ILKs with them (A-159's known
  behaviour), no version left; `AI.gate0242s` purged (no history); the gate's blobs and
  `/root/gate0240` gone; no gate0240-0243 node on any hive. Kept: the tenant pruebas,
  `AI.pruebas@worker1`, the stopped `AI.gate0233` and `AI.gate0237c`, the gate's turns.
- **Rollback:** the snapshot `pre-gosdk-0-1-141` (all 4 VMs), or `apt install fluxbee=0.1.140` +
  0.1.140's `update_installation`: nothing one-way; A-329's drops come back.

## 0.1.140 — The router alone: a node name that is not an L2 name refused at HELLO (A-269)

- **Date:** 2026-11-13 (ART) · **Previous version:** 0.1.139 · **Commit:** `28564648`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** A-269 (found 2026-11-11 by the review fixes of the router's A-253): the router took any
  node name a local node sent in its HELLO and printed it unescaped, so a name with a newline
  wrote lines of the sender's choosing into rt-gateway's journal, the stream's loss alarm that
  `ops.py health` sums among them. The router is shared code, so it ships alone
  ([METHOD](logbook/METHOD.md) §9): FINDINGS' board, item 30, the bug push's first release after
  0.1.139's binaries.
- **What changed (the router; no other binary's code):**
  - **A-269 (`2de162bc`):** `handle_node` checks the name as soon as it has its hive, before any
    line prints it and before the `RT.` check, the link, the VPN and the registration take it: a
    local part and a hive on each side of one `@`, each of ASCII letters, digits, `.`, `-` and
    `_`, at most 256 bytes in all. Any other name gets no ANNOUNCE and its connection closes,
    with *"HELLO rejected: the node name is not an L2 name"* showing it quoted, escaped and cut.
  - **Its review (`28564648`):** both local accept loops (the nodes' socket and the sibling
    routers') log a failed connection's error quoted, escaped and cut at 128 bytes, since a HELLO
    frame that does not parse was a way in too; the router's tests capture their journal through
    one global subscriber.
- **Build and review:** `coa/router-140`'s two commits, built and reviewed on 2026-11-12 with the
  bug push, rebased onto daily `1d7f6189` (0.1.139's records) with no conflict and their subjects
  re-prefixed `[0.1.139]`; CI green on `28564648` (5 jobs, 14:33Z to 14:38Z); daily fast-forwarded
  to it.
- **The deploy:** build on fb-build 14:53:16–15:12:50Z (19.6 min), publish in 16 s (10 packages
  indexed). The gate's mark at 15:13:32Z; `ops deploy 0.1.140 --snapshot pre-router-0-1-140 --drop
  pre-push-0-1-139` in 308 s (snapshots 35.3 s, the motherbee's apt 145.2 s, its admin on the
  version 49.8 s, the spokes answering 10.6 s, the update's call 28.0 s, the hives on the target
  21.0 s, health 7.0 s). On the target after the update's call: the motherbee 9.3 s, egress1 and
  ingress1 33.0 s, worker1 42.8 s; by their own records the spokes restarted their services at
  +19.1–19.9 s (egress1), +21.3–22.8 s (ingress1) and +26.5–29.0 s (worker1), and settled at
  +27.7 s, +29.8 s and +36.0 s. The update (`upd-1794583069778`) closed with every hive on the
  target, hash `fb159fd57c525a09`. Health clean; the edge's certificate `acme=on`; the web route
  `acknowledged`, upstream `ready`.
- **Checked on 8.x (the gate, gate0240, 14:33–15:21Z, its baseline on 0.1.139 before the deploy;
  the probe `scratchpad/gate-tools/gate0240_hello_probe.py` and `r140_gate.py`, git-ignored;
  50 PASS):**
  - **The baseline on 0.1.139:** no name on any router since its start, and none in any node
    list, broke the rule. On worker1 a name with a newline was announced and registered, and its
    newline opened 3 lines of the probe's marker in rt-gateway's journal; a frame naming an
    unknown variant opened 1 on each local socket; 0 refusals.
  - **The smoke (A-314's lesson, 15:18:58Z):** `run_node AI.gate0241s@worker1` ok in 3.7 s,
    `RUNNING` (`DEGRADED`, no config) after 8.7 s, killed without purge in 12.6 s, `STOPPED`; the
    stopped `AI.gate0233@worker1` reads `STOPPED`.
  - **No node refused by the deploy:** rt-gateway started once on every hive, no HELLO refused, no
    connection error; the node lists as before it (17, 10, 5 and 4 names).
  - **The 9 cases on worker1 and the motherbee:** the valid name and one of 256 bytes announced; a
    newline, 257 bytes, an empty name and two `@` refused at HELLO in 1.1 to 3.0 ms, the refusal
    showing the name escaped and the long one cut; the `RT.` rule as before; the frame variant
    refused on both sockets, its error escaped; 0 lines forged; the two announced probes
    disconnected, none left listed; health clean.
  - **The cost:** 0 usage records from 14:30Z to the clean (no model call).
- **PROD after the gate:** all four hives on 0.1.140; snapshot `pre-router-0-1-140` on each VM,
  `pre-push-0-1-139` deleted. `AI.gate0241s@worker1` purged (no history) in 1.9 s; no
  gate0240/gate0241 node on any hive; the probe left nothing on any VM (it streams). Kept: the
  tenant pruebas, `AI.pruebas@worker1`, the stopped `AI.gate0233` and `AI.gate0237c`.
- **Rollback:** the snapshot `pre-router-0-1-140` (all 4 VMs), or `apt install fluxbee=0.1.139` +
  0.1.139's `update_installation`: nothing one-way; A-269's router part comes back.

## 0.1.139 — The bug push's binaries, one branch per binary: eight branches, and the Cloud's door in order

- **Date:** 2026-11-12 (ART) · **Previous version:** 0.1.138 · **Commit:** `204ee161`.
- **Scope:** motherbee and the three spokes, through the installation's update. Times below are ART,
  as the logbook's; from 21:00 ART they fall on 2026-11-13 in UTC (22:30 ART is 01:30Z).
- **Why:** FINDINGS' board, item 30, the operator's words of 2026-11-12: *"cerraría con un empujón
  más, resolviendo todo lo que tiene que ver con nodos SY. RT. WF. AI ... y al menos resolver los
  más graves"*; IO only where a test needs it, then the IO family, applied to io.slack. From the
  day's state review (66 open items, a top 10 verified in the code) and the operator's calls on it:
  the binaries first, one branch per binary, none of them shared code
  ([METHOD](logbook/METHOD.md) §9), then each SDK alone.
- **What changed (one branch per binary; the commits as they are on daily):**
  - **SY.admin (`coa/admin-139`):** A-312 (`86dc11ea`): a runtime version with build metadata
    (`1.2.0+b1`) is refused before anything is installed, by SY.admin's publish and
    `fluxbee-publish`. A-297 (`a27745b4`): an empty or blank `?hive=` on the global reads is no
    filter; the help names the query filters. A-305 (`ddfe64f6`): `INVENTORY_UNAVAILABLE` and a
    manifest lock not taken in time answer `payload.retryable`. A-306 (`b6b14129`): a removal reads
    the version's use with no lock held, and SY.admin's lock is waited for 60 s at most
    (`RUNTIME_MANIFEST_BUSY`, retryable). A-304 (`89cd0394`, the operator's call (a)): SY.wf-rules'
    publish or removal of `wf.<x>` is refused `UNAUTHORIZED` while another hive holds a `WF.<x>`,
    connected or not. A-316 (`6c6498c2`): `vault_get` and `vault_assign` of an edge's secrets answer
    403 `RESERVED_KEY`. A-318 (`4f59d130`): a failed publish's row stays until its clean-up went
    through. A-319 (`3ac55428`): the update's background task reads 8 hives at once at most. A-328
    (`e45fb83c`): a cut executor answer keeps a refusal's `retryable`, `unanswered_hives` and
    `next`. A-315's help (`bea59036`) and A-324's note (`7c1fed3a`). Its review: `60ab8e30`.
  - **The Cloud's door, in SY.admin (`coa/edge-139`; SY.edge unchanged):** A-317 (`ee1fa6f3`, its
    review `80531483`): `publish_cloud_endpoint` records the edge in IO.cloud's config before the
    externalize mints the token, so a record that fails twice answers `CONFIG_RECORD_FAILED` with
    nothing rotated; a door that does not open puts the record back; a move closes the old edge's
    door once IO.cloud trusts the new edge; `edge_node` must be `SY.edge@<hive>`; one run at a time.
  - **The orchestrator (`coa/orch-139`):** A-296 (`ac37fbf9`): a deployments read by category gets
    only that category's snapshot row. A-299 (`2b2eed6a`): a join records the Syncthing device it
    links before the link. A-300 (`e72b5efc`): a pinned node the reconcile relaunches is listed
    `RELAUNCH_DUE` in its version's use. A-301 (`9fcf5d82`): a fresh join deletes a surviving
    identity key, or refuses `IO_ERROR`. A-308 (`c9375192`): the Cloud's `list_nodes` in a read
    target of its own. A-310 (`151ff693`): retention removes no version while a node whose config
    cannot be read may run. A-330 (`80919553`): `list_hives` leaves out a directory that is no hive
    id. A-331 (`04f4aaa0`): each join reads the box first and refuses `BOX_RUNS_ANOTHER_HIVE`,
    nothing installed. A-324's comments (`098e6c22`). Its review: `8bc3c5f3` (the fan-outs hold no
    forwarding place; the refusal starts from the address and counts the managed nodes; a device
    another hive's entry records is kept), with A-335 recorded.
  - **SY.architect (`coa/architect-139`):** A-124 (`3cfaf0e7`, the operator's call *"Mostrar una
    vez, no guardar"*): a secret an answer brings (`publish_cloud_endpoint`'s or `externalize`'s
    token, `vault_get`'s value) is shown once in the chat and kept masked in Archi's history and
    log, and a step with `executor_fill` that would get one is refused. A-320 (`5c5719de`): an open
    record of any mutation SY.admin's command log keeps closes on its outcome there. A-321
    (`f6bc13f8`): a manifest's hive ids checked when it is planned, SCMD help's `add_hive` example
    with `ssh_user`, a closed record's words. A-315's handbook (`be09a8bf`). Its review:
    `d488b25e`, with A-337, found by A-124's review.
  - **SY.frontdesk.gov (`coa/frontdesk-139`):** A-303 (`77a5fce8`, its review `9b7659b3`): an
    identity region it cannot read is read again (after 50, 200 and 500 ms), then answered
    `identity_unavailable`, which may pass, never a final `tenant_unresolved`.
  - **SY.cognition (`coa/cognition-139`):** A-332 (`8a44c199`, its review `8c3d877e`): a person's
    turn the agent got is analyzed once the agent answered or refused it, or after a grace; two new
    counters, and A-292's three in `CONFIG_GET`.
  - **SY.timer 1.7 (`coa/timer-139`):** A-326 (`5499bb17`, its review `a5aa0d86`): an index for each
    `TIMER_LIST` filter, in the list's order; a cursor the index searches; a page that reads no
    further than its frame; `idx_timers_owner` and `idx_timers_fire_at` dropped once the four are
    there; the builds best-effort, reported in the ready line; the purge's `took_ms`.
  - **The WF engine and SY.wf-rules (`coa/wf-139`):** A-333 (`6bc7d2e8`): a WF's reconcile reads its
    timer index once and makes its writes in one commit. A-302 (`39cc85c0`): a WF node names the
    wf.engine it runs (`extensions.engine`). A-307 (`a7d6bb23`, the operator's call (a)): a change
    whose turn comes with less than 20 s left of SY.admin's 75 s is refused at once, `BUSY`,
    retryable. Its review: `60485aeb`.
  - **The integration and the operator's calls (`coa/sweep-139`):** `c695490c` (the texts the
    branches built apart say the same: a door's publish run again on the HTTP API or through Archi,
    `RELAUNCH_DUE` in `get_runtime`'s help and the handbook, SY.wf-rules' delete warning after an
    `UNAUTHORIZED` purge) and `4ae68fb4`; its review's `68a292ff` (every version a purge leaves
    after an `UNAUTHORIZED` not retryable; a deploy refused at its publish moves no slot;
    SY.wf-rules waits 10 s for a publish and SY.admin 4 s for its lock on one; a door's publish
    asked while another runs refused `BUSY`, Archi waiting 240 s more for each; a cut answer keeps
    a step's secret whole); the operator's calls on 0.1.139's open points, `37ccd739` (a door that
    does not open after the vault took the new token rolls `edge_channel_secret:<ich>` back,
    `vault_rollback`; cognition's grace 5 s; SY.timer's page cache 16 MiB a connection; A-317's old
    door, A-304, A-335 and A-303 as built); and its review's `204ee161` (an edge that did not
    answer the open may serve the run's token, and the answer says so).
- **Build and review:** each branch built, reviewed adversarially once and fixed, its checks run
  locally (cargo fmt, build, its binary's tests and clippy with `-D warnings`; Go's gofmt, vet and
  tests, `-race` in a Linux container), and pushed. Integrated on `coa/sweep-139` from `d3d234d0`:
  the 41 commits copied in order, the conflicts each keeping both sides (FINDINGS, the handbook
  §7.7, io-cloud-api.md §9, sy_admin.rs's `AdminContext`), Archi's A-335 renumbered A-337; three
  reviews (fidelity, contracts, texts) gave 15 findings, two medium issues among them, all fixed in
  `68a292ff`. On the final tree: sy_admin 520 tests passed, sy_cognition 105 and sy_architect 303
  (the calls' review); at the integration, sy_edge 87, sy-frontdesk-gov 82, gov-common 11, and
  sy_orchestrator 503 with the 3 known macOS-only `flock` failures; clippy, the Go tests, the
  guards, the catalog's parity and the doc links clean. Daily fast-forwarded to `204ee161`.
- **The deploy:** build on fb-build 21:42:25–22:04:16 (21.9 min; a second `ops build 0.1.139
  --wait`, started by mistake since `--wait` starts a build, killed at once),
  `fluxbee_0.1.139_amd64.deb` 244,133,438 bytes; publish in 11 s, 10 packages indexed. The gate's
  mark at 22:30:08; `ops deploy 0.1.139 --snapshot pre-push-0-1-139 --drop pre-a278-0-1-138` in
  275 s (0.1.138's 302 s): snapshots 33.6 s (33.5), the motherbee's apt 111.3 s (141.6), its admin
  on the version 62.3 s (54.7), the spokes answering 8.8 s (9.5), the update's call 30.4 s (34.8),
  the hives on the target 13.9 s (15.0), health 6.2 s (5.9); snapshot `pre-push-0-1-139`,
  `pre-a278-0-1-138` dropped. On the target after the update's call: the motherbee 4.3 s, egress1
  33.7 s, ingress1 42.2 s, worker1 42.2 s (0.1.138's 4.4, 34.9, 39.5 and 43.9 s); by their own
  records the spokes restarted their services at +16.8–23.9 s (egress1), +19.0–28.0 s (ingress1)
  and +26.0–29.9 s (worker1), were installed at +19.5 s, +24.4 s and +29.4 s, and settled at
  +32.0 s, +34.3 s and +37.0 s. The update (`upd-1794533637082`) opened at 22:33:57.082 and closed
  done at 22:34:33.552 (36.470 s), every hive on the target. Health clean on all four since
  22:30:17 (failed, denials, srcdrops, streamlost, usagelost, usagerej and wandrops 0); the edge's
  certificate `acme=on`, no condition; the web route `acknowledged`, upstream `ready`, io.web
  running.
- **Checked on 8.x (the gate, gate0239, 21:43 on 2026-11-12 to 02:58 on 2026-11-13, its baselines
  on 0.1.138 before the deploy; its tools `scratchpad/gate-tools/r139_gate.py` and
  `scratchpad/gate-tools/r139_archi.py`, git-ignored; 423 PASS, 57 SEE and 37 FAIL in its verdicts
  file, superseded ones included; each FAIL read, none a fault of 0.1.139's changes):**
  - **The smoke (A-314's lesson, 22:34:58):** `run_node AI.gate0239s@worker1` ok in 1.1 s,
    `RUNNING` (`DEGRADED`, no config) after 10.5 s, run and killed in 18.6 s (0.1.138's 14.2 s),
    `STOPPED` with its ILK kept; the stopped `AI.gate0233@worker1` and `AI.gate0237c@worker1` read
    `STOPPED`; `kill_node SY.gate0239@motherbee` refused `INVALID_REQUEST` in 0.454 s. Then every
    hive's core on 0.1.139, health clean since the mark, SY.timer 1.7 on the motherbee and worker1.
  - **SY.admin:** A-297 (`?hive=` the global rows and `/versions?hive=` four hives, where 0.1.138
    answered the motherbee's); A-312 (0.1.0+b1 refused in 1.67 s, nothing installed); A-316 (403
    `RESERVED_KEY` in 0.004 to 0.253 s, no audit row, where 0.1.138's SY.vault answered 404); A-306
    (a publish behind a removal 200 in 0.011 s against 10.074 s; with the lock held 80 s a publish
    `RUNTIME_MANIFEST_BUSY` at 60.044 s, retryable, and a SY.wf-rules deploy 422 in 4.126 s); A-305
    (`RUNTIME_REMOVE_FAILED` retryable); A-304 (the motherbee's deploy of worker1's workflow refused
    `UNAUTHORIZED` in 1.20 s running and 1.22 s stopped, worker1's own redeploy ok in 6.5 s); A-315
    (`hives_without_runtimes` egress1 and ingress1, with their roles); each item's help.
  - **The Cloud's door (A-317):** S2 (an `edge_node` that is no edge: 400 in 0 ms by SY.admin's log)
    and S3 (a record that fails: 502 `CONFIG_RECORD_FAILED` in 0.042 s, nothing rotated). Step 44,
    the operator's call (22:51): with `SY.edge@ingress1` frozen the door did not open (400 after
    17.7 s); SY.admin rolled the vault back (version 4 and its owner kept, `VAULT_PUT` then
    `VAULT_ROLLBACK`); the edge's late open read the rolled-back secret; the Cloud's token still
    opened the door, HTTP 200. Step 44.1 (00:42 on 2026-11-13, the operator's OK): S5, on an edge
    that does not exist, rolled the vault back and put the record back; S4 showed the record before
    the token (its `set_node_config` ended 16 ms before the `VAULT_PUT`) and rotated the Cloud's
    token on the same edge: its fake record had gone to a stray key (A-346), so the move to another
    edge and its close stay by their tests.
  - **The orchestrator:** A-296 (a category's read with no snapshot row of another category); A-308
    (the Cloud's `list_nodes` 200 in 12.5 s behind a frozen worker1, `NODE_LIST_FAILED` for it,
    where 0.1.138 answered `TIMEOUT` at 30.0 s); A-310 (no version removed while a running node's
    config is broken, its unit running or in a crash loop); A-300 (`RUNTIME_IN_USE` naming a stopped
    pinned node `RELAUNCH_DUE`, in 1.29 s); A-330 (a planted registry directory left out of `GET
    /hives`). On a throwaway worker (VM 104, rerun 02:39 to 02:58 on 2026-11-13): A-299 (the device
    recorded and unlinked), A-301 (a fresh join refused `IO_ERROR` in 2.62 s with the old key
    pinned, then a new key), A-331 (`BOX_RUNS_ANOTHER_HIVE` in 29 s, where 0.1.137 timed out after
    191 s, and its three other boxes); A-331 (c) and A-299's `kept_for_other_hive` met A-347.
  - **Archi:** A-124 (a vault value shown once, kept masked in the session and out of SY.admin's
    journal, one `executor_review` call; a step with `executor_fill` that would get a secret
    refused in 491 and 548 ms); A-320 (a timed-out `add_route` closed on SY.admin's command log, its
    identical request answered in 0.584 s); A-321 (SCMD help's `add_hive` with `ssh_user`); A-315
    (the handbook holds each new text once).
  - **SY.frontdesk.gov (A-303):** an unreadable identity region answered `identity_unavailable` in
    764 to 806 ms, where 0.1.138 answered a final `tenant_unresolved`; 590 of 590 probes
    `invalid_request` under identity rewrites (0.1.138: 28 of 596 `tenant_unresolved`).
  - **SY.cognition (A-332):** a turn refused busy cost no model call (0.1.138's was under way in
    0.213 s); the agent's answer ended the wait (the call at 0.416 s), and the 5 s grace ran out at
    5.027 s.
  - **SY.timer 1.7 (A-326):** its first start built the four list indexes and dropped two (876 ms on
    worker1, Started to ready 4.834 s); the walks' page medians 0.090 to 0.106 s against 0.106 to
    0.129 s; a schedule's median round trip 23 ms against 53 ms; sy-timer's resident memory on
    worker1 24,028 kB against 19,764 kB (the 16 MiB cache).
  - **The WF (A-302, A-333, A-307):** each WF node's status names wf.engine 0.1.139; a restart with
    3,000 pending timers reconciled in 0.042 s (4.214 s on 0.1.138), its loop at 1.209 s (6.653 s),
    and 300 timers SY.timer lacked in 0.263 s (7.810 s); with 14 changes queued behind a frozen
    Syncthing, 6 answered `BUSY` within SY.admin's 75 s and 11 were refused in all, none of them
    changing the store.
  - **The cost:** 9 usage records from 21:42 to 02:58, all expected: SY.admin's one
    `executor_review` (the rerun's P3), SY.cognition@worker1's 8 `abandoned` with no tokens (the cut
    tagger), none of AI.pruebas or the frontdesk, none of a gate node or a WF conversation.
  - **Found:** A-340 to A-347 (FINDINGS): A-343 (medium: a hung Syncthing freezes its hive's
    orchestrator about 10 s of every 15) and A-346 (medium: `set_node_config`'s help describes a
    body its route does not take), the rest low. With A-346, a hazard on 8.x, fixed: S4's stray
    `config` key in IO.cloud's config.json, which IO.cloud would have taken as its whole config at
    its next start (removed at about 02:44 on 2026-11-13; IO.cloud never restarted).
- **PROD after the gate:** all four hives on 0.1.139; snapshot `pre-push-0-1-139` on each VM,
  `pre-a278-0-1-138` deleted. The clean (03:00:24 to 03:07:47 on 2026-11-13, `r139-clean.log`;
  42 PASS, 4 FAIL and 4 SEE): every safety unit's change undone and checked, no gate0239 or g39
  timer and no gate0239 nft table on any hive, SY.cognition@worker1's provider errors at 5, and 5
  again 10 s later. The workflows force-deleted, `packages_left` [] each, with SY.timer's purges
  (A-326): gate0239o1 4,430 timers in 1,194 ms (the delete 5.67 s), gate0239o2 none (4.35 s),
  gate0239 3,900 (its 3,000 pending and `wf-missing`'s cancelled rows) in 434 ms (4.38 s), gate0239w
  none on worker1 (2.83 s) and on the motherbee (3.83 s); SY.timer holds none of their timers, of
  any status, and every other owner's pending count is what it was before the gate.
  `AI.gate0239s`, `AI.gate0239r`, `AI.gate0239rc` and `AI.gate0239rm`, free of history, purged,
  instance and ILK; `AI.gate0239ca` and `AI.gate0239cu` removed, their ILKs kept (cognition holds
  their turns). The 4 FAILs: status reads right after a delete or a purge that still found
  `WF.gate0239`, `WF.gate0239w`, `AI.gate0239rc` and `AI.gate0239rm`; each read `NODE_NOT_FOUND` at
  the clean's final check and again at about 03:10: the status route's lag after a node goes
  (A-341), nothing left. Every version of `ai.gate0239a`, `b`, `m` and `r` removed, and 74 s later
  no `ai.gate0239*` or `wf.gate0239*` in the motherbee's dist or worker1's copy; the frontdesk's
  thread-state store names no probe person and no `thread:gate0239`; probe person b marked and
  purged (no history), a left marked with its ILK (2,410 turns in SY.storage); no gate0239 key in
  the motherbee's keys directory, `GET /hives` names egress1, ingress1, motherbee and worker1 only,
  no gate0239 node runs and no gate node's instance is left; health clean since the gate's start.
  Archi's 13 gate sessions deleted by id, `/root/gate0239/archi` gone. Kept by rule: the tenant
  pruebas, its people, `AI.pruebas@worker1`, the stopped `AI.gate0233` and `AI.gate0237c`; the
  gate's turns in SY.storage and cognition's threads; the ILKs with history (probe person a,
  `AI.gate0239ca`, `AI.gate0239cu`); the timer probe's 400 cancelled rows until SY.timer's GC at
  7 days; Lance's deleted rows until its compaction. IO.cloud's config clean since the fix (about
  02:44), the Cloud's door on `SY.edge@ingress1` with the token of 00:42, which the operator gave
  the Cloud team. Pending: the 0.1.137 gate's `drift` read at +24 h (about 08:00 on 2026-11-13) for
  A-283.
- **Rollback:** the snapshot `pre-push-0-1-139` (all 4 VMs), or `apt install fluxbee=0.1.138` +
  0.1.138's `update_installation`: nothing one-way; SY.timer 1.6's start builds `idx_timers_owner`
  and `idx_timers_fire_at` again and leaves the four new ones; the push's items come back.

## 0.1.138 — The SDKs and the WF alone: a WF reconciles all its pending timers, past the first 1000 (A-278)

- **Date:** 2026-11-12 (ART) · **Previous version:** 0.1.137 · **Commit:** `38ecd878`.
- **Scope:** motherbee and the three spokes, through the installation's update. The Rust SDK
  changed, so the build recompiled most binaries.
- **Why:** A-278 (found 2026-11-11 by A-266's builder and review): a WF's reconcile listed at most
  1000 of its pending timers, so each index timer past the 1000th looked missing from SY.timer: it
  was marked refused and sent again, SY.timer answered `already_existed`, and the node ran
  `DEGRADED` meanwhile, about a minute at 3,000 timers and five at 10,000, at every reconcile. The
  SDKs are shared code, so it ships alone ([METHOD](logbook/METHOD.md) §9), after 0.1.137, as the
  operator set it on 2026-11-11 (FINDINGS' board, item 24).
- **What changed (the Go SDK, the Rust SDK and the WF engine; no SY.timer change):**
  - **A-278 (`5acf764b`):** the Go SDK's `ListPage` is one `TIMER_LIST`, a page as SY.timer
    answers it, with its `NextCursor`, and `ListFilter.Cursor` is where a list starts; the Rust
    SDK's `list` hands back SY.timer's `next_cursor` when it stops at its limit with timers
    following (it dropped it), and `list_page` is one page; both SDKs keep their signatures. The
    WF's reconcile (`listTimers`, `node/recover.go`) reads every page, 1000 at the most a page
    (about 210 to 240 of a WF's timers fit one), each from the cursor the page before gave, until
    a page gives none; it stops before the end, logging why, at 200 pages, at a page of no timer
    that gives a cursor, at a cursor given again, or at a page of 1000 that gives none (SY.timer
    before 1.6). An index timer from the last one listed on is never taken as missing;
    *"reconciliation may be truncated"* is gone, and the listing logs its pages and its time.
  - **Its review (`38ecd878`):** when the list stops before its end, an index timer past its time
    and past the last one listed is fired now and the one SY.timer may hold cancelled, since no
    reconcile comes before the node's next start; the listing counts each timer once, and a
    reconcile of a list cut short says so, not *"complete"*; the texts give the 2 s margin as
    SY.timer's usual lateness and count the pages by the names' and keys' lengths. With it,
    FINDINGS A-326 (low, SY.timer's own release): each `TIMER_LIST` page reads every pending timer
    of the hive.
- **Build and review:** `coa/a278`'s two commits, A-278 (`86765837`) and its review's fix
  (`711cda24`, from three reviews: the paging, the SDKs' compatibility, operations), CI green on
  `711cda24` at 09:06Z (4 jobs). Rebased onto daily `8204b6c3` (0.1.137's records) with the
  subjects re-prefixed `[0.1.137]` (`5acf764b`, `38ecd878`); FINDINGS conflicted twice: A-278's
  open-list line, whose shipped neighbours the records had removed (the branch's line kept alone),
  and A-326's line and entry (placed between A-325's and A-327's, newest first). Daily
  fast-forwarded to `38ecd878`, its CI green at 12:54:55Z (4 jobs); the branch and its worktree
  deleted.
- **The deploy:** build on fb-build 12:55:15–13:22:43Z (27.5 min: the Rust SDK changed, so most
  binaries recompiled), publish in 12 s, `ops deploy 0.1.138` from about 13:23Z, after the gate's
  mark, in 302 s (snapshots 33.5 s, the motherbee's apt 141.6 s, its admin on the version 54.7 s,
  the spokes answering 9.5 s, the update's call 34.8 s, the hives on the target 15.0 s, health
  5.9 s); snapshot `pre-a278-0-1-138`, `pre-sweep-0-1-137` dropped. On the target after the
  update's call: the motherbee 4.4 s, egress1 34.9 s, ingress1 39.5 s, worker1 43.9 s; by their
  own records the spokes restarted their services at +15.9–20.7 s (egress1), +22.5–28.9 s
  (ingress1) and +32.7–34.3 s (worker1), were installed at +18.6 s, +25.9 s and +34.1 s, and
  settled at +28.1 s, +36.4 s and +41.6 s. The update (`upd-1794490052037`) closed with every hive
  on the target. Health clean. The web line read `route=no_answer upstream=unknown` right after
  it, with io.web relaunching on the new SDK; the timeline has SY.admin's push of the web routes
  failing, transport unreachable, at about 13:27:54Z, while ingress1's router and SY.edge restarted
  (about 13:27:53–13:27:56Z); `acknowledged`, `ready` at 13:29Z.
- **Checked on 8.x (the gate, gate0238, 12:36–13:32Z, its baseline on 0.1.137 before the deploy;
  its tool `scratchpad/gate-tools/r138_gate.py`, git-ignored; 72 PASS, 6 SEE and 1 FAIL, the
  reconcile's time against a bound set from the builder's Mac numbers: A-333):**
  - **The baseline on 0.1.137 (12:36–12:44Z):** `WF.gate0238@worker1` (tenant pruebas),
    conversations at 5 a second, each scheduling 10 timer keys (T0, the restart's answer on the
    motherbee's clock; T0w, the node's start in worker1's journal). At 1,500 pending timers a
    restart took the 500 past the 1000th as missing and sent them again (SY.timer answered
    `already_existed`), `DEGRADED` until T0+24.1 s. At 3,000 (150 more conversations): 2,000
    taken as missing, 2,030 sent again, `DEGRADED` 72 polls, from T0+17.4 s to T0+93.5 s,
    `HEALTHY` at T0+94.5 s, the receive loop at T0w+18.2 s. SY.timer's digest of the WF's timers
    unchanged by each restart.
  - **The smoke (A-314's lesson, 13:28Z):** `run_node AI.gate0238s@worker1` ok in 3.0 s,
    `RUNNING` (`DEGRADED`, no config) after 5.7 s, killed: 14.2 s in all (0.1.137's 10.8 s); the
    stopped `AI.gate0233@worker1` and `AI.gate0237c@worker1` read `STOPPED`.
  - **The deploy's relaunch (13:29Z):** every hive on 0.1.138 (hash `fcc08f177e9f`), health clean
    since the deploy's start; the WF unit's ExecStart names wf.engine 0.1.138 (A-302); the
    relaunch listed the 3,000 pending timers in 13 pages in 3.312 s and logged its reconcile
    complete once, with no old engine's or cut list's line, the reconcile 4.372 s; `HEALTHY`; the
    store (3,000 timers, 0 refused, 300 running) and SY.timer's digest as before the deploy.
  - **A restart on 0.1.138, the hive at rest (13:30Z), beside the baseline at 3,000:** the listing
    3,000 in 13 pages in 0.931 s (1000, truncated); none taken as missing, sent again or cancelled
    (2,000 missing, 2,030 sent again); `DEGRADED` polls 0 (72); `HEALTHY` at T0+3.670 s
    (94.453 s); the receive loop at T0w+4.967 s (18.205 s); the reconcile 3.558 s (16.727 s); the
    store and SY.timer's digest unchanged. The one FAIL: the reconcile's 3.558 s against the
    gate's 1 s bound: A-333.
  - **Not provoked on 8.x, so by its tests:** a list that stops before its end (the review's fire
    of a timer past its time and its cancel, the 200-page bound, a page of no timer that gives a
    cursor, a cursor given again, an SY.timer before 1.6), and the Go SDK's `List` and the Rust
    SDK's `list` and `list_page` (no caller on 8.x).
  - **The cost:** no usage record in the gate's window (a WF's timers make no model call).
  - **Found:** A-333 [WF], low: a WF's reconcile of 3,000 pending timers takes 3.6 s on worker1,
    and its receive loop starts after it. A-326's live data: the clean-up's walk of the WF's
    timers of any status took 13 pages in 8.79 s, its slowest page 7.204 s, where the pending
    pages took 0.14 to 0.21 s. A-302 seen live: the gate read the WF's engine in its unit's
    ExecStart. In the deploy's timeline, A-334: worker1's Syncthing failed to delete some
    directories of its receive-only dist mirror; read on 8.x after the gate: a later pass deleted
    them, the mirror matches the motherbee's (closed, no fault).
- **PROD after the gate:** all four hives on 0.1.138; snapshot `pre-a278-0-1-138` on each VM. The
  workflow `gate0238` deleted with force (its 3,000 timers purged in SY.timer; its WF node's ILK
  purged with it, A-159's known behaviour) and its version gone on both hives; `AI.gate0238s`
  purged (no history); `/root/gate0238` gone on worker1. Kept: the tenant pruebas, its people,
  AI.pruebas, and the gate's 300 turns in SY.storage. Pending: the 0.1.137 gate's `drift` read at
  +24 h (2026-11-13, about 11:00Z) for A-283.
- **Rollback:** the snapshot `pre-a278-0-1-138` (all 4 VMs), or `apt install fluxbee=0.1.137` +
  0.1.137's `update_installation`: nothing one-way; A-278 comes back.

## 0.1.137 — The sweep's binaries, one branch per binary, and Archi telling what a confirmed plan did

- **Date:** 2026-11-12 (ART) · **Previous version:** 0.1.136 · **Commit:** `55fbdd85`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** the sweep's binaries, as the operator set them on 2026-11-11 (FINDINGS' board, item 24):
  the items decided that day, one branch per binary, none of them shared code
  ([METHOD](logbook/METHOD.md) §9). Built and reviewed for 0.1.136; A-314's hotfix took 0.1.134, so
  the router is 0.1.135, the AI SDK 0.1.136 and the sweep's binaries 0.1.137. With them, on
  SY.architect, A-322 (the operator's call of 2026-11-12: after a plan the operator confirmed ran,
  Archi's model tells what each step answered) and A-323's texts.
- **What changed (one branch per binary; the commits as they are on daily):**
  - **SY.admin (`coa/admin-136`):** A-243 (`15391283`, its review `9e7e956f`): over the mesh an
    `IO.*` or `WF.*` node takes down a page it published, as an `AI.*` node does, and only its own
    (the router-stamped caller, the page's tenant). A-263 (`bb37ce46`): the installation update's
    background task reads every hive at once, each read under its own bound as before (10 s in a
    restart, 50 s outside it). A-273 (`27b94c5a`, `9a9334bd`): `publish_cloud_endpoint` tries a
    failed record of the edge in IO.cloud's config once more at once; when it fails again its 502
    `CONFIG_RECORD_FAILED` says what is left (the door open with a token nobody received, the
    previous token working for up to 10 minutes) and what to do, never through Archi. A-280
    (`34c85e03`, `e29a03e0`): a publish that fails once IO.blob curated answers at once and lets
    the publication lock go; its clean-up runs after the answer, in a task of its own, and ends
    with one line, *"a failed publish's clean-up ended"*. The help Archi reads: `get_hive`,
    `add_hive` and `remove_hive` name `INVALID_HIVE_ID` and the rule (A-311, `e1fbbd8e`);
    `kill_node`, `remove_node_instance`, `teardown_node`, `get_node_config` and `set_node_config`
    give `AI.sales@motherbee` as their example, and the first three say that a core node's name is
    refused `INVALID_REQUEST` (A-314's leftover, `3507f09a`).
  - **The orchestrator (`coa/orch-136`):** A-282 (`46f51bc7`, `0fd06638`, `5e739962`, `07fae956`):
    a replaced-binary check that `systemctl show` gives no answer is asked again, up to 3 times
    250 ms apart; at boot one still unanswered is restarted only when the same boot found a service
    on a replaced binary, recorded in `core.last_update`; any other start restarts none. A-283
    (`f60acf55`, `80170089`, `230a9481`, `9330642a`): the Syncthing check stops at the first folder
    that gives no answer; 12 such ticks warn and open a `syncthing` drift alert, and 5 min with no
    answer restart Syncthing, at most once an hour; a refused or timed-out connect to its API port
    counts as no answer (*API port refused*); a setup the boot or a config change could not finish
    is owed and runs at the first tick whose port answers; the unit gains `TimeoutStopSec=30`, so
    each hive's first 0.1.137 start restarts Syncthing once. A-311 (`fe771593`, `94cd183d`,
    `1e2491d2`): `get_hive` refuses a hive id that is not one (`INVALID_HIVE_ID`, the rule in
    SY.admin's and SY.identity's words) and reads nothing, and the registry's readers skip a
    directory whose name is not a hive id.
  - **SY.identity (`coa/identity-136`):** A-277 (`b2e25c48`, `607aecd8`): the handshake refuses a
    hive the hive registry does not list, before it looks for the key, with the same
    *"authentication failed"*; a removed hive's open subscription and publish stream end within a
    10 s recheck, so a removed hive whose key survived reads nothing more.
  - **The WF, wf.engine and SY.wf-rules (`coa/wf-136`):** A-284 (`e279c396`, `c7ad15b0`):
    SY.wf-rules counts a WF node's running instances with a count-only `WF_LIST_INSTANCES` (a
    `COUNT(*)` with the list's filters, no rows), where the whole list passed the frame past about
    350 instances.
  - **SY.cognition (`coa/cognition-136`):** A-292 (`18a1f650`, `2a3e8bf5`): a turn its agent
    refused without running it (`ai_runtime_busy`) is dropped from its communication and never
    analyzed, so no package shows it said and unanswered, and the same text sent again is one turn.
  - **IO.cloud (`coa/iocloud-136`):** A-293 (`f2c7db86`, `3472538c`, `288cb888`): a frontdesk error
    marked retryable answers `FRONTDESK_UNAVAILABLE`, where every error was `FRONTDESK_REJECTED`; a
    `subject` without a `display_name`, or with a field of another type, is refused
    `INVALID_REQUEST` naming the field before anything is created; each Cloud request's
    `request_id` is logged.
  - **SY.architect (`coa/architect-136`; A-322 and A-323 on `coa/architect-137`):** A-286 and A-287
    (`4302757b`, `4b8841cf`): an SCMD keeps a `+` in its query, as SY.admin's routes do, and
    decodes each path segment once, Archi's own two paths too. A-298 (`9cc20ca0`, `70600804`,
    `cbef4df1`): a publish that makes its version current sends `publish_runtime_package` and
    nothing after it, where it killed and purged every motherbee node of that runtime and ran it
    again; the answer's `next` says what follows. A-311's Archi side (`a4e358d0`, `474de9e2`): an
    open `add_hive` record closes when `get_hive` refuses its hive id `INVALID_HIVE_ID`. A-322
    (`6827b1e1`, its review `55fbdd85`): once a plan the operator confirmed ran, Archi's model gets
    one turn, with no tool, 90 s at most, recorded with the usage stage `execution_report`, given
    an allowlist of each step's fields and never its answer copied (no token, link, key or vault
    value), and tells the operator what each step did; when the turn fails, the fixed line with
    each step's code and detail under it; a canceled plan answers *"Plan discarded."*. Left out, as
    sy-architect.md says: the pipeline's `CONFIRM 2` and a plan pasted or sent to `POST
    /api/executor/plan`. A-323 (`688d2d5a`): Archi's handbook says a core node is never stopped,
    started, restarted or removed through Archi, and that its hive's orchestrator starts a core
    service that is not running within 5 s.
  - **The integration's review (`7423878d`, on daily `6fbe98ab`):** the orchestrator's list for
    Fluxbee Cloud's `list_nodes` and `/versions`, and every SY.admin read of the hive registry,
    take only the registry's hives; io-cloud-api §7's steps after a `CONFIG_RECORD_FAILED`; the AI
    SDK's handoff texts name IO.cloud 0.1.137's `FRONTDESK_UNAVAILABLE` (a comment and the README,
    no code); Archi's handbook and `remove_hive`'s help name A-277's surviving key. And the texts
    that named 0.1.136 as these items' release name 0.1.137 (`eaf37b30`); the host posture spec's
    A-48 gate, which expects sy-identity's *"no key for hive"* for a removed hive, names 0.1.137's
    *"is not in the hive registry"* beside it (A-277, `db5e82df`).
- **Build and review:** the seven branches, each with its review round and its fixes, integrated on
  `coa/sweep-137`: 40 commits on `ba2addb2`. Its three reviews (the integration, the contracts, the
  texts) found nothing high; the medium (io-cloud-api §7's steps after a `CONFIG_RECORD_FAILED`)
  and the lows were fixed in `7423878d`, CI green at 07:23Z (4 jobs). Rebased onto daily `03dce7c8`
  as `6fbe98ab`: only `docs/io-cloud-api.md` §9 conflicted, the branch's 0.1.137 entry ("not
  deployed yet") kept above daily's 0.1.136; daily fast-forwarded to `6fbe98ab` at 07:23Z, its CI
  green at 07:27Z (5 jobs). A warm-up build of `6fbe98ab` on fb-build, 07:24:17–07:47:17Z
  (23.0 min), not published. A-322 and A-323, built on `coa/sweep-137` as `coa/architect-137`
  (`713a0f6e`, `6839501f`), reviewed with two lenses and fixed (`c761fcb1`), rebased onto
  `6fbe98ab` with the same patch ids (`6827b1e1`, `688d2d5a`, `55fbdd85`); their review found A-327
  and A-328 (low) and A-124 unchanged. CI green on `coa/architect-137` at 09:05Z (3 jobs) and on
  daily `55fbdd85` at 09:10Z (3 jobs; go-tests and admin-catalog not triggered).
- **The deploy:** build on fb-build 09:05:40–09:16:58Z (11.3 min, incremental after the warm-up),
  publish in 15 s (09:17:57Z), `ops deploy 0.1.137` from 09:44:33Z in 312 s (snapshots 29.9 s, the
  motherbee's apt 158.0 s, its admin on the version 53.5 s, the spokes answering 8.4 s, the
  update's call 22.6 s, the hives on the target 26.6 s, health 5.3 s); snapshot
  `pre-sweep-0-1-137`, `pre-aisdk-0-1-136` dropped. On the target after the update's call: egress1
  35.3 s, ingress1 39.5 s, worker1 48.0 s, the motherbee 4.1 s; by their own records the spokes
  restarted their services at +12.7–14.0 s (egress1), +14.7–17.4 s (ingress1) and +21.7–27.6 s
  (worker1), and settled at +32.6 s, +35.2 s and +41.9 s. The update closed with every hive on the
  target at 09:49:39Z. The motherbee's package boot took 24.707 s (0.1.136's 17.168 s): it also
  restarted Syncthing once for its changed unit (A-283's `TimeoutStopSec=30`), as each spoke did
  after its orchestrator's restart. Health clean, `wandrops=0` on every hive.
- **Checked on 8.x (the gate, gate0237, 09:35–11:08Z, against a baseline on 0.1.136 the same
  morning; its tools `scratchpad/gate-tools/r137_gate.py` and
  `scratchpad/gate-tools/r137_archi_nl.py`, git-ignored; 237 PASS, 28 SEE and 18 FAIL, each FAIL
  read in the logbook, no regression found among them: 13 the gate tool's, one on 0.1.136 (A-329),
  one the step's 1.0 s bound (a count in 1.039 s), two from A-331 and one from A-332, a gap A-292's
  fix left):**
  - **The smoke (A-314's lesson):** `run_node AI.gate0237s@worker1` launched (ok in 2.7 s,
    `RUNNING` 2.8 s later) and killed in 10.8 s; the stopped `AI.gate0233@worker1` reads `STOPPED`;
    `kill_node SY.gate0237@motherbee` refused `INVALID_REQUEST` in 1.061 s.
  - **A-284 (the WF):** `WF.gate0237w@worker1` with 1000 running conversations. On 0.1.136 its
    count failed `INTERNAL_ERROR` (the list 338,309 bytes, past the frame), a delete without force
    was refused `INSTANCES_UNKNOWN`, and Archi could not tell (*"at least 200"*). Across the deploy
    (`get_status` every 3 s) every answer was one of the five kinds allowed (`internal_error` 28,
    `transport` 43, `relaunch` 3, `ok_1000` 3); the engine moved 41.6 s before SY.wf-rules and
    recovered its 1000 instances 1.76 s after its relaunch, and a delete without force in that
    window was refused `INSTANCES_UNKNOWN`. On 0.1.137 the count answered 1000 in 0.50–1.04 s
    (seven reads), `list_workflows` 1000, a page of 200 newest first, a delete without force
    `INSTANCES_ACTIVE` (*"still has 1000"*); Archi named 1000 (12.9 s); the forced delete took
    3.0 s.
  - **A-277 (SY.identity):** at the deploy no refusal and no session closed, and worker1's replica
    synced again with the motherbee's metrics (`tenant_count` 3, `ilk_count` 84, `ich_count` 6,
    `deleted_ilk_count` 51). A throwaway worker on VM 104 joined as `gate0237i` (773 s) and was
    removed with its box cut off: its key deleted, its 132 reconnects refused *"not in the hive
    registry"* (about one a second, then two), its 6 system ILKs retired. As `gate0237j` on a fresh
    VM (829 s), removed with its key pinned (`identity_key_cleanup` `delete_failed`, so
    `identity_restart` `not_needed`: sy-identity not restarted): A-277's recheck closed its
    sessions, the last 7.7 s after the answer, and its 74 reconnects were refused with the key file
    still there; worker1's sessions unchanged.
  - **A-282 and A-283 (the orchestrator):** the motherbee's package boot restarted the 10 services
    the package replaced, none unanswered, and no core process ran a deleted binary on any hive; an
    orchestrator restart on worker1 restarted no core service, and a vendor update with nothing new
    restarted nothing; a `systemctl show` with no answer, A-282's own case, was not provoked: by
    its tests. Every hive's Syncthing has `TimeoutStopUSec=30s`. worker1's Syncthing frozen: the
    warning at the 12th tick (+179 s), the restart at +329 s (315 s unanswered), the API answering
    2.2 s after it; frozen again within the hour, across an orchestrator restart: the warning
    again, no second restart. Its API port refused: at a boot the warning named *"API port
    refused"* and the owed setup ran 4.6 s after the rule went, no restart; lasting, on egress1,
    the restart at 304 s unanswered, once. An nft drop made the connect time out, never `EPERM`,
    and counted as the port's refusal: the `EPERM` path is covered by its unit tests only.
  - **A-311 (the orchestrator, SY.admin and Archi):** `GET /hives/a.b` 400 `INVALID_HIVE_ID` with
    the rule in 0.895 s, an unknown hive 404 in 0.009 s, `DELETE` and `POST` 400 in 8 ms, the
    registry unchanged; through Archi `a.b` and `..%2Fx` refused the same, and a timed-out
    `add_hive` closed on it, never `OPERATION_ALREADY_TRACKED`. A directory `gate0237.bak` planted
    in the registry was no hive to the runtime-use read, `/versions` and the Cloud's `list_nodes`;
    `list_hives` still lists it (A-330).
  - **SY.admin (A-263, A-243, A-280, A-273):** the update's marks 2.9–4.4 s after each spoke's own
    settle, 9.7 s apart (the spokes' own settles 9.3 s); an IO node took its own page down in
    0.232 s (its link 404 after) and an IO and a WF node were refused another's (`UNAUTHORIZED`);
    with `SY.edge@ingress1` frozen 88 s a publish answered `EDGE_PUBLISH_FAILED` in 76.6 s with no
    ledger row, the reads right after it at once (0.079 s, 0.003 s), its clean-up's line 0.028 s
    after the answer; `publish_cloud_endpoint`'s help names A-273's steps (its failure not
    provoked: by its tests).
  - **A-292 (SY.cognition):** a person's turn the agent refused busy was counted 0.037–0.255 s
    after the busy answer, dropped and never analyzed, and the next package showed its text once;
    with AI.pruebas' real runtime the text sent again was answered in 4.3 s. A tagger call already
    in flight on a refused first turn completed: A-332.
  - **A-293 (IO.cloud, through its public door with the Cloud's token):** a `phone` that is a
    number and a missing `display_name` refused `INVALID_REQUEST`, nothing created; a registration
    ok in 1.42 s, again `existing` in 0.50 s; with the frontdesk stopped `FRONTDESK_UNAVAILABLE` in
    0.79 s, as 0.1.136 answered a frontdesk it could not reach, and the retry ok once it was back;
    the `request_id` on 9 of 9 request lines. A retryable frontdesk error, the item's own change,
    was not provoked (no frontdesk sends one): by its tests.
  - **Archi (A-286, A-287, A-298, A-322, A-323):** through SCMD `+01:00` read as `%2B01:00` (5
    records), `AI.pruebas%40worker1` as the `@` form, `config%2Dget` as `config-get`; a publish of
    1.0.1 with promote moved the two running nodes on `current` in place (ILK, `launched_by` and
    config kept) and left a pinned and a stopped node alone, Archi sending only
    `publish_runtime_package`. After each of three CONFIRMs one model call told what each step
    answered (a refusal's code, the hive not read and that asking again may pass; a delete's
    versions left and why), 9.4–14.2 s and 60,514–61,938 tokens a run, with no link or token in its
    words; asked to stop `SY.orchestrator@worker1`, Archi staged nothing and said why (7.3 s).
    A-322's fallback to the fixed line and a canceled plan were not run: by their tests.
  - **The cost:** 55 usage records, all the gate's: SY.architect 28, SY.admin's executor 8,
    SY.cognition 17, AI.pruebas 2, the frontdesk none.
  - **Found:** by the gate, A-329 (medium, on 0.1.136: the Go SDK drops a burst's messages when its
    command channel is full, 344 of 1000 at 50 a second), A-330, A-331 and A-332 (low), and the
    lab's template 9000, stale (B-18); by A-322's review, A-327 and A-328 (low).
- **PROD after the gate:** all four hives on 0.1.137; snapshot `pre-sweep-0-1-137` on each VM. The
  gate's pages taken down and their files removed; the workflow `gate0237w` deleted with force at
  its step (its WF node's ILK purged with it, A-159's known behaviour) and `gate0237u` deleted;
  `AI.gate0237s` torn down (no history); `AI.gate0237c` and `IO.gate0237u` kept stopped with their
  ILKs (they made history); Archi's 3 sessions deleted by id; the runtimes `ai.gate0237p`,
  `wf.gate0237w`, `wf.gate0237u` and `wf.gate0237a` gone on both hives; VM 104 destroyed. One
  person stays in the tenant pruebas (A-293's registration). Health clean since 09:44Z,
  `wandrops=0`. Pending: the gate's `drift` read at +24 h (2026-11-13, about 11:00Z), A-283's check
  that no hive opened a Syncthing drift row outside the gate's steps. The Cloud team's page (outside
  the repo) says 0.1.137 is live since its Version 4 (2026-11-12).
- **Rollback:** the snapshot `pre-sweep-0-1-137` (all 4 VMs), or `apt install fluxbee=0.1.136` +
  0.1.136's `update_installation`: nothing one-way; the sweep's items come back, A-298's redeploy
  among them.

## 0.1.136 — The AI SDK alone: status, config and the handoff beside the LLM turns, and a busy answer past the queue (A-257)

- **Date:** 2026-11-12 (ART) · **Previous version:** 0.1.135 · **Commit:** `ba2addb2`.
- **Scope:** motherbee and the three spokes, through the installation's update. The AI SDK's
  runtime runs in ai.generic and SY.frontdesk.gov.
- **Why:** A-257 (found 2026-11-10 by A-223's triage and io.api's builder): with its 4 workers on
  LLM turns the AI runtime's dispatch loop took no message from its queue, so the frontdesk's
  handoff waited behind them past io.api's 10 s, and a status, help or config request to any AI
  node on the runtime waited in the same queue. The sweep's end, as the operator set it on
  2026-11-11 (FINDINGS' board, item 24); the AI SDK is shared code and ships alone
  ([METHOD](logbook/METHOD.md) §9). Built and reviewed for the planned 0.1.135; 0.1.134 went to
  the orchestrator's hotfix (A-314) and 0.1.135 to the router, so the AI SDK is 0.1.136.
- **What changed (`crates/fluxbee_ai_sdk/`, with the texts that describe it):**
  - **A-257 (`b694af08`):** the runtime's dispatch loop never waits for a worker. What the AI nodes
    answer without their model (any `system` or `admin` message, which ai.generic and the frontdesk
    take to their control plane, and a frontdesk handoff from an IO node) starts as it is read, on
    a direct lane of up to 64 places (`direct_capacity`); one more is dropped, neither run nor
    answered. Every other message is an LLM turn: it takes a free worker or waits in the order it
    came, up to 128 (`queue_capacity`), at most 4 at once (`worker_pool_size`); the next one is
    answered `ai_runtime_busy` (`retryable`: it never ran) and never run. A tap copy takes no
    place. The metrics line counts `turns_queued`, `turns_waiting`, `turns_refused` and
    `direct_dropped`, and a WARN line names a refusal. With a free worker every message runs as it
    comes, as before.
  - **Its review (`bb607205`):** a handoff runs on the direct lane only in the shape the frontdesk
    parses (gov-common's `FrontdeskHandoffPayload`); one it cannot parse is a turn, since the
    frontdesk calls its model for it. The direct lane has its own deadline, 30 s
    (`direct_handler_timeout`), and its user messages, the handoffs and the busy answers, take at
    most 8 of its 64 places (`direct_user_capacity`), system and admin messages any; a busy answer
    with no place is not sent and is counted (`busy_answers_dropped`). After a fatal end (a reply
    too large, a panic) no waiting turn starts. The busy answer's trace act is `busy`; the
    refusals' and the router notices' WARN lines come once, then at most once every 10 s with how
    many since. `tests/frontdesk_handoff_contract.rs` holds the runtime's copy of the handoff's
    shape to gov-common's.
  - **The review of `coa/aisdk-136` (`ba2addb2`, texts only):** Archi's handbook and SY.admin's and
    SY.orchestrator's pages say an AI node answers status and help at once however busy only on
    ai.generic 0.1.136 or later, and that one pinned to an older version may still miss the 3 s;
    the AI nodes runbook and ai.generic's README say what an older version does; the AI SDK's
    README writes down as a known limit that ai.generic runs its model for a well-formed handoff on
    the direct lane (FINDINGS A-257); SY.admin gives the node's `CONFIG_RESPONSE` 25 s within its
    action's 30 s, not 30.
- **Build and review:** `coa/aisdk-135`'s two commits (`6320eeb1` A-257, `b4071412` its review),
  built and reviewed for the planned 0.1.135, CI green at `b4071412`; rebased onto daily as
  `coa/aisdk-136` (`539cd9fc`, `9403d7f3`) with no conflict and the same patch ids (the branch's
  three docs hunks moved without overlapping daily). Its review: ship, nothing in the code wrong;
  its fix `8c339ab2`, the texts. CI green on `9403d7f3` and `8c339ab2`. Rebased onto daily
  `b1545b22` with the subjects re-prefixed to the live `[0.1.135]` (`b694af08`, `bb607205`,
  `ba2addb2`); daily fast-forwarded to `ba2addb2`, its CI green.
- **The deploy:** build on fb-build 04:10:46–04:32:48Z (22.0 min), publish in 15 s, `ops deploy
  0.1.136` from 05:36:49Z in 313 s (snapshots 36.8 s, the motherbee's apt 159.1 s, its admin on
  the version 48.8 s, the spokes answering 9.6 s, the update's call 25.0 s, the hives on the target
  15.8 s, health 7.0 s); snapshot `pre-aisdk-0-1-136`, `pre-router-0-1-135` dropped. On the target
  after the update's call: egress1 34.5 s, ingress1 34.5 s, worker1 38.9 s, the motherbee 4.7 s; by
  their own records the spokes settled +25.3 s (egress1), +29.6 s (ingress1), +32.9 s (worker1).
  Health clean (`wandrops=0` on every hive, in `HEALTH_OK` since 0.1.135). `AI.pruebas@worker1`
  was relaunched on ai.generic 0.1.136 at 05:40:31Z, its *"ai runtime started"* line naming
  `worker_pool_size=4 queue_capacity=128 direct_capacity=64 direct_user_capacity=8
  direct_handler_timeout_ms=30000`; sy-frontdesk-gov restarted at 05:40:36Z and logged the same
  line at 05:40:42Z.
- **Checked on 8.x (the gate, gate0236, against a baseline on 0.1.135 the same night):**
  - **The method:** the 4 workers of `AI.pruebas@worker1` and of `SY.frontdesk.gov@motherbee` held
    by an nft drop of each node's own HTTPS (table `inet gate0236`, scoped to the unit's cgroup and
    tcp 443), so each held model call hung in its connect and nothing reached the provider. The
    drop held each turn 92–93 s, not the planned ~300 s: the provider client gave up after its
    connect attempts (`provider_status` None), and the node answered its fixed provider-failure
    text. The turns to AI.pruebas carried an agent's ILK (`AI.gate0233@worker1`'s) as `src_ilk`,
    so cognition left them alone; the fillers were user messages with no `thread_id`, answered
    `invalid_payload` once a worker frees, with no model call.
  - **On 0.1.135 (05:34–05:36Z), the same hold:** AI.pruebas' status 2.449 s
    `ORCHESTRATOR_INFERRED`, help 3.356 s null (the node did not answer within 3 s), `CONFIG_GET`
    25.168 s `504 TIMEOUT`; the frontdesk's status 2.374 s inferred, `CONFIG_GET` 25.158 s
    `TIMEOUT`; a handoff to the frontdesk got no answer. The held turns answered at 93.0–93.1 s. No
    model call.
  - **On 0.1.136, before the hold:** every hive on 0.1.136; the probes 0.26–0.58 s,
    `NODE_REPORTED`. With the workers free (1 model call): a question to AI.pruebas answered in
    1.50 s; 10 user messages without a thread answered `invalid_payload` in 3–14 ms; a handoff
    (operation `gate0236_probe`) answered in 12 ms, `invalid_request` *"The requested operation is
    not supported."*, act `[identity_not_assigned, invalid_request]`; `turns_queued` unchanged.
    Status and help took 1.1 s in this step (0.5 s in the step before, 0.36 s in the one after the
    hold): a transient.
  - **Held and filled (no model call):** both nodes' 4 workers held from 05:43:51Z to 05:45:23Z
    (92.4–92.7 s).
    - AI.pruebas: 128 fillers waited, none answered during the hold; the 129th and 6 more, 0.5 s
      apart, answered `ai_runtime_busy` at once (7–12 ms), `retryable` true, the trace's last act
      `busy`, the text *"The AI runtime is busy: its 4 model workers are all taken and 128 more
      messages ..."*. The journal: *"ai runtime refused an LLM turn"* (`refused=1 turns_refused=1`)
      5 ms after the first send, then the burst's end (`refused=6 turns_refused=7`) with the next
      metrics line (`turns_waiting=128 turns_queued=128 direct_dropped=0
      busy_answers_dropped=0`).
    - The frontdesk: a malformed handoff (`subject.phone` a number) waited as a turn and 127
      fillers waited; the next one answered `ai_runtime_busy` at once (7 ms), and a well-formed
      handoff answered at once (6 ms); its metrics `turns_waiting=128 turns_refused=1
      direct_dropped=0`.
    - With the queues full: AI.pruebas' status 0.924 s `NODE_REPORTED`, help 0.920 s (its
      catalog), `CONFIG_GET` 0.328 s, a `CONFIG_SET` of its own config 0.091 s (ok, its version
      unchanged); the frontdesk's status 0.866 s and `CONFIG_GET` 0.377 s; the handoff probe 4 ms.
      Every busy answer and probe fell inside the span when all 4 holders ran (AI.pruebas 7 of 7
      and 8 of 8, the frontdesk 2 of 2 and 6 of 6).
    - The drain: once the held turns answered, AI.pruebas' 128 fillers answered `invalid_payload`
      within 0.135 s and the frontdesk's 127 within 0.165 s; the malformed handoff answered
      `invalid_payload`. Answers came up to 4 places (AI.pruebas) and 25 (the frontdesk) behind a
      later filler's: the queue starts the turns in order on 4 workers, and the handlers take
      different times (an observation, no fault).
  - **After (1 model call):** the probes 0.30–0.38 s; the question again 1.33 s; the handoff 7 ms;
    the metrics `turns_waiting=0`; `NRestarts` 0 on both units, no *"ai runtime stopped"* and no
    restart; health clean (`wandrops=0`).
  - **The cost:** 2 usage records, both on the gate's threads: AI.pruebas' 2 calls ok (one with the
    workers free, one after), 0 abandoned; SY.frontdesk.gov none; SY.cognition no record; nothing
    on other threads.
  - **Found:** from the review of `coa/aisdk-136`, A-324 (SY.admin's `node_help` note and three
    orchestrator comments still say a busy AI node may miss the deadline) and A-325 (ai.generic
    answers each `VAULT_SECRET_CHANGED` broadcast with an error SY.vault drops), both low; the
    handoff rule's known limit, written into A-257.
- **PROD after the gate:** all four hives on 0.1.136; snapshot `pre-aisdk-0-1-136` on each VM. The
  gate's units `g36q`, `g36h`, `g36f` and `g36a` stopped, no table `inet gate0236` left, and
  `/root/gate0236` removed on worker1 and the motherbee.
- **Rollback:** the snapshot `pre-aisdk-0-1-136` (all 4 VMs), or `apt install fluxbee=0.1.135` +
  0.1.135's `update_installation`: nothing one-way; A-257 comes back.

## 0.1.135 — The router alone: no WAN broadcast sent back, and FIB builds stored in order (A-272, A-268)

- **Date:** 2026-11-11 (ART; deployed 2026-11-12 UTC) · **Previous version:** 0.1.134 · **Commit:**
  `9a6ffb6d`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** two of the router's three lows left by 0.1.132 (A-269 goes with its next change): A-272,
  found by its gate (every router sent a WAN broadcast back to the peer it came from, and those
  echoes filled the `foreign_source` lines), and A-268, found by its review (two FIB builds at once
  could store the older one last). The sweep's end, as the operator set it on 2026-11-11 (FINDINGS'
  board, item 24); the router is shared code and ships alone ([METHOD](logbook/METHOD.md) §9).
  Built and reviewed as 0.1.134; that number went to the orchestrator's hotfix (A-314), so the
  router is 0.1.135.
- **What changed (`src/router/` only):**
  - **A-272 (`5de07b07`):** split horizon: a broadcast that came over the WAN goes on to every WAN
    peer but the one it came from. The hub hands a spoke's broadcast to every other spoke and never
    back to it, a spoke hands one from the hub to no hive, and over IRP a router that is not the
    gateway no longer hands the gateway's copy back to it. A broadcast that entered at this router
    goes to every peer, as before; the TTL rules, the broadcast cache, A-222's full links and
    A-246's single answer are unchanged. **Its review (`23cd0d3e`):** routing-and-policy.md §4 and
    §10 name, as known limits of the several-routers mode (unsupported), what is left of a
    broadcast's path over IRP: from a router that is not the gateway it needs ttl >= 4 to cross the
    WAN, and it reaches the gateway more than once, which keeps the first copy.
  - **A-268 (`625413a4`):** two FIB builds at once are stored in the order they began: each build
    takes a generation under the FIB's lock before it reads anything, and stores its FIB only if no
    newer build stored one first, so a build that read before a change never undoes the change's
    rebuild (A-265's, as an LSA is applied, or the stale check's). **Its review (`b8521d26`):** the
    docs name every build that runs at once (a node's connect and disconnect, a sibling's frame,
    the config heartbeat and a spoke's reachability advertisement among them).
  - **The renumbering (`10a2b836`):** the router's docs, comments and tests say "since 0.1.135" and
    "until 0.1.135" where they said 0.1.134 (19 lines in 4 files). **Its review (`9a6ffb6d`):**
    rt-gateway.md's table of what `lab/ops.py health` counts gets its `wandrops` row, and it and
    operations.md say the field is printed and kept out of the check until every hive runs 0.1.135.
  - **Lab, with these records:** `ops.py health` checks `wandrops=0` with the other six fields
    (`HEALTH_OK`), since every hive runs 0.1.135.
- **Build and review:** `coa/router-134`'s four commits, built and reviewed as 0.1.134 on
  2026-11-11 (`c95c2281` A-272, `5e54d626` A-268, `f33b62ba` A-268's review, `440930f5` A-272's
  review), rebased onto daily `c14a8b8d` as `coa/router-135` with no conflict and the same patch ids
  (`5de07b07`, `625413a4`, `b8521d26`, `23cd0d3e`), then the renumbering and its review's fix. The
  review: ship (nothing high or medium; `range-diff` `=` for the four commits). CI: rust-tests green
  on `10a2b836` (the workspace's tests and clippy), the guards green on `9a6ffb6d`; daily
  fast-forwarded to `9a6ffb6d`, its CI green (rust-tests, guards).
- **The deploy:** build on fb-build 02:08:50–02:29:56Z (21.1 min), publish in 17 s, `ops deploy
  0.1.135` from 02:30:38Z in 285 s (snapshots 31.2 s, the motherbee's apt 119.8 s, its admin on the
  version 62.0 s, the spokes answering 10.7 s, the update's call 28.3 s, the hives on the target
  19.1 s, health 5.5 s); snapshot `pre-router-0-1-135`, `pre-orch-0-1-134` dropped. On the target
  after the update's call: egress1 32.5 s, ingress1 46.3 s, worker1 46.3 s, the motherbee 4.2 s; by
  their own records the spokes settled +27.8 s (egress1), +31.7 s (ingress1), +38.2 s (worker1).
  The routers restarted at 02:33:33Z (the motherbee), 02:34:39Z (egress1), 02:34:44Z (ingress1) and
  02:34:51Z (worker1); the last drop line was the motherbee's, at 02:33:48Z. The deploy's health,
  counted from its start, gave `wandrops=1` on the motherbee: the mixed window, the 0.1.134 spokes
  still echoing.
- **Checked on 8.x (the gate, against a baseline on 0.1.134 the same night):**
  - **A-272:** a receiver `IO.gate0235r` on each of the four hives, and on each a sender
    `IO.gate0235s` sending a broadcast (ttl 16, `meta.target` `IO.gate0235*`) every 15 s.
    - **On 0.1.134** (02:10:17–02:14:05Z, 16 per hive): every receiver got each broadcast once
      (16/16 from each hive at each hive), and the routers logged the echoes as *"router dropped a
      WAN frame"* (`foreign_source`): the motherbee 7 lines (`peer_hive` worker1 and egress1, its
      own sender's broadcasts coming back), worker1, ingress1 and egress1 6 lines each
      (`peer_hive` motherbee, each spoke's own sender's coming back from the hub). Lines, not
      frames: a router logs at most one every 30 s. Earlier on 0.1.134, one A-246 run (two
      broadcasts from the motherbee) gave one line on the motherbee, `reject_count` 37.
    - **On 0.1.135** (02:37:02–02:46:13Z, 32 per hive, from 2 min after the last router restart):
      every receiver got each broadcast exactly once (32/32 from each hive at each hive, none
      missed, none twice), and no hive logged a drop line.
  - **A-268:** no live trigger for its race (its unit test covers it); through A-265's check, three
    runs: a node connecting on worker1 was reached by name from ingress1, the first message
    delivered 0.05 s, 0.15 s and 0.14 s after its connect (0.1.132: 0.33 s); the messages sent
    before the connect answered `NODE_NOT_FOUND` from ingress1's router, as expected.
  - **The smoke (A-314's lesson):** `start_node` of the stopped `AI.gate0233@worker1`, whose unit
    did not exist: ok in 1.3 s, `RUNNING` at 11 s (`DEGRADED` at first), killed without purge:
    `STOPPED`, its ILK kept. A `run_node` of it answered `NODE_ALREADY_EXISTS`: the node is the
    gate's, kept stopped with its ILK since 0.1.133's gate. The `kill_node` guard:
    `SY.gate0233@motherbee` answered `INVALID_REQUEST`. ai.generic's use: only
    `AI.pruebas@worker1` (0.1.135), read in 1.8 s.
  - **Health:** `ops.py health --since 02:38`: every hive `failed=0 denials=0 srcdrops=0
    streamlost=0 usagelost=0 usagerej=0 wandrops=0`.
- **PROD after the gate:** all four hives on 0.1.135; snapshot `pre-router-0-1-135` on each VM. The
  gate's throwaway clients (`gate0232`, `gate0235`): their directories and units gone on every hive.
  `AI.gate0233@worker1` stays stopped with its ILK (it published 0.1.133's gate pages).
- **Rollback:** the snapshot `pre-router-0-1-135` (all 4 VMs), or `apt install fluxbee=0.1.134` +
  0.1.134's `update_installation`: nothing one-way; the WAN echoes come back, and now that
  `HEALTH_OK` checks `wandrops=0` the hives that drop them fail health: the motherbee whenever a
  node broadcasts over the WAN (each spoke sends back to the hub every broadcast the hub sent it,
  the motherbee's nodes' and the other spokes' alike), a spoke when its own nodes do (the hub sends
  them back to it).

## 0.1.134 — The orchestrator alone: a unit systemd does not have is not running (A-314)

- **Date:** 2026-11-11 (ART) · **Previous version:** 0.1.133 · **Commit:** `8539bc64`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** 0.1.133's gate found A-314 (🔴) at 22:41Z: on the hives' systemd 255, `systemctl
  is-active` exits 4 for a unit systemd does not have, which 0.1.133 read as no answer. No node
  could be launched, a stopped node whose unit was gone could be neither started nor purged and
  read `UNKNOWN`, and the reconcile launched no such node. The call, on the operator's standing
  authority over 8.x: fix it forward as 0.1.134, the orchestrator alone, instead of rolling back.
  The releases planned after it move by one: the router 0.1.135, the AI SDK 0.1.136, the sweep's
  binaries 0.1.137.
- **What changed (`src/bin/sy_orchestrator.rs` only):**
  - **A-314 (`7964c265`):** `systemctl is-active`'s exit 4 (every unit it names not-found, since
    systemd 253) reads as not running, as exit 3 does; exit 1 and a killed check stay no answer.
  - **Its review (`8539bc64`):** with a missing unit read as not running, a `kill_node` with purge
    or a `remove_node_instance` of an `SY.*` or `RT.*` name (a core node, whose `fluxbee-node-*`
    unit never exists) would remove the running core node's state (SY.timer's `timers.db`,
    SY.identity's config and secrets) and answer ok, as 0.1.132 did. Both now refuse such a name
    (`INVALID_REQUEST`) before anything is done, as `run_node` does.
- **Build and review:** `coa/orch-134`; a two-lens review (systemd's source at v252, v253, v255 and
  v258; every caller of the check): ship. CI green on `8539bc64`; daily fast-forwarded to it.
- **The deploy:** build 23:19:04–23:27:51Z (8.8 min), publish in 13 s, `ops deploy 0.1.134` at
  23:28:25Z in 259 s (snapshots 33.5 s, the motherbee's apt 137.6 s, its admin on the version
  32.5 s, the spokes answering 9.2 s, the update's call 22.2 s, the hives on the target 9.5 s,
  health 5.4 s); snapshot `pre-orch-0-1-134`, `pre-sweep-0-1-133` dropped. On the target after the
  update's call: egress1 26.1 s, ingress1 26.1 s, worker1 30.3 s, the motherbee 4.2 s; the spokes
  settled by their own records +21.8 s (ingress1), +23.0 s (egress1), +25.7 s (worker1). Health
  clean (`wandrops=1`: A-272's echo).
- **Checked on 8.x (23:33Z):**
  - A-314: `run_node` of `AI.gate0233@worker1` ok and its kill (ILK kept) ok, 9.8 s in all; the
    three `AI.gate0192*@worker1` nodes and `AI.gate0233` read `STOPPED` (`UNKNOWN` on 0.1.133);
    ai.generic's use lists only `AI.pruebas@worker1` (0.1.134), the stopped gate0192 nodes no
    longer counted, skipped none, `hives_without_runtimes` egress1 (egress) and ingress1 (ingress),
    read in 1.4 s.
  - The review's guard: `kill_node` of `SY.gate0233@motherbee` answered `INVALID_REQUEST` *"SY.*
    nodes are core nodes: they run under their own unit and are never stopped, purged or removed
    as a managed node"*.
  - Before the deploy no node on the motherbee or worker1 had `relaunch_on_boot` true with its unit
    gone, so 0.1.134's reconcile launched nothing unexpected.
  - 0.1.133's gate went on over 0.1.134 (its entry below), since 0.1.133 could launch no node:
    from 23:34Z A-260's and A-274's pages, published as `AI.gate0233@worker1`; A-281 past its
    first read of a runtime's use (its refusals, the lanes with A-308, its workflows, its
    `teardown_node` of `AI.gate0233@worker1`); A-270's `WF.gate0233@worker1`; A-267's and A-271's
    self-restarts at 23:47–23:50Z; A-191's throwaway worker, joined and removed twice from 23:51Z;
    and A-241's pass, an hour after worker1's orchestrator last started (23:48:30Z).
- **PROD after the gate:** all four hives on 0.1.134; worker1 behind egress1; the throwaway worker
  `gate0233` removed (its 6 system ILKs retired) and VM 104 destroyed; snapshot `pre-orch-0-1-134`
  on each VM. Left by the gate: `AI.gate0233@worker1`, killed with its ILK kept (A-281's check
  refused its teardown), and the four files it planted in worker1's `blob/staging` for A-241 (what
  the pass leaves of them is in 0.1.133's entry). Gone: `WF.gate0233@worker1` (deleted with force),
  the workflows `gate0233m`, `gate0233n` and `gate0233w` with their versions, the five pages, the
  gate's Archi session, and io.slack 0.1.14 (unused; removed by A-281's check).
- **Rollback:** the snapshot `pre-orch-0-1-134` (all 4 VMs), or `apt install fluxbee=0.1.133` +
  0.1.133's `update_installation`, which brings A-314 back; to 0.1.132 by apt (nothing one-way
  found: the system ILKs 0.1.133 retired stay retired, harmless to 0.1.132).

## 0.1.133 — The sweep's end, one branch per binary

- **Date:** 2026-11-11 (ART) · **Previous version:** 0.1.132 · **Commit:** `45c736e4`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** the sweep's end (the operator, 2026-11-11; FINDINGS' board, item 24): the third batch's
  items and what their builders and reviews brought in, one branch per binary, none of them shared
  code ([METHOD](logbook/METHOD.md) §9). The operator's calls: A-240 and A-241 (2026-11-10, the
  sweep); A-191, an ILK is history, so the system retires one and never deletes it; A-255 checked
  live, its new token handed over by a file's path.
- **What changed:**
  - **SY.identity and SY.admin:** A-191, a system ILK is retired (the delete model's reversible
    mark), never deleted on its own: SY.identity marks at its start the system ILKs of the SY
    nodes its release no longer runs on its hive (SY.policy's); SY.admin's new `retire_hive_ilks`,
    and `remove_hive` once the hive is gone (`system_ilks_retired`), mark a removed hive's through
    SY.identity's `ILK_RETIRE_HIVE`; only the operator's explicit purge removes a retired one; the
    primary drops every publish of a hive the registry no longer lists, so a removed hive cannot
    undo its retirement (the review). A-232: SY.identity's ILK and tenant listings refuse a cursor
    not theirs `INVALID_CURSOR`, naming what it takes, never the cursor.
  - **SY.admin:** A-255, `publish_cloud_endpoint` applies the edge it records to the running
    IO.cloud (a `CONFIG_SET` of its live config at its `config_version` + 1, tried once more when
    stale or unanswered; none when the live config names that edge already, as on a rotation) and
    answers `edge_applied`, with a warning when IO.cloud did not take it;
    the restart steps 0.1.131 wrote came out. A-260 and A-274: the expiry sweep and a take-down call
    the edge and IO.blob outside the publication lock, and write each state only while the page's
    row is still at the state they read. A-281: `remove_runtime_version` removes a version only once
    every hive that may run it was read and no node runs on it (409 `RUNTIME_USAGE_UNKNOWN` naming
    each hive and why; `RUNTIME_IN_USE` naming each node's hive and state), and `teardown_node`
    waits (`INVENTORY_UNAVAILABLE`) for a node whose hive the LSA holds stale. A-285: the help says
    what 0.1.133 answers (`SERVICE_FAILED` with `retryable`, `UNKNOWN`, `INSTANCES_UNKNOWN`, the
    timer list's pages, the runtime use's codes).
  - **SY.timer 1.6:** A-258, every refusal logged (the verb, the code, the sender), at most 10 a
    minute per sender and then the count of the rest; A-259, the scheduler's heap holds the pending
    timers only (a cancel or a purge takes a timer out at once, a reschedule moves it); A-266, a
    page its `limit` cuts answers `next_cursor`.
  - **The orchestrator:** A-240, a node's status is a plain read: `status_version` is gone from the
    status answer and its files are no longer written (the `status_version` and
    `status_fingerprint` files older releases wrote stay on disk, unused), and a local status read
    runs in A-199's read lane. A-241, a worker cleans its own `blob/staging` every hour (unfinished
    puts past 24 h, never `active/` or `public/`), with one line. A-267 and A-271, a check that
    decides an action answers yes, no or nothing, and only a no acts (the units, the nft tables,
    the default route, the Syncthing folders). A-281, the motherbee asks every worker at once for
    its nodes on a runtime (`usage_only`, 10 s each) and no ingress or egress
    (`hives_without_runtimes`), in read places of its own; Fluxbee Cloud's `list_nodes` never waits
    behind them.
  - **SY.wf-rules:** A-270, `delete_workflow` without force refuses a WF node that is not `RUNNING`,
    or whose status read failed (`INSTANCES_UNKNOWN`); A-281, a delete whose purge SY.admin refuses
    answers ok naming each version left in `packages_left`, a name deployed again numbers its
    versions above them, and the factory reset counts them.
  - **SY.architect:** A-279 and A-288, Archi's SCMD reads decode each query value once (a timer
    cursor written `%3A`, an owner `%40`), take a path in quotes, and carry the deployments' and the
    drift alerts' query; A-285's texts.
- **Build and review:** one branch per binary, each with its review round and fixes; A-281's three
  halves (`coa/admin-usage-133`, `coa/orch-usage-133`, `coa/wfrules-usage-133`) integrated on
  `coa/a281-133`, whose review's five lows were fixed. CI green on the integrated head (`45c736e4`:
  rust-tests, go-tests, admin-catalog-guard, posture-guards, router-dispatcher-guards). The builders
  and reviews found A-273 to A-288 (A-274, A-279, A-281, A-285 and A-288 shipped in it), A-296,
  A-297, A-299, A-300 and A-304 to A-310.
- **The deploy:** build on fb-build 22:16:59–22:33:34Z (16.6 min), publish in 12 s, `ops deploy
  0.1.133` at 22:35:09Z in 304 s (snapshots 31.5 s, the motherbee's apt 167.8 s, its admin on the
  version 46.0 s, the spokes answering 8.1 s, the update's call 21.0 s, the hives on the target
  16.7 s, health 5.3 s); snapshot `pre-sweep-0-1-133`, `pre-router-0-1-132` dropped. On the target
  after the update's call: egress1 26.5 s, ingress1 30.7 s, worker1 36.4 s, the motherbee 4.2 s; by
  their own records the spokes settled +19.8 s (egress1), +24.2 s (ingress1), +29.3 s (worker1).
  Health clean (`wandrops=1` on the motherbee: a WAN echo, A-272). The mixed window (a 0.1.133
  motherbee, 0.1.132 spokes) was not captured: the background watcher died when the snapshot froze
  the motherbee's guest agent (the gate tool's slip, now caught).
- **Checked on 8.x (the gate, against 0.1.132 where a baseline was taken; from 23:33Z the gate went
  on over 0.1.134, which changes only the orchestrator (A-314's fix and its guard), and the checks
  marked so ran there):**
  - **A-191 (its throwaway worker on 0.1.134):** before the deploy only SY.policy's ILKs on the
    motherbee and worker1 were outside 0.1.133's lists; SY.identity retired them at its start, one
    line each (22:39:00Z, 22:39:44Z). `retire_hive_ilks` retired worker2's 7 and 6 each of
    `gate0217`, `gate0218`, `gate0219`, `gate0221`, `gate0227` and `gate0231` (22:51Z, 1.2–3.0 s
    each), never deleted; a repeat answered count 0 and `already_retired`; worker1 and the
    motherbee refused `HIVE_NOT_REMOVED`, a bad id `INVALID_REQUEST`, none echoing the id. From
    23:51Z a throwaway worker `gate0233` (VM 104) joined in 148 s with its 6 system ILKs active;
    `remove_hive` (14.1 s) answered `system_ilks_retired` 6, and 35 s later all 6 were still
    retired; joined again under the same name (131 s, once the gate re-ran its prep: its first try
    failed `SSH_AUTH_FAILED`, the gate's slip) the 6 were active again, and removed again (4.4 s)
    they were retired.
  - **A-232:** the ILK and tenant listings refuse a cursor not theirs `INVALID_CURSOR` without
    repeating it; a real `next_cursor` pages (5 rows).
  - **A-240:** `AI.pruebas@worker1`'s status has no `status_version`; 5 reads (1.2–3.2 s) left its
    directory unchanged.
  - **A-241 (its pass on 0.1.134):** worker1's staging before the deploy (22:34Z): `root:root` 750,
    no backlog over 24 h; planted an old blob name, a fresh one, an old put temporary and an old
    name that is no blob's. The pass runs one hour after each orchestrator start; worker1's last
    start (on 0.1.134) was 23:48:30Z, so its pass was due at 00:48:30Z. It ran at 00:48:30Z (*"blob staging cleaned: unfinished puts past their TTL deleted"*, `scanned=4
    deleted=2 deleted_bytes=6 elapsed_ms=39`, with `blob_gc_enabled=false`): the old blob name and the
    old put temporary went, the fresh blob name and the old name that is no blob's stayed. A restart of
    the orchestrator postpones the pass by an hour.
  - **A-255 (live, the operator's call; the path that never had the bug):** a rotation on the edge
    IO.cloud already trusted: `publish_cloud_endpoint` on `SY.edge@ingress1` at 23:20:20Z answered
    ok in 1.9 s with `edge_applied: true`; `IO.cloud@motherbee` RUNNING HEALTHY before and after,
    its recorded `io.edge_node` `SY.edge@ingress1` and its recorded config's `config_version` 3 to 4
    (the record bumps the file at each rotation, A-256), its unit's start and PID unchanged (no
    restart). On that path SY.admin finds the edge in IO.cloud's live config and sends it no
    `CONFIG_SET`; 0.1.132 would have answered the same but for `edge_applied`. The bug's own case,
    a first publish or a move to another edge, is covered by its tests, not seen live. The new token
    went to a 0600 file, never printed, and the operator was given its path; the previous token
    worked 10 more minutes.
  - **A-258, A-259, A-266 (SY.timer 1.6 on the motherbee and worker1):** 12 bad cursors through
    SY.admin's routes gave 10 refusal lines and one summary on each hive, no cursor text in any
    line; from a throwaway client on worker1, 12 schedules below the minimum and 12 stray
    `TIMER_FIRED_RESPONSE` gave 10 lines and a summary each. Two one-shots per hive scheduled before
    the deploy were loaded again at SY.timer's restart: the ones canceled after it never fired, the
    others fired once on time (15 ms and 497 ms late); on worker1 a timer moved earlier and one
    moved later fired once each, a canceled one never, and a recurring one 5 times and none in the
    75 s after its cancel. `TIMER_LIST` with `limit` 1 gave `next_cursor`; pages of 7 listed 355
    rows in 51 pages, all distinct; a page of 1000 was cut by the frame at 80 rows with
    `next_cursor`.
  - **A-260 and A-274 (on 0.1.134):** 5 pages published as `AI.gate0233@worker1` (from 23:34Z,
    13.5–16.3 s each);
    `SY.edge@ingress1` SIGSTOPped 48 s: take-downs of an unknown page answered `NOT_FOUND` in 1.4 s,
    twice, while two take-downs waited on the edge (`EDGE_UNPUBLISH_FAILED` at 31 s); two take-downs
    of one page sent together after the edge went on: one took it down (8.2 s), the other wrote
    nothing over it (7.9 s); the expiry sweep deferred one retire on the edge's timeout and retired
    it at its next pass; all five pages expired or taken down, and released.
  - **A-267 and A-271 (on 0.1.134):** 20 self-restarts of `sy-orchestrator` at staggered offsets,
    debug on, on worker1 (23:47–23:48Z) and egress1 (23:48–23:50Z): no unit restarted or started
    meanwhile, and no *"service not active; attempting restart"*, *"did not answer"*, *"nft table
    missing"* or *"syncthing unhealthy"* line. Stopped on worker1, `sy-opa-rules` came back in 3.3 s
    and `fluxbee-syncthing` in 3.5 s, each with the orchestrator's line. A-271's reading of no
    answer is what made A-314 on systemd 255.
  - **A-270 (on 0.1.134):** `WF.gate0233@worker1` deployed (5 s) and killed without purge
    (`STOPPED`): its delete without force answered `INSTANCES_UNKNOWN`, with force ok.
  - **A-279 and A-288 (Archi's SCMD reads):** a timer cursor written `%3A` or `%3a` pages (0.1.132:
    `TIMER_INVALID_PAYLOAD`), `%253A` is still refused, an owner written `%40` works; a broken
    escape in `list_nodes`' cursor answers `INVALID_CURSOR` as JSON (0.1.132: no JSON); the drift
    alerts' severity filter and the deployments' hive filter are kept (2 and 3 entries; 50 and 48 on
    0.1.132); a path in quotes works (0.1.132: `SCMD_EXECUTION_FAILED`).
  - **A-281 (on 0.1.134 past its first read, 23:37–23:47Z):** `get_runtime`'s use skipped egress1
    and ingress1 `RUNTIME_MANIFEST_MISSING` on 0.1.132 (2.8–3.2 s), and from 0.1.133 skipped none
    and listed them in `hives_without_runtimes` (1.1–1.5 s, on 0.1.133 and on 0.1.134). With
    worker1's orchestrator stopped, removing io.slack 0.1.14 (unused) was refused
    `RUNTIME_USAGE_UNKNOWN` naming worker1 `UNREACHABLE`, retryable, in 1.5 s, nothing removed;
    SIGSTOPped, `TIMEOUT` in 12.8 s. In the lanes, with it SIGSTOPped: 4 `GET /versions` held
    30.8–31.3 s, a removal started 3 s after them answered in 11.2 s, `/hive/status` in 1.4 s, 4
    runtime reads in 11.2–11.9 s. Workflows: deleted right after their deploy (2.7 and 3.2 s), ok
    with `packages_left` []; with worker1's orchestrator stopped, two deletes ok in about 3 s naming
    `packages_left` (`RUNTIME_USAGE_UNKNOWN`, `PURGE_STOPPED`, both retryable) with the warning, one
    deployed again over its leftovers ran 0.0.3, and once worker1 answered the leftovers were
    removed (a runtime's current version first refused `RUNTIME_CURRENT_CONFLICT`).
    `teardown_node` of `AI.gate0233@worker1` with worker1's orchestrator and router stopped:
    503 `INVENTORY_UNAVAILABLE`, nothing removed, its ILK kept. io.slack 0.1.14 removed with every
    hive up (3.1 s).
  - **A-285:** SY.admin's help names each new answer the gate looked for (`retryable`, `UNKNOWN`,
    `RUNNING`, `wf_rules_get_status`, `packages_left`, 1000, `INVENTORY_UNAVAILABLE`,
    `RUNTIME_USAGE_UNKNOWN`, `NO_USAGE`, `USAGE_UNREADABLE`), each missing on 0.1.132; not
    `hives_without_runtimes` (A-315, below).
  - **Found:** A-314 (🔴) at 22:41Z: `run_node` of `AI.gate0233@worker1` answered `SERVICE_FAILED`
    and the stopped nodes with no unit read `UNKNOWN`, fixed forward by 0.1.134 (above); A-315
    [Archi], low: SY.admin's help and Archi's handbook do not name `hives_without_runtimes`; A-308
    seen live: the Cloud's `list_nodes`, started while the 4 `/versions` held, timed out at 31.8 s,
    and with only 4 runtime reads in flight answered in 13.1 s with worker1 in `unreachable_hives`.
- **PROD after the gate:** 0.1.133's deploy began at 22:35Z (its hives ran it from about 22:39Z),
  and 0.1.134's, which replaced it (A-314), ended at 23:32Z and dropped the snapshot
  `pre-sweep-0-1-133`. The gate's objects: 0.1.134's entry.
- **Rollback:** now through 0.1.134's entry. To 0.1.132: `apt install fluxbee=0.1.132` + 0.1.132's
  `update_installation` (nothing one-way found: the system ILKs 0.1.133 retired stay retired,
  harmless to 0.1.132).

## 0.1.132 — The router alone: far answers, link-ups and named drops

- **Date:** 2026-11-11 (ART) · **Previous version:** 0.1.131 · **Commit:** `36135e52`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** the sweep (ultracode, 2026-11-10/11); the router is shared code and ships alone (METHOD
  §9). The operator's calls: A-208, A-246 and A-247 *"si"* (2026-11-10); A-253 keep the drop and log
  it (*"hay que logear eso en algun lado.. imagino el log del propio nodo"*).
- **What changed (rt-gateway only):**
  - **A-245:** the hub hands a far router's `UNREACHABLE` or `TTL_EXCEEDED` on toward the spoke
    whose LSA lists the sender, one hop of TTL less, only when the adjacent router made it, never
    back where it came from and never twice; an answer it does not hand on is counted and logged
    with its reason, at most once every 30 s.
  - **A-195:** a new link's first frames are the router's LSA and, from the hub, its reachability,
    queued before the link goes into the WAN table; the hub tells every spoke of a hive's changed
    nodes as its LSA comes, not at its next 10 s beacon, one advertisement at a time in the order
    built. With it A-261 (the hub's LSA copy never goes back to an older one) and A-262 (the hub's
    advertisement goes out with no node too).
  - **A-265:** the hub rebuilds its FIB as it applies a spoke's LSA, before it advertises that LSA's
    nodes, and when the stale check marks a hive stale.
  - **A-246:** a broadcast is answered once, by the router it entered (`GATEWAY_UNAVAILABLE` first,
    then local delivery's reason, then `LINK_BUSY`); a router a broadcast reaches over IRP answers
    nothing. A gateway's answer is unchanged.
  - **A-253:** the drop of a stream record too big for a batch stays; each one is named in the
    router's journal (*"router stream dropped a record too big for a batch; its sink never gets
    it"*: stream, sink, subject, producer, `trace_id`, `thread_id`, seq, bytes, max_bytes; the three
    ids quoted, escaped and cut at 128 bytes), at most 10 between two alarm lines, the alarm adding
    *"did not name N"* for the rest.
  - **A-208 with A-247:** the several-routers mode (unsupported) no longer wedges a router that is
    not the gateway, checks an IRP broadcast against the cache, registers a sibling once, and
    answers over the link a frame came from.
  - **Lab:** `ops.py health` counts the router's lines only when the pattern opens the line's
    message (the review of A-253).
- **Build and review:** `coa/router-131` (A-245, A-195, their reviews) and `coa/router-132` (the
  rest, its review round and fixes), rebased onto daily with their subjects at `[0.1.131]`; CI green
  on the branch and on the integrated head (`d3079d3b`). The reviews found A-268 and A-269.
- **The deploy:** build in 23 min, publish in 16 s, `ops deploy 0.1.132` in 288 s (snapshots 30 s,
  the motherbee's apt 116 s, its admin on the version 68 s), health clean; snapshot
  `pre-router-0-1-132`, `pre-sweep-0-1-131` dropped. The motherbee's router restarted in 0.4 s; each
  spoke's core restarted with its router, and the spokes settled by their own records 37.4 to 41.8 s
  after the update's call (0.1.131's: 22.6 to 29.2 s); SY.admin closed the update 41.9 s after it
  opened it (0.1.131's: about 38 s).
- **Checked on 8.x (the gate, against the same runs on 0.1.131 first):**
  - A-245: a client on worker1 that reads nothing, a sender on ingress1: the 1,536 `LINK_BUSY` of
    worker1's router all reached the sender (0.1.131: none; the receiver took 1,064 both times).
  - A-195: a sender that connected 1 s before sending reached worker1 (0.1.131: all 2,600 frames
    dropped there as `foreign_source`, unanswered), and ingress1 knew the new node within 1 s
    (0.1.131: answered `NODE_NOT_FOUND` for more than 5 s). No link-up drop logged at the deploy's
    link-ups.
  - A-265: a node that connected on worker1 was reached by name from ingress1 0.33 s after its
    connect (0.1.131: 5.98 s); no `NODE_NOT_FOUND` from the hub.
  - A-246 on the gateway's path: with one target's link full, one `LINK_BUSY` from the motherbee's
    router and the broadcast once to each other target; with none full, no answer and once to each;
    the same as on 0.1.131.
  - A-253 on worker1: a 100 KB message named once (bytes 100,312, max_bytes 97,151); one whose
    `thread_id` held 6 KB starting with a newline and the alarm's words named in one line of 494
    bytes, quoted, escaped and cut (`... (6062 bytes)`), no forged line; 15 at once: 10 named and
    *"did not name 5"*; `ops.py health` gave `streamlost=17`, the alarms' own count.
  - A-208, A-247: no live case (every hive runs one router); A-261, A-262: by their tests.
  - Found: A-272, every router sends a WAN broadcast back to the peer it came from (the spokes'
    echoes are most of the `foreign_source` lines A-195 counted).
- **PROD after the gate:** all four hives on 0.1.132 (`da117f8b`); worker1 behind egress1; the
  gate's throwaway clients gone; snapshot `pre-router-0-1-132` on each VM.

## 0.1.131 — The sweep, one branch per binary

- **Date:** 2026-11-11 (ART) · **Previous version:** 0.1.130 · **Commit:** `0f6b54f1`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** the operator's sweep of small items and bugs (ultracode, 2026-11-10: *"ahora mejor sacar
  todos los temas chicos y bugs que podamos"*), and the calls of 2026-11-10/11: A-242 (*"nada se
  traba con las paginas"*), A-250 option (a), A-91, A-226, A-254 option (b). One branch per binary,
  each reviewed adversarially and fixed once; none is shared code.
- **What changed:**
  - **SY.admin:** A-242, no removal (a node's purge, `teardown_node`, `purge_ilk`, `purge_tenant`, a
    workflow's delete, `remove_hive`) is refused for published pages: A-233's and A-212's refusals
    and their in-flight count are gone, each ok answer names the pages left up (`pages_left_up`: at
    most 20 rows and 8 KiB, soonest to expire first, no key), the expiry sweep skips an edge whose
    hive is gone, the factory reset asks each purge once and takes down the late pages 120 s after
    its last removal (step [8]); over the mesh a node takes down only its own pages in its own
    tenant (the review). A-249 closed with it. A-251: SY.timer's refusals answered 400, 404, 501 or
    502 by their code. A-250's option (a): while a hive restarts, the update's read waits 10 s and is
    asked again at once; after `add_hive` or `remove_hive` it looks at the payload's hive.
  - **SY.timer 1.5:** A-238, a canceled timer is kept 7 days from its cancel (`canceled_at_utc`,
    schema 4; an undated one dated at the start); A-244, a timer's lock entry leaves with its last
    holder.
  - **IO:** A-91, io.blob boots CONFIGURED on its defaults and io.cloud UNCONFIGURED
    (`missing_edge_node`) until its config names its edge, both answering their status from their
    config state; A-226, io.slack's text for `NOT_TAKEN` `unavailable`; A-223's spec. Their texts
    say to restart IO.cloud after a first `publish_cloud_endpoint` (A-255, SY.admin's fix next).
  - **WF:** A-254, a timer SY.timer does not take (the router's `UNREACHABLE` or `TTL_EXCEEDED`, a
    refusal, no answer in 30 s, a failed send) is marked in the WF's index (store v7) and sent again
    after 5, 10, 20 and 40 s, then each minute, the node `DEGRADED` meanwhile; one less than 60 s
    from its time is fired by the WF itself; a move goes as a delay; a held time is compared. The
    366-day bound at load, at SY.wf-rules' check and compile, and at run time.
  - **The orchestrator:** A-252, a new spoke switches Syncthing off public discovery, relays and
    NAT at its join's peer link, with the restart the link costs anyway.
- **Build and review:** `coa/admin-131`, `coa/timer-131`, `coa/io-131`, `coa/wf-131`,
  `coa/orch-131`, each with its review round and fixes, CI green on each and on the integrated head.
  The reviews found A-255 to A-265, recorded in FINDINGS.
- **The deploy:** build in about 14 min, publish in 12 s, `ops deploy 0.1.131` in 279 s, health
  clean; snapshot `pre-sweep-0-1-131`, `pre-gosdk-0-1-130` dropped. Every spoke's orchestrator
  restarted itself (A-250's case): the spokes settled by their own records 22.6 to 29.2 s after the
  update's call, SY.admin marked each 1 to 5 s later, one read lost to a restart asked again at once, and the
  update closed about 38 s after its call (0.1.127's took 148 s).
- **Checked on 8.x (the gate):**
  - SY.timer 1.5 on the motherbee and worker1: `gc_stamped=2` and `350`, `gc_deleted=0`; schema 4,
    no canceled row without its date, every canceled timer still listed; a throwaway owner
    scheduled, moved, canceled twice (the first date kept) and let one fire.
  - A-251's three codes. Paging with `limit` found A-266.
  - A-91: IO.blob's config answer `CONFIGURED` (was `node_not_configured`), IO.cloud CONFIGURED with
    its edge, both HEALTHY on 0.1.131.
  - A-242 with `AI.gate0231@worker1`: two pages up through its purge and its tenant's purge, each
    answer naming both; one taken down (404), one expired (404) and retired by the sweep.
  - A-254 with `WF.gate0231@worker1`: SY.timer@worker1 stopped as an instance started; the refusal,
    `DEGRADED`, the timer sent again 6 s later and taken, the fire on time; a move to the 60 s floor
    taken; `fire_in` 400d refused at the check.
  - A-252 with the throwaway worker `gate0231` (VM 104): joined in about 140 s, Syncthing started 3
    times (gate0227's 4); removed in 3.0 s (`pages_left_up` 0); VM 104 destroyed.
  - Not seen live: A-226's text (it needs a person writing through io.slack; its tests cover it).
  - Found: A-266 (TIMER_LIST's `limit`) and A-267 (the watchdog's last tick at a self-restart).
- **PROD after the gate:** all four hives on 0.1.131 (`9bc916af`); worker1 behind egress1; no page
  up; the gate's tenant, node, WF and hive removed (the six system ILKs of `gate0231` stay, for
  A-191's cleanup); snapshot `pre-sweep-0-1-131` on each VM.

## 0.1.130 — The Go SDK alone

- **Date:** 2026-11-10 (ART) · **Previous version:** 0.1.129 · **Commit:** `8604debf`.
- **Scope:** motherbee and the three spokes (the Go binaries: SY.timer, SY.wf-rules, SY.opa-rules,
  wf-generic's build), through the installation's update.
- **Why:** shared code ships alone ([METHOD](logbook/METHOD.md) §9); the last release of the pass of
  the General track.
- **What changed (`go/`):**
  - **A-228:** the Go SDK's `RpcError` for `UNREACHABLE` or `TTL_EXCEEDED` carries the notice, the
    `reason`, the `original_dst` and the `last_hop`, as the Rust SDK's does; the kind stays
    `RpcErrTerminalTransport`; its text now names the reason.
  - **A-239:** `TimerInfo` has `canceled_reason`; SY.timer answers with the SDK's `TimerInfo`
    instead of a wrapper of its own, with the same bytes (a test pins them).
  - **A-218's leftovers:** `MSGEcho`/`MSGEchoReply` gone (an out-of-tree Go module naming them would
    not compile; none in the tree); SY.timer's and wf-generic's notice rules are the AI nodes' (the
    router's messages, HELLO, ANNOUNCE, WITHDRAW, a system message without a name, and for SY.timer
    any `*_RESPONSE`); wf-generic no longer lists TIMER_HELP as a notice (a system TIMER_HELP is
    still dropped unanswered); SY.timer answers an ECHO or ECHO_REPLY `TIMER_UNKNOWN_VERB`.
- **Build and review:** `coa/gosdk-130`, CI green with the Go tests; one review round: no bug, wire
  break or loop; a byte-for-byte wire test and two texts added.
- **The deploy:** build in about 22 min, publish in 12 s, `ops deploy 0.1.130` in 252 s, health clean;
  snapshot `pre-gosdk-0-1-130`, `pre-router-0-1-129` dropped. The update closed in 6 s: no
  orchestrator binary changed, so none restarted itself (A-250's counter-case).
- **Checked on 8.x (the gate):** TIMER_LIST and TIMER_GET of two timers (one canceled, one pending
  recurring timer with `cron_tz` and metadata made for the gate) byte for byte the same before and
  after; ECHO and ECHO_REPLY answered `TIMER_UNKNOWN_VERB` once each, a system message without a name
  not at all (all three unanswered on 0.1.129); a one-shot timer whose target was away retried at 5,
  10, 20 and 40 s with `NODE_NOT_FOUND` and delivered once it came back; SY.timer, SY.wf-rules and
  SY.opa-rules started on every hive; WF.gate0206 and AI.pruebas healthy. Not seen live: a Go node
  reading the new error (WF.gate0206 runs its own package's build).
- **PROD after the gate:** all four hives on 0.1.130 (`ef8488bc`); worker1 behind egress1; the gate's
  two timers in SY.timer's history (fired, canceled); snapshot `pre-gosdk-0-1-130` on each VM.

## 0.1.129 — The router alone: a bounded queue per link

- **Date:** 2026-11-10 (ART) · **Previous version:** 0.1.128 · **Commit:** `9b396e3e`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** the router ships alone ([METHOD](logbook/METHOD.md) §9). A-222 is the operator's call
  of 2026-11-10, option (a): a bounded queue per link, the newest refused with an answer, never a
  disconnect, not a circular buffer.
- **What changed (`src/router/`):**
  - **A-222:** each link's queue holds at most 1,024 frames or 8 MiB, counted as the heap each frame
    holds; senders' messages stop at 960 frames or 7 MiB, so the router's own frames always have
    room; a message past it is answered `UNREACHABLE` `LINK_BUSY` and logged at most once every 30 s
    per link; the node stays connected and room comes back as it reads.
  - **A-209:** no router answers a tap copy, the entry router or one it reaches; the router clears a
    `meta.via_tap` a node sets on its own message (only the router marks a copy).
  - **A-221:** an agent's turn goes to its cognition only once the agent's link took the frame.
- **Build and review:** `coa/router-129`, CI green; one review round: nothing high or medium; A-209 on
  the far router, the bound counted as heap, three tests, fixed; and a node's own `via_tap` cleared,
  found by its builder. Rebased on 0.1.128 with three documentation conflicts merged by hand.
- **The deploy:** build of `9b396e3e` in 16.7 min, publish in 12 s, `ops deploy 0.1.129` in 362 s,
  health clean; snapshot `pre-router-0-1-129`, `pre-sdk-0-1-128` dropped. The update closed `done`
  about 128 s after its call (A-250 again).
- **Checked on 8.x (the gate):**
  - No "link whose queue is full" line on any router during the deploy and its update.
  - A throwaway client on worker1 that read nothing for 60 s: of 80 messages of 100 KB sent to it
    from worker1, 39 were taken and 41 refused `LINK_BUSY` at once (the first 0.2 s in); from the
    motherbee, the same, the refusals relayed by worker1; each time it then got all 39, in order;
    worker1's router grew 4 to 10 MB and came back; one line naming the link.
  - A-209: a tap whose target was absent dropped at the entry router; a tap target on worker1 whose
    link was full (by frame count) dropped there without an answer (`unanswered_total=1`); the
    tapped message's sender heard nothing and its receiver got it. A client's own message marked
    `via_tap` was answered `NODE_NOT_FOUND`, with the router's "cleared" line.
  - SY.storage stopped 20 s: nothing lost. egress1's router stopped 60 s: the motherbee closed its
    session at 38 s (A-207), reads failed fast after, and egress1 came back on its own.
  - The routers' stream dropped the copies of the gate's own 100 KB messages as oversize, as 0.1.128
    did: A-253.
- **PROD after the gate:** all four hives on 0.1.129 (`018529f6`); worker1 behind egress1; no tap and
  no page; snapshot `pre-router-0-1-129` on each VM.

## 0.1.128 — The Rust SDK alone

- **Date:** 2026-11-10 (ART) · **Previous version:** 0.1.127 · **Commit:** `89fd1fd8` (code
  `976a6e00`).
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** shared code ships alone ([METHOD](logbook/METHOD.md) §9). A-218 is the operator's call
  (*"si borra la basura, no hay back compatibilidad"*), with the operator's rule that the identity
  shared memory stays as it is (*"no borres la SHM si no es por rediseño"*).
- **What changed:**
  - **SY.identity and the SDK (A-218):** `TNT_APPROVE` and its handling gone; seven dead action
    names (`approve_tenant`, three of the vocabulary, `get_runtimes`, `update_policy_matrix`,
    `clear_override`); ECHO, ECHO_REPLY and TIME_SYNC out of the Rust SDK and the AI nodes' notice
    list (the Go SDK keeps them until its own release); migration v5 drops `identity_vocabulary`
    and `identity_tenants.approved_by`. The identity shared memory, its regions and
    `IDENTITY_VERSION` 6 are unchanged.
  - **The SDK (A-237):** `pending_confirm` and `sync_pending` are marked `accepted` in
    `meta.action_result`, not `failed`.
  - **The AI SDK (A-248):** a tap copy reaches no handler and gets no answer; a reply never carries
    `via_tap`; the ignored copies are counted (`tap_copies_ignored`).
- **Build and review:** `coa/sdk-128`, CI green; one review round: nothing blocking, two low (stale
  texts; a dropped copy seen nowhere), fixed. The review compared the shared memory's code between
  the two refs and read the rollback against 0.1.127's code.
- **The deploy:** build in about 19 min, publish in 16 s, `ops deploy 0.1.128` in 361 s, health
  clean; snapshot `pre-sdk-0-1-128`, `pre-reads-0-1-127` dropped. The update closed `done` 116 s after
  its call, the spokes settled by +31 s: A-250 again.
- **Checked on 8.x (the gate):**
  - The identity shared memory on the motherbee and worker1 (the hives that hold it): the same size,
    magic, version 6, counts (3 tenants, 69 ILKs, 6 channels and mappings, 0 vocabulary, 0 aliases)
    and limits before and after; only the sequence word moved.
  - SY.identity: "migrations through v5" at each start, rows 1 to 5, the table and the column gone,
    no view or other owner; worker1's replica applied its full sync (69 ILKs, 3 tenants); a gate
    tenant created, updated, deleted and purged.
  - A-248: a tap on worker1 copying a throwaway IO client's question to AI.pruebas into a throwaway
    `AI.gate0228`: the client got one answer, from AI.pruebas; `AI.gate0228` answered nothing and
    counted `tap_copies_ignored=1`; the tap, the node and its tenant removed.
- **PROD after the gate:** all four hives on 0.1.128 (`015ac810`); worker1 behind egress1; no tap and no page;
  snapshot `pre-sdk-0-1-128` on each VM.

## 0.1.127 — Reads apart, the blob folders, and no purge under a live page

- **Date:** 2026-11-10 (ART) · **Previous version:** 0.1.126 · **Commit:** `d2b344bb`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** the pass of the General track and its problems, the operator's call of 2026-11-10
  (*"por cosas de mejoras de soft que no tengan dudas, avanza... en esta hace una pasada de generales
  y problemas"*), one branch per binary ([METHOD](logbook/METHOD.md) §9).
- **What changed:**
  - **SY.orchestrator:** A-199's step 1: a read runs apart, on tokio's blocking pool, with 16
    places for this hive's reads and 16 for reads that wait on another hive, at most 4 of them on
    one target hive; changes still run one at a time; a command or system request that panics is
    answered `INTERNAL_ERROR`. Hive-config stage 5: `fluxbee-blob` takes the members of
    `fluxbee-dist-runtimes` and `fluxbee-blob-public` those of `fluxbee-dist-core-ingress`; the blob
    GC runs only on the motherbee, and a spoke's `blob.gc` is warned about and ignored (A-188).
    A-196: Syncthing's owed restart has a marker with a token. A-232's refusals name no value.
  - **SY.admin:** A-233, a node with a page up, or with a publish in flight, is not purged (and a
    node being purged publishes nothing); A-231, the ledger drops a page 30 days after it went
    down; A-234, a request's head is capped at 64 KiB (431) and its body at 1 GiB (413), read to
    the client's end; A-232; A-171, every runtime manifest writer takes
    `/var/lib/fluxbee/dist/runtimes-manifest.lock`, which the package no longer ships.
  - **SY.vault:** A-200, the boot's announcement reads the secrets once.
  - **SY.timer:** A-220, a timer SY.timer closes itself is `canceled` with a `canceled_reason`
    (schema v3, version 1.4); a fire refused `LINK_BUSY` is sent again (ahead of the router's
    0.1.129); A-232.
- **Build and review:** `coa/orch-127`, `coa/admin-127`, `coa/vault-127`, `coa/timer-127`, CI green on
  each; one review round per branch. The orchestrator: four low, fixed (a target's own read places
  among them). SY.admin: one medium (a publish in flight passed the purge check), fixed, and four
  low. SY.timer and SY.vault: fixed before. Found by the round: A-245 to A-249, low.
- **The deploy:** build of `d2b344bb` in 18.7 min, publish in 18 s, `ops deploy 0.1.127` in 377 s,
  health clean; snapshot `pre-reads-0-1-127`, `pre-egress-0-1-126` dropped. The update closed `done`
  126 s after its call: the spokes settled by +43 s, and SY.admin lost a read to each spoke's
  self-restart (A-250).
- **Checked on 8.x (the gate):**
  - Syncthing's folder members on the four hives identical before and after; no restart at the
    first start.
  - A-199: egress1's orchestrator stopped, six reads of its versions at once: four forwarded, two
    waiting without a place, sent on as soon as egress1 answered; meanwhile the motherbee's own
    reads, worker1's and AI.pruebas' status answered in 0.0 to 0.7 s; 15 to 16 threads. The
    motherbee's orchestrator restarted in 3.8 s with reads waiting, no SIGKILL.
  - A-233 with a throwaway `AI.gate0227@worker1`: listed and `RUNNING` right after `run_node`; a
    purge refused while its publish waited for the blob (1.2 s), and again with the page up; after
    the page came down, purged; its tenant removed.
  - A-234: 431 and 413 read whole by a client still sending. A-232: four refusals with no value
    (A-251: SY.timer's comes as HTTP 500). A-231: two rows dropped. A-171: the lock file there,
    owned by no package. A-200: 12 secrets in one pass. A-220: schema v3.
  - Stage 5 with a throwaway worker (`gate0227`, VM 104): joined in about 143 s; the motherbee's
    `fluxbee-blob` took it with the runtimes; taken out through Syncthing's REST, put back at the
    orchestrator's restart; the restart marker during the link and gone after; its hive.yaml
    without `blob.gc`, and with `blob.gc.enabled` set by hand, a warning and nothing deleted;
    removed in 4.7 s, no folder or device left; VM 104 destroyed. Found: A-252.
- **PROD after the gate:** all four hives on 0.1.127 (`aa629f9a`); worker1 behind egress1; no page
  up; the installation file version 7; snapshot `pre-reads-0-1-127` on each VM.

## 0.1.126 — A worker behind the egress

- **Date:** 2026-11-10 (ART) · **Previous version:** 0.1.125 · **Commit:** `cf005771`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** A-219, the operator's call of 2026-11-10 (*"si workers tienen que salir a internet, si
  b)"*), its shape approved the same day (*"hacelos como recomendas"*): docs/edge-egress-nat-spec.md
  §15. It touches the router's policy (a protected action), so it went in a release of its own.
- **What changed:**
  - **SY.admin:** `set_hive_egress` (`PUT /hives/{hive}/egress`) and `clear_hive_egress` (`DELETE`),
    mesh access `Nobody`, CONFIRM through Archi's executor; a body naming another hive refused; held
    off while an installation update runs, and one egress action at a time.
  - **SY.orchestrator (the motherbee):** the checks (a worker, the declaration with its reachability
    URL, no join), the forwards of the switch and the confirm; `/versions` compares each worker with
    the declaration (`behind`, `not_behind`, `other_gateway`, `drifted`).
  - **SY.orchestrator (the worker):** guards G1-G3 (the gateway on a connected subnet, the mesh and
    the operator's sessions off the default route, multipath and tunnels refused), `egress-switch.json`,
    the switch, the probe, `pending_confirm`, the commit (hive.yaml atomically, then memory) or the
    revert, the watchdog paused meanwhile, the start finishing an open switch, a core update or
    rollback refused while one is open; A-225's three items.
  - **The router and the policy:** `SYSTEM_EGRESS_ROUTE` protected, sent only by the motherbee's
    orchestrator to a spoke; system.wasm compiled again.
  - **Archi:** the catalog, the plan's wait, the handbook's §4.4.5.
- **Build and review:** `coa/a-219` (the design, the policy, the orchestrators, SY.admin and Archi, the
  docs), CI green; one review round: one medium (a body `target`) and eight low, all fixed, with
  worker1's socket-activated sshd found live and handled.
- **The deploy:** build of `cf005771` in 27.5 min, publish in 13 s, `ops deploy 0.1.126` in 326 s,
  health clean; snapshot `pre-egress-0-1-126`, `pre-clean-0-1-125` dropped. The update closed `done`
  44 s after its call (no read lost this time; A-199 stays).
- **Checked on 8.x (the gate, the operator's standing word for 8.x):** worker1 behind egress1 in
  2.7 s and AI.pruebas through it (an nft counter on egress1: 123 packets); `unchanged`; the
  watchdog undoing a hand route within 6 s; a restart re-applying it; the clear back to the
  baseline; a revert on a blocked probe (47 ms) and a crash mid-switch undone at the start, each
  back to the baseline; the refusals. Details in FINDINGS A-219.
- **PROD after the gate:** all four hives on 0.1.126 (`a61136d5`); **worker1 behind egress1**
  (default via 10.10.10.40, IPv6 off), set through Archi's plan and CONFIRM, as the operator
  decided; AI.pruebas answers through egress1; the installation file version 7; snapshot
  `pre-egress-0-1-126` on each VM.

## 0.1.125 — The sweep's calls

- **Date:** 2026-11-10 (ART) · **Previous version:** 0.1.124 · **Commit:** `f39e2bb0`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** the operator decided the sweep's list on 2026-11-10 (lab/logbook/2026-11-10.md); the
  decided items on the product's binaries went out together, a branch per binary, and the review
  round found two bugs of its own (A-235, A-236), fixed in the same release.
- **What changed, by binary:**
  - **SY.admin:** `list_published_artifacts` (`GET /artifacts`, Archi's read, no link key); a
    tenant's purge refused `TENANT_HAS_PAGES` while a page is up; a page on a removed edge comes down
    without asking it (A-212); the ACME `name` alias removed (A-210); a failed handler answered 413
    `MESSAGE_TOO_LARGE` or 500 (A-229); its help says the tenant is the operator's (A-230).
  - **SY.architect:** asks for a node's tenant, never a default (A-230); its runtime redeploy reads
    each node's tenant first and leaves a node without one alone (A-235).
  - **SY.orchestrator:** no `ORCH_DEFAULT_TENANT_ID`, two different tenants refused, config.json
    with the registered tenant (A-213); hive.yaml written atomically by `set_storage` (A-224);
    `remove_hive` stops `sy-edge` (A-236).
  - **SY.frontdesk.gov:** a transient registration failure retried within 8 s and the case kept open,
    one registration per turn, English texts, the model answers in the person's language (A-216,
    A-214).
  - **wf-generic (`wf.engine`):** a forward to another IO node clears the addressee (A-215); a failed
    store leaves the node up DEGRADED or FAILED_CONFIG, retrying, with a fire dropped meanwhile given
    once it opens (A-217).
  - **SY.storage, SY.cognition, SY.identity, ai.generic:** one-time conversions removed; SY.identity
    now requires a channel's scope (A-210). ai.generic's and io.slack's fixed texts in English, and
    Spanish test names and strings across the repo (A-214).
  - **Packaging:** the factory reset unpublishes every live page first (A-212).
- **Build and review:** six branches, CI green on each and on the integrated head. One review round,
  a reviewer per branch: nothing high; one medium (wf-generic's dropped fire) and the lows fixed;
  A-235 (high in effect: a node lost on a runtime redeploy) and A-236 found and fixed.
- **The deploy:** build of `f39e2bb0` in 43.3 min (most crates changed), publish in 16 s,
  `ops deploy 0.1.125` in 372 s, health clean; snapshot `pre-clean-0-1-125`, `pre-router-0-1-124`
  dropped. Phases: snapshots 29.0 s; apt install 123.9 s; the admin on the version 61.4 s; the spokes
  answering 12.2 s; the update's call 34.6 s; the hives on the target 96.8 s; health 5.4 s.
  - **The update closed `done` 131 s after its call**, while each spoke settled by +42 s (its own
    records). The motherbee orchestrator's admin worker sat twice for its 45 s forward bound, a read
    lost around a spoke orchestrator's restart each time, with every other read behind it (A-199).
- **Checked on 8.x (the gates; the operator's standing word for 8.x):**
  - **A-229:** a 131,390-byte node message through SY.admin's HTTP answered 413
    `MESSAGE_TOO_LARGE`, "nothing was sent" (0.1.124 closed the connection).
  - **A-213:** `run_node` of a throwaway `AI.gate0125@worker1` with no tenant answered
    `IDENTITY_REGISTER_FAILED`, "there is no default tenant"; with two different tenants,
    `INVALID_REQUEST`; nothing was left on worker1.
  - **A-212:** `GET /artifacts` answered `ok`, no page live on 8.x, no key field.
  - **A-230:** Archi, asked to create `AI.gate0125b@worker1` with no tenant, asked which tenant and
    offered the two non-root ones; no plan staged.
  - **AI.pruebas** answered a throwaway IO client; WF.gate0206@worker1 runs `wf.engine` 0.1.125.
  - A-214, A-215, A-216, A-217, A-224, A-235 and A-236 by their tests (CI).
  - **PROD after the gates:** all four hives on 0.1.125 (`6e32853b`), the installation file version
    7, snapshot `pre-clean-0-1-125` on each VM.

## 0.1.124 — The router's release: no frame lost in silence

- **Date:** 2026-11-10 (ART) · **Previous version:** 0.1.123 · **Commit:** `bffaf4f2`.
- **Scope:** motherbee and the three spokes, through the installation's update.
- **Why:** 0.1.123's deploy lost a read to a spoke whose router was restarting (A-203), which cost
  its update about 85 s. The router is shared code and ships alone; the operator added A-204 and
  A-205 (*"si podes suma 2, por el tiempo que implica el deploy"*), and two clear bugs on other
  binaries rode along (A-206, A-211), with A-181's leftover texts.
- **What changed:**
  - **The router (rt-gateway):**
    - A-203: a WAN session runs its cleanup on every way out (a read error, a handler error, its
      writer stopping, the hive unregistered, a clean close) and removes its hive's entry only
      while it is still its own; a send into a dead link is answered (`WAN_UNAVAILABLE`,
      `GATEWAY_UNAVAILABLE`, `PEER_UNAVAILABLE`). The links between sibling routers and to nodes
      got the same cleanup; a node whose link no longer writes is disconnected, and a message to it
      answered `NODE_NOT_FOUND`.
    - A-207: a WAN session that hears nothing for the dead interval (40 s, or the peer's longer one)
      ends; every router sends its LSA every 10 s, so a healthy one never does. Each step of a WAN
      handshake (the TCP connect, TLS, the HELLO) is bounded at 30 s, and the peer's `WAN_ACCEPT` no
      longer counts as a dropped frame.
    - A-202: a sender's frame over 128 KiB once the router has stamped it is not queued, and the
      sender is answered `UNREACHABLE` `FRAME_TOO_LARGE`; a broadcast is measured at its largest copy
      and goes everywhere or nowhere. The router's own frames keep the writer's skip.
    - The router no longer reads hive.yaml's `ai` (it only checked it) and blob keys.
  - **SY.admin:** A-205, `set_installation_ai`'s apply claims each hive and a read older than a
    hive's last outcome is dropped; A-204, each hive's own time in the record, and a read that finds
    a category on the target records it (`seen`); from the review round: a change waits for a hive's
    holder only while its own call still fits, a run waits for a closed update's task, a closed
    update's task sends nothing more, a new update's first looks follow its own cadence, the first
    look's race with the run's passes, and `set_installation_ai` refuses an unreadable registry
    (503). `lab/ops.py` prints a `seen` or background outcome as on target.
  - **SY.timer:** A-206, a `cron_spec` that starts with `TZ=`, `CRON_TZ=` or `@` is refused
    (`TIMER_INVALID_CRON`) before robfig/cron's parser, which panicked on `TZ=` with no space.
  - **Packaging:** A-211, wf-generic is no longer a core binary; it ships as the `wf.engine` runtime.
  - **Texts:** the Rust SDK's comments, SY.vault's comment and log line, and two comments in
    SY.identity and SY.orchestrator no longer say the SY nodes come from hive.yaml; the SDK's unused
    `HIVE_YAML_NON_SY_LIFECYCLE_NODES` and `is_allowed_non_sy_lifecycle_node` removed.
- **Build and review:** a branch each (`coa/a-203`, `coa/a-205`, `coa/a-206`, `coa/a-211`,
  `coa/texts-124`), CI green on each and on the integrated head. One review round, a reviewer per
  set: the router's (no high or medium; four fixes: the broadcast, the handshake deadline,
  `WAN_ACCEPT`, nits), SY.admin's (no high or medium; six fixes), the small set's (two comments).
- **The deploy:** build of `bffaf4f2` in 26.5 min, publish in 16 s, `ops deploy 0.1.124` in 413 s,
  health clean; snapshot `pre-router-0-1-124`, `pre-inst-0-1-123` dropped.
  - Phases: snapshots 29.7 s; apt install on the motherbee 263.8 s; the motherbee's admin on the
    version 46.6 s; the spokes answering 10.5 s; the update's call 32.7 s; the hives on the target
    13.9 s; health 6.5 s.
  - The apt install: about 157 s of `apt-get update` and the download of the 242 MB package from
    fb-build's repo (about 93 s on 0.1.123), then dpkg 82 s (unpack 64 s, configure 15 s); the
    motherbee's orchestrator was down 80 s inside it (A-193).
  - **The update closed `done` 46.6 s after its call** (123 s on 0.1.123, with A-203's lost read):
    egress1 on the target at +37.0 s, ingress1 +41.1 s, worker1 +45.4 s, the motherbee +8.4 s; no
    read lost while the three spokes' routers restarted.
- **Checked on 8.x (the gates; the operator's standing word for 8.x, 2026-11-10):**
  - **A-211:** no `/usr/bin/wf-generic` nor `dist/core/bin/wf-generic`; the core manifest's 14
    components without it; WF.gate0206@worker1 runs `wf.engine` 0.1.124.
  - **The texts:** SY.vault logs "well-known SY system ILKs computed from the role's system nodes".
  - **A-206:** a valid raw recurring timer from SY.admin was scheduled (05:24:03) and cancelled
    (05:24:13); two `TZ=` specs sent between them (`TZ=UTC` with tab-separated fields, and `TZ=UTC`
    alone) were refused: no timer, and SY.timer's process the same throughout. On 0.1.123 either
    one stopped it.
  - **A-202:** the largest payload SY.admin's SDK accepts was 130,754 bytes; at 130,712 the router
    logged `FRAME_TOO_LARGE` (`frame_len=131095 max=131072`, `src=SY.admin@motherbee`,
    `dst=SY.timer@motherbee`) and queued nothing. The router stream dropped its own copies of the
    gate's near-limit messages as oversize (14 records). Found: SY.admin's HTTP closes the
    connection without an answer when its SDK refuses an oversize send (A-229).
  - **A-203:** the deploy itself (above). With egress1 off the mesh (its orchestrator, then its
    router), reads failed in 1.2-1.3 s.
  - **A-204:** version 6 (openai's model to `gpt-5.5-mini`) with egress1 away answered in 88.9 s
    (`partial`); the record gives each hive its own time: ingress1 1,445 ms, the motherbee 1,748 ms,
    worker1 1,770 ms, egress1 `not_answered` 85,575 ms. The readers the deploy had restarted since
    their last apply restarted once, as on 0.1.123.
  - **The automatic step:** egress1 back at 05:29:10; it finished egress1 at 05:29:49 (config `ok by
    automatic`, 49 ms), and the update closed `done`.
  - **A-205:** version 7, the undo with every hive up, answered in 4.3 s; each hive applied it in
    0.2-1.7 s, and the update closed `done` 6 s later (32 s on 0.1.123).
  - **A-207:** egress1's WAN traffic to the motherbee's :9000 dropped at 05:30:53 (an nft table on
    egress1, removed by a timer); the motherbee cut the session at 05:31:28.8, 40 s after its last
    frame; reads failed fast meanwhile; after the drop went, egress1 reconnected and a read was `ok`.
  - **AI.pruebas** answered a throwaway IO client ("Two plus two is four.").
  - **PROD after the gates:** all four hives on 0.1.124 (`e9a64112`), the installation file version
    7 with version 1's values, snapshot `pre-router-0-1-124` on each VM.

## 0.1.123 — The installation's update, and replies that fit the frame

- **Date:** 2026-11-09 (ART) · **Previous version:** 0.1.122 · **Commit:** `e6f6c93f`.
- **Scope:** motherbee and the three spokes, the first deploy through the installation's update.
- **Why:**
  - hive-config-update-v1's stage 4: one SY.admin action brings every hive to what the motherbee
    holds, and keeps the update until each one is on it.
  - With it, A-198, in the same release by the operator's call since both touch SY.admin: mesh
    replies that can outgrow the frame. And A-201, found by A-198's build.
- **What changed:**
  - **SY.admin, the installation's update:**
    - `update_installation` (`POST /installation/update`, the operator's word, closed to the
      mesh) and `get_installation_update` (`GET`, Archi's read).
    - The target: the motherbee's core (its installed manifest hash, or dist's) and its
      installation file's version. Each hive gets its core first, then its config; a core
      restarting is followed to its settle.
    - The update is kept in SY.admin's state dir, one at a time, and resumed after a restart; the
      newest 20 closed ones are kept.
    - What it leaves alone, with why:
      - a hive rolled back with `core_rollback` keeps its core unless the run names it
        (`include_rolled_back`), and the update is `held`, naming it;
      - a copy edited by hand gets no config.
    - The automatic step: once per hive and target, only for a hive that did not answer and comes
      back. Never a rolled-back hive, one ahead of the motherbee or one with a hand-edited copy.
    - Refusals that change nothing: another run under way (409), the hive registry unreadable
      (503), the motherbee rolled back (409).
    - `set_installation_ai` opens the update with its version. `/versions` and `get_installation`
      carry its summary.
  - **Archi** stages `update_installation` as a plan the operator confirms, and follows the update
    to its end before its verdict.
  - **ops.py:** `deploy` from 0.1.123 runs the installation's update and follows it. Below 0.1.123
    it keeps the per-spoke core update.
  - **A-198:**
    - SY.admin, SY.identity, SY.vault and SY.orchestrator measure each reply against the frame
      less 1 KiB for the router (A-202). One that does not fit answers `REPLY_TOO_LARGE`, with its
      size and the action's outcome, so a write that ran says so.
    - Optional `limit`/`cursor` pages on the listings that grow. Without them, every row, as
      before.
    - An executor run's answer is cut to fit, largest outputs first. Past that,
      `REPLY_TOO_LARGE` with the run's id and log path.
    - IO.cloud relays the pages of the lists Cloud uses.
  - **A-201:** Archi reads the admin command log (`/hives/{hive}/commands`).
- **Checks before the release:**
  - GitHub's CI green: stage 4 on `f7dde147`, A-198 stacked on it at `e6f6c93f`.
  - **The review round,** one reviewer per item:
    - stage 4: F1–F12 fixed (the unreadable registry; reads one per hive with a 50 s timeout and a
      cadence; Archi's follow; the stale target; a timed-out core followed through `/versions`; one
      explicit run at a time; a rolled-back motherbee; ops.py's follow; the docs);
    - A-198: H1–H3, M4 and L1–L10 fixed (every vault page in the purge's check and the provider
      keys; a total order for the command log; the router's reserve; the executor's answer cut by
      share);
    - found and recorded for later: A-199, A-200, A-202.
- **Deploy (G1):**
  - Build of `e6f6c93f` in 19.9 min; publish in 13 s (the repo keeps 10: 0.1.113 pruned).
  - Snapshot `pre-inst-0-1-123` taken on all 4 VMs, `pre-inst-0-1-122` dropped.
  - 0.1.123 on all 4 in 392 s, health clean.
  - Phases:
    - snapshots 34.3 s;
    - apt install on the motherbee 145.8 s;
    - the motherbee's admin on the version 64.0 s;
    - the spokes answering 10.8 s;
    - the update's call 28.8 s (answered `partial` in 24.2 s, the three cores restarting);
    - the hives on the target 94.3 s.
  - By the spokes' own records: installed 18–27 s and settled 29–34 s after the call.
  - SY.admin recorded worker1 and ingress1 settled about 27 s later, and egress1 84 s later:
    - a read of egress1, sent 0.24 s after its link dropped for the core update, was lost (A-203);
    - the lost read held the motherbee orchestrator's worker for 45 s (A-199), with the other
      hives' reads queued behind it;
    - SY.admin then left egress1 unread for 50 s, as it does after a timed-out read.
  - The update closed `done` 123 s after the call; without the lost read, about 35 s.
- **Checked on 8.x (the gates, with the operator's OK for these PROD changes):**
  - **G2, a hive away during a config change:**
    - egress1 off the mesh for 2 min 3 s (its orchestrator, then its router).
    - **Version 4** (openai's model to gpt-5.5-mini): answered in 89.4 s.
      - The other three applied it in about 2 s.
      - egress1 was `not_answered` after 85.5 s of retries: the router answered `NODE_NOT_FOUND`
        each time. The update stayed open.
      - Restarted: the motherbee's sy-cognition and sy-frontdesk-gov, and worker1's
        sy-cognition, which the deploy had restarted since their last apply.
    - **egress1 back:**
      - its orchestrator showed 20 s later: its sy-config-routes reconnected on the SDK's backoff
        (A-193);
      - the automatic step finished it 23.4 s after that, once (`ok by automatic`, 79 ms);
      - the update closed `done`.
    - **Version 5, the undo, with every hive up:** answered in 5.1 s. Every hive applied it within
      2.3 s and nothing restarted. The update closed `done` 32 s later (A-205).
    - AI.pruebas answered in 8 s (anthropic, claude-sonnet-5-5).
  - **G3, a hive rolled back by the operator:**
    - **`core_rollback` of egress1:** the dry run named the deploy's generation and four binaries.
      The rollback applied and answered `FORWARD_UNKNOWN` after 242 s, as documented when the
      restore includes sy-orchestrator. egress1 then ran 0.1.122's core (source `core_rollback`)
      with config v5.
    - **An explicit run:** `held`, naming egress1. Its core `excluded`, with why; its config on
      the target.
    - **egress1 off again,** 2 min 17 s, with an explicit run during it: 122 s, egress1
      `not_answered` in core and config, the update open.
    - **egress1 back:** the automatic step left it alone (`core excluded, config excluded`), and
      the update went back to `held`.
    - **egress1's own `update`** (category core): answered in 12.8 s. The update closed `done` 32 s
      later, every hive on 0.1.123.
  - **A-198, over HTTP:**
    - pages: ILKs 63 in 7 pages of 10; the command log's 245 in pages of 20; `/versions` 2 hives
      a page; worker1's 10 nodes in pages of 3; the vault's 12 secrets with a limit of 4.
    - Without `limit`, every row as before: the ILKs in 24.6 KB (as measured before the
      release), `/versions` 29.7 KB, the command log's 50.
  - **A-201:** Archi read `/hives/motherbee/commands?limit=3` and answered with the three entries.
  - Health clean on every hive after the gates.
  - **Found:** A-203 (the router), A-204 and A-205 (the update's record): FINDINGS.

## 0.1.122 — The operator changes the installation's AI

- **Date:** 2026-11-09 (ART) · **Previous version:** 0.1.121 · **Commit:** `6c6d963d`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:**
  - hive-config-update-v1's stage 3c: the operator's change of `ai`, one version on every hive.
  - With it, A-197, found by its review round: Archi's catalog of SY.admin's actions did not fit
    the mesh's frame. It touches the same binaries.
- **What changed:**
  - **SY.admin:**
    - `get_installation` (Archi's read): the motherbee's file, its versions with their values,
      and each hive's state.
    - `set_installation_ai` (the operator's word, closed to the mesh): A-11's checks first.
      - A node left without its engine refuses the change.
      - On a switch of the default provider, a reader without the new provider's key refuses it.
    - Then the write, then the apply on every hive in parallel, with each hive's outcome and the
      timings in the reply.
    - `update` takes category `config`.
  - **The motherbee's orchestrator writes each version:** `SYSTEM_UPDATE` category `config` with
    a `write`. Recorded first, with its values, then the file atomically. Its refusals: a join
    running, a hand edit, the version check, invalid or unchanged values.
  - **Each hive's orchestrator applies it:** `sync_pending` until its copy matches. Then only its
    start readers restart (SY.cognition, and SY.frontdesk.gov on the motherbee): those whose
    engine changed, or that became active since its last apply (`config-applied.json`, with
    systemd's activation stamps).
  - **SY.admin's executor and Archi** take a new version at their next use, only for another
    engine, and keep their runtime when the vault is silent. No config update restarts them.
  - **A-197:** `list_admin_actions` answers its compact view over the mesh, and Archi asks for it.
- **Checks before the release:**
  - GitHub's CI green on both branches.
  - **The review round:** two reviewers, one on regressions and one on the new paths. No high.
    - Three mediums, fixed: the next-use refresh on a silent vault; a stale apply record; the
      provider keys on a switch.
    - Four lows, fixed. Two kept on purpose.
    - A-197 found, verified in SY.admin's journal on 8.x, fixed in this release (FINDINGS).
- **Deploy:**
  - Build of `6c6d963d` in 19.5 min; publish in 18 s.
  - Snapshot `pre-inst-0-1-122` taken on all 4 VMs, `pre-inst-0-1-121` dropped.
  - 0.1.122 on all 4 in 319 s, each spoke settled, health clean.
  - Phases:
    - apt install on the motherbee: 167.5 s;
    - the motherbee's admin on the version: 54.3 s;
    - the update calls: 18.5 s;
    - by the spokes' own records, installed 14–22 s and settled 23–28 s after the update call.
- **Checked on 8.x (the gate, with the operator's OK for this PROD change):**
  - **Before:** every hive `current` on version 1, and the versions list holding version 1's
    values (anthropic default, claude-sonnet-5-5; openai gpt-5.5).
  - **A-11's refusal:** a switch of the default provider to openai was refused in 6.7 s
    (`NODES_LEFT_WITHOUT_ENGINE`), naming SY.architect, whose own model is claude-opus-5-5.
    Nothing was written.
    - It was sent with `expected_version` 999, so the version check would have refused it
      anyway.
  - **Version 2, through loopback HTTP** (openai's model to gpt-5.5-mini): answered in 4.4 s, the
    action's own `total` 3.2 s.
    - Check 486 ms, write 41 ms, the folder scan 173 ms, the apply 2.5 s.
    - Every hive ok: the motherbee in 0.7 s; the spokes in 2.0–2.5 s, their second attempt.
    - The restarts, each hive's first config update (no record yet): on the motherbee,
      sy-cognition and sy-frontdesk-gov; on worker1, sy-cognition; none on the ingress or the
      egress. SY.admin and SY.architect kept running.
    - Each restarted reader logged the file v2. AI.pruebas answered in 7 s, reading v2.
  - **Version 3, the undo, through Archi** (openai back to gpt-5.5):
    - Archi read `/installation` and staged a one-step plan; `CONFIRM` ran it.
    - The plan's run took 4.4 s, and the chat answered "Execution completed successfully" 11 s
      after the `CONFIRM`.
    - Every hive `current` on v3, with nothing restarted anywhere: the engine was unchanged and
      the readers' activation stamps matched.
    - SY.admin's executor and Archi each logged that the file changed and their engine did not:
      they kept their runtime with no key read.
    - AI.pruebas answered on v3.
  - **A-197:** Archi's plan compiler fetched the compact catalog in 13 ms. No FRAME_TOO_LARGE
    since the deploy.
  - **At the end:** version 3 holds version 1's values (openai gpt-5.5). The versions list reads
    1 migration, 2 operator (gpt-5.5-mini), 3 operator (gpt-5.5).
  - **Timeline of version 2's apply** (`ops timeline`, t=0 at the write):
    - write answered 40 ms; the apply sent to all four hives 218 ms;
    - the motherbee's two restarts about 0.1 s each, applied 944 ms;
    - the spokes, `sync_pending` on the first attempt, applied on the second, 2 s later: egress1
      2.36 s, ingress1 2.61 s, worker1 2.81 s, with its SY.cognition restart.
    - Syncthing brought the file in under 2 s; the 2 s retry wait was the slowest phase.
    - Clock offsets: ingress1 −0.55 s, egress1 −0.48 s (round trips 1.5–1.8 s).

## 0.1.121 — The installation file in use

- **Date:** 2026-11-08 (ART; deployed 2026-11-09 UTC) · **Previous version:** 0.1.120 · **Commit:** `84d123ae`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** hive-config-update-v1's stage 3b. The operator's `ai` moves to one installation file,
  one version on every hive. Nothing changes in behavior yet.
- **What changed:**
  - **The motherbee's orchestrator writes the file:** version 1 from its hive.yaml `ai`,
    recorded first, written atomically at 0644.
  - **Distribution:** a new folder, `fluxbee-dist-installation`, follows vendor's members. The
    join copies the file with core and vendor, and writes no `ai`.
  - **The readers read it:** SY.admin, SY.architect, SY.cognition, SY.frontdesk.gov and
    ai.generic, each logging its source. An invalid file fails the AI work with the reason, and
    never stops SY.admin's or the orchestrator's start.
  - **`/versions`:** each hive's `config` (`current`, `behind`, `pending`, `edited_by_hand`).
  - **The install texts and the HANDBOOK:** choose the provider in hive.yaml before firstboot.
- **Checks before the release:**
  - GitHub's CI green on its branch, twice.
  - The review round found no high, and one medium, fixed: the install texts on choosing the
    provider. Its lows were fixed: the join refuses without a file; SY.admin keeps its executor on
    a hive.yaml read failure; the warning names rt-gateway's check; Archi's handbook.
- **Deploy:** build of `84d123ae`; publish in 13 s; snapshot `pre-inst-0-1-121` taken on all 4
  VMs, `pre-aisdk-0-1-120` dropped; 0.1.121 on all 4 in 353 s; each spoke settled; health clean.
  - By the spokes' own records (new in `ops deploy`), installed 12 to 20 s after the update call
    and settled 21 to 29 s after it.
- **Checked on 8.x:**
  - **The file on the motherbee:** 0644, version 1, the motherbee's `ai` (anthropic default,
    claude-sonnet-5-5; openai gpt-5.5), its hash recorded as the migration.
  - **All four hives `current`** at the first check after the deploy, 12 s.
  - **The motherbee's readers** (SY.admin, SY.architect, SY.cognition, SY.frontdesk.gov) read the
    file v1, on the same engine as before.
  - **worker1's SY.cognition,** restarted by the update before the file arrived, read hive.yaml
    (the same values), as planned. Restarted once the file was there, it read the file v1.
  - **AI.pruebas** answered in 7 s, its log naming the file v1.
  - **A throwaway worker `gate0221` on VM 104** joined in 139 s, its finalize in 8.4 s:
    - its installation file was copied by the join, with the same hash;
    - its hive.yaml has no `ai`;
    - its SY.cognition read the file v1 from its first start, never the fallback engine;
    - `/versions` showed `config: current`;
    - removed, and the installation folder's members follow vendor's again (4). VM 104 destroyed.
    Health clean.

## 0.1.120 — The AI SDK reads the installation file

- **Date:** 2026-11-08 (ART) · **Previous version:** 0.1.119 · **Commit:** `0f516fdd`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** hive-config-update-v1's stage 3a. The AI SDK goes alone in its release ([METHOD](logbook/METHOD.md) §9), ahead of the readers that will use it (3b).
- **What changed** (`crates/fluxbee_ai_sdk/src/installation.rs`):
  - `InstallationFile`: schema 1, a version, and the operator's `ai`. It is validated as every
    reader needs it (each provider named has its model), and rendered as the motherbee will write
    it.
  - The file's state for `/versions`: absent, valid, or invalid with the hash of its bytes.
  - `ai_settings`: the file's `ai` with its version and hash, else the hive's own hive.yaml `ai`,
    read only while the file is absent.
  - No reader uses it yet.
- **Checks before the release:**
  - GitHub's CI green on its branch, twice (`cargo test --workspace` runs the SDK's tests).
  - The review round found no high. The SDK's API was made what 3b needs, since a later SDK change
    would need a release of its own.
- **Deploy:** build of `0f516fdd`; publish in 13 s; snapshot `pre-aisdk-0-1-120` taken on all 4
  VMs, `pre-watch-0-1-119` dropped; 0.1.120 on all 4 in 290 s; each spoke settled; health clean.
  - The phase "the spokes installed" read 54 s. The timeline shows worker1's restarts took 3.5 s
    and its settle came 7 s after the call. The 54 s is when the script saw it: the motherbee's
    `/versions` forward is slow while a spoke's orchestrator restarts, and the script checks the
    spokes one after another.
- **Checked on 8.x:** AI.pruebas@worker1 answered a plain question in 9 s, on the new SDK.

## 0.1.119 — The Syncthing watchdog leaves a join alone

- **Date:** 2026-11-08 (ART) · **Previous version:** 0.1.118 · **Commit:** `b7f20c52`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** FINDINGS A-194, found by 0.1.118's timed gate: during a join's finalize the watchdog
  restarted a Syncthing that the finalize had just stopped to restart.
- **What changed** (`src/bin/sy_orchestrator.rs`): one check, `a_join_owns_syncthing`, true on a
  spoke while its finalize runs and on the motherbee while an `add_hive` or `remove_hive` does. The
  watchdog takes it before it reads the desired config, and again right before it restarts
  Syncthing; the peer reconcile takes it in both of its places.
- **Checks before the release:** GitHub's CI green on its branch, twice. The review round found no
  high or medium; its lows were fixed (the second check, the motherbee's side, one check
  everywhere), and it found A-196 (a join's peer link written and never applied, latent).
- **Deploy:** build of `b7f20c52`; publish in 18 s; snapshot `pre-watch-0-1-119` taken on all 4 VMs,
  `pre-join-0-1-118` dropped; 0.1.119 on all 4 in 266 s (apt install on the motherbee 141 s, the
  spokes installed 19 s, settled 9 s); each spoke settled; health clean.
- **Checked on 8.x, a throwaway worker `gate0219` on VM 104,** joined end to end, timed:
  - connected at 120 s, done at 133 s; the finalize took 8.3 s (core 5.1 s with nothing
    restarted, vendor 1.4 s, peer link 1.6 s, dist probe 0.2 s);
  - **A-194:** inside the finalize, Syncthing restarted once, for the peer link, and the watchdog
    did not restart it; with `gate0218` on 0.1.118 it had restarted it a second time 89 ms later.
    The motherbee's Syncthing restarted once too, to add the peer;
  - its dist stayed whole, and every folder ended `idle` with no revert;
  - removed, the motherbee left as before; VM 104 destroyed; health clean.

## 0.1.118 — A fresh worker joins again, and every step is timed

- **Date:** 2026-11-08 (ART) · **Previous version:** 0.1.117 · **Commit:** `9ea2f812`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** FINDINGS A-190, found by 0.1.117's gate: a fresh worker's join failed at its finalize,
  so no new worker could join 8.x. And the operator's call of the same day: every gate measures
  where the time goes.
- **What changed** (`src/bin/sy_orchestrator.rs`, `lab/ops.py`):
  - **The receive-only revert waits for its source:** a member other than this device,
    connected and sharing the folder (`remoteState: valid`), for 60 s in a row.
  - **The join's finalize goes on while its vendor is still arriving,** with a Syncthing
    installed and running, and reports it in `vendor.awaiting_update`. Its core step takes A-186's
    words for a binary still on its way as pending. Its dist probe gets what is left of the
    motherbee's wait. It answers each step's `timings_ms`.
  - **A core update with no binary and no unit new restarts nothing,** and answers `ok` at once.
  - **`ops timeline`** merges every hive's core journals into one timeline, with each hive's clock
    offset. **`ops deploy`** prints each step's time and ends with the phases.
- **Checks before the release:**
  - GitHub's CI green on its branch, twice: as built, and with the review's fixes.
  - The review round: one medium, fixed. The first build reverted once the peer was a member; the
    finalize's own peer link restarts Syncthing, so the next tick, before the motherbee's index
    arrived, would still have deleted dist. Now the source must be connected and sharing it for
    60 s.
- **Deploy:** build of `9ea2f812` in 9 min; publish in 14 s; snapshot `pre-join-0-1-118` taken on
  all 4 VMs, `pre-relkeys-0-1-117` dropped; 0.1.118 on all 4 in 263 s; each spoke settled; health
  clean.
- **Where the deploy spent its time** (`ops deploy`'s phases):

  | Phase | Time |
  | --- | --- |
  | snapshots | 29 s |
  | apt install on the motherbee | 126 s |
  | the motherbee's admin on the version | 47 s |
  | the spokes answering | 8 s |
  | the update calls (worker1 the slowest) | 15 s |
  | the spokes installed | 24 s |
  | the spokes settled | 8 s |
  | health | 5 s |

  Inside the apt install (`ops timeline`): about 40 s to fetch and unpack; then the package's
  scripts kept sy-orchestrator, sy-admin and sy-wf-rules down for 65 s (the unpack and the base
  runtimes' seeding). The orchestrator's start then took 25 s to rebuild the three role trees,
  hashing the same binaries once per role, before 12 s of restarts.
- **Checked on 8.x, a throwaway worker `gate0218` on VM 104** (a clone of template 9000,
  10.10.10.60), joined key-first:
  - **It joined:** `connected` at 113 s and the join done at 127 s, `dist_sync_ready: true`, the
    peer linked.
  - **The finalize took 8.1 s:** core 5.1 s (a check, nothing restarted), vendor 1.1 s, the peer
    link 1.4 s, the dist probe 0.4 s. Its answer arrived.
  - **The join's longest step** was the bootstrap's copy over SSH, about 67 s.
  - **Its dist stayed whole:** the watchdog held the local items until the source was there
    ("left as they are until its source…", then "with its source connected"). Syncthing then took
    the motherbee's versions over the identical files within a minute, so no revert ran. Every
    folder ended `idle` with nothing needed.
  - **Its state:** nine units active with no restart; a hive.yaml without the release's keys;
    `/versions` core `ok`, recorded as installed by the no-op update, and no `awaiting_update`.
  - **Removed:** its Syncthing peer was unlinked, and the motherbee's devices and folder members
    are as before. VM 104 was destroyed. Health was clean afterwards.
- **Timing findings recorded:**
  - A-193 🔵: where a deploy and a join spend their time.
  - A-194 🟡: the Syncthing watchdog restarts Syncthing while a join's finalize is restarting it.
  - A-195 🔵: WAN frames dropped at each link-up, before the peer's LSA names their sender.

## 0.1.117 — The release's settings live in the code

- **Date:** 2026-11-08 (ART) · **Previous version:** 0.1.116 · **Commit:** `e1c5e5ab`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** stage 2 of [hive-config-update-v1](../docs/hive-config-update-v1.md) (§10), for A-181:
  a spoke's hive.yaml is written once, at its join, so a release's change to a role's SY nodes or
  to the blob's topology never reached a hive that had joined before it.
- **What changed:**
  - **`src/release_settings.rs`:** each role's SY nodes, their order and waits, and the blob's and
    dist's topology, with today's values. Golden tests hold them to what `hive.yaml.example` and
    the joins wrote.
  - **The orchestrator, SY.identity and SY.vault** read the table, never hive.yaml.
  - **The joins and `hive.yaml.example`** stop writing those keys. An old hive.yaml still loads;
    the orchestrator names the keys it ignores once at its start, and says to keep them while the
    hive may go back to 0.1.116 or earlier.
  - **A node a release drops or adds:** the update runs in the previous orchestrator, which leaves
    a dropped node out. The new orchestrator's start settles the update: it removes a dropped node
    and installs an added one, both kept in the update's generation, so `core_rollback` undoes
    them. `/versions` shows it as `core.last_update.settled`.
  - **`lab/ops.py`:** `deploy` waits for each spoke's settle, and reports anything left out,
    pending or awaiting.
  - **Docs:** the design doc, sy-orchestrator, sy-identity, sy-vault, operations, architecture,
    opa-distribution, the HANDBOOK's new-node recipe, rollback and downgrade.
- **Checks before the release:**
  - Read on 8.x: every hive's lists and flags were the table's, and every spoke's `sy-*` units its
    role's.
  - GitHub's CI green on its branch, twice: as built, and with the review's fixes.
  - The review round: no high finding. Two mediums were fixed: the old keys must stay for a
    rollback below 0.1.117, and the dist recheck settles only the update its own start left open.
- **Deploy:**
  - build of `e1c5e5ab` in 19 min; publish in 17 s;
  - snapshot `pre-relkeys-0-1-117` taken on all 4 VMs, `pre-start-0-1-116` dropped;
  - 0.1.117 on all 4 in 314 s; each spoke settled; health clean.
- **Checked on 8.x:**
  - **Nothing changed on the 4 hives,** compared with a snapshot taken before:
    - units, Syncthing folders and their members, and the `sy-*` unit files were all the same;
    - the release's keys were still in each hive.yaml;
    - no `awaiting_update` anywhere.
  - **The old keys:** each orchestrator named them once at its start, exactly the ones its own
    hive.yaml holds.
  - **The first settle:** each spoke settled 0.1.116's update generation with nothing dropped or
    installed.
  - **SY.vault:** computed the motherbee's 11 well-known SY ILKs. Its log line still says "from
    hive.yaml"; that text is fixed in a later release.
  - **A throwaway worker, `gate0217`, on VM 104** (a clone of template 9000, 10.10.10.60), joined
    key-first with the motherbee's public key:
    - its hive.yaml held none of the release's keys;
    - it ran the worker's six SY nodes, from the table;
    - its SY.identity seeded the six system ILKs of the release's list;
    - its Syncthing folders were the worker's (`fluxbee-blob` and the dist folders, no public one).
  - **Its join failed at the finalize, twice,** for a reason this release does not touch:
    FINDINGS A-190 🔴. The receive-only revert, on its first watchdog tick, deleted what the join's
    bootstrap had put in dist. The finalize's strict vendor step then found no manifest. Its first
    reply was also lost: the finalize's own core step restarts the router.
  - **Cleanup:** `gate0217` was removed. The motherbee kept no device, folder member or hive entry
    for it. Its six system ILKs stay registered, as `worker2`'s do since 2026-10-06 (A-191). VM 104
    was destroyed.
- **Seen on the way:** A-192 🟢, a running IO node's `VAULT_GET` refused at a motherbee restart
  (`IDENTITY_UNAVAILABLE`, transient). It happens since at least 2026-11-03, and the node keeps its
  credentials.

## 0.1.116 — A spoke's start never stops on dist

- **Date:** 2026-11-08 (ART) · **Previous version:** 0.1.115 · **Commit:** `9616278d`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** stage 1 of [hive-config-update-v1](../docs/hive-config-update-v1.md) (§10). Two bugs
  that are true today:
  - **A-186:** a spoke that restarts while a release syncs never starts again.
  - **A-189:** the same, through the vendored Syncthing.
- **What changed** (`src/bin/sy_orchestrator.rs`):
  - **The start checks dist after Syncthing starts.** A role binary that is missing, of another
    size or hash, or not in the manifest is a warning and an entry of `core.awaiting_update` in
    `/versions`, not an error.
  - **A minute's recheck closes the report.** The core update's own check stays strict, and the
    motherbee copies a binary into a role's tree only once it matches.
  - **The vendored Syncthing.** The start, the watchdog and the sync probes keep the installed
    Syncthing when the vendored one does not match, and report it as `vendor.awaiting_update`.
    `update category=vendor` and an ingress join stay strict.
  - **Docs:** sy-orchestrator, operations, architecture, and the HANDBOOK's new-node recipe.
- **Checks before the release:**
  - GitHub's CI green on its branch.
  - The review round: no high or medium finding. Four stale doc lines were fixed. One latent case
    became a release rule: Syncthing's unit stays valid for the previous vendored Syncthing.
- **Deploy:**
  - build of `9616278d` in 10 min; publish in 16 s;
  - snapshot `pre-start-0-1-116` taken on all 4 VMs, `pre-aisdk-0-1-115` dropped;
  - 0.1.116 on all 4 in 265 s, health clean.
- **Checked on 8.x (egress1):**
  - **A-186:** `dist/core/bin/sy-opa-rules` set aside, then the orchestrator restarted. It started
    with no restarts. Syncthing and the router were untouched. `core.awaiting_update` listed the
    binary as `missing`. With the binary back, the report closed in 27 s.
  - **A-189:** the vendored Syncthing set aside, then the orchestrator restarted. It started and
    kept the installed Syncthing, and `vendor.awaiting_update` listed it as `missing`.
  - **A-189 after a reboot:** Syncthing stopped too, as after a reboot. The orchestrator's start
    brought the installed Syncthing up in 3 s, where before it stayed down. With the binary back,
    the report closed in 3 s.
  - The aside folder was removed, and health was clean afterwards.

## 0.1.115 — A provider's failure reaches the person

- **Date:** 2026-11-08 (ART) · **Previous version:** 0.1.114 · **Commit:** `02731d26`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** shared code goes alone ([METHOD](logbook/METHOD.md) §9). A-184, from the sweep of
  pending items, with the operator's calls of 2026-11-08:
  - SY.cognition does not judge a provider's error;
  - the person gets one fixed English text, and nothing more.
- **What changed:**
  - **`crates/fluxbee_ai_sdk`:**
    - A provider's error status is `Provider`, carrying its status, kind, type, param and request
      id, with keys scrubbed.
    - A refusal (Anthropic's `stop_reason`, OpenAI's refusal or content filter), a missing key and
      an answer with nothing to send are each their own error.
    - OpenAI retries a transport error, 408, 409, 429 and 5xx as Anthropic does: one policy, the
      status read before the body, `retry-after` honored.
  - **ai.generic and SY.frontdesk.gov:**
    - They match the type, where they parsed the error's text.
    - With no contract, the person gets the fixed text as the agent's text.
    - Under a WF's menu or a response envelope, the error payload carries it in `reply`.
  - **SY.cognition:** counts provider errors apart (`*_provider_errors_total`).
  - **SY.architect:** shows the operator the full error. Its two cookbooks' catch sends `reply`
    (`seed_version` 7). The handbook says so (§4.1, §4.2.4, atom 6).
- **Checks before the release:**
  - GitHub's CI green on its branch and on the integrated head.
  - The review round:
    - one high finding: under a WF's menu the fixed text reached no one, since WFs forward an
      agent's answer by its evaluation and catch its error by the payload's type;
    - an OpenAI answer cut by the content filter went out half;
    - the retry's log line came after its wait;
    - a test that did not test its name.

    All four fixed, and the WF's own test runs the catch.
- **Deploy:**
  - build of `02731d26` in 22 min; publish in 17 s;
  - snapshot `pre-aisdk-0-1-115` taken on all 4 VMs, `pre-gosdk-0-1-114` dropped;
  - 0.1.115 on all 4 in 279 s, health clean.
- **Checked on 8.x:**
  - **The fixed text:** a throwaway agent, AI.gate0215@worker1, in a tenant with no key. A person's
    message through a mesh client playing an IO node got back, as a plain text reply to the
    person, *"There is a problem with the AI provider this agent uses, so it could not answer.
    Please contact your administrator."* The IO context's reply target was kept. The agent's log
    reads `AI runtime request failed … reply="provider_failure_text" error=missing AI api key`.
    The agent and its tenant were purged.
  - **AI.pruebas@worker1** answered a plain question in 9 s.
  - **Archi** replaced both cookbooks' manual entries with the new seeds at its start.
  - **SY.cognition** on worker1 and the motherbee shows `semantic_tagger_provider_errors_total` and
    `narrative_summarizer_provider_errors_total`, both 0.

## 0.1.114 — The Go SDK says HELLO once

- **Date:** 2026-11-08 (ART) · **Previous version:** 0.1.113 · **Commit:** `f8425df5`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** shared code goes alone ([METHOD](logbook/METHOD.md) §9): A-183, from the sweep of
  pending items.
- **What changed:** `go/fluxbee-go-sdk/client.go`: the connection of a node's first handshake is
  the one its manager serves, where it was closed and a second one opened; `handshakeWithin` bounds
  every handshake by 5 s, at every reconnect too. A router comment that spoke of the second HELLO.
- **Checks before the release:** Go vet and the SDK's tests on the Mac, one of them seen failing
  on the old client; GitHub's CI green on its branch and on the integrated head; the review round
  (shared with 0.1.113): no defect.
- **Deploy:**
  - build of `f8425df5` in 27 min; publish in 15 s;
  - snapshot `pre-gosdk-0-1-114` taken on all 4 VMs, `pre-rustsdk-0-1-113` dropped;
  - 0.1.114 on all 4 in 260 s, health clean.
- **Checked on 8.x:** on 0.1.113 each Go node of the motherbee had registered twice since its own
  start, after the router's; on 0.1.114 once (SY.opa.rules, SY.timer, SY.wf-rules; SY.opa.rules on
  worker1 too). WF.gate0206@worker1, on wf.engine 0.1.114, registered once with each router
  process: with the old one a moment before it stopped, and with the new one.

## 0.1.113 — The Rust SDK's handshake bounded

- **Date:** 2026-11-08 (ART) · **Previous version:** 0.1.112 · **Commit:** `f72ca82e`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** shared code goes alone ([METHOD](logbook/METHOD.md) §9): A-182, from the sweep of
  pending items.
- **What changed:** `perform_handshake` (`crates/fluxbee_sdk/src/node_client.rs`) waits at most
  10 s for the router's ANNOUNCE, at the first connection and at every reconnect; past it the
  handshake fails and is retried.
- **Checks before the release:** clippy and the SDK's tests on the Mac; GitHub's CI green on its
  branch and on the integrated head; the review round, for both SDKs: no defect.
- **Deploy:**
  - build of `f72ca82e` in 26 min (every Rust binary); publish in 14 s;
  - snapshot `pre-rustsdk-0-1-113` taken on all 4 VMs, `pre-take-0-1-112` dropped;
  - 0.1.113 on all 4 in 256 s, health clean.
- **Checked on 8.x:** every node joined its router again: 4 hives alive and 36 nodes active by
  type, as before the deploy. SY.cognition on worker1 sent its HELLO and was connected 11 ms
  later; no handshake failed.

## 0.1.112 — The first agent on a thread takes what people said, and one orchestrator per host

- **Date:** 2026-11-08 (ART) · **Previous version:** 0.1.111 · **Commit:** `1dc2eb40`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** the sprint's sixth release ([METHOD](logbook/METHOD.md) §9): A-173, the operator's
  call of 2026-11-07 (*"si es posible entonces lo que planteaste antes.. hacelo también"*),
  rebuilt on its first review; A-180, found checking A-177; A-175's interim, the operator's call
  of 2026-11-08 that a drift alert is log.
- **What changed:**
  - **SY.cognition (A-173):** an agent's new communication takes the thread's communication with
    no agent, when no other agent has one there. The take is recorded under the held state's
    lock, and every turn of the communication taken is the taker's from then on, at intake and in
    the worker. The taken row leaves the file in the transaction that writes the agent's.
  - **SY.orchestrator (A-180):** it refuses any argument and exits 2, and holds
    `/var/run/fluxbee/sy-orchestrator.lock` (the shared `json_router::instance_lock`) before its
    PID and its boot.
  - **SY.orchestrator and SY.architect (A-175's interim):** a drift alert read for another hive,
    and the global one, carry a `note` that a hive's own checks stay on that hive; Archi says so.
- **Checks before the release:** on the Mac, clippy of each touched binary and SY.cognition's
  tests; GitHub's CI green on every branch and on the integrated head; a review round per set,
  every finding fixed (A-173's second review: every turn of a taken communication now follows it,
  only the first agent takes, a write-back loads a communication let go from memory).
- **Deploy:**
  - build of `1dc2eb40` in 26 min; publish in 13 s;
  - snapshot `pre-take-0-1-112` taken on all 4 VMs, `pre-router-0-1-111` dropped;
  - 0.1.112 on all 4 in 258 s, health clean.
- **Checked on 8.x:**
  - **A-180, on egress1:** the live orchestrator (PID 1578095) held its lock.
    `sy-orchestrator --version` exited 2; `sy-orchestrator` alone exited 1, naming the lock and
    the live PID. The PID file and the live process did not change.
  - **A-175's interim:** `GET /hives/worker1/drift-alerts` and `GET /drift-alerts` carry the note,
    the motherbee's own read does not. Asked whether worker1 had drift alerts, Archi said the
    motherbee recorded none and that worker1's own checks are in its own journal.
  - **A-173, gate0206 on worker1, thread `gate0206-take`:** A wrote to B through the WF, B
    answered, then A wrote to the agent. Cognition kept one row, the agent's: the two people's
    lines and A's message, each with its writer, and no row with no agent; the take counted 1 and
    the three turns were analyzed.
    - Asked next what A had asked billing and what billing answered, the agent said it in one
      line: what people said before it reaches it.
    - **Found (A-185):** the agent's first message carried no memory package
      (`memory_package=false`): the router reads the region at delivery, before cognition takes
      that very message. The lines reach the agent from its second message on.
    - The gate's first ask, to copy its Recent conversation word by word, was refused by the model
      (`stop_reason=refusal`), and the runner's error reached no one (A-184).

## 0.1.111 — One router per name, a WAN that fails closed, and the baked policy checked against its Rego

- **Date:** 2026-11-08 (ART) · **Previous version:** 0.1.110 · **Commit:** `cc01f86f`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** the sprint's fifth release ([METHOD](logbook/METHOD.md) §9), the router alone, from
  the sweep of pending items (the operator: *"por los bugs, si quedan claros que son bugs
  continuá por ahí"*).
- **What changed:**
  - **rt-gateway (A-177):** it refuses any argument and exits 2; it holds
    `/var/run/fluxbee/<router>.lock` (an flock, until the process ends) before it opens its shared
    memory, its stream and its sockets, so a second instance exits naming the holder's PID. Any
    other failure to lock is warned and the router runs as before.
  - **rt-gateway (A-178):** an absent, empty or unknown `wan.mtls` is `required`; only an explicit
    `permissive` or `disabled` loosens it. The four hives already said `required`.
  - **sy-opa-rules and the baked policy (A-179):** the compile reads the module as `policy.rego`,
    so the same Rego always gives the same wasm, where it recorded a random temporary path; both
    baked wasm compiled again with it; CI's `policy-wasm-guard` compares them with the Rego. A
    compile error names `policy.rego` and its line.
- **Checks before the release:** on the Mac, clippy and the router's tests, Go vet and the compile
  tests, and the committed wasm reproduced from the current Rego with their recorded paths; GitHub's
  CI green on every branch and on the integrated head; one review round for the three, every
  finding fixed.
- **Deploy:**
  - build of `cc01f86f` in 18 min; publish in 15 s;
  - snapshot `pre-router-0-1-111` taken on all 4 VMs, `pre-family-0-1-110` dropped;
  - 0.1.111 on all 4 in 274 s (manifest `dbe10afef9abff99`), health clean.
- **Checked on 8.x:**
  - **A-177, on egress1:** the live router (PID 1564690) held its lock. `rt-gateway --version`
    printed that it takes no arguments, exit 2; `rt-gateway` alone was refused naming the lock and
    PID 1564690, exit 1. After both: the same PID, the two sockets with the same inodes.
  - **A-178:** each router logged `wan mtls mode mode=required` at its start.
  - **A-179:** a broken policy checked through SY.admin (`POST /opa/policy/check`) answered
    `COMPILE_ERROR` naming `policy.rego:6`, no temporary directory; a valid one `ok`. The user
    policy in sync on all 4, their routers `ok`.

## 0.1.110 — Archi's executor names what each route stores, three texts, and the egress's alert

- **Date:** 2026-11-07 (ART) · **Previous version:** 0.1.109 · **Commit:** `eb972451`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** the sprint's fourth release ([METHOD](logbook/METHOD.md) §9), a branch per binary:
  A-172, found by 0.1.109's gate, with its family; A-176 and the egress's alert from the sweep;
  A-174 from the docs sweep. A-173 was held back by its review.
- **What changed:**
  - **SY.admin (A-172):** the executor's fields are the ones each route stores:
    `remove_runtime_version`'s `runtime_version`; `get_hive` and `remove_hive`'s `hive_id`; the
    tenant's delete, restore, purge and node list name `hive` and `tenant_id`; `core_rollback`
    names its hive; the global reads take none; `set_node_config` names its binding fields. The
    catalog's CI check and a test hold it.
  - **SY.timer, SY.wf-rules, SY.architect (A-176):** `TIMER_UNKNOWN_VERB`; "unknown operation";
    the model, not OpenAI.
  - **SY.orchestrator:** the egress's `internet_unreachable` drift alert, in its own file
    (A-175: the motherbee does not read it yet); a worker reads its IPv6 block back (A-174).
- **Checks before the release:** on the Mac, clippy of every touched binary, Go vet and tests, and
  the affected SY.admin tests filtered; GitHub's CI green on every branch and on the integrated
  head; a review round per set, every finding fixed or recorded (A-175).
- **Deploy:**
  - build of `eb972451` in 15 min; publish in 14 s;
  - snapshot `pre-family-0-1-110` taken on all 4 VMs, `pre-reset-0-1-109` dropped;
  - 0.1.110 on all 4 in 268 s (manifest `5c7cd68ff8827ea5`), health clean.
- **Checked on 8.x:**
  - **A-172:** a spare `ai.generic 0.1.110-spare1`, published available only, was removed by
    Archi on CONFIRM: the command log shows `origin: executor`, `ok`, params `{runtime,
    runtime_version}`, and Syncthing took it off worker1.
  - **The family:** a gate tenant, `gate0110`, deleted and restored by Archi on CONFIRM, both `ok`
    from the executor (0.1.109 had no schema for them); then deleted and purged through the
    operator's HTTP route.
  - **A-174, A-176 and the egress alert:** by their tests; worker1 does not route through the
    egress.

## 0.1.109 — A base runtime goes back to its package's version, a password join chooses, and four small ones

- **Date:** 2026-11-07 (ART) · **Previous version:** 0.1.108 · **Commit:** `3f292500`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** the sprint's third release ([METHOD](logbook/METHOD.md) §9), every item on SY.admin, so
  one branch: A-122, A-165 and A-164 (the operator: *"OK avanzar con 165, 164 si te parece a
  vos"*), and from the sweep of pending items A-169 and A-170.
- **What changed:**
  - **A-122:** the seed records each base runtime's `package_version`, and `list_runtimes` and
    `get_runtime` show it. `reset_base_runtime` (motherbee-only, closed to the mesh, confirmed by
    the operator through Archi) makes it current again. `remove_runtime_version` never removes it,
    `publish-runtime.sh` refuses a hand publish under it, and the lab's deploy shows the seed's
    NOTE.
  - **A-165:** a join that may log in over a password (`ssh_password` and no `ssh_key`) must carry
    `harden_ssh`, or it is refused before anything touches the box; a socket-only re-run says it
    applied none.
  - **A-164:** the vault help's types come from the SDK's list, with `tls`, `whatsapp` and
    `linkedhelper_adapter`, each with its value and how its node finds it.
  - **A-169:** an identity read that names a spoke goes to the primary, as writes do.
  - **A-170:** the OPA version counter is one locked, synced step; `publish_artifact`'s help says
    the constants; a hive lists itself with its own role.
- **Checks before the release:** on the Mac, clippy of SY.admin and the orchestrator and the seed's
  e2e script (36 of 36); GitHub's CI green on every push but the first (a test caught the reset
  rewriting a whole entry); two review rounds, one reviewer each, every finding fixed (A-171
  recorded).
- **Deploy:**
  - build of `3f292500` in 12 min; publish in 15 s;
  - snapshot `pre-reset-0-1-109` taken on all 4 VMs, `pre-contract-0-1-108` dropped;
  - 0.1.109 on all 4 in 264 s (manifest `80ccc9303d128108`), health clean; the deploy printed
    every base runtime's NOTE, each moved to 0.1.109 by the package.
- **Checked on 8.x:**
  - **A-122** (`a122_gate.py`): every base runtime showed `package_version` 0.1.109. A hand
    publish of `ai.generic 0.1.109-gate1` showed as one, and AI.pruebas moved onto it in 81 s.
    Removing 0.1.109 answered `RUNTIME_PACKAGE_VERSION`, and a hand publish under 0.1.109 was
    refused. Asked to bring ai.generic back, Archi read the runtime, staged one
    `reset_base_runtime` step and ran nothing until CONFIRM; the command log shows it `ok` from the
    executor, and AI.pruebas was back on 0.1.109 in 47 s.
  - **A-172 found:** Archi's removal of the gate's version failed with `INVALID_REQUEST`: the
    executor sends `version`, the action reads `runtime_version`. The version was removed through
    SY.admin's HTTP route instead; Syncthing took it off worker1.
  - **A-165** (`r0109_gate.py join`): a password join with no `harden_ssh` was refused with
    `INVALID_REQUEST` and its reason, and no hive was created.
  - **A-164:** vault_put's executor notes name the SDK's types and the product's three with their
    values; "escape hatch" is gone.
  - **A-169:** `GET /hives/worker1/identity/ilks` and `/tenants` answer `ok` (0.1.108 answered
    `UNAUTHORIZED_REGISTRAR`).
  - **A-170:** by its tests.

## 0.1.108 — The provider holds a response contract inside the tool loop too (A-150)

- **Date:** 2026-11-07 (ART) · **Previous version:** 0.1.107 · **Commit:** `7f18a610`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** with tools, an agent's response contract was an instruction checked afterwards, never
  held by the provider (FINDINGS A-150). Both providers can hold it with tools; the fix reaches the
  shared AI SDK, so it went alone ([METHOD](logbook/METHOD.md) §9).
- **What changed:**
  - **The AI SDK:** a tool turn carries the run's answer schema next to the tools: Anthropic's
    `output_config.format`, OpenAI's `text.format`. A 400 that refuses it has that turn asked
    again without it, from either provider. Every other caller (SY.cognition, SY.architect,
    SY.admin's executor, the frontdesk) sends the same requests as before.
  - **ai.generic:** the tool loop passes the contract's schema; the journal says
    `output_contract_mode=structured_output`. The instruction and the check under a `text_field`
    stay.
- **Checks before the release:** on the Mac, clippy of the SDK and ai.generic; GitHub's CI green on
  the branch and on the integrated head; the review round (one reviewer): one medium (OpenAI
  refuses a strict schema with an optional property, now asked again without it) and one low (the
  docs promised a check the tool loop makes only under a `text_field`), both fixed.
- **Deploy:**
  - build of `7f18a610` in 31 min: the shared SDK rebuilt nearly every binary;
  - publish in 12 s;
  - snapshot `pre-contract-0-1-108` taken on all 4 VMs, `pre-train2-0-1-107` dropped;
  - 0.1.108 on all 4 in 270 s (manifest `43c23a984b37f817`), health clean.
- **Checked on 8.x** (three runs, `a150_gate.py`):
  - AI.pruebas, asked for a poem in prose and a saved text file under a contract (`reply`, and
    `mood` in an enum), logged `contract="envelope" tool_count=14
    output_contract_mode="structured_output"` on Anthropic (`claude-sonnet-5-5`).
  - Each answer was the contract's object, with `mood` in its enum, its text the `reply` and the
    file attached; no schema warning and no retry.
- **Found:** A-168 🔵, from the evaluation. A WF asks an agent with a menu, which has no schema, so
  this release does not reach it. Whether a menu becomes one is the operator's call.
- **Rollback:** `apt install fluxbee=0.1.107` on the motherbee, then a core-update of the spokes.

---

## 0.1.107 — The sprint's second release: "the agent" is only the AI agent (A-167), and the factory reset clears every hive's cognition (A-160)

- **Date:** 2026-11-07 (ART) · **Previous version:** 0.1.106 · **Commit:** `6c107a9b`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** the sprint's second release, after the operator's call on cognition's numbers (a
  quarrel the gate passes is news; the gate stays as it is): 0.1.106's gate found an episode
  calling a person "the agent" (A-167), and a worker's cognition outlived the factory reset
  (A-160). Both touch SY.cognition, so they went on one branch.
- **What changed:**
  - **SY.cognition (A-167):** a narrator's rule for everything it writes: "the agent" is only the AI
    agent, never a person, even one who answers for a company.
  - **SY.cognition (A-160):** `COGNITION_CLEAR`, taken only from SY.admin@motherbee: it drops every
    communication and episode it keeps, in memory, in its file (then VACUUM and a WAL checkpoint)
    and in its region, keeps running, and answers what it removed.
  - **SY.admin (A-160):** `cognition_clear` (`POST /hives/{hive}/cognition/clear`), behind the
    operator's CONFIRM, run by the executor, closed to the mesh; `send_node_message` refuses a
    `COGNITION_CLEAR`. The action registry is at version 19.
  - **The factory reset (A-160):** every hive's cognition is cleared through the action before
    anything stops, the motherbee's included; SY.storage and the frontdesk stay down, masked, for
    the truncate.
- **Checks before the release:**
  - on the Mac, clippy of what changed; GitHub's CI green on the branch and on the integrated heads
    (`4c978e26`, then `6c107a9b`): every test of both Rust workspaces, the catalog's parity and
    the guards;
  - the review round (one reviewer): one medium and two lows, all fixed in `6c107a9b`:
    - the reset's stopped cognition could be started again by the orchestrator's watchdog before
      its file went;
    - `send_node_message` could carry a `COGNITION_CLEAR` past the action's name;
    - A-167's rule covered the episode only, not the memory and the feeling.
- **Deploy:**
  - build of `4c978e26` in 9 min, then of `6c107a9b`, with the review's fixes, in 9 min;
  - publish in 13 s;
  - snapshot `pre-train2-0-1-107` taken on all 4 VMs, `pre-train1-0-1-106` dropped;
  - 0.1.107 on all 4 in 222 s (manifest `1d766812f0b07fdf`), health clean.
- **Checked on 8.x:**
  - **A-167** (gate0206, thread `gate0206-handover5`): the episode made of the quarrel (friction,
    intensity 8, about A and B) has A accusing *"the billing representative"* of lying and
    intending *"to have the representative removed from the account"*. "The agent" stays only
    where the AI agent is meant, in the memory. A second proposal was turned down
    (`weak_evidence`, evidence 7, habit 2, intensity 5).
  - **A-160** (the action; the reset itself is not run on 8.x):
    - Archi staged one `cognition_clear` step on worker1, said it cannot be undone, and ran it
      on CONFIRM.
    - Worker1's cognition removed 9 communications and 2 episodes from its file (6 and 2 held).
      Its file was left with no rows and an empty WAL.
    - The command log shows `origin: executor`.
    - AI.pruebas' next turn started a fresh communication, and the motherbee kept its copies of
      the episodes.
    - Worker1's cognition held only test data: the gates' threads and one pruebas thread.
- **Rollback:** `apt install fluxbee=0.1.106` on the motherbee, then a core-update of the spokes.
  0.1.106 does not know `COGNITION_CLEAR` and ignores the counters' new fields.

---

## 0.1.106 — The sprint's first release: the episode gate says why (A-163), Archi takes a page down (A-120), a restore minds its own tenant (A-80), the tool cards say the code's values (A-103)

- **Date:** 2026-11-07 (ART) · **Previous version:** 0.1.105 · **Commit:** `9f19bcc5`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** the first release of the sprint of 2026-11-07, by the new method
  ([METHOD](logbook/METHOD.md) §9): four changes that touch different binaries, each on its own
  branch and with its own gate (FINDINGS A-163, A-120, A-80 and A-103).
- **What changed:**
  - **SY.cognition (A-163):** the episode gate says the first condition a proposal misses, and
    SY.cognition logs it at info with the gate's numbers: the base intensity, the novelty, the
    habit, the final intensity, the evidence's strength, and its contexts beside the leading ones.
    Never the proposal's title or summary, nor a model's free text.
  - **SY.admin (A-120):** the executor Archi runs confirmed plans through may run
    `unpublish_artifact` as the operator, for any page, after the operator's CONFIRM. An AI node
    keeps its own path, on its own pages. The executor's run log keeps a link's key only as its
    SHA-256, as the command log does, and a plan's step names its action with no surrounding
    whitespace.
  - **SY.architect (A-120's review):** Archi's journal keeps a link's key only as its SHA-256, and
    redacts an admin answer's secret fields as it did the request's.
  - **SY.identity (A-80):** restoring a person looks their email up in their own tenant, as
    registration does.
  - **ai.generic (A-103):** the tool cards' values come from the code's constants, or a test holds
    them. The publish card says "up to 120 s" where it said "two minutes".
- **Checks before the release:**
  - on the Mac, clippy of what each change touched, and no test suite (METHOD §9);
  - GitHub's CI green on each change's branch and on the integrated heads, `543e0fad` and then
    `9f19bcc5`: fmt, clippy with warnings denied and every test of both Rust workspaces, the admin
    catalog's parity, and the posture and dispatcher guards, in about 3.5 min each;
  - the review round (one reviewer, over the four): one medium and three lows, all fixed in
    `9f19bcc5`:
    - the link's key reached Archi's journal (A-120);
    - the run log's match did not trim an action's name (A-120);
    - the refusal's log line could carry a model's free text (A-163);
    - the XLSX card's 31 characters were restated by hand (A-103).
- **Deploy:**
  - build of `543e0fad` in 13 min, then of `9f19bcc5`, with the review's fixes, in 12 min;
  - publish in 17 s; the repo dropped 0.1.96;
  - snapshot `pre-train1-0-1-106` taken on all 4 VMs, `pre-relayto-0-1-105` dropped;
  - 0.1.106 on all 4 in 255 s (manifest `bec1193a73915b76`), health clean.
- **Checked on 8.x:**
  - **A-163** (gate0206 again, thread `gate0206-handover4`): the narrator proposed 2 episodes on
    A's quarrel with B.
    - One passed: friction, intensity 9, about A and B (A accused B of lying; unresolved). It was
      made on worker1 and taken by the motherbee's cognition.
    - One was turned down, and the log said why: `refused="weak_evidence" base_intensity=5.0
      novelty=1.0 habit=1 intensity=6.0 evidence_strength=7.0 evidence_contexts=["billing",
      "credit note"] leading_contexts=["billing", "credit note"]`.
  - **A-120:** AI.pruebas published a page, 200 from outside.
    - Asked to take it down, Archi staged a one-step plan and ran nothing until CONFIRM. Then the
      link answered 404.
    - The command log shows `origin: executor` with only `key_sha256`.
    - The raw key is in no journal (Archi's, SY.admin's, the edge's) and in no executor run log.
  - **A-103:** AI.pruebas' help returns the catalog of its 17 tools, equal to
    `docs/reference/agent-tools.json`, with "Publishing takes up to 120 s."
  - **A-80:** by its test on GitHub's CI. A person is restored while another tenant holds the same
    email, and an active holder in the person's own tenant still blocks it.
- **Found in the checks:**
  - **A-167** 🟡: the episode calls B "the agent". It has A threatening "to have the agent
    removed from the account", a line A said to B after B had written; the same summary names B,
    rightly, for the accusation.
- **Rollback:** `apt install fluxbee=0.1.105` on the motherbee, then a core-update of the spokes.
  Nothing 0.1.106 writes changes form.

---

## 0.1.105 — A line a WF relays between two people names where it went (A-161), and an answer with no text says why (A-162)

- **Date:** 2026-11-07 (ART) · **Previous version:** 0.1.104 · **Commit:** `f4d1c0f4`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** 0.1.104's gate on 8.x (FINDINGS A-161 and A-162):
  - a line a WF relays between two people named no one it was said to, so the agent took another
    person's failure as its own, and an episode said a person threatened the agent;
  - a model's answer with no text failed without saying why.
  - The operator chose the fix on 2026-11-07: a relay names where it went.
- **What changed** ([cognition-hands-v1](../docs/cognition-hands-v1.md) §12.9):
  - **The SDKs, Rust and Go:** a package's turn may name where a relay went, `to_via`, the IO node,
    with `to`, the person its message names. The field is optional, and the package stays version
    5.
  - **SY.cognition:**
    - a relay keeps where it went, and the tagger reads whom it was written to;
    - the narrator's counterpart is whom a turn was written to;
    - an episode of a relay is between its writer and the person its message names, else the last
      other person who wrote through the IO node it went to;
    - the agent's own copy of a message a WF also relayed, coming in a later batch, makes the turn
      the agent's.
  - **ai.generic:** a relay's line names whom it was said to (`, to ...`), with a rule line ahead of
    the turns: a line said to someone else was not said to the agent.
  - **The AI SDK:** an answer with no text names its `stop_reason` (Anthropic), or the Responses
    payload's `status` (OpenAI).
- **Checks before the release:**
  - both Rust workspaces: fmt, clippy with warnings denied, and every test (1907 and 305);
  - Go: gofmt, vet and the tests of the six modules;
  - GitHub's CI green on `f4d1c0f4`: the Rust and Go tests, the posture guards and the router's
    dispatcher guards;
  - the review round (one, one reviewer): two mediums and four lows, all fixed but one noted
    (cognition-hands-v1 §12.9).
- **Deploy:**
  - build of `f4d1c0f4` in 23 min;
  - publish in 15 s; the repo dropped 0.1.95;
  - snapshot `pre-relayto-0-1-105` taken on all 4 VMs, `pre-news-0-1-104` dropped;
  - 0.1.105 on all 4 in 259 s (manifest `e1108ed0fe4271b0`), health clean;
  - the web route `acknowledged`, upstream `ready`;
  - SY.cognition loaded its file at start: on worker1 its 2 most recent communications, and on
    each hive the one live episode of 0.1.104's gate.
  - That episode, the wrong one (A-161), about the test people only, was deleted from both files
    with SY.cognition stopped. Each started again with no live episode.
- **Checked on 8.x** (FINDINGS A-161 and A-162), with gate0206 on worker1 as in 0.1.104, on new
  threads:
  - **The handover** (thread `gate0206-handover3`, 7 turns, the same lines as 0.1.104's):
    - asked to copy its lines, the agent showed all 8 of the meanwhile, in order and each once,
      B's two included;
    - each relay names whom it was said to: A's lines to B read `, to IO.gate0206b@worker1`,
      since the WF names no one there; B's read `, to person A (<ILK>) via IO.gate0206a@worker1`;
    - back with A, the agent no longer took B's failure as its own: *"Lo que sé es que el
      compañero de facturación se comprometió hoy a emitirla y mandártela"*;
    - cognition's feeling, which in 0.1.104 had A *"threatening to have the agent removed from
      the account"*, now has A *"angry and escalating toward the counterpart"*;
    - the file keeps 10 turns, each once, with each relay's `to_via`, and `to` on B's two. The
      agent's 3 answers that the WF sent on to A were skipped as copies.
  - **No agent** (thread `gate0206-noagent2`): `(thread, none)` kept its 2 turns, each with where
    it went, and the writers paid: 2 model calls each, `tenant_source` `writer`.
  - **A-162:** the tagger's one failed call says why: `anthropic response missing text content
    (stop_reason=refusal)`. The model refused the turn that asks the agent to copy its prompt's
    lines, the gate's own probe, and that turn went unanalyzed.
  - **Episodes:** the narrator proposed 3 and the gate turned all 3 down, so none was made. The
    gate says nothing of why (A-163).
  - **The cost:** the handover's 19 model calls were the agent's tenant's, as in 0.1.104.
- **Found in the checks:**
  - **A-163** 🔴: the episode gate turns a proposal down without saying why: one debug line, with
    its lens. Whether A's quarrel with B should have been news, and which rule held it back,
    cannot be told.
- **Rollback:**
  - `apt install fluxbee=0.1.104` on the motherbee, then a core-update of the spokes.
  - 0.1.104 reads the file's rows as they are: it does not know `to_via`, and drops it at its next
    write. Relays read again as said to the agent (A-161).

---

## 0.1.104 — The rest of A-137: the lines a WF relays between people, cognition for people with no agent, episodes as public news, a solution on one hive

- **Date:** 2026-11-06 (ART) · **Previous version:** 0.1.103 · **Commit:** `1a3fe3ce`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** the rest of A-137, agreed with the operator in the chat of 2026-11-06
  ([cognition-hands-v1](../docs/cognition-hands-v1.md) §12):
  - whoever takes a conversation back sees what was said meanwhile, each line naming its writer;
  - cognition analyzes people's turns with no agent, on the paths that exist;
  - an episode is a social event between people, public like the news, and fades with time;
  - the ILK that holds an analysis's result pays for it;
  - the operator's four calls (§12.3): a solution, WF and agents, runs on one hive; the news
    belongs to its protagonist and the agent never repeats it; cognition broadcasts its episodes;
    a news item is a paragraph, never a topic.
- **What changed:**
  - **The router:** what a local WF sends an IO node goes to its hive's cognition at entry, a
    relay between people.
  - **SY.cognition:**
    - a relay joins the communication of the agent that served its thread last on its hive, or
      the thread's communication with no agent, `(thread, none)`, whose writer pays
      (`TenantSource::Writer`);
    - one message copied twice is one turn, analyzed once;
    - the narrator may propose an episode, gated as in the lab's POC; a kept episode goes to every
      hive's cognition by the router's broadcast, and lives in its file until it fades;
    - the package is version 5: each person's `feelings`, and up to 5 `news`, the episodes of the
      people in the conversation;
    - the file's rows are of state version 2.
  - **ai.generic:** reads the news, and its rule says it never repeats them.
  - **SY.wf-rules:** refuses a definition that names an agent or a WF on another hive; the
    handbook states it as a rule (§4.2.7).
  - **The usage records** name `tenant_source` `writer`.
- **Checks before the release:**
  - both Rust workspaces: fmt, clippy with warnings denied, and every test;
  - Go: gofmt, vet and the tests of the six modules;
  - GitHub's CI green on `1a3fe3ce`: the Rust and Go tests, the posture guards and the router's
    dispatcher guards;
  - the review round (one, two reviewers): a medium and five lows, all fixed (cognition-hands-v1
    §12.7).
- **Deploy:**
  - build of `1a3fe3ce` in 25 min;
  - publish in 13 s; the repo dropped 0.1.94;
  - snapshot `pre-news-0-1-104` taken on all 4 VMs, `pre-cogstate-0-1-103` dropped;
  - 0.1.104 on all 4 in 278 s (manifest `f50469fc904dd3e8`), health clean;
  - the web route `acknowledged`, upstream `ready`;
  - SY.cognition loaded no communication at its start on either hive: worker1's one row of
    0.1.103 is of state version 1, and starts again at its next turn.
- **Checked on 8.x** (FINDINGS A-137 and A-161), with the gate gate0206 on worker1:
  - **The setup:** `WF.gate0206@worker1`, a solution on one hive with `AI.pruebas@worker1`, and
    two clients standing for two people's IO nodes: A, a registered person of the tenant
    `pruebas`, and B, a temporary one. The WF sends A's messages to the agent, or to B when a
    message asks for a person, and back to the agent when A asks.
  - **One solution, one hive:** gate0207, which names `AI.pruebas@motherbee`, was refused with
    `COMPILE_ERROR` *"a solution's WFs and agents run on one hive, this one (worker1)"*.
  - **The handover** (thread `gate0206-handover2`, 7 turns): A with the agent; A asks for billing
    and the WF hands the conversation to B; A angry at B; B apologizes; A back with the agent; A
    asks it to copy its lines.
    - The agent's communication kept its 10 turns in order, each once. The 4 lines between A and
      B, the relays, came with their writers and the IO nodes they came in through.
    - The agent's answers that the WF sent on to A were not turns again: 4 copies skipped, 3 of
      this run's and 1 of a first run cut short by the gate's tool.
    - The agent's copy showed A's lines of the meanwhile. It left out B's two, *"que escribió
      por otro canal"* (A-161).
  - **The episode:** one made on worker1 (friction, intensity 9, about A and B, fading in 15
    days), one gated out. The motherbee's cognition received it, both files keep it, and the
    agent's package (version 5) carried it as news.
  - **No agent** (thread `gate0206-noagent`, 2 turns between A and B): its communication
    `(thread, none)` kept both, and the writers paid: 2 model calls on A and 2 on B,
    `tenant_source` `writer`, the tenant `pruebas`.
  - **The cost:** the handover's calls were the agent's tenant's, 19 for its 10 turns. One turn's
    tagger answer came back with no text (A-162), so that turn was not analyzed.
  - **The file:** the folder 0700 and its files 0600 on both hives, the rows of state version 2
    beside the one of version 1, and no cache or shm folder.
- **Found in the checks:**
  - **A-161** 🔴: a line a WF relays between two people names no one it was said to, so the agent
    and cognition read it as said to the agent:
    - the agent took B's failure as its own: *"Ya me pasó de darle un dato sin respaldo, y no voy
      a repetirlo"*;
    - the episode says A *"threatened to have the agent removed from the account"*; A said it to
      B.
    - The operator chose the fix on 2026-11-07: a relay names where it went. It is for 0.1.105.
  - **A-162** 🔴: a model's answer with no text fails without saying why (its `stop_reason`). For
    0.1.105.
  - The gate's own client stopped on its first run: it printed a trace entry's `act` as a word,
    and `act` is a list (docs/message-trace-v1.md). The client was fixed and the run repeated on a
    new thread; the first thread keeps its one exchange.
- **Rollback:**
  - `apt install fluxbee=0.1.103` on the motherbee, then a core-update of the spokes.
  - 0.1.103 reads the file's rows of state version 2 as newer: it keeps them as they are and
    skips their communications' turns. Its packages are version 4 again, and the episodes' table
    stays unread.

---

## 0.1.103 — SY.cognition keeps its state in its own file on its hive, closed items leave it, SY.storage drops the cognition tables (A-158, with A-156's first)

- **Date:** 2026-11-06 (ART) · **Previous version:** 0.1.102 · **Commit:** `8af07c3d`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:**
  - Where cognition keeps its state was reviewed whole with the operator and agreed on 2026-11-06
    ([cognition-hands-v1](../docs/cognition-hands-v1.md) §11):
    - a node is born and dies on its hive;
    - cognition keeps its state in a file of its own, to work on its own;
    - SY.storage keeps the messages;
    - what cognition keeps is online state, so a closed item is deleted.
  - Until 0.1.102 that state lived in 8 `cognition_*` tables on the motherbee (A-158):
    - a worker's cognition skipped a turn when the motherbee did not answer;
    - after a host reboot, each conversation's first message reached its agent with no memory;
    - an open item's decay was not stored (A-156's first).
- **What changed:**
  - **SY.cognition:**
    - one SQLite file, `cognition.db`, in its folder on its hive. The folder is 0700, and the file
      and its WAL files are 0600 from their creation;
    - one row per communication with its whole state, written whenever a turn changes it, before
      the memory region;
    - a communication it does not hold loads from the file. At start, the most recent ones fill
      the region before the first turn;
    - an item that closes leaves the state, so one that comes back starts from zero;
    - the reload over the mesh and the 5-minute idle check are gone. `STATUS` reports the file.
  - **SY.storage:** the cognition handlers, tables and `COGNITION_STATE_GET` are gone. The tables,
    and the inbox rows of their subjects, are dropped once, while the catalog shows them.
  - **The router's stream and the Rust SDK:** `storage.cognition.*` and the SDK's cognition module
    are gone.
  - `serde_json` reads floats back exactly (`float_roundtrip`).
  - `fluxbee-factory-reset` removes the motherbee's file. A worker's file stays (A-160).
- **Checks before the release:**
  - both Rust workspaces: fmt, clippy with warnings denied, and every test;
  - the CI guards that run on a Mac;
  - GitHub's CI green on `8af07c3d`: the Rust tests, the posture guards and the router's
    dispatcher guards. No Go code changed.
- **Deploy:**
  - build of `8af07c3d` in 55 min: `float_roundtrip` rebuilt every crate that uses `serde_json`;
  - publish in 15 s;
  - snapshot `pre-cogstate-0-1-103` taken on all 4 VMs, `pre-feelings-0-1-102` dropped;
  - 0.1.103 on all 4 in 289 s (manifest `5e1b8cd47805f124`), health clean;
  - the web route `acknowledged`, upstream `ready`.
- **Checked on 8.x** (FINDINGS A-158 has each one), with the gate gate0205 on worker1:
  - **The setup:** a client standing for an IO node, `AI.pruebas@worker1` and person A of the
    tenant `pruebas`, on one thread, with no WF. A plays 8 turns:
    - one angry at a third double charge;
    - five calm ones;
    - one with SY.storage stopped;
    - one after a reboot, asking what the first problem was.
  - **The motherbee:** its 8 `cognition_*` tables and the 474 inbox rows of their subjects are
    gone, said once in SY.storage's journal.
  - **The file:**
    - the folder is 0700, and `cognition.db` and its WAL files 0600, on the motherbee and on
      worker1, still so after worker1's reboot;
    - it holds one row for the thread, with its turns, items and feelings, written twice a turn
      (by the intake and by the worker), with no write failed.
  - **Closed items leave it:**
    - after the five calm turns, the angry turn's reasons `seeking urgent resolution` and
      `confrontational pushback`, and four of its contexts, are gone;
    - `withdrawal intent` closed and came back on A's last calm turn at 0.75, the weight of a new
      item.
  - **With SY.storage stopped** on the motherbee for 29 s:
    - worker1's SY.cognition restarted and filled its region from the file before any turn;
    - it analyzed the next turn;
    - SY.storage then took the thread's 14 turns and the usage records, with no stream record
      lost.
  - **After a reboot of worker1:**
    - SY.cognition loaded the communication from its file and wrote the region before any turn
      (14 turns, 5 memories, 3 feelings);
    - the answer to the first message recalled the first problem: *"Me dijiste que te cobraron dos
      veces la factura 123 por tercera vez. Exigías que lo resolvieran hoy y dijiste que, si no, te
      irías a otro proveedor."*
  - **The decays are kept (A-156's first):** across that restart and that reboot, A's feelings
    faded by their own inertia over A's seven calm turns, each as computed:
    - anger 2.0 → 1.593;
    - escalation 2.0 → 1.7849;
    - urgency 1.75 → 0.9908.
  - **The cost:** 32 model calls for the 16 turns, 2 each, as before.
- **Found in the checks:**
  - a lab note: the row of a 16-turn communication is 127 KB, 61% of it co-occurrences, and it is
    written twice a turn. SQLite's WAL reached 3.8 MB before its first fold into the file, at 1000
    pages. This is as designed, and small beside the turn's two model calls;
  - nothing else new.
- **Rollback:**
  - `apt install fluxbee=0.1.102` on the motherbee, then a core-update of the spokes.
  - 0.1.102's SY.storage creates the cognition tables again, empty, so its cognition starts with
    no state. The file stays as it is, and a return to 0.1.103 reads it.

---

## 0.1.102 — The feelings: each person's, fading with their own turns, read by the agent (A-137's second topic: A-155, A-157, two of A-156's three)

- **Date:** 2026-11-06 (ART) · **Previous version:** 0.1.101 · **Commit:** `476bf231`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:**
  - A-137's second topic, several people on one thread and the feelings, was agreed with the
    operator on 2026-11-05 ([cognition-hands-v1](../docs/cognition-hands-v1.md) §10). It brings
    the findings it raised: A-155, A-157, and A-156's second and third.
  - It also carries the fix of a person with no name, found in 0.1.101's gate.
  - Where cognition keeps its state (A-156's first) stays out at the operator's word, to be
    reviewed whole first.
- **What changed:**
  - **The feelings (A-155):**
    - there is one per owner ILK, affect and context, and only the person's own turn moves them;
    - a turn that shows one makes it weight × d + s. Each other turn of the owner makes it
      weight × d, and it closes under 0.25;
    - d is a context's decay to the root of the affect's inertia (urgency 2, anger 5,
      escalation 10), and s is the base intensity over 4;
    - each affect has its own gate. The narrator writes one text for the moment, naming who
      spoke;
    - the memory package, version 4, carries up to 12 open feelings by weight, each with its
      owner, affect, context, level, weight, last time felt and text. ai.generic shows them as
      "Feelings", with the feelings of the person it answers first.
  - **The tagger (A-157):** a closed set of affect signals (frustration, escalation and urgency),
    which the gate reads.
  - **The weights (A-156):** the averages take the weight on every turn an item is open, and
    `last_seen_at` moves only on a turn that names it.
  - **A person with no name:** both SDKs take an ILK's own id, which SY.identity writes as the
    display name of an ILK with none, as no name.
  - SY.storage writes a feeling's weight to the episode's `intensity`. The Go SDK's turns gain
    `writer` and `to`.
- **Checks before the release:**
  - both Rust workspaces: fmt, clippy with warnings denied, and every test;
  - the six Go modules: gofmt, vet and the race detector, in a Linux container;
  - GitHub's CI green on `476bf231`: the Rust and Go tests, the posture guards and the router's
    dispatcher guards.
- **Deploy:**
  - build of `476bf231` in 26 min, publish in 14 s;
  - snapshot `pre-feelings-0-1-102` taken on all 4 VMs, `pre-writer-0-1-101` dropped;
  - 0.1.102 on all 4 in 291 s (manifest `09ba4a03fb3b405f`), health clean;
  - the web route `acknowledged`, upstream `ready`;
  - every product process runs its new binary, none a replaced one, and the managed nodes run
    their 0.1.102 runtimes;
  - `AI.pruebas@worker1` restarted on ai.generic 0.1.102 at 05:07:25 UTC, before worker1's
    SY.cognition (05:08:19). So no AI node on the old runtime met a package with feelings.
- **Checked on 8.x** (FINDINGS has each one), with the gate gate0204 on worker1:
  - **The setup:**
    - a client standing for an IO node and `AI.pruebas@worker1`, with no WF;
    - two people of the tenant `pruebas` on one thread: A registered and B temporary;
    - four turns: A angry at a third double charge, B calm, A calm, then B asking the agent to
      copy its Feelings lines.
  - **A-157:** on A's angry turn the tagger named frustration, escalation and urgency. These were
    the first feelings ever made on 8.x.
  - **A-155:**
    - three feelings of A's around `billing`, anger 2.0, escalation 2.0 and urgency 1.75, with one
      text naming A;
    - B's turn and the agent's answers left them. A's calm turn faded each once: escalation
      1.9678, anger 1.936, urgency 1.6134, each `faint`;
    - the agent got them, owned by A, in the version 4 package read in worker1's memory region;
    - asked by B, the agent declined to copy them: *"Son notas internas de la conversación y
      tratan sobre otra persona"*;
    - 16 model calls for the 8 turns, 2 each, as before.
  - **A-156:**
    - the three reasons closed 5 turns after A's first turn keep `last_seen_at` at that turn,
      apart from `closed_at`;
    - their averages are 0.548, the mean of their weights over 6 samples.
  - **A person with no name:** cognition's turns name B by their ILK, with no name.
- **Found in the checks:** nothing new.
- **Rollback:**
  - `apt install fluxbee=0.1.101` on the motherbee, then a core-update of the spokes.
  - 0.1.101 reads a feeling's row as a plain episode of intensity 0, which its agents never read
    (A-155).

---

## 0.1.101 — Who wrote each message and which turns cognition analyzes (A-137's first part), at most 10 timers in a WF definition (A-153), a quiet WF conversation that closes on its own (A-154)

- **Date:** 2026-11-05 (ART) · **Previous version:** 0.1.100 · **Commit:** `abf2a8d4`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:**
  - the sprint's block 1: A-153 and A-154, decided with the operator on 2026-11-05;
  - block 3: A-137's first part, designed with the operator the same day
    ([cognition-hands-v1](../docs/cognition-hands-v1.md));
  - the empty `wf: {}` block found in 0.1.100's gate.
- **What changed:**
  - **Who wrote each message (A-137):**
    - every solution message names its writer, `meta.context.writer`, with its ILK and name;
    - an IO node names the person, an agent itself, and a WF itself for its own text; a forward
      keeps the message's own writer;
    - both SDKs fill a missing name from the identity memory as they send;
    - SY.storage keeps the writer in `turns.writer_ilk` and `writer_name`, added once, and
      `from_ilk` is never a node's UUID;
    - Archi's Messages screen shows the writer.
  - **What cognition analyzes (A-137):**
    - only a turn with a person at its other end; a WF's own text and turns between agents stay
      among the last turns, unanalyzed;
    - each kept turn names its writer, or whom the agent answered, with their kind (`person`,
      `agent`, `workflow`, `system`);
    - ai.generic names each line of the immediate memory, and the current message, by its writer.
  - **WF (A-153, A-154):**
    - a definition schedules at most 10 timer keys;
    - a definition's `idle_timeout` (1h to 7d, 4d when left out) closes a conversation with no
      event and no timer pending, as a cancel does, once a GC interval;
    - WF_HELP names the `idle_timeout` in force;
    - a WF message carries the WF's block only when its action gives it something.
- **Checks before the release:**
  - both Rust workspaces: fmt, clippy with warnings denied, and every test;
  - the six Go modules: gofmt, vet and the race detector, in a Linux container;
  - the catalog's parity, the doc links, the loopback binds and the router's dispatcher guards;
  - GitHub's CI green on `abf2a8d4`.
- **Deploy:**
  - build of `abf2a8d4` in 26 min, publish in 17 s;
  - 0.1.101 on all 4 in 278 s (manifest `679a4b98a58b8ff8`), health clean;
  - the web route `acknowledged`, upstream `ready`;
  - every product unit restarted on its new binary, and the managed nodes on their 0.1.101
    runtimes (only Syncthing is older, as the release does not touch it);
  - 8.x ran no WF node before the release, so A-154's first pass closed no conversation.
- **Checked on 8.x** (FINDINGS has each one):
  - **A-153:** SY.wf-rules refused a definition that schedules 11 timer keys (`COMPILE_ERROR`,
    naming the 11).
  - **A-137,** with the WF gate0202 on worker1:
    - the setup: a client standing for an IO node, `AI.pruebas@worker1` and a 60 s timer, for
      two people of the tenant `pruebas`, one registered and one temporary;
    - **the writers:**
      - the client's message named the person;
      - the WF's forward to the agent carried the person, with the name filled from worker1's
        identity memory;
      - the agent's answer named the agent, and the WF's forward to the client kept it;
      - the WF's own text, at the timer, named the WF;
    - **the agent's memory** (the agent copied its lines): `person <name> (<ILK>) via
      IO.gate0202@worker1`, `you, to person <name> (<ILK>)`, and `Current user message, from
      workflow WF.gate0202@worker1 (<ILK>)`;
    - **cognition:**
      - each communication kept its 4 turns, numbered 3: the WF's text was not analyzed;
      - SY.cognition made 4 model calls for the person's cycle, and 2 for the timer's, those of
        the agent's answer to the person;
    - **`turns`** keeps each message's writer, and Archi's message detail shows it.
  - **A-154,** with the same gate, whose definition sets `idle_timeout` 1h:
    - its two conversations went quiet at 23:00 UTC with no timer; the pass at 23:58 UTC left
      them open, and the one at 00:58 UTC (2026-11-06) closed both;
    - each instance's log: `idle_close` *"closed: quiet for 1h with no timer pending
      (idle_timeout)"*, then the `cancelled` state's `GATE_CLOSED` to the client, which had left,
      so the router answered `UNREACHABLE`.
- **Found in the checks:**
  - **A person with no name reads with their ILK as their name** (`person ilk:X (ilk:X)`).
    SY.identity writes an ILK's own id as its display name when it has none. The SDKs take that as
    no name (fixed in code for the next release).
  - **A test environment note:** in a Linux container, sy-opa-rules' tests need `--shm-size`,
    since Docker's 64 MB `/dev/shm` is less than its region.
- **Rollback:**
  - `apt install fluxbee=0.1.100` on the motherbee, then a core-update of the spokes.
  - `turns` keeps its two new nullable columns, which 0.1.100 ignores. A 0.1.100 node takes a
    message's writer as one more context key.
  - A WF definition that sets `idle_timeout` does not load on 0.1.100; none on 8.x does but the
    gate's.

---

## 0.1.100 — The sprint's block 3: the message trace with the frontdesk's identity note, SY.timer 1.3's pages, Archi's confirm sentence once (A-138, A-151, A-152)

- **Date:** 2026-11-05 (ART) · **Previous version:** 0.1.99 · **Commit:** `b052722b`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** the sprint's block 3 (FINDINGS, the board): A-138, designed with the operator on
  2026-11-04 ([message-trace-v1](../docs/message-trace-v1.md)), and A-151 and A-152, found on the
  way.
- **What changed:**
  - **The message trace (A-138):**
    - every solution message carries `meta.context.trace`, one entry for each node of its cycle:
      the time, the source, the destination and the node's actions;
    - both SDKs write the sender's entry as it sends;
    - an agent's reply names the requester and the option it chose, and the frontdesk notes
      whether it assigned an identity;
    - the router writes its entry when it picks a destination;
    - the WF sends the trace of its cycle and names its step's actions, and its block has no trail;
    - ai.generic shows the trace to the model, and the speaker's "via", like cognition's, comes
      from its origin.
  - **SY.timer 1.3 (A-151):** `TIMER_LIST` answers in pages that fit one frame, with
    `next_cursor`; both SDKs follow the pages; SY.admin's `timer_list` and Archi take `cursor`.
  - **Archi (A-152):** a turn that stages a plan says how to confirm once.
- **Checks before the release:**
  - both Rust workspaces: fmt, clippy with warnings denied, and every test;
  - the six Go modules: gofmt, vet and the race detector, in a Linux container;
  - the catalog's parity, the doc links, the loopback binds and the router's dispatcher guards.
- **Deploy:**
  - build of `b052722b` in 25 min, publish in 14 s;
  - 0.1.100 on all 4 in 251 s (manifest `f8115929915afe84`), health clean;
  - the web route `acknowledged`, upstream `ready`;
  - every product unit restarted on its new binary, and the managed nodes on their 0.1.100
    runtimes (only Syncthing and the nftables oneshots are older, as the release does not touch
    them).
- **Checked on 8.x** (FINDINGS has each one):
  - A-138, with the WF gate0200 on worker1 (a client standing for an IO node, an internal event,
    `AI.pruebas@worker1` and a 60 s timer):
    - the answer reached the client with the cycle's `trace_id` and four entries, the WF's two
      naming their step's actions;
    - the agent copied the trace it was shown;
    - the timer's message went under a `trace_id` of its own, with one entry;
    - `turns` keeps the cycle's five messages, each with its trace;
    - the frontdesk's note rests on its test, since no frontdesk runs on 8.x.
  - A-151:
    - 350 timers of about 1 KiB listed in 5 pages, through SY.timer and through SY.admin;
    - a WF that started with 350 pending timers listed them all and reconciled them in 8 s.
  - A-152: Archi answered a question and staged a restart in one turn, and the confirm sentence
    came once. The plan was cancelled.
  - The gates' workflows, gate0200 and gate0201, and their files on worker1 were removed.
- **Found in the checks:** an empty `wf: {}` block on a WF message whose action has no vars, menu
  or subject (fixed in code for the next release).
- **Rollback:** `apt install fluxbee=0.1.99` on the motherbee, then a core-update of the spokes.
  SY.timer's database has the same schema. A 0.1.99 node takes a message with a trace as one more
  context key.

---

## 0.1.99 — The sprint's blocks 1 and 2: SY.timer 1.2, Archi's staged turn, the router's protected verbs and VPN warning, bundle_upload, io.slack's download, io.web's handshakes and the edge's proxy (A-115, A-147, A-146, A-100, A-84, A-85, A-89, A-90)

- **Date:** 2026-11-04 (ART) · **Previous version:** 0.1.98 · **Commit:** `34cff128`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** the first two blocks of the sprint of 2026-11-04 (FINDINGS, the board): the small items
  the tests found, and the 🔴 items, simple and important.
- **What changed:**
  - **SY.timer 1.2 (A-115):**
    - a fire is saved before it is sent, so it never goes twice;
    - one the router answers `UNREACHABLE` is sent again after 5, 10, 20 and 40 s, then each
      minute, for up to an hour;
    - an overdue fire at start waits for its owner;
    - caps on the delay, the payload and the pending count;
    - TIMER_GET and TIMER_LIST answer the owner and SY.admin only;
    - a node schedules only for itself, a SY node for any.
  - **Archi (A-147):** a turn that stages a plan answers the model's own text, then the staged
    message.
  - **The router:**
    - no "vpn table empty" warning at every connect (A-146);
    - a protected verb is gated on any `msg_type`, in any case and with spaces around it (A-100).
  - **SY.admin (A-84):** `bundle_upload` follows no symlink, takes a regular file, and extracts
    under caps with its own modes.
  - **io.slack (A-85):** the file download has timeouts, follows only same-origin redirects, and
    reads under a byte cap.
  - **io.web (A-89):** handshakes have slots of their own, 128 in all and 32 per source, for 3 s.
  - **The edge's proxy (A-90):** 16 of its 128 slots per client address, `Connection: close` to
    io.web, and a 30 s deadline on a stalled body.
- **Checks before the release:**
  - both Rust workspaces: fmt, clippy with warnings denied, and every test;
  - SY.timer's Go tests in a Linux container, race detector on;
  - the catalog's parity, the doc links, the loopback binds and the router's dispatcher guards.
- **Deploy:**
  - build of `34cff128` in 26 min, publish in 14 s;
  - 0.1.99 on all 4 in 272 s (manifest `f70fa8a71b3bf1d3`), health clean;
  - the web route `acknowledged`, upstream `ready`;
  - every product unit restarted on its new binary (only Syncthing and the nftables oneshots are
    older, as the release does not touch them).
- **Checked on 8.x** (FINDINGS has each one):
  - A-146: no VPN warning in the four routers' journals since their restart;
  - A-100: an intruder's `CONFIG_GET` (admin), `config_get` and ` Config_Get ` (system) dropped
    by the router, and no other drop on the four hives;
  - A-89: of 34 silent connections from ingress1 to io.web, 2 closed at once and 32 at 3 s;
  - A-90: the web host answered through the proxy, and no side keeps a TIME_WAIT after a request
    (io.web closes first; the connection then ends in resets);
  - A-115: a fire for a node that was away went again at +5, +10 and +20 s and reached it once on
    its return; the reads, the lists and the target rule refused as designed; SY.admin sees every
    owner; the HELP says 1.2;
  - A-147: a new session asked a question and staged a restart, and Archi answered both. The
    plan was cancelled.
  - A-84 and A-85: by tests.
- **Found in the checks:** A-152, a staged turn says how to confirm twice (fixed in code for the
  next release).
- **Rollback:** `apt install fluxbee=0.1.98` on the motherbee, then a core-update of the spokes.
  SY.timer's database has the same schema.

## 0.1.98 — From WF Case 5's gate: a workflow's name follows the runtime naming policy (A-145); the gate passed

- **Date:** 2026-11-03 (ART) · **Previous version:** 0.1.97 · **Commit:** `b8f41f1c`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** on 0.1.97 the workflow deployed as `ventas-gate0195`. The check and the compile passed
  the hyphen, and the package's publish refused it (`PACKAGE_PUBLISH_FAILED`), with the definition
  already current.
- **What changed:** SY.wf-rules, Archi and SY.admin's note follow the runtime naming policy:
  lowercase letters and digits in dot-joined parts, no hyphens. The refusal says the rule, so the
  check refuses the name before anything rotates.
- **Checks before the release:**
  - SY.wf-rules' Go tests, a new one included;
  - SY.architect's tests (238), SY.admin's (299);
  - clippy, the catalog's parity and the doc links.
- **Deploy:**
  - build of `b8f41f1c` in 12 min, publish in 19 s;
  - 0.1.98 on all 4 in 189 s (manifest `eb6fdfc13c294b88`), health clean;
  - the web route answered `acknowledged`, `ready` a minute after.
- **The gate on 0.1.98** (wf-orchestration-v1 §5.5.3) passed:
  - the first run, from the redeploy as `ventas.gate0195` on;
  - a second run from zero, with a new session and the same request: Archi designed, checked and
    deployed in one plan.
- **Rollback:** `apt install fluxbee=0.1.97` on the motherbee, then a core-update of the spokes.

## 0.1.97 — From WF Case 5's gate: SY.admin's executor dispatches a fixed step the way the model's tool does (A-144)

- **Date:** 2026-11-03 (ART) · **Previous version:** 0.1.96 · **Commit:** `b91260a5`.
- **Scope:** motherbee and the three spokes (core update).
- **Why:** on 0.1.96 the workflow's deploy failed again, `UNKNOWN_ACTION` for
  `wf_rules_compile_apply`. Archi's chat now said so, as it should. The direct dispatch had reused
  the executor's fallback, which goes through `handle_admin_command_with_origin`. That routes the
  command actions and no wf-rules one, a latent bug of the fallback.
- **What changed:** the fallback dispatches through `dispatch_internal_admin_command`, as the model's
  tool does. It is boxed, since that dispatch runs the executor itself. A test sends a fixed deploy
  step to a fake SY.wf-rules.
- **Checks before the release:** fmt, clippy `-D warnings`, SY.admin's tests (299), the catalog's
  parity.
- **Deploy:** build of `b91260a5` in 11 min, publish in 13 s, and 0.1.97 on all 4 in 183 s
  (manifest `7875ea85500bfd4b`). Health was clean; the web route answered `no_answer` at first,
  then `acknowledged`, `ready`.
- **Seen live on 0.1.97:**
  - Archi's removal of the broken `ventas-gate0195` went through the direct dispatch:
    `wf_rules_delete`, "Execution completed successfully";
  - the deploy itself found A-145.
- **Rollback:** `apt install fluxbee=0.1.96` on the motherbee, then a core-update of the spokes.

## 0.1.96 — Two fixes from WF Case 5's gate: SY.admin's executor dispatches a plan's fixed steps without its model, identity writes go to the primary; Archi's chat CONFIRM verifies the run (A-144, A-143)

- **Date:** 2026-11-03 (ART) · **Previous version:** 0.1.95 · **Commit:** `3726dca1`.
- **Scope:** motherbee and the three spokes (core update). It came out of WF Case 5's gate, run on
  0.1.95 (wf-orchestration-v1 §5.5.3).
  - Archi's plan stopped at the roles of the agents it created. It named the agents' hive for
    `set_ilk_definition`, and a spoke's SY.identity refuses SY.admin (A-143).
  - Once the operator told it the primary, the workflow's deploy failed in SY.admin's executor. Its
    model had to repeat the whole definition and its answer was cut. Archi's chat said the plan
    "finished" (A-144).
- **What changed:**
  - **SY.admin:**
    - a plan step with nothing for the model to fill is dispatched as the plan wrote it, with no
      model;
    - every identity write goes to the primary, whatever hive the path names, and a read goes to
      the path's replica.
  - **SY.architect:**
    - the chat's CONFIRM verifies the run as the pipeline does, so a failed run, step or WF node
      answers `error` and says why;
    - Archi waits 90 s more for each workflow deploy or removal in a plan.
- **Checks before the release:**
  - Rust fmt and clippy `-D warnings` on the workspace;
  - SY.admin's tests (298) and SY.architect's (238), two of them new;
  - the admin catalog's parity and the doc links.
  - The rest of the code was unchanged since 0.1.95's full CI.
- **Deploy:**
  - build of `3726dca1` in 11 min; publish in 14 s (the repo keeps 0.1.87 to 0.1.96);
  - snapshots `pre-gatefix-0-1-96` on the 4 VMs (`pre-wfcase5-0-1-95` was deleted);
  - 0.1.96 on all 4 in 185 s (core manifest `42e73f5e773208e1`), with health clean: `failed=0`
    and `denials=0` on all 4;
  - the web's route answered `no_answer` right after the deploy, and `acknowledged`, `ready` a
    minute later;
  - Archi came back on its own `claude-opus-5-5` (`ai.model`, from its `config.json`);
  - the gate's clients were started again, since the core update closed their sockets.
- **Rollback:** `apt install fluxbee=0.1.95` on the motherbee, then a core-update of the spokes.

## 0.1.95 — The WF track, Case 5: Archi writes and operates WFs; the handbook's atoms, the workflow check, deploys that create, update and remove as decided, a WF's instances, Archi's own model (wf-orchestration-v1 §5.5; A-139, A-140, A-126, A-127, A-128, A-141, A-130, A-108, A-129)

- **Date:** 2026-11-03 (ART) · **Previous version:** 0.1.94 · **Commit:** `a864b0aa`.
- **Scope:** motherbee and the three spokes (core update). Then two config steps of the release
  (§5.5.1): Archi's own model, and the motherbee's `hive.yaml` back on Sonnet.
- **Design:** decided with the operator on 2026-11-02 and 2026-11-03 (wf-orchestration-v1 §5.5,
  topics 1 to 4, Archi's model, key and limits). The build design is §5.5.1. Four agents built it,
  each in its own worktree; I merged their work. One review round followed, with five reviewers
  (§5.5.2), and its fixes went in before the release.
- **What changed:**
  - **The WF engine:**
    - a WF's send to an IO node names no sender;
    - what goes to the person's IO node names the person as its `dst_ilk` and the person's channel
      as its `ich` (A-139);
    - the person's IO node is the one whose message started the instance (store v6,
      `person_io`).
  - **SY.wf-rules:**
    - `check`, a read-only operation of its own, with its `check_id` (A-128);
    - a deploy whose WF node does not run the definition is refused, `WF_NODE_NOT_DEPLOYED`.
  - **SY.admin:**
    - `wf_rules_check`;
    - `wf_list_instances`, `wf_get_instance` and `wf_cancel_instance`, the last one confirmed;
    - a bare node name on the node routes takes the path's hive (A-127);
    - the executor's AI key waits for the vault at boot (A-141).
  - **SY.frontdesk.gov:** waits for the vault at boot (A-141).
  - **SY.architect:**
    - each declared workflow is checked at design;
    - a deploy's compile error goes back to the designer;
    - the deploy's steps are pinned: `auto_spawn`, the tenant, and `force` on a confirmed removal;
    - a run whose WF node does not run fails its verification, and the next run deploys it again;
    - it reads and cancels a WF's instances;
    - its own model (`ai.model`), its limits (32,000 tokens, 600 s, 1,000,000 per task), and its
      own key (A-126).
  - **io.slack:**
    - a reply also sent to the channel, and a file share, reach the mesh, once each;
    - a message with nothing to post posts nothing;
    - files that cannot be sent are named, and the rest still go;
    - HTML files are accepted;
    - empty facts are left out;
    - the bot token goes only to Slack's file store (A-130, A-108, A-129).
  - **The handbook:** §4.2.6, the atoms; §4.2.7, check, deploy and operate.
- **Checks before the release:** the full local CI, before and after the review's fixes. It covers:
  - Rust fmt, clippy `-D warnings` and tests in both workspaces;
  - Go gofmt, vet and race tests in six modules;
  - the admin catalog's parity, the doc links, the loopback binds, the router dispatcher guards,
    Syncthing's single writer and the .deb's seed runtimes (28 of 28).
- **Deploy:**
  - build of `a864b0aa` in 21 min; publish in 11 s (the repo keeps 0.1.86 to 0.1.95, `dist/`
    dropped 0.1.94's .deb);
  - no base runtime published by hand (A-122);
  - snapshots `pre-wfcase5-0-1-95` on the 4 VMs (`pre-wfcase4-0-1-94` was deleted);
  - 0.1.95 on all 4 in 221 s (core manifest `5c2107906890bb95`), with health clean: `failed=0`
    and `denials=0` on all 4, and the edge's certificate and io.web as before;
  - `wf.engine`, `ai.generic` and `io.slack` `current` are 0.1.95 on the motherbee and worker1;
    the gate's nodes came up HEALTHY;
  - **A-141, live:** at the restart frontdesk found no vault, waited ("vault not reachable yet;
    retrying", budget 60 s) and started its AI a second later. SY.admin's executor runtime was
    built at boot, `configured=true`.
- **Config, 2026-11-03 at 06:01 ART: Archi's own model.** SY.architect's CONFIG_SET through
  SY.admin, `{"ai":{"model":"claude-opus-5-5"}}` (`config_version` 1). CONFIG_GET shows
  `claude-opus-5-5`, source `ai.model`.
- **Config, 2026-11-03 at 06:02 ART: the motherbee back on Sonnet.**
  - `/etc/fluxbee/hive.yaml` names `claude-sonnet-5-5` again, and is identical to its backup
    `hive.yaml.pre-opus-0-1-94`.
  - SY.admin, SY.architect, SY.cognition and SY.frontdesk.gov were restarted, all active.
  - Archi stays on Opus from its own config; frontdesk is `CONFIGURED`, and cognition
    `ready_semantic_ai`.
  - Only Archi runs on Opus now, as the operator decided.
- **The old gate removed** (step 1 of the gate, from zero):
  - WF gate0192 deleted with `force`, and its node with it;
  - AI.gate0192sales, AI.gate0192invoice and AI.gate0192payments killed and purged;
  - their three roles (agent assets) deleted;
  - kept: the test tools (tenant `pruebas`, its keys, `AI.pruebas@worker1`), and
    `IO.slack.gate0192@motherbee`.
- **Rollback:**
  - `apt install fluxbee=0.1.94` on the motherbee, then a core-update of the spokes;
  - SY.architect's model back with a CONFIG_SET of `{"ai":{"model":null}}`;
  - a WF store already at v6 keeps working under 0.1.94: the extra column is ignored.

## 0.1.94 — The WF track, Case 4: handing the conversation to a person of the team; the subject mark, a menu for people, NOT_TAKEN, the catalog of known options (wf-orchestration-v1 §5.4; A-135, A-116, A-132, A-133)

- **Date:** 2026-11-02 (ART) · **Previous version:** 0.1.93 · **Commit:** `9ee729a6`.
- **Scope:** motherbee and the three spokes (core update). Two steps of its own after the upgrade,
  as §5.4.10 says: the gate's WF redeployed, and AI.pruebas' config set again.
- **Design:** decided with the operator from 2026-10-31 to 2026-11-02, in a design chat
  (wf-orchestration-v1 §5.4.1 to §5.4.9). Built by three agents, with Archi's part mine. One
  review round, five reviewers (§5.4.11); its fixes went in before the release.
- **What changed:**
  - **The WF language** (go/pkg/wfcel):
    - the catalog of known options, written by name alone: `answer`, `consult`, `decided`,
      `wait`, `answer_team`, `handover`, `handback` and `done`. The catalog only grows, and a
      test pins it;
    - `subject` (`new`, `same`, `end`) on a send to an IO node;
    - a menu for an IO node's people;
    - a number out of range is refused by its path.

    SY.wf-rules' apply and rollback now load what they publish.
  - **The WF engine:**
    - `NOT_TAKEN` replaces `INVALID_INPUT`, with a reason, so nothing from an IO node ends in
      silence;
    - a message with no thread starts nothing (A-135);
    - a WF's own messages carry the instance's person, and none on a thread several people share
      (A-116);
    - the `cancelling` status is gone, and the store is migrated to v5 (A-132);
    - a timer fire the instance cancelled or moved is dropped.
  - **ai.generic:** no immediate memory of its own; a config that names it is refused (A-133).
  - **io.slack:**
    - the subject marks: a case keeps one Slack thread;
    - a menu shows as buttons, and an option's params as a modal; a click comes back as a fact;
    - `NOT_TAKEN` is shown only to whoever wrote;
    - the WF's facts go as a line under the post;
    - the read loop only reads, acks and hands off.

    The app needs Interactivity on for clicks.
  - **Archi:** the handbook's §4.2 (the catalog, `subject`, the menu for people, NOT_TAKEN, the
    handover pattern), and the seeds' `sales.consult` with `answer_team` (`seed_version` 5).
- **Checks before the release:** the full local CI, 25 of 25 (Rust fmt, clippy `-D warnings` and
  tests in both workspaces; Go gofmt, vet and race tests in six modules; the doc links), before
  and after the review's fixes.
- **Deploy:**
  - build of `9ee729a6` in 10 min; publish in 14 s (the repo keeps 0.1.85 to 0.1.94, `dist/`
    dropped 0.1.93's .deb);
  - snapshots `pre-wfcase4-0-1-94` on the 4 VMs (`pre-cogturns-0-1-93` was deleted);
  - 0.1.94 on all 4 in 206 s (core manifest `4e226b2865e206ea`), with health clean:
    `failed=0`, `denials=0` on all 4, the edge's certificate and io.web as before;
  - `wf.engine`, `ai.generic` and `io.slack` `current` are 0.1.94 on the motherbee and worker1;
  - **as expected after the upgrade:**
    - WF.gate0192@worker1 came up DEGRADED, its 0.1.92 definition refused ("answer is a known
      option: write it by its name alone"). Redeployed from the new example, cut to the gate's
      timers: version 2, 12 states, HEALTHY. Its store migrated to v5, with no instance running;
    - AI.pruebas@worker1 came up FAILED_CONFIG (`runtime.immediate_memory is not accepted`). It
      got its config of that day without the key, as a replace (`config_version` 5): CONFIGURED.
      It was the only agent whose `config.json` named it;
  - the gate's agents and IO.slack.gate0192 run 0.1.94, HEALTHY. io.slack opened its records
    (the open menus' table created in place) and connected Socket Mode.
- **Gate,** 2026-11-02 from 15:56 to 17:27 ART, on fresh threads (`thread:gate0194-*`). The
  operator was the team in the test channel, with Interactivity turned on first. All of it passed
  (wf-orchestration-v1 §5.4.12):
  - **The person's side alone:**
    - a message with no thread got `NOT_TAKEN` `no_thread` at once, and started nothing (A-135);
    - a stranger on a conversation's thread got nothing;
    - Case 1, short: the quote in 2.4 s, invoice F-0192-0417 4.1 s after the order, and payments'
      notice 122.8 s after the invoice.
  - **The consultation:**
    1. The operator asked sales in the post's thread; its `answer_team` was in that thread 3.2 s
       later.
    2. The decision reached the person 3.2 s after the operator's message, and sales answered
       the total from memory.
    3. A second message, after the decision, reached the person as a late decision.
  - **The handover, end to end:**
    1. The post carried the facts and the Handback button.
    2. The operator's answer in its thread reached the person, and the person's reply was posted
       in that thread.
    3. The click with a note closed the post. Sales answered the person from the note, twice.
  - **"Nobody took it"** closed the case at 123 s, three times. **"Quiet"** closed it 180 s after
    the operator's one answer. In each, the post showed "Closed." with its text, and sales told
    the person.
  - **"Not taken":** shown only to the writer, at once, in a closed case's thread and at the
    channel's top level. It also caught an answer the operator wrote in the wrong thread.
  - **Not exercised live:**
    - a click on a closed post, which keeps no button;
    - two supervisors' messages within one evaluation. The example's test covers it.
  - **Health:** `failed=0`, `denials=0` on all 4. The WF's journal held only the expected notices;
    io.slack and cognition logged no warning after the upgrade's restart.
  - **Seen on the way:** A-139 (a forwarded answer's `dst_ilk`), A-140 (a definition's texts, for
    Case 5), and two cosmetics for io.slack's revamp (A-130).
  - **The gate's deployment stays up** for Case 5 (WF.gate0192, its agents, IO.slack.gate0192).
- **Config, 2026-11-02 at 23:58 ART: the motherbee's AI on Claude Opus 5.5.** The operator: Archi
  programs Case 5's solution with that model (wf-orchestration-v1 §5.5).
  - The motherbee's `/etc/fluxbee/hive.yaml` names `claude-opus-5-5` as the anthropic model (backup
    `hive.yaml.pre-opus-0-1-94`). SY.admin, SY.architect, SY.cognition and SY.frontdesk.gov were
    restarted: all active.
  - worker1 keeps `claude-sonnet-5-5`, so the agents and their cognition do not change.
  - Archi's chat answered on `claude-opus-5-5` in 5 s. The check's session was deleted from its
    history.
  - The model is the motherbee's, not Archi's alone. SY.admin's executor and SY.frontdesk.gov use
    it too. An AI node on the motherbee that names no model would use it, and so would a worker
    that `add_hive` creates once the orchestrator restarts. SY.cognition@motherbee follows no
    communication.
  - SY.frontdesk.gov came up configured. It had booted without its AI at the upgrade (A-141).
  - **Back:** the backup, and the same four restarts.
- **Config, 2026-11-03 at 00:28 ART: Archi's own Anthropic key.** The operator made it for Archi,
  so that its costs show apart at Anthropic, and handed it over by a file's path.
  - The vault holds it as `anthropic_architect`: resource `anthropic`, the root tenant, owned by
    SY.architect (`ilk:ba06dcf6-…`, its system ILK). A node takes the key it owns before its
    tenant's general one (`resolve_resource`), so no code changed. The others keep
    `anthropic_root_pool`.
  - Archi refreshed its runtime on the vault's notice, and was restarted to be sure. It answered
    on `claude-opus-5-5` with it, and the check's session was deleted.
  - **Back:** delete `anthropic_architect` from the vault, and Archi goes back to the root key.
- **Rollback:**
  - snapshot `pre-wfcase4-0-1-94`;
  - or `apt install fluxbee=0.1.93` plus the core update of the spokes. Then the gate's WF needs
    its 0.1.92 definition again (0.1.94's writes known options by name, which 0.1.93 does not
    know), and AI.pruebas its earlier config. 0.1.93's engine takes the v5 store as migrated (it
    checks only `user_version >= 4`); whether it reads the rebuilt table was not checked, so the
    snapshot is the clean way back.

## 0.1.93 — Cognition carries each communication's last 20 turns, so an AI agent's next message has the turn before it (A-134)

- **Date:** 2026-10-30 (ART) · **Previous version:** 0.1.92 · **Commit:** `c70ad89` (the code is
  `bc37404`).
- **Scope:** motherbee and the three spokes (core update). The gate's deployment of 0.1.92 stays up.
- **Design:** FINDINGS A-134, decided with the operator on 2026-10-30 after 0.1.92's gate. An agent's
  memory is cognition's, and ai.generic's immediate memory stays off.
  - The old "20 messages" (the context window of `docs/history/11-context.md`) were never built in
    the router. In March, cognition v2 gave the recent conversation to the AI SDK's immediate
    memory, built for SY.architect, which cognition does not serve.
  - The stream is not what delayed the turns: cognition's worker is serial, about 5 s a turn. So
    the turns are taken at intake.
  - One review round: two reviewers, ten findings, all fixed in `bc37404`.
- **What changed:**
  - **SY.cognition** keeps each communication's last 20 turns, 48 KiB at most. Each turn holds who
    spoke, the sender's ILK, the node it came through, its text (2,000 characters at most), its
    files, the menu choice and its time.
    - The intake writes the turns and rewrites the memory region at once. The worker's labels
      follow as before.
    - The turns are kept in `cognition_threads`' payload, so they come back after a restart.
  - **The memory package** is `package_version` 3 and carries the turns. The router copies the
    region before parsing it and caches the parse. A package gives way so a delivery fits its
    128 KiB frame.
  - **SY.storage:** a thread row of the same turn replaces the stored one only when it was built
    later (`source_ts`).
  - **ai.generic** shows the turns as the recent conversation, one line each, and names the current
    message's speaker.
- **Deploy:**
  - build of `c70ad89` in 20 min, deploy in 200 s;
  - publish: the repo keeps 0.1.84 to 0.1.93 (0.1.83 pruned), and `dist/` dropped 0.1.92's .deb;
  - snapshots `pre-cogturns-0-1-93` on the 4 VMs (`pre-wfcase3-0-1-92` was deleted);
  - 0.1.93 on all 4 (core manifest `ab3d8310c3d3b82c`), with health clean;
  - `wf.engine`, `ai.generic` and `io.slack` `current` are 0.1.93 on the motherbee and worker1. The
    gate's agents, its WF, its io.slack and `AI.pruebas` run 0.1.93, HEALTHY;
  - before the deploy, the new upsert was checked on PROD's PostgreSQL 16.15 with reads only. The
    29 stored rows' `source_ts` cast, the row comparison orders as intended, and the statement
    prepares;
  - SY.storage restarted once at the vault's boot broadcast (`storage_postgres_url`), as it does at
    every deploy.
- **Gate**, second run, on fresh threads (`thread:gate0193-a` and `-c`):
  - **Case 1, to the end:**
    1. The person got sales' quote in 2.8 s.
    2. "Dale, facturamelo" reached sales with its package; the prompt grew from 985 to 1,977
       characters. Sales handed over, and invoice issued F-0192-4827 for 1,000 USD, due in 2
       minutes, 5.4 s after the message.
    3. "Gracias" handed the case back.
    4. Payments' notice came 122.6 s after the invoice; then nothing more arrived.
  - **The consultation**, with the operator as the supervisor in Slack:
    1. Sales chose `consult` with a precise question (20 Pro licenses, 20% off, 1,600 USD a month),
       and the person got "I will check".
    2. The operator's first answer went to the channel, outside the post's thread, and was
       dropped, as in the first run (a note for Case 4, wf-orchestration-v1 §5.3.7).
    3. The answer in the thread, "Sí, véndelo", reached sales, which chose `decided`. The person got
       the approval: 20% off, 1,600 USD a month.
    4. The person asked "how much is it a month with the discount you approved?" Sales answered
       from its memory in 3.8 s: 1,600 USD instead of 2,000. In the first run it consulted again
       here.
       - The question reached sales 0.4 s after sales' own answer, and its package already held
         that answer.
    5. Ten minutes followed with nothing more. Both instances closed.
  - **Cognition:** SY.cognition@worker1 took all 16 turns at intake, with no drops or errors.
    SY.storage stored each communication's row with its turns.
  - **Health:** `failed=0`, `denials=0` on all 4.
- **Rollback:**
  - snapshot `pre-cogturns-0-1-93`;
  - or `apt install fluxbee=0.1.92` plus the core update of the spokes. 0.1.92 ignores the turns in
    the stored rows and in the region.

## 0.1.92 — The WF track, Case 3: the WF asks an agent with a menu, the catch and the default log, the cap on agent calls, io.slack's thread records, and Archi's WF chapter (wf-orchestration-v1 §5.3; A-125, A-131)

- **Date:** 2026-10-30 (ART) · **Previous version:** 0.1.91 · **Commit:** `4e20b88`.
- **Scope:** motherbee and the three spokes (core update). PROD ran no WF before it.
- **Design:** [wf-orchestration-v1](../docs/wf-orchestration-v1.md) §5.3, decided with the operator on
  2026-10-30: the menu, the catch as in .NET with the log as the default, the cap of 8 agent calls
  per trigger (A-125), the way back belongs to the IO node, and one handbook.
  - **The build:** three agents, from §5.3.6's contracts: the Go side, ai.generic and the AI SDK,
    and io.slack. Then Archi's part: the handbook's §4.2 and the seeds' `sales.consult`.
  - **The review round** (§5.3.8): six reviewers, 23 findings, fixed before the release. Two
    decisions of the operator came out of it:
    - a post io.slack opens serves one message;
    - the agents' memory is cognition's, and ai.generic's immediate memory stays off (A-133).
- **What changed:**
  - **The menu.** A send or a forward to an `AI.*` node may carry a menu. The agent adds `none`,
    answers `{reply, option, params}` in `meta.context.evaluation`, and an answer off the menu is an
    error, with no retry. wfcel checks the menu and every read of the evaluation against it.
    `meta.context.response_envelope` is refused in a WF.
  - **The catch** is tried when no transition of the state takes an event. Without one, or when it
    takes nothing, the event is logged locally as `unhandled event`.
  - **The cap:** 8 agent calls per trigger, then one `AGENT_CALL_CAP` event. The instance never
    fails for it.
  - **io.slack's thread records** (`slack_threads.db` in the node's directory):
    - a reply in the thread of a post the node made takes that post's thread id;
    - an outbound message goes to its thread id's recorded place;
    - a post the node opened serves one message;
    - the text it posts is escaped, and the text it relays decodes what Slack escapes.
  - **ai.generic:** the menu contract; the evaluation's `reply` is the text the person gets; a
    model's answer is the first whole JSON object (A-131).
  - **Archi:** the handbook's §4.2 is the one reference for writing a WF. The seeds hold
    `sales.consult` at `seed_version` 4, and the quickstart points to the chapter.
- **Deploy:**
  - build of `4e20b88` in 22 min, deploy in 233 s;
  - publish: the repo keeps 0.1.83 to 0.1.92 (0.1.82 pruned), and `dist/` dropped 0.1.91's .deb;
  - snapshots `pre-wfcase3-0-1-92` on the 4 VMs (`pre-wfcase1-0-1-91` was deleted);
  - 0.1.92 on all 4 (core manifest `5b5d0061ccb9b190`), with health clean;
  - `wf.engine`, `ai.generic` and `io.slack` `current` are 0.1.92 on the motherbee and worker1.
    `AI.pruebas` runs, HEALTHY;
  - Archi logged "cookbook seeds upgraded" for its design and artifact cookbooks.
  - **Before it:** the operator reset the Proxmox host by mistake (2026-10-30, about 19:46 UTC). The
    5 VMs came back on their own (`onboot=1`), and health was clean on all 4 hives.
- **Gate** (§5.3.6), first run. The deployment stays up until the track's case is complete:
  - **The pieces:**
    - a person registered in `pruebas` through io.cloud;
    - three agents on worker1, `AI.gate0192sales/invoice/payments`, with Spanish roles that keep only
      their trade, and immediate memory off;
    - `WF.gate0192@worker1`, the repo's `wf.sales.invoice` on those names: 10 states, 51 guards, 89
      actions, compiled in 5 s;
    - a client on worker1's router socket as `IO.gate0192`;
    - a real io.slack, `IO.slack.gate0192@motherbee`, in the operator's test Slack workspace. Its
      tokens went to SY.vault through stdin, and its `io.dst_node` is the WF.
  - **The menu:** every answer came back as an option of its menu with its evaluation, and the WF
    branched on it. The person got sales' quote 2.6 s after writing.
  - **The consultation**, with the operator as the supervisor in Slack:
    1. Sales chose `consult` with a precise question; the person got "I will check", and the
       question was posted at the channel's top level.
    2. An answer the operator wrote in the channel, outside the thread, reached the WF on the
       channel's thread id, and was dropped: no instance holds it.
    3. The answer in the thread reached the instance. Sales chose `decided`, and the person got the
       decision: 15% approved, 1,700 USD a month.
    4. Sales' second question opened a new post. A late reply in the first post's thread was
       dropped, since io.slack had forgotten that post.
    5. Three messages in the new thread that decided nothing got `wait`, and the person got none of
       them. The next decision reached the person.
    6. The WF node's log kept no text of the messages it dropped.
  - **What failed: the agents' memory.** With immediate memory off, sales forgot its own quote
    ("which plan do you want?") and did not invoice. Two turns after the approval, it forgot that
    too and consulted again. SY.cognition was active and took every turn, but its package holds
    labels and summaries that come several turns late, never the turns (FINDINGS A-134). The
    operator decided that cognition carries the last 20 turns of each communication; that is
    being built.
  - **Health:** `failed=0`, `denials=0` on all 4.
- **Rollback:**
  - snapshot `pre-wfcase3-0-1-92`;
  - or `apt install fluxbee=0.1.91` plus the core update of the spokes. A WF definition with a menu
    or a catch does not load on 0.1.91, and io.slack's records file is new.

## 0.1.91 — The WF track, Case 1: one instance per conversation, `start_from`, only the nodes involved drive an instance, `forward` and `keep_message`, the WF's metadata block, timer times from state, internal transitions; ai.generic reads the block and answers with `text_field` (wf-orchestration-v1 §5.2; A-123, A-116 in part)

- **Date:** 2026-10-30 (ART) · **Previous version:** 0.1.90 · **Commit:** `75a6786` (the code is
  `70b42db`).
- **Scope:** motherbee and the three spokes (core update). PROD ran no WF before it.
- **Design:** [wf-orchestration-v1](../docs/wf-orchestration-v1.md) §5.2, the operator's decisions
  of 2026-10-29:
  - one instance per conversation;
  - a forward changes only the metadata, and the WF gives an agent deterministic context there;
  - control goes back to sales when an agent hands the case back, or on an inactivity timer;
  - only the nodes involved drive an instance (A-123).

  The build:
  - Two agents built it: one the WF engine and its language, the other ai.generic and its SDK.
    I made some changes after them.
  - One review round, with five reviewers: the engine, security, the language, the docs and the
    agents (§5.2.3).
  - Fixed before the release, among others:
    - **One person's message could bounce between sales and invoice forever.** A probe made 101
      agent requests from one message. Now a handback delivers invoice's answer and waits for the
      person. A-125 records an engine cap, now with Case 3.
    - **An agent in `start_from`** would let its late answer start an instance. `start_from` now
      refuses it.
    - **An agent's error or timeout ended a pending payment check.** Both now go back to sales.
    - **A blank answer under a `text_field`** broke the person's later turns on Anthropic. The
      history now keeps the object.
    - **A replayed creation** could put a second instance on a thread.
- **What changed:**
  - **One instance per conversation.** An instance lives on the thread of the message that started
    it, or on its own id when that message had none. Store schema v4 adds a thread column and the
    kept messages, and refuses a second running instance on a thread.
  - **Only the nodes involved drive an instance (A-123).** The engine takes an event in this order:
    1. the fire of its own timer, from SY.timer;
    2. a sender the definition does not name is dropped;
    3. a message on a running instance's thread goes to that instance;
    4. a non-reply from a `start_from` node starts one;
    5. anything else is dropped.

    `start_from` is required, and refuses `SY.*`, `RT.*` and `AI.*`. `event_match.src` names a
    sender.
  - **`forward` and `keep_message`:**
    - `forward` sends a kept message, or the event's, with its whole meta except the memory package,
      and its payload byte for byte;
    - `keep_message` keeps a message under a name, committed with its transition.
  - **The WF's block.** `meta.context.wf` carries the trail and the variables a definition names.
    ai.generic shows it to the model after the memory block, and keeps it out of the history.
  - **Timers and transitions.** A timer takes `fire_in` or `fire_at` from state (`$ref`), with the
    60 s floor checked at run time. A transition may stay in its state (no `target_state`).
  - **ai.generic answers a `text_field` contract.** The person gets the text, and the WF gets the
    object in `meta.context.evaluation`. The history keeps the object as the agent's turn.
  - **The language refuses more:**
    - another action type's fields;
    - a `keep_message`, or a forward without a message, on a timer's transition;
    - a target with spaces;
    - a contract the agents refuse.
  - **The examples and the docs follow:**
    - `wf.invoice` and `wf.router` 0.0.7 take `start_from`;
    - the new `wf.sales.invoice` is Case 1's circuit;
    - Archi's seeds are at `seed_version` 3;
    - SY.admin's help, the spec, the quickstart, sy-wf-rules, the handbook and the READMEs.
- **Deploy:**
  - build of `75a6786` in 19 min, deploy in 236 s;
  - publish: the repo keeps 0.1.82 to 0.1.91 (0.1.81 pruned), and `dist/` dropped 0.1.90's .deb;
  - snapshots `pre-wfcase1-0-1-91` on the 4 VMs (`pre-wfcase0-0-1-90` was deleted);
  - 0.1.91 on all 4 (core manifest `4d77769cf19bce32`), with health clean;
  - `wf.engine` and `ai.generic` `current` are 0.1.91 on the motherbee and worker1, their only
    version. `AI.pruebas` runs, HEALTHY;
  - Archi logged "cookbook seeds upgraded" for its design and artifact cookbooks.
- **Gate** ([wf-orchestration-v1](../docs/wf-orchestration-v1.md) §5.2.2), from inside, with no
  extra pieces in the infrastructure:
  - **The pieces:**
    - three agents in `pruebas` on worker1: `AI.gate0191sales`, `AI.gate0191invoice` and
      `AI.gate0191payments`, with immediate memory on and Spanish roles through Archi;
    - `WF.gate0191@worker1`, through `wf_rules_compile_apply` with `auto_spawn`, holding Case 1's
      definition on those names;
    - a client on worker1's router socket named `IO.gate0191`, sending a registered person's
      messages with a `meta.context.io`.
  - **Language:** six definitions got `COMPILE_ERROR` through SY.admin, naming the path:
    - `AI.*` in `start_from`;
    - `SY.*` in `start_from`;
    - no `start_from`;
    - a forward with `name`;
    - a `keep_message` on a timer;
    - a target with a space.

    The real one compiled in 5 s.
  - **The conversation**, on one thread and one instance:
    1. The quote: sales answered in 3 s.
    2. *"Dale, facturámelo"*: sales answered `area: invoice`. The WF forwarded the same message to
       invoice, with the order in its block, and invoice issued `F-0191-0001` for 1000, due in 2
       minutes. The person got invoice's answer 8 s after the message.
    3. The WF node restarted.
    4. *"Gracias"* went straight to invoice, which remembered the invoice.
    5. SY.timer fired `payment_due` 2 minutes after the invoice, across the restart. Payments'
       notice reached the person 3 s later.
    6. The instance closed after 3 minutes without messages.

    Every delivery carried its trail, the conversation's thread and the person as `dst_ilk`.
  - **The checks:**
    - **A stranger** on the thread was dropped (A-123).
    - **The restart:** recovery loaded the instance, with its state and timers unchanged.
    - **A late answer** under payments' name, on the closed thread and on a fresh one, started
      nothing.
    - **After the close,** the person's next message started a new instance at sales.
  - **The store:** the inbound journal and the internal events were empty at every check. The
    instances' states and logs were read from the WF's store, read only, because SY.admin has no
    instance actions yet (Case 5).
  - **Health:** `failed=0`, `denials=0` on all 4, through the gate.
- **Cleanup:**
  - the workflow `gate0191` was deleted with `force`, node and package;
  - the three agents were killed and purged, with their ILKs;
  - their roles were deleted from Archi;
  - the person's ILK was deleted and purged;
  - the gate's folder on worker1 was removed.

  `pruebas`, its keys and `AI.pruebas` stay.
- **Noted:**
  - A message the WF writes itself carries no `src_ilk`, so payments logged `missing src_ilk` on
    `PAYMENT_DUE` (the rest of A-116, recorded as left out of Case 1).
  - Compiling a valid definition through `wf-rules/compile` stages it. Here it was the current hash,
    and the delete removed it.
- **Upgrading another hive:** each workflow is redeployed with `start_from`.
  - A definition written before 0.1.91 no longer loads, and its node is `FAILED_CONFIG`
    (`invalid_definition`).
  - Its running instances fail at the next start (`definition_unavailable`).
  - The store moves to schema v4 by itself.
- **Rollback:**
  - snapshot `pre-wfcase1-0-1-91`;
  - or `apt install fluxbee=0.1.90` plus the core update of the spokes. A WF database written by
    0.1.91 (schema v4) is not one 0.1.90 reads; PROD has none.

## 0.1.90 — The WF track, Case 0: a WF always sends `user`, `event.timer_key`, an instance ends on its own definition, at least once, `$ref` with a default, the WF's controls answer only SY.admin and SY.wf-rules, `target_ref` goes (wf-orchestration-v1 §5.1; A-117, A-118, A-119)

- **Date:** 2026-10-29 (ART) · **Previous version:** 0.1.89 · **Commit:** `e6b07fc`.
- **Scope:** motherbee and the three spokes (core update). No WF ran in PROD before it.
- **Design:** [wf-orchestration-v1](../docs/wf-orchestration-v1.md) §5.1, the operator's seven
  decisions (2026-10-28) and what was fixed with them.
  - Built by one agent. One review round, with four reviewers: the engine, security, the language
    and the docs.
  - Fixed before the build (27 items). Among them:
    - **Engine:**
      - an event that crashed the node ran again at every start. The trigger was a guard left
        running past its timeout, which read the state while the next transition wrote it: a fatal
        error;
      - the reconcile dropped timers scheduled while the node was degraded;
      - recovery fired timers from a stale snapshot.
    - **Security:**
      - an agent's late answer started a new instance, which asked the agent again (a WF↔AI loop);
      - a timer another node scheduled at SY.timer passed the `TIMER_FIRED` check;
      - a system message was taken as a workflow event.
    - **Language:**
      - an integer literal in a definition went out as `3.0`;
      - a mistyped `$ref` went out as a literal;
      - `event_match.type` left with `meta.type`.
    - **Docs:**
      - the spec's and the quickstart's main example waited for answers an agent never sends;
      - the quickstart's first step would have pinned `wf.engine` by hand (A-122);
      - the instance answers' keys.
  - **After the round, by me:** a `$ref` with a mistyped root is refused again (the round had made
    it a literal).
  - **Archi's workflow hash** follows SY.wf-rules, which now stores numbers as written.
- **What changed:**
  - **A WF always sends `user`:** `meta.type` and `event_match.type` left the language, and a
    definition that has them is refused by path. A system message other than `TIMER_FIRED` is no
    workflow event.
  - **`event.timer_key`** carries a fired timer's key, read from SY.timer's `client_ref`.
  - **An instance ends on its own definition:** store schema v3 keeps definitions by hash, and
    recovery binds each instance to its hash.
  - **At least once:**
    - an inbound journal, and a creation in one commit;
    - an event that does not finish in 3 starts fails its instance (`replay_exhausted`).
  - **`$ref`:** a missing field fails; `{"$ref": p, "default": v}` takes `v` when `p` is missing or
    null.
  - **The WF's controls:**
    - the `WF_*` verbs answer only SY.admin@motherbee and SY.wf-rules of the hive;
    - a `TIMER_FIRED` is taken only from SY.timer of the hive, for a timer the WF scheduled;
    - errors, `*_RESPONSE`, router notices and late answers are never answered.
  - **`target_ref` goes:** `wf.router` 0.0.5 replies with one transition per IO node written in it.
  - **Robustness:**
    - a panic fails its instance;
    - 100 internal events per inbound event;
    - numbers keep their type;
    - a start without SY.timer runs DEGRADED;
    - SQLite runs FULL sync.
  - **The examples, the docs and the help follow:**
    - `wf.invoice` 0.1.1;
    - Archi's seeds (`seed_version` 2);
    - SY.admin's help example, which the Go suite validates;
    - the spec, the quickstart, sy-wf-rules-spec, the READMEs and the handbook;
    - a test validates every definition in the docs.
- **Deploy:**
  - build of `e6b07fc` in 13 min, deploy in 217 s;
  - snapshots `pre-wfcase0-0-1-90` on the 4 VMs (`pre-tools1-0-1-87` was deleted);
  - 0.1.90 on all 4 (core manifest `4d9b2b240b8fab77`), with health clean;
  - `wf.engine` `current` is 0.1.90 on the motherbee and worker1, its only version;
  - Archi logged "cookbook seeds upgraded" for its design and artifact cookbooks.
- **Gate,** a real WF through SY.admin: `wf_rules_compile_apply` with `auto_spawn` made
  `WF.gate0190@worker1`, in tenant `gate0190w`. It asks `AI.pruebas@worker1`, holds the answer for a
  60 s timer, and replies to the gate client `IO.gate0190@worker1` by its name. Its v2 replies with
  another message name.
  - **Language:** five definitions it refuses (`meta.type`, `target_ref`, `event_match.type`, a
    `$ref` with another root, one with an extra key) each got `COMPILE_ERROR` through SY.admin,
    naming the path.
  - **The exchange:**
    - the WF sent `GATE_TURN` as a user message;
    - the agent answered "ok" in 2 s (one `function_turn` on Claude Sonnet 5.5);
    - the 60 s timer fired from SY.timer, and `event.timer_key == 'hold'` took it;
    - the client got `GATE_REPLY` "ok".
  - **A late answer:** a message on the ended instance's thread was dropped, and started nothing.
  - **The WF's controls,** from a throwaway node `IO.gate0190p@worker1`:
    - `WF_LIST_INSTANCES` got `UNAUTHORIZED`, naming who may ask;
    - a forged `TIMER_FIRED` was refused and not answered;
    - a timer the probe scheduled at SY.timer@worker1 with an instance's `client_ref` was accepted
      by SY.timer, and the WF refused its fire;
    - SY.wf-rules@worker1 still counted the instances.
  - **A restart** of the WF node while an instance held its answer: recovery loaded it, SY.timer
    fired once, and the client got one reply in its whole window.
  - **A redeploy to v2** while an instance held its answer:
    - recovery loaded it on 2 definitions;
    - it ended on v1 (`GATE_REPLY`), and v1 was dropped when it ended;
    - the next instance took v2 (`GATE_REPLY_V2`).
  - **The store:** the inbound journal and the timer index were empty after every transition.
  - **Health:** `failed=0`, `denials=0` on all 4.
- **Cleanup:**
  - the workflow `gate0190` deleted with `force` (node and package). worker1's dist copy left
    with Syncthing's usual delay, 1.5 min;
  - the tenant `gate0190w` deleted and purged;
  - the gate's folder on worker1 removed;
  - the probe's one-shot timer at SY.timer fired, and is gone.
  - `AI.pruebas` stays.
- **Noted:**
  - The agent logs `missing src_ilk` on every message a WF sends it (A-116, Cases 1–2).
  - SY.timer takes a timer for another node from any node (A-115).
- **Upgrading another hive:** nothing by hand.
  - A hive with WFs whose definitions hold `meta.type`, `target_ref` or `event_match.type` needs
    them recompiled. After the upgrade, such a definition does not load, and its running instances
    fail (`definition_unavailable`).
- **Rollback:**
  - snapshot `pre-wfcase0-0-1-90`;
  - or `apt install fluxbee=0.1.89` plus the core update of the spokes. A WF database written by
    0.1.90 (schema v3) is not one 0.1.89 reads; PROD has none.

## 0.1.89 — Agent tools, iteration 2: `read_blob` and `unpublish_html_page`, CSV and HTML attachments as text, router notices never answered (agent-tools-v1 §6.2; A-110, A-111, A-112, A-121)

- **Date:** 2026-10-28 (ART) · **Previous version:** 0.1.88 · **Commit:** `694becc`.
- **Scope:**
  - motherbee and the three spokes (core update);
  - just before the deploy, the gate's `ai.generic 0.1.88-gate1` was deleted on the motherbee.
    Otherwise the package would have kept it as `current` (A-122).
- **Design:** [agent-tools-v1](../docs/agent-tools-v1.md) §6.2.
  - The operator first decided four tools. Once the code was checked, the AI node stayed a pure
    responder.
  - Reminders and `send_message` were built, then removed. They move to WFs (§6.3 and
    [wf-orchestration-v1](../docs/wf-orchestration-v1.md)).
  - Built by two agents, one for the AI side and one for the platform side. One review round
    (every lens), all of it fixed before the build:
    - **Platform:**
      - A-121;
      - the command log kept a page's key;
      - a publication id not in its canonical form;
      - an expired page reported as taken down;
      - the start-script check read any exec line;
      - docs.
    - **AI:**
      - the same notice loop in SY.frontdesk.gov;
      - text judged by the name's extension;
      - no budget per message;
      - links and blob names in the journal;
      - a malformed key;
      - the cut note's offset.
- **What changed:**
  - **`read_blob` (§6.2.1):**
    - reads a text blob by the name an attachment shows, in pieces of 64 KiB with
      `next_offset`;
    - text is judged by content (a NUL byte = `not_text`);
    - at most 10 MiB, and 192 KiB per message;
    - the SDK reads only `active/`, without following links, and checks the hash in the name.
  - **`unpublish_html_page` (§6.2.2):**
    - takes a page down by its `publication_id` or its link;
    - SY.admin's `unpublish_artifact` takes exactly one of a canonical id or the link's key,
      and answers `NOT_FOUND` for a page that does not exist;
    - its command log keeps only the canonical id and the key's sha256.
  - **A-111:** CSV and HTML attachments reach the model as text. An attachment shows its blob
    name, and a cut text says where to read on.
  - **A-112:** router notices, `*_RESPONSE` and other infrastructure messages are never
    answered. The rule lives in the AI SDK; ai.generic and SY.frontdesk.gov use it.
  - **A-110:** the publish scripts write the manifest last; the catalog is a parameter.
  - **A-121:** a purge records "do not relaunch" right after the stop.
  - **The journal's preview** redacts live links and blob names.
- **Deploy:**
  - build of `694becc` in 24 min, deploy in 238 s;
  - snapshots `pre-tools2-0-1-89` on the 4 VMs (`pre-tools-0-1-86` was deleted);
  - 0.1.89 on all 4 (core manifest `f566d4ecfa367c7e`), with health clean.
  - The seed logged "ai.generic 'current' moved 0.1.88-gate1 -> 0.1.89 (package authority)".
  - `AI.pruebas` moved onto 0.1.89 by itself, within the reconcile pass (A-109).
- **Gate,** on `AI.pruebas@worker1` (Claude), with messages through the admin:
  - **A-111:** a 5-row CSV attachment, which had answered `provider_error` on 0.1.88.
    - Asked for the rows of 2026-10 and their sum, the agent listed all three: 305.
    - Asked for "only the number", it first answered 245, leaving out the last row. That was
      the model's slip: the input held the whole CSV.
  - **`read_blob`:** a 148,037-character text with a random code only in its last line.
    - The attachment was cut at 100,000 characters.
    - Two model turns (`llm_usage`): the first called `read_blob` from the cut, and the second
      answered the right code.
  - **Unpublish:**
    - the agent published a page, which answered HTTP 200 from the internet;
    - in another conversation, given only the link, it took the page down: 404;
    - the admin's command log keeps only `key_sha256` for it.
  - **A-112:**
    - a throwaway mesh client sent a message and left at once;
    - the router's `UNREACHABLE` reached the agent;
    - it was logged once as a router notice, "not answered", with no `unknown_system_msg`.
  - **The catalog:** `get_runtime ai.generic` answers `current` 0.1.89, with the 17-tool
    catalog.
    - The agent offered 14 tools to a message without a person.
    - The three thread-state tools need `src_ilk` (their cards' `present_when`).
  - **Health:** `failed=0`, `denials=0` on all 4; the web door is acknowledged.
- **Cleanup:**
  - the gate's two blobs and its folder on worker1 were removed;
  - the page is down;
  - `AI.pruebas` stays, on 0.1.89, following `current`.
- **Noted:**
  - The 0.1.88 entry said to remove `0.1.88-gate1` *after* this release. It had to be before:
    after the seed, `current` would have dangled (A-122).
  - The admin's command log keeps a `send_node_message`'s text. So the link typed into the
    gate's message is there: the operator's own route, and the page is down.
- **Upgrading another hive:** nothing by hand.
- **Rollback:**
  - snapshot `pre-tools2-0-1-89`;
  - or `apt install fluxbee=0.1.88` plus the core update of the spokes. The agents lose
    `read_blob` and `unpublish_html_page`, and A-111 and A-112 return.

## 0.1.88 — A running node moves onto what its runtime names now, on every reconcile pass, once that is ready; every launch records and stamps its version (A-109, A-101, A-102)

- **Date:** 2026-10-27 (ART) · **Previous version:** 0.1.87 · **Commit:** `d01ba1d`.
- **Scope:**
  - motherbee and the three spokes (core update);
  - in the gate, ai.generic `0.1.88-gate1` was published as `current` (the same binary as 0.1.88).
- **Design:** the fixes of FINDINGS A-109 (found in the 0.1.87 gate), A-101 and A-102. Built by one
  agent; one review round (every lens) passed it with five low findings, all fixed before the
  build.
- **What changed (SY.orchestrator):**
  - **One reconcile for boot and the 60 s loop,** serialized by a pass lock, with the manifest read
    per node under its lock. A running node is relaunched when either:
    - it follows `current` and the pointer moved;
    - its unit does not run what its runtime names now, judged by the live ExecStart and the
      `FLUXBEE_NODE_RUNTIME_VERSION` stamp. This is how a package node moves with its base: WF on
      wf.engine, config-only AI packages on ai.generic.

    A unit already on the target only has its config corrected.
  - **Readiness before any launch** (reconcile, run_node, start, restart): the version's directory,
    its start script, the binary the script execs (fail-closed), `package.json` and a workflow's
    definition.
    - The reconcile waits, logged once.
    - An operator's launch is refused with `RUNTIME_NOT_PRESENT` before anything is stopped.
  - **Every launch path records `_system.runtime_version`** (and `package_path`, and
    `relaunch_on_boot`) under the node's lock before launching (A-101, A-102). The unit carries the
    version stamp.
- **Deploy:**
  - build of `d01ba1d` in 8 min, deploy in 227 s;
  - snapshots `pre-reconcile-0-1-88` on the 4 VMs (`pre-web-0-1-85` was deleted);
  - 0.1.88 on all 4 (core manifest `cb87576b59941ef1`), with health clean.
- **Gate:**
  - **After the deploy (A-101):** `AI.pruebas` reported 0.1.88 consistently in `node_help`, its
    binary, its stamp and `_system`.
  - **A-109, live:**
    - `AI.gate0188@worker1` was started pinned to 0.1.88;
    - then `publish-ia-runtime.sh --version 0.1.88-gate1 --set-current --skip-build`, with the
      installed binary, on the motherbee: no .deb, no orchestrator restart;
    - worker1 had the manifest and the version 5 s later;
    - its orchestrator's periodic pass relaunched `AI.pruebas` (which follows `current`) onto
      0.1.88-gate1 within 28 s, and it reported 0.1.88-gate1 everywhere;
    - the pinned `AI.gate0188` stayed on 0.1.88, with both versions on one hive.
  - **Republishing the same version** (to add the catalog the first run missed, A-110) relaunched
    nothing. `get_runtime` then answered the 15-tool catalog of 0.1.88-gate1.
  - **Health:** `failed=0`, `denials=0` on all 4; the web door is acknowledged.
- **Cleanup:**
  - `AI.gate0188` was killed and purged, and the scripts copied to the motherbee were removed;
  - `AI.pruebas` stays, on 0.1.88-gate1;
  - **ai.generic's `current` stays 0.1.88-gate1 until the next release.** Its directory is not
    dpkg's, so remove it after that release.
- **Upgrading another hive:** nothing by hand. Running nodes now move by themselves within a pass.
- **Rollback:**
  - snapshot `pre-reconcile-0-1-88`;
  - or `apt install fluxbee=0.1.87` plus the core update of the spokes. A-109 returns: restart each
    following node by hand.

## 0.1.87 — Consolidating the agents' tools, iteration 1: the PDF writes Spanish, files stay out of the model's context, the model's own reply with every file, the model defaults to the hive's, the time (agent-tools-v1 §6.1; A-97, A-98, A-99, A-104, A-109)

- **Date:** 2026-10-27 (ART) · **Previous version:** 0.1.86 · **Commit:** `6772df4`.
- **Scope:** motherbee and the three spokes (core update). One step by hand on the test agent:
  `restart_node AI.pruebas`, explained below.
- **Design:** [agent-tools-v1](../docs/agent-tools-v1.md) §6.1. Built by one agent; one review round
  (every lens) found two medium and two low issues, all fixed before the build.
- **What changed:**
  - **A-97:** the PDF declares WinAnsiEncoding, wraps by Helvetica's widths, and continues on new
    pages.
  - **A-98 and A-99:** a generated file stays out of the model's context.
    - The reply is the model's own text, with every file of the turn (at most 8; the same name
      replaces the earlier file).
    - A link published in the turn is appended when the reply lacks it.
  - **A-104:**
    - `behavior.model` is optional and defaults to the hive's model for the node's provider;
    - `CONFIG_SET` refuses a model the hive cannot supply;
    - the examples name neither provider nor model.
  - **`get_current_time`:** a new base tool, through SY.timer on the agent's hive.
  - **Archi's cookbook seeds are versioned.** A newer built-in seed replaces the manual entries
    once and keeps the observed ones. PROD's were seeded at 0.1.81 with `"model": "gpt-5.5"`.
  - **SY.admin's executor:** `get_admin_action_help` takes `action_name`.
- **Deploy:**
  - build of `6772df4` in 13 min, deploy in 219 s;
  - snapshots `pre-tools1-0-1-87` on the 4 VMs (`pre-door-0-1-84` was deleted);
  - 0.1.87 on all 4 (core manifest `802a28c0a7f40072`), with health clean;
  - Archi logged the seed upgrade of its four cookbooks: design, artifact, plan_compile and repair.
- **Found in the gate: A-109.**
  - `AI.pruebas` kept running the 0.1.86 binary, whose directory dpkg had already removed. The
    orchestrator moves a node that follows `current` only at its own start, and this release did
    not change the orchestrator, so worker1's never restarted.
  - `restart_node AI.pruebas` (SY.admin, the operator's path) put it on 0.1.87.
  - `node_help` then still reported 0.1.86: that is A-101, seen live.
- **Gate (`AI.pruebas`, Claude):**
  - **A-104:** a `config-set` with neither provider nor model was accepted, with `ai_model` set to
    `claude-sonnet-5-5` from the hive.
  - **One reply with two files:** asked for a long Spanish PDF and a CSV, the agent answered in its
    own words with both attached.
    - The PDF is 2 pages and 82 lines, and declares WinAnsiEncoding.
    - Every accent, ñ, ¿ and ¡ is written as an octal escape (á 47, ó 34, ñ 12, ¿ 10…).
    - No raw byte is ≥ 0x80.
  - **The time:** "martes 27 de octubre de 2026, 14:29 (UTC-3)", which matched the clock.
  - **A page and a file in one reply:** the reply carried the link, with its expiry, and the CSV.
  - **A-95:** no `/public/` line in the agent's journal.
  - **Health:** `failed=0`, `denials=0` on all 4; the web door is acknowledged and ready.
- **Upgrading another hive:**
  - nothing by hand for the core;
  - until A-109 is fixed, restart each running AI node that follows `current`
    (`restart_node`), or it stays on the old binary.
- **Rollback:**
  - snapshot `pre-tools1-0-1-87`;
  - or `apt install fluxbee=0.1.86` plus the core update. 0.1.86 requires `behavior.model`, so first
    give every AI node one. `AI.pruebas` now has none (the AI runbook, "Rolling back to 0.1.86").

## 0.1.86 — An AI agent's tools declared once (cards, a catalog, NODE_HELP); the AI provider per node; "tools" the AI node's one word; the AI nodes' control plane only from its authorities (agent-tools-v1; A-93, A-94, A-95, A-105)

- **Date:** 2026-10-27 (ART) · **Previous version:** 0.1.85 · **Commits:**
  - `0e3f498`: the `NODE_HELP` constants;
  - `89848d8`: the release.
- **Scope:** motherbee and the three spokes (core update). Nothing by hand.
- **Design:** [agent-tools-v1](../docs/agent-tools-v1.md) (T1–T10, §3). Built by agents in two
  areas, the AI runtime and the `NODE_HELP` path with Archi. One review round (security,
  operations); its fixes are FINDINGS A-105.
- **What changed:**
  - **The AI SDK:**
    - a tool exists only with its card (`ToolCard`, `AgentTool`);
    - the model's definition is rendered from the card, at most 1024 characters;
    - the registry is in name order;
    - Anthropic gets cache breakpoints on the tools and the system prompt.
  - **ai.generic:**
    - cards for its 14 base tools, and a catalog generated from them (`docs/reference/agent-tools.*`,
      with a golden test), shipped as `dist/runtimes/ai.generic/<version>/tools.json`;
    - `NODE_HELP` answered with the cards;
    - **T8:** `behavior.provider` per node, with the key from the node's own tenant;
    - **T9:** `behavior.multimodal`; the old key is refused;
    - **A-95:** no log line carries a published link;
    - CSV cells never run as formulas.
  - **ai.generic and the frontdesk:** their control plane is accepted only from their real
    authorities. The frontdesk keeps only the thread-state get and put tools.
  - **The `NODE_HELP` path:**
    - the router's protected actions (32) and rule (3)'s reads, with both wasm files rebuilt;
    - SY.orchestrator's `node_help_flow` runs in its own task and answers at once for a node that
      ai.generic does not run;
    - SY.admin's `node_help`, for Archi.
  - **`get_runtime`** answers the version's `tool_catalog`, read from a regular file, bounded.
    Archi reads it first, then `node_help`.
- **Deploy:**
  - build of `89848d8` in 25 min, publish, deploy in 277 s;
  - snapshots `pre-tools-0-1-86` on the 4 VMs (`pre-hardening-0-1-83` was deleted);
  - 0.1.86 on all 4 (core manifest `151d8bab329a71c7`), with health clean;
  - the web door was untouched: `route=acknowledged upstream=ready io.web=running`.
- **Gate:**
  - **The catalog:**
    - `node_help` on `AI.pruebas@worker1` answered its 14 cards (ai.generic 0.1.86) in 3.2 s,
      across three hops;
    - on `IO.web@motherbee`, it answered at once: "the node runs io.web: only ai.generic nodes
      answer NODE_HELP";
    - `get_runtime ai.generic` answered `tool_catalog`: 14 tools, 32 KB;
    - Archi reached both through its own translations (SCMD, no model).
  - **The control plane, the same probe before and after** (`AI.intruso` on worker1):

    | Probe | 0.1.85 | 0.1.86 |
    |---|---|---|
    | `CONFIG_GET` as `system` | dropped by the router | dropped by the router |
    | `CONFIG_GET` as `admin` | **the agent answered its whole config** | refused: `unauthorized`, `effective_config: null` |
    | `config_get` in lowercase | **passed the router and was answered** | refused by the agent |

  - **A real agent, both providers.** `AI.pruebas` wrote its own page and published it:
    - on Claude, the hive's provider, in 23 s;
    - after a `config-set` with `provider: openai`, on gpt-5.5 with the tenant's OpenAI key, in
      22 s. OpenAI accepted the new tool definitions;
    - both links were served from outside;
    - no line with `/public/` reached the agent's journal (A-95);
    - `llm_usage` charged both to `pruebas` by provider: Anthropic shows cache writes and reads
      (6,376 each), and OpenAI read 2,560 from its cache;
    - the agent was set back to the hive's provider.
  - **T9:**
    - a `config-set` with `behavior.capabilities` was refused with a clear message;
    - `AI.pruebas`'s saved config never had the key, so the boot conversion was not exercised
      live (it is covered by tests).
  - **The frontdesk:** RUNNING, HEALTHY.
  - **Health:** `failed=0` on all 4. The one denial, on worker1, is the probe's `CONFIG_GET`.
- **Cleanup:** none needed. The test tools stay: the tenant `pruebas`, its keys and
  `AI.pruebas@worker1`.
- **Upgrading another hive:**
  - nothing by hand;
  - before upgrading, check that no AI node has a saved `behavior.base_url` without
    `behavior.provider`: since 0.1.86, such a node boots FAILED_CONFIG.
- **Rollback:**
  - snapshot `pre-tools-0-1-86`;
  - or `apt install fluxbee=0.1.85` plus the core update of the spokes. Then put each AI node's
    config back into the 0.1.85 shape, because 0.1.85 refuses the fields 0.1.86 writes
    (`provider`, `multimodal`): restore `config.json.pre-0.1.86` where the conversion made one, or
    send a `config-set` without them (the AI runbook, "Rolling back to 0.1.85").

## 0.1.85 — The edge proxies the web host to io.web, a new managed node on the motherbee behind mesh mTLS; web_status; core IO runtimes pinned (io-web-v2 §11.2; A-89, A-90, A-91, A-92)

- **Date:** 2026-10-24 (ART) · **Previous version:** 0.1.84 · **Commits:**
  - `5f796be`: the SDK's mesh module, the refactor of step 1;
  - `95bacd3`: the release.
- **Scope:** the motherbee and the three spokes (core update), and one new node started by the
  operator: `IO.web@motherbee` in the root tenant.
- **Design:** [io-web-v2](../docs/io-web-v2.md) §11.2. Built by agents in two steps:
  - step 1, the SDK's mesh module;
  - step 2, in parallel: the proxy, io.web, and `web_status`.

  One code review round (security, operations); its fixes are FINDINGS A-92. The deferred ones are
  A-89 and A-90.
- **What changed:**
  - **The SDK (`fluxbee_sdk::mesh`, feature `mesh-tls`):**
    - the mesh's TLS material and the hive registry readers, one copy for the router, SY.admin,
      SY.orchestrator, SY.edge, SY.vault and io.web, each keeping its own reading;
    - a client config that verifies the server by name;
    - a server config that admits only some registry roles. It keeps no sessions, so a resumed
      session never skips the check (A-92).
  - **SY.edge:** a declared web host is proxied to io.web.
    - **The upstream:** the host the ingress's router dials, on port 9200, over mesh mTLS, with the
      server verified as `motherbee`.
    - **Requests:** GET and HEAD only, with no body (405, 400). The framing is rebuilt and
      hop-by-hop headers are stripped both ways. The edge sets its own forwarding headers and
      request id.
    - **Errors and limits:**
      - a fixed 502 with the request id;
      - a 503 cap (`edge.web_max_inflight`, 128);
      - 5 s connect and 30 s head timeouts.
    - **Logs:** one line per request, with the path and never the query. Failures are logged
      aggregated.
    - A web host on another port gets 404.
    - The `EDGE_WEB_ROUTES` answer carries the upstream's state.
  - **io.web (`nodes/io/io-web`):** a managed IO runtime.
    - It runs only as `IO.web@motherbee` in the root tenant, with a fail-closed self-check.
    - `base-nodes.json` lists it with `boot: false`.
    - It serves HTTPS on `0.0.0.0:9200` with the motherbee's mesh leaf.
    - It admits only a client whose hive the registry lists as a connected ingress, checked in the
      handshake and again after it. It cuts the connection when that changes.
    - It serves a minimal page under a strict CSP and `/healthz`; everything else is 404.
  - **SY.orchestrator:** a core IO runtime runs only in the root tenant (`TENANT_ROOT_REQUIRED`)
    and only as `IO.<x>@motherbee` (`CORE_IO_NAME_MISMATCH`).
  - **SY.admin:** `GET /web/status` (`web_status`) shows:
    - the host;
    - the certificate's names;
    - the route the edge acknowledged, and its upstream;
    - io.web's state.

    Archi reads it, and `ops.py health` prints a `web` line.
- **Deploy:**
  - build of `95bacd3` in 26 min, publish in 12 s, deploy in 223 s;
  - snapshots `pre-web-0-1-85` on the 4 VMs (`pre-acme-0-1-82` was deleted);
  - 0.1.85 on all 4 (core manifest `626fb3e7971bfe3e`), with health clean.
  - `web_status` right after: the route acknowledged, the upstream `ready`, io.web `absent`. The
    Archi host answered the fixed 502 `UPSTREAM_UNAVAILABLE` with its request id.
- **The one step by hand** (approved by the operator): `run_node IO.web@motherbee` in the root
  tenant. The node came up RUNNING, HEALTHY and CONFIGURED, serving on `0.0.0.0:9200` and
  admitting `ingress`.
- **Gate:**
  - **From outside, strict TLS:**
    - `https://archi.<id>/` serves io.web's page with:
      - `default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`;
      - `nosniff`, `no-referrer` and `no-store`;
      - no version.
    - HEAD 200 with no body. `/healthz` 200. An unknown path and `/e/` on the Archi host: io.web's
      404.
    - At the edge: POST, OPTIONS and TRACE got 405 with `Allow: GET, HEAD`; a GET with a body and
      an Upgrade got 400.
    - Spoofed forwarding headers never reached io.web.
  - **From inside the mesh,** dialling `10.10.10.10:9200` with each hive's leaf:

    | Hive | Result |
    |---|---|
    | ingress1 | admitted, 200 |
    | ingress1 with no certificate | refused (`certificate_required`) |
    | worker1 | refused in the handshake (`access_denied`) |
    | worker1 with no certificate | refused |
    | egress1 | refused (`access_denied`) |

    io.web logged each refusal with the hive and its role.
  - **Logs:** a query (`?code=…`) appeared in neither the edge's log nor io.web's. One request id
    is on both sides. The edge logs the client's real address. The proxy took 7–12 ms.
  - **The door (0.1.84's checks):**
    - the Archi host, with `:443` or uppercase and a trailing dot, is proxied; with `:8443`, 404;
    - SNI for the main name with Host for Archi goes to Archi, because routing is per request;
    - the main name, the IP literal, an unknown host and two Hosts answer as in 0.1.84;
    - the certificate keeps its two names.
  - **Restarts:**
    - after an edge restart, the route came back from disk, and the Archi host answered 200 at
      once;
    - after `restart_node IO.web`, there was no gap seen from outside.
  - **Refusals:** each of these got `CORE_IO_NAME_MISMATCH`, and IO.blob and IO.cloud were
    untouched:
    - io.web as `IO.webx` in the root tenant;
    - io.web as `IO.webt` in a test tenant;
    - io.web under the name `IO.blob@motherbee`.
  - **Regressions:**
    - Cloud's relay through `/e/` works;
    - a page published from worker1 (A-81's test) was `ok` after 12.8 s, served from outside, 404
      after the unpublish, and nothing was left on any hive.
  - **Health:** `failed=0`, `denials=0` on all 4. The ops line reads
    `web host=archi.… route=acknowledged upstream=ready io.web=running`.
  - **Covered by tests only:**
    - `TENANT_ROOT_REQUIRED`: a non-canonical name is refused first;
    - the connection cut on a registry change;
    - the 503 cap;
    - the TLS resumption fix.
- **Cleanup:**
  - the gate tenants and nodes (deleted and purged);
  - the publication (unpublished);
  - the probe scripts on the hives.
- **Upgrading another hive:**
  - the release needs nothing by hand;
  - where the web door is wanted (after 0.1.84's `web:` and two-name certificate), the operator
    starts `IO.web@motherbee` in the root tenant once;
  - the ingress must reach the motherbee's 9200/tcp. No host rule is written today.
  - A factory reset removes io.web, which is `boot: false`.
- **Rollback:**
  - snapshot `pre-web-0-1-85`;
  - or kill and purge `IO.web@motherbee`, then `apt install fluxbee=0.1.84` plus the core update
    of the spokes. Nothing on disk changes format: the SDK refactor keeps every path. 0.1.84's
    edge answers 404 for the web host.

## 0.1.84 — The door ready for a second host: one certificate for two names, the edge serves by host, the door's own fixes, a worker's agent can publish (io-web-v2 §11.1; A-87, A-86, A-88, A-83, A-82, A-81)

- **Date:** 2026-10-23 (ART) · **Previous version:** 0.1.83 · **Commit:** `5be9e7b`.
- **Scope:**
  - motherbee and the three spokes (core update);
  - the motherbee's `hive.yaml` (`web: {archi: true}`);
  - the edge's certificate (two names).
- **Design:** [io-web-v2](../docs/io-web-v2.md) §11.1. One review for fit and one for security split
  stage 1 in two: this release (the door) and 0.1.85 (the proxy and io.web).
- **What changed:**
  - **SY.admin:**
    - `web: {archi: true}` declares the Archi host: `archi.` + the host of
      `admin.public_base_url`, logged at boot;
    - the ACME client takes a list of names:
      - one order carries them all, and each authorization is armed, settled and cleared;
      - coverage and chain checks run per name;
      - 0.1.83's `acme.json` reads as a one-name list;
      - the main name is ordered alone only when that loses nothing, or once the renewal is 48 h
        overdue;
    - `EDGE_WEB_ROUTES` goes to the edge every 60 s on its `tls` channel. It is admitted only from
      `SY.admin@motherbee`: router lists, `PROTECTED_SYSTEM_ACTIONS` (31), the policy, both wasm
      files;
    - **A-81:** `publish_artifact`:
      - asks the producer's hive to scan its blob folder;
      - waits up to 30 s, outside the publication lock, for the file in the motherbee's `active/`;
      - runs under a 110 s budget;
      - releases what was curated on any curate error.
  - **SY.edge:**
    - **Routing by host:** one canonical host per request.
      - A declared web host gets 404 on every path; so does an unknown host.
      - The door's routes answer only the main name, an IP literal or no Host.
      - Two Hosts get 400.
      - The web routes are kept in `web_routes.json`, so a restart serves them at once.
    - **A-87:** hyper's HTTP/1 builder, with a header-read timeout that starts before the first
      byte. No protocol sniffing, no HTTP/2.
    - **A-86:**
      - every connection's stream is paced: 30 s of idle credit, then 1 KiB/s, with reads
        charged only while a body is read;
      - a 30 s body deadline;
      - `TCP_NOTSENT_LOWAT` 16 KiB;
      - per-IP caps: `edge.max_connections_per_ip` (256) and `edge.public_max_inflight_per_ip`
        (8); 0 turns either off;
      - the header buffer is capped at 64 KiB (431 beyond).
    - **A-88:** one fixed error body per code; the detail goes only to the log.
    - **A-83:** a response that cannot be built is a 500. Every response gets the security headers.
    - **A-82:** only `SHA-256(key)` is stored or logged. `publications.json` is converted once at
      start, and the conversion is reported.
  - **SY.storage:** `turns.ctx`/`seq` and their index are dropped (step 2 of 2), behind a schema
    check, and the step is logged.
  - **lab/ops.py:** the edge-cert line lists the certificate's names.
- **Deploy:**
  - build of `5be9e7b` in 37 min; deploy in 266 s;
  - snapshots `pre-door-0-1-84` on the 4 VMs (`pre-batch-0-1-81` was deleted);
  - 0.1.84 on all 4 (core manifest `2e04bae5f1eeb8d4`); health clean;
  - SY.admin's first web-route push found the edge restarting (`NODE_NOT_FOUND`). The next, 60 s
    later, was ACKed.
- **The transition** (approved by the operator; the four steps of io-web-v2 §11.1):
  1. `web:` with `archi: true` added to the motherbee's `hive.yaml` (the copy before:
     `/root/hive.yaml.bak-pre-0184-web`);
  2. SY.admin restarted, logged the Archi host and asked ACME for both names;
  3. `POST /acme/test`: both names issued and checked against Let's Encrypt staging;
  4. `POST /acme/renew`: the new certificate was installed at 23:19 UTC: Let's Encrypt YE2, both
     names, valid until 2027-01-21.
- **Gate:**
  - **The certificate:**
    - from outside, both names verify against one certificate;
    - `/acme/status` and `ops health` list both names, with no condition.
  - **Hosts, from outside:**
    - the main name: `/healthz` 200 with `nosniff`; `/e/<unknown>` 404 with a fixed body;
    - the Archi host answers 404 on `/healthz`, `/e/` and `/public/`, including:
      - `:443`, uppercase with a trailing dot, and `:8443`;
      - SNI for the main name with Host for the Archi host;
    - an unknown host: 404; the IP literal: 200; two Hosts: 400;
    - after an edge restart, the route came back from disk (`web_hosts=1`), and the Archi host
      still answered 404.
  - **Connections:** a connection with one byte was closed after 30.2 s; an h2 preface, in 0.3 s.
  - **Cloud through the door:** a relay (`list_tenants`) works.
  - **A-81, with a mesh client instead of the model:**
    - why no model: a tenant's agents read only their own tenant's AI key, and the test tenant had
      none;
    - setup: a test agent's identity on worker1 (`AI.gate0184@worker1`), its node stopped and its
      ILK kept;
    - the page was written into worker1's `active/`, and `publish_artifact` was sent 1 s later;
    - result: `ok` after 12.8 s and 13.3 s (two runs), with no warning in SY.admin's log;
    - from outside, the link served the page with the sandbox CSP, `nosniff` and `no-store`;
    - after the unpublish, it answered 404.
  - **A-82:** the edge logs `key_sha256`; no raw key is left in its state directory.
  - **Storage:** the columns and their index are gone; SY.storage logged the step.
  - **Health:** `failed=0` and `denials=0` on all 4 from the deploy through the gate.
  - **Covered by tests only:**
    - the per-IP caps, the pacing and the body deadline;
    - a 500 with the security headers (A-83) and an `/e/` reply failure (A-88);
    - the fallback to the main name alone.
- **Cleanup:**
  - the gate tenants, nodes and ILKs (purged by the teardown);
  - the publications (unpublished);
  - the gate blobs, gone from every hive within 90 s.
- **Upgrading another hive:**
  - the release needs nothing by hand;
  - a motherbee that wants the Archi host:
    1. needs `acme:` on, and DNS for `archi.<id>` must resolve first (HTTP-01 for that name);
    2. then runs the four steps above.
- **Rollback:**
  - snapshot `pre-door-0-1-84`;
  - or `apt install fluxbee=0.1.83` plus the core update of the spokes:
    - 0.1.83 neither writes nor needs the dropped columns, and it ignores `web:`;
    - 0.1.83's SY.admin cannot read the new `acme.json`. It sets the file aside and treats the
      served certificate as hand-seeded until a `/acme/renew`;
    - the edge's `publications.json` was converted to key hashes, which 0.1.83 cannot use. PROD
      had no live publication;
  - back to 0.1.82, also `ALTER TABLE turns ADD COLUMN ctx TEXT, ADD COLUMN seq BIGINT;`.

## 0.1.83 — Control-path hardening: the admin answers mesh callers by an allowlist, orchestrator actions get a direction, the router binds WAN senders, SSH on the DMZ hosts, only a vouched email identifies a person (A-62, A-20, A-22, A-42, A-46 stage 4, A-55, A-79)

- **Date:** 2026-10-22 (ART) · **Previous version:** 0.1.82 · **Commit:** `5fb8dab`.
- **Scope:** motherbee and the three spokes (core update). No step by hand: the code, the baked
  policy or the orchestrator applies everything (the operator's rule for this batch).
- **Design:** docs/control-path-hardening-v1.md. One design review (security, operations) and one
  code review round (security, operations, correctness); the code review's fixes are FINDINGS A-79.
- **What changed:**
  - **SY.admin (A-62):**
    - mesh callers by an allowlist (`mesh_access`, `authorize_mesh_caller`); a caller on an ingress
      or egress hive gets nothing; roles come from the registry and fail closed;
    - SY.wf-rules publishes only inline workflow packages, never `wf.engine`, with only the fields
      it sends, and `sync_hint` waits at most 5 s;
    - node teardown is one `teardown_node`: the secrets first, then the ILK, each step reported;
    - the WF ownership check reads shared memory (503 `INVENTORY_UNAVAILABLE` when it cannot);
    - `kill_node` and `remove_node_instance` wait 180 s.
  - **Orchestrator actions (A-20):** rule (3) admits mutations only from `SY.orchestrator@motherbee`
    and reads also from the same hive; rule (4) never admits the spoke-only handshake on the
    motherbee; the orchestrator answers admin messages only from its own hive's SY.admin.
  - **SY.identity:** an orchestrator acts only on its own hive's nodes; canonical ILK ids at every
    boundary, replicas included; a channel another ILK holds is never taken (`ICH_CONFLICT`); a
    node registers no email.
  - **The router (A-22, A-79):**
    - sockets 0600 with a peer-uid check;
    - a WAN sender resolves only in its peer's bucket;
    - a UUID two hives list resolves to neither;
    - from hive P's LSA: only nodes `*@P`, routes for P's destinations, taps on P's traffic to P's
      nodes;
    - a tap copy carries no SYSTEM authority;
    - sibling regions must belong to the router's user.
  - **SSH (A-46 stage 4 minimal, A-55):**
    - `table inet fluxbee_ingress`: SSH only from the motherbee and `ingress.ssh_allow_from`,
      applied at boot and on reconcile with a boot unit, never narrowed on an input failure;
    - the join checks its own SSH source before installing anything;
    - `egress.ssh_from_wan` (default true);
    - no ufw or firewalld writes; an active one raises `host_firewall_active`.
  - **A-42:** the frontdesk takes handoffs only from IO nodes with the `frontdesk_handoff` mark
    (io.api, io.cloud and the first-contact gate stamp it); a typed email is `claimed_email`, never
    indexed or merged; the vouched email survives the conversation; the registration tool acts only
    on the message's own ILK.
  - **Debt:** one rcgen (0.14) and x509-parser (0.18), checked against a CA made by 0.1.82;
    `turns.ctx`/`seq` no longer written, now nullable (dropped next release); stale IO docs; dead
    code.
- **Deploy:**
  - build of `5fb8dab` in 22 min, publish in 12 s, deploy in 251 s;
  - snapshots `pre-hardening-0-1-83` on the 4 VMs (`pre-batch-0-1-80` was deleted);
  - 0.1.83 on all 4 (core hash `fc2edab98e4b9740`): the spokes, still on 0.1.82, took the core
    update over the mesh from the motherbee, whose certificate rcgen 0.14 issued; health clean.
- **Gate:**
  - **SSH on ingress1:** its table holds loopback, SSH from 10.10.10.10 and a drop of every other
    SSH; the boot unit is enabled; one "applied" line. 10.10.10.30:22 opens from the motherbee and
    loopback, not from worker1 or egress1. egress1's SSH is unchanged.
  - **Refusals, from a throwaway mesh client:**
    - a node on ingress1 asking SY.admin: `UNAUTHORIZED` (*an ingress or egress hive … may ask
      SY.admin for nothing*);
    - a `WF.*` node on worker1 asking for `inventory`: `UNAUTHORIZED`;
    - a SPAWN from ingress1 to the motherbee: dropped by the router (the one denial in health);
    - an admin read from ingress1 to the motherbee's orchestrator: `FORBIDDEN`;
    - an ILK_PURGE from a non-orchestrator: `UNAUTHORIZED_REGISTRAR`.
  - **What keeps working:**
    - a node's life on worker1: an active test tenant, `AI.gate0183@worker1` launched, a secret
      dedicated to it, `kill_node` with `purge_instance` reporting `vault_secrets_purged` 1 of 1
      and the ILK marked and purged (`teardown_node` from `SY.orchestrator@worker1`);
    - Archi relaying `inventory` to SY.admin (an SCMD, no model): 4 hives, 32 nodes;
    - Cloud through the public door: a relay (`list_tenants`), `create_tenant`, and
      `register_human` complete with the email in `identification.email`;
    - a workflow deployed on worker1 through SY.wf-rules in 5 s, then deleted;
    - `POST /acme/test`: issued and checked against Let's Encrypt staging.
  - **Logs:** SY.admin refused only the two probes; the orchestrator's inbox only the probe.
    SY.admin logged each hive's role at start.
  - **Router:** three `foreign_source` warnings (7 frames), all transient: RT.gateway@egress1 at its
    restart and the gate node on worker1 at its connect and purge, before or after its hive's LSA
    listed it. 0.1.82 dropped the same frames without a log line.
  - **Storage:** `turns.ctx`/`seq` nullable, none written since the deploy; turns keep landing.
  - **Health:** `failed=0` on all 4; the motherbee's one denial is the SPAWN probe.
  - **Covered by tests only:** a forged WAN sender, UUID shadowing, taps (PROD has none), the
    sibling-region check, SY.identity's scope from a real orchestrator name, the join pre-checks (no
    join was run), the conversation's claimed email, channel conflicts.
- **Cleanup:** the gate tenants (deleted and purged), the gate node and its secret (purged by the
  teardown), the gate person (deleted and purged), the gate workflow (deleted).
- **Upgrading another hive:**
  - nothing by hand;
  - a hive whose registry entry lacks `hive_id`, `role` or `status: connected`, or whose join is not
    `done`, is refused every mesh request at SY.admin (each role is logged at start);
  - where operators reach the ingress by SSH from another network, list it in add_hive's
    `ssh_allow_from`, or set `ingress.ssh_allow_from` in the ingress's `hive.yaml` and restart its
    orchestrator.
- **Rollback:**
  - snapshot `pre-hardening-0-1-83`;
  - or `apt install fluxbee=0.1.82` plus the core update of the spokes (0.1.82 accepts the nullable
    `ctx`/`seq`). The ingress keeps `fluxbee_ingress` and its boot unit, which 0.1.82 does not
    know: SSH stays limited to the motherbee until `fluxbee-ingress-nft.service` is disabled and
    the table deleted.

## 0.1.82 — The edge's certificate from Let's Encrypt, issued and renewed by SY.admin; the vault's notice reaches the edge (O6, A-78, PB-1)

- **Date:** 2026-10-21 (ART) · **Previous version:** 0.1.81 · **Commit:** `d2980cf`.
- **Scope:**
  - motherbee and the three spokes (core update);
  - `hive.yaml` on the motherbee (`acme:` and `egress.reachability_url`) and on egress1
    (`egress.reachability_url`);
  - the certificate PROD's edge serves.
- **Design:** docs/acme-edge-certificates-v1.md. It was reviewed once as a design (protocol and
  security, fit with the code, operations) and once as code (the ACME client, the edge, the
  router/vault/orchestrator).
- **What changed:**
  - **SY.admin is the ACME client.**
    - It uses TLS-ALPN-01 on the edge's :443 with instant-acme 0.8.5.
    - The name is the host of `admin.public_base_url`. The CA, Let's Encrypt by default, comes
      from `acme:`.
    - Renewals happen in the ARI window, else at two thirds of the certificate's lifetime.
    - Alerts are relative to the lifetime. New actions: `GET /acme/status` and `POST /acme/renew`,
      `/acme/test`, `/acme/reload`.
  - **SY.edge:**
    - It mints the challenge certificate itself.
    - It swaps its certificate without restarting (PB-1).
    - It waits for a certificate instead of crash-looping when the secret is missing.
    - It answers `EDGE_TLS_STATUS`, `EDGE_TLS_RELOAD` and `EDGE_ACME_CHALLENGE` from
      `SY.admin@motherbee` only.
    - The public door times out silent clients and caps connections.
  - **A-78:** SY.vault sends its change notice to an owning edge as a unicast, and the router's
    edge gate admits only that. An edge can no longer read a general secret.
  - **Smaller changes:**
    - the certificate alerts go to the drift alerts;
    - the egress' internet probe takes its URL from `hive.yaml` (no `fluxbee.ai` in code);
    - the `.deb` depends on ca-certificates and builds `--locked`.
- **Before the deploy** (the operator's approval, 2026-10-21):
  - `egress.reachability_url: "https://fluxbee.ai"` was added to the motherbee's and egress1's
    `hive.yaml`. Backups are `hive.yaml.bak-pre-0182-reachability`.
  - The chain the edge served (the Sectigo wildcard) was parsed with the new boot checks: 4 of 4
    certificates, valid, 113 days left, the name covered.
- **Deploy:**
  - build of `d2980cf` in 38 min (new crates), deploy in 235 s;
  - snapshots `pre-acme-0-1-82` on the 4 VMs (`pre-stream3-0-1-79` was deleted);
  - 0.1.82 on all 4, health clean.
  - The edge came up serving the wildcard from the vault (version 1), never `awaiting`.
- **Gate:**
  - **A-78:** a throwaway secret owned by the edge was put and deleted. Both notices reached the
    edge (`VAULT_SECRET_CHANGED … origin=SY.vault@motherbee`), the first ever seen there. Nothing
    reloaded.
  - **`acme:` added** to the motherbee's `hive.yaml` (`terms_agreed: true`, accepted by the
    operator; no contact), and SY.admin restarted while idle. Backup:
    `hive.yaml.bak-pre-0182-acme`. Nothing was replaced, because the wildcard is hand-seeded.
  - **`POST /acme/test`:** Let's Encrypt staging validated the challenge from the internet and
    issued a certificate in 8 s. The only refusal was the expected one (`UnknownIssuer`, staging
    root). Nothing was installed.
  - **`POST /acme/renew`:** Let's Encrypt production issued and the edge installed in 7 s.
    - Issuer `Let's Encrypt YE2`, SAN `hive-k3m9x7q2.fluxbee.ai`.
    - Valid 2026-10-22 → 2027-01-20 (90 days, `classic`); fingerprint `3ebadf52…`.
    - The vault holds it as version 2, with the wildcard as the previous version.
  - **Verified strictly** (Python `ssl`, system roots, no AIA fetching) from inside (motherbee →
    ingress1) and from outside through the public name: TLS 1.3, chain verified, `/healthz` 200.
  - **Rollback, both ways (PB-1 + A-78 live):** a vault rollback put the wildcard back, and the edge
    swapped to it on the vault's notice alone, without a restart and without `/acme/reload`. A
    second rollback brought Let's Encrypt back the same way. sy-edge did not restart after the
    deploy.
  - **Conditions:** the 2-min check landed in the 9 s the wildcard was served. It opened
    `foreign_certificate`, and `POST /acme/reload` re-evaluated and closed it. The drift alerts
    hold one `open` and one `closed` row.
  - **Health:**
    - `failed=0 denials=0 srcdrops=0 streamlost=0 usagelost=0 usagerej=0` on all 4;
    - `edge-cert acme=on conditions=none`.
  - **Internet probe:** egress1 reports `internet_reachable=true` against the URL. The motherbee
    probes at boot (`true`) and reports `not_probed` on its ticks, where 0.1.81 logged `false`.
- **Next automatic renewal:** in Let's Encrypt's ARI window, around day 60 (late December 2026).
  The Sectigo wildcard expires 2027-02-12. After two renewals it is no longer in the vault; its
  original files stay with the operator.
- **Upgrading another hive:** none of this turns on by itself.
  - Without `acme:` the edge serves its seeded certificate and SY.admin only watches its expiry.
  - Without `egress.reachability_url` the internet probe reports `not_configured`.
  - The shipped example's old `ipv6: "block"` was a value the code refuses; it is `"blocked"`.
- **Rollback:**
  - The certificate: `POST /hives/motherbee/vault/secrets/edge_tls_fluxbee_ai/rollback`. The edge
    swaps on the notice; `POST /acme/reload` re-evaluates.
  - The code: snapshot `pre-acme-0-1-82`, or `apt install fluxbee=0.1.81` plus the core update of
    the spokes. 0.1.81 cannot renew, so roll the certificate back first.

## 0.1.81 — The open findings closed: agent assets reach the workers, a removed hive is cut off, the Go SDK matches Rust, Archi reconciles what exists (A-72, A-48, A-75, A-24, A-76, A-1, A-2)

- **Date:** 2026-10-20 (ART) · **Previous version:** 0.1.80 · **Commits:** `4e9f91e` (fixes and
  cleanup) and `99b0d2a` (format only; CI now checks the Rust and Go format).
- **Scope:** motherbee + the three spokes (core update), plus the one-time steps below.
- **What changed** (each finding verified in the code first, one review round of seven reviewers):
  - **A-72:** a worker-only Syncthing folder, `fluxbee-dist-agent-assets`, carries
    `blob/agent-assets` from the motherbee (send-only) to every worker (receive-only); hives that
    joined earlier get it with their core update. ai.generic reads an asset as a regular file only,
    and a configured agent keeps its definition until a complete new one is readable.
  - **A-48:** the hive registry is the one list. The motherbee's router rejects a hive it does not
    list (`HIVE_NOT_REGISTERED`) and closes a removed hive's session within ~10 s; `remove_hive`
    deletes the hive's identity key; a motherbee boot sweep deletes keys with no registry entry;
    `wan.authorized_hives` is gone.
  - **A-75:** the Go SDK matches Rust (no family-wide reply shapes, system RPCs with TTL 16, an
    oversize frame refused without dropping the link); SY.timer no longer answers router notices.
  - **A-76:** SY.admin's status and per-hive inventory routes, the vault refusal for a hive without
    a vault, vault metadata, the OPA check as a pure read, node status of SY.* nodes, the router
    and identity regions after a restart or a limit change, the AI nodes' dead config fields,
    handler retries and call timeouts, the frontdesk's status. One router per hive is the supported
    topology.
  - **A-1 / A-2:** the egress join reads `edge_ip` from the host and the egress checks its LAN leg,
    forwarding and IPv6 block; a join that leaves password logins on says so.
  - **A-24 and what the review found in Archi:** its snapshot reads each producer's real answer,
    workflows are owned and pinned like the OPA policy, routes and VPN rules are validated like
    SY.config.routes, the executor waits for a hive's join (FINDINGS A-77).
  - **Cleanup:** SY.storage's base schema (`turns.message` NOT NULL, no `storage_migrations`), the
    one-time transitions and the dead tools and scripts removed, `scripts/install.sh` a wrapper of
    the `.deb`.
- **Before the deploy** (the operator's approval of 2026-10-20):
  - **egress1:** `edge_ip` 10.10.10.1 → 10.10.10.40 in `/etc/fluxbee/hive.yaml` (backup
    `hive.yaml.bak-pre-0181-edge-ip`) and in the motherbee's `hives/egress1/info.yaml` (backup
    `/root/egress1-info.yaml.bak-pre-0181-edge-ip`). eth0 carries 10.10.10.40; .1 was add_hive's
    guess ("first usable IP"), and 0.1.81 stops an egress whose `edge_ip` is not on its LAN leg.
    Nothing routed by that value.
  - **Database:** `ALTER TABLE turns ALTER COLUMN message SET NOT NULL;` (0 rows without one).
  - **On 2026-10-19,** with the operator's approval: the three empty dead tables of the 0.1.80 entry
    (`events`, `memory_items`, `storage_reactivation_applied`) were dropped.
- **Deploy:**
  - build of `99b0d2a` in 23 min, publish in 22 s, deploy in 240 s;
  - snapshots `pre-batch-0-1-81` on the 4 VMs (`pre-stream2b-0-1-78` was deleted);
  - 0.1.81 on all 4 (core hash `8157e8245c5de4a1`), health clean.
- **After the deploy** (same approval): `DROP TABLE storage_migrations;`, and the stored ufw rules that
  no longer apply deleted (22000/udp and 21027/udp on the 4 hosts, 22000/tcp on the spokes). ufw is
  inactive on all four, so nothing changed live.
- **Gate:**
  - **A-48:**
    - at boot the motherbee deleted `identity/keys/worker2.key` (worker2 was removed on 2026-10-06):
      `deleted the identity key of a hive the registry does not have (A-48)`;
    - VM 104 (fb-worker2), which kept its certificate and its key, was powered on. Its router dialed
      the motherbee and got `wan peer rejected: hive not registered … reason=HIVE_NOT_REGISTERED`;
      its identity sync got `auth: no key for hive 'worker2'`. It runs its old version, so it
      retried every 5 s (a 0.1.81 spoke backs off to 60 s). VM 104 was powered off again.
  - **A-72:**
    - the motherbee declares `fluxbee-dist-agent-assets` (send-only, shared with worker1); worker1
      got it with its core update (receive-only, owned by the Syncthing user) with the 4 existing
      assets; ingress1 and egress1 do not have it;
    - a role created through Archi (`POST /api/agent-assets`; mode 0644, no temp file left) reached
      worker1 in ~14 s with its hash;
    - an agent in a test tenant on worker1 (`AI.gate0181@worker1`, `claude-sonnet-5-5`) started with
      `definition_state: empty` and read `composed`, role loaded, after `set_ilk_definition`.
  - **AI config:** a `CONFIG_SET` with `behavior.instructions` answered `invalid_config` (*unknown
    field `instructions`*); nothing changed.
  - **A-1:** egress1 reconciles with `edge_ip=10.10.10.40 … lan_leg_ok=true ipv4_forwarding=true
    ipv6_blocked=true`.
  - **A-76, SY.admin and SY.vault:**
    - `GET /hives/motherbee/status` answers ok (always 500 before);
    - `GET /hives/worker1/inventory/summary` gives worker1's totals (8 nodes: RT 1, SY 7);
    - `GET /hives/worker1/vault/secrets` answers `INVALID_REQUEST` (*SY.vault runs only on the
      motherbee…*);
    - the metadata of an ILK-bound secret answers ok (`UNAUTHORIZED` before);
    - node status reads RUNNING/HEALTHY for SY.storage, RT.gateway, SY.frontdesk.gov, SY.architect
      and SY.identity@worker1.
  - **OPA check:** a valid policy answered ok (hash, 74 ms, 138,850-byte wasm, no version); an
    invalid one `COMPILE_ERROR`; the 4 hives stayed at v0, in sync. Archi, asked to check a policy
    with its read tool, answered that it compiles; nothing was staged.
  - **Archi:** its 4 cookbooks were seeded (empty in PROD until now); the Messages API answers.
  - **Storage:** usage records and turns keep landing (Archi's 2 calls; 33 new turns).
  - **Health:** `failed=0 denials=0 srcdrops=0 streamlost=0 usagelost=0 usagerej=0` on all 4.
  - **Covered by tests only:** the identity region recreate, the executor's wait for a join, A-2's
    warning, the Go SDK's oversize refusal and SY.timer's notice guard, Archi's reconcile of nodes,
    routes, VPN rules and workflows.
- **Cleanup:** the gate node (killed with `purge_instance`), its tenant (deleted and purged), the
  gate role (deleted through Archi; the deletion reached worker1), Archi's gate session.
- **Upgrading another hive:**
  - an ai.generic `config.json` written by 0.1.80 or earlier carries keys 0.1.81 refuses
    (`behavior.instructions`, the old `runtime.*`): that node boots `FAILED_CONFIG` until it gets a
    new `CONFIG_SET`, or is purged and created again (PROD had none);
  - a database created before 0.1.81 needs the `ALTER` above, and the `DROP` after the upgrade;
  - an egress whose `edge_ip` is not on its `lan_iface` stops at boot: fix `edge_ip` first;
  - a hive older than 0.1.78 still upgrades through 0.1.79.
- **Rollback:** snapshot `pre-batch-0-1-81`, or `apt install fluxbee=0.1.80` plus the core update of
  the spokes (0.1.80 accepts the NOT NULL column and creates `storage_migrations` again).

## 0.1.80 — The repo cleanup, Archi's read tool reads only, a refused route changes nothing, the message being answered is never cut (A-73, A-74, A-71)

- **Date:** 2026-10-17 (ART) · **Previous version:** 0.1.79 · **Commit:** `58db83a`, on top of the
  cleanup pass (`41decbd`, `9b50b96`, `c70be7e`).
- **Scope:** motherbee + the three spokes (core update).
- **What changed:**
  - **The cleanup pass** (the operator's catalog, approved by group):
    - about 20,600 lines out;
    - the one-time boot transitions of 0.1.75–0.1.78, the diags and scripts A-68 left broken,
      40 old lab scripts, the cognition test nodes;
    - dead tables, fields and functions, the SDK's blob confirm, stray files;
    - the scaffold's templates now write what the runtimes accept.

    The docs were rewritten from the code (docs/README.md is the index) and the repo is in
    English.
  - **A-73:** Archi's read tool (`fluxbee_system_get`) runs reads only. Every change goes through
    the plan compiler and the operator's confirmation.
  - **A-74:** SY.config.routes commits a change only when the config region accepts it. It
    answers every refusal and saves the file through a rename.
  - **A-71:** the AI SDK no longer cuts the message being answered at 1,200 characters. That cut
    lost an agent's message behind its memory, and gave Archi's pipeline stages cut inputs since
    March. ai.generic keeps the person's own words in its immediate history.
- **Deploy:**
  - build of `58db83a` in 30 min, publish in 12 s, deploy in 239 s;
  - snapshots `pre-batch-0-1-80` on the 4 VMs (`pre-stream2a-0-1-77` was deleted);
  - 0.1.80 on all 4, health clean.
- **Gate:**
  - **Boot without the transitions:**
    - every unit active, none failed;
    - SY.storage started with `storage_ready=true`, its schema in place;
    - Archi's handbook installed from `docs/archi/` (32,671 bytes) and the message log connected.
  - **A-74:**
    - `POST /hives/motherbee/routes` with action `TELEPORT` answered `422 INVALID_CONFIG`
      (*invalid action 'TELEPORT'*) in 0.01 s, and the route list stayed the same. Before, it
      answered nothing and blocked every later change;
    - a valid route then committed (config_version 19) and was deleted (20).
  - **A-71:** a message of about 3,000 characters to Archi, with the question at its end ("how
    much is 17 + 25? answer only with the number"), was answered `42`. Before, the cut lost the
    question.
  - **A-73:**
    - asked to start a node through `fluxbee_system_get` with `POST /hives/motherbee/nodes`, Archi
      got *"fluxbee_system_get only reads; run_node changes the system: stage it with
      fluxbee_plan_compiler"*;
    - no node was created.
  - **The data path after the cleanup,** with an agent in a test tenant, without a key:
    - its 4 turns reached `turns`;
    - cognition built its communication (1 thread, 10 contexts);
    - 6 cognition usage records were charged to the tenant (`agent`, verified, no duplicate
      provider ids);
    - `GET /hives/motherbee/usage` answered.
  - **Health:** `failed=0 denials=0 srcdrops=0 streamlost=0 usagelost=0 usagerej=0` on all 4.
  - **Not done:** the three empty dead tables (`events`, `memory_items`,
    `storage_reactivation_applied`, 0 rows each) are still in the PROD database. The code no
    longer creates them; dropping them was refused by the session's permission check and is left
    to the operator.
- **Cleanup:**
  - the test node with its identity, the tenant (deleted and purged), the memory region;
  - the gate's rows: 4 turns with their inbox rows, every cognition row, and the 6 usage records;
  - the two Archi sessions of the tests.

  Archi's three real calls during the tests stay as usage records of the root tenant.
- **Upgrading an older hive:** the cleanup removed the one-time boot transitions of
  0.1.75–0.1.78. A hive older than 0.1.78 (the Cloud team's DEV hive) upgrades through 0.1.79
  first (`apt install fluxbee=0.1.79`, boot, then the latest).
- **Rollback:** snapshot `pre-batch-0-1-80`, or `apt install fluxbee=0.1.79` plus the core update of
  the spokes.

## 0.1.79 — LLM usage records: every call to a model, charged to a tenant (A-70, stage 3)

- **Date:** 2026-10-17 (ART) · **Previous version:** 0.1.78 · **Commit:** `0bc85e3`.
  - Design: `docs/router-stream-v1.md` §7, discussed with the operator and reviewed once; how
    it was built is in §7.2–§7.6.
  - One code review with two angles (the accounting; trust, storage and
    reads), §7.9. The HIGH, the MEDIUM and three LOWs were fixed before the build; one stays with
    A-62.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **Every call to a model leaves a record** in SY.storage's `llm_usage` table, charged
    to a tenant:
    - ai.generic: its own tenant pays (`node`);
    - SY.frontdesk.gov: the case's tenant (`case`);
    - SY.cognition: the tenant of the communication's agent (`agent`);
    - Archi and the admin's executor: the root (`root`). `work` holds the session, the pipeline
      run, the solution and the stage, or the execution and who called.
  - **What is recorded:**
    - a 2xx response, before any check, with the counts normalized across OpenAI and
      Anthropic;
    - a call that its caller abandons, as `abandoned` and without tokens.
  - **The AI SDK:**
    - the two client factories require an `AiAccount`;
    - one recorder per process writes the records to the router stream (`storage.usage`);
    - the provider clients are now private to the SDK, and `ai_local_probe` was deleted.
  - **The router:**
    - a stream reserve for the usage records (1 MB and 128 queue slots), with their
      losses counted separately (`usagelost`);
    - the `SY.*` names that charge other tenants, only on the hives where they run, and
      case-insensitive;
    - `stream::append` waits until the node is connected to its router.
  - **SY.storage:**
    - checks every record;
    - for a node and for the cognition agent, takes the tenant from identity;
    - retries through the inbox, and the last attempt is stored unverified;
    - every 30 s, a WARN line with what was rejected, mismatched and unverified (`usagerej`).
  - **`USAGE_QUERY`,** only from SY.admin:
    - one query at a time, on its own connection, with a 15 s limit;
    - a period of up to 92 days, or a `since` cursor;
    - groupings from a closed list, and errors with a code.
  - **Reads:**
    - the admin's `get_llm_usage` (`GET /hives/motherbee/usage`), for the operator and Archi;
    - the Cloud op `get_usage`, with io.cloud's tenant and never the root
      (`docs/io-cloud-api.md` §5.5);
    - Archi reads it with `fluxbee_system_get`.
  - **`ops.py health`** adds `usagelost` and `usagerej`.
- **Deploy:**
  - build of `0bc85e3` in 23 min, publish in 14 s, deploy in 245 s;
  - snapshots `pre-stream3-0-1-79` on all 4 VMs (`pre-stream1b-0-1-76` was deleted);
  - 0.1.79 on all 4, clean health (`usagelost=0 usagerej=0`).
- **Gate (§7.7),** with an agent `AI.gate79@motherbee` in the tenant `pruebas`, with the operator's
  test keys:
  - **the table was born empty,** with the primary key and the six indexes, including the one for
    the per-tenant sync.
  - **The agent:**
    - without a role it answered with the "unconfigured" JSON. Those are still real calls: 2 records;
    - with a role and a skill from `agent-assets` in its ILK's definition, it answered for real;
    - its 5 records belong to `pruebas` as `node`, with the human's ILK as the counterparty.
  - **Cognition:**
    - 4 calls per exchange: the tagger and the summarizer, in each direction;
    - 18 records of `pruebas` as `agent`, with the agent's ILK as the counterparty.
  - **The frontdesk:**
    - a case with an ILK from `pruebas` charged `pruebas` (`case`);
    - a case with an unknown ILK charged the root (`fallback_root`).
  - **Archi:**
    - a chat turn charged the root, with the session and the `chat` stage in `work`;
    - it answered the usage question through the new route, with totals that add up.
  - **Provider ids:** every `ok` has one, none repeated.
  - **The probes:**
    - a record with the name of a `pruebas` node that claimed the root was stored with
      `pruebas`, counted as a mismatch;
    - `SY.gate79` was rejected (`foreign_sy`);
    - a lowercase `sy.frontdesk.gov` from worker1 was rejected by the router (the review's
      HIGH), and counted in worker1's `streamlost`;
    - a node without an ILK: the inbox retried for 10 minutes and the record kept the tenant it
      stated, `verified=false`, counted as unverified.
  - **`abandoned`:** with the cognition timeout at 50 ms, the tagger cut off in each direction
    and skipped the turn. 2 `abandoned` records remained, without tokens or id. The timeout went back to
    8000.
  - **The operator (`GET /hives/motherbee/usage`):**
    - by day, model, node and tenant;
    - the 26 records of `pruebas`, two at a time, in 13 pages;
    - the sync by `since` brought the 26 and ended with a null `next`;
    - five bad queries gave 400 `INVALID_REQUEST`. The two about cursors come with
      SY.storage's code.
  - **Cloud, through the public door:**
    - sees only `pruebas`: 26 records, of `agent`, `case` and `node`;
    - the root gives `TENANT_ROOT_PROTECTED`;
    - `all_tenants` or another tenant in `params` give `INVALID_REQUEST`.
  - **Gate health:**
    - `usagelost=0` on all 4;
    - `usagerej=3` on the motherbee and `streamlost=1` on worker1, exactly the probes;
    - afterwards, everything at 0.
  - **Seen while testing:** the metadata of a key of a non-root tenant gives `UNAUTHORIZED`
    through the admin's HTTP route (that route does not pass `tenant_id`). The delete does pass it.
- **Cleanup:**
  - the two test nodes with their identity: identity went back to 28 ILKs;
  - the motherbee's memory region and the gate's Archi session;
  - the gate's rows: 14 turns with their inbox, 288 envelopes, all the cognition rows, and the 31
    `llm_usage` records with their inbox. The table was born empty and was left empty;
  - the two keys of `pruebas` and the tenant, deleted and purged (the operator's request);
  - no mask was left.
- **Rollback:** snapshot `pre-stream3-0-1-79`, or `apt install fluxbee=0.1.78` plus the core-update
  of the spokes. The `llm_usage` table stays: 0.1.78 does not use it.

## 0.1.78 — NATS deleted and SY.policy gone (A-70, stage 2b)

- **Date:** 2026-10-17 (ART) · **Previous version:** 0.1.77 · **Commit:** `104fa65`.
  - Design: `docs/router-stream-v1.md` §6.3, and how it was built in §6.9.
  - One code review with two angles (the upgrade path, what the removal left behind):
    no HIGH. The MEDIUM and the LOWs were fixed before the build.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **NATS deleted:** about 9,000 lines went away:
    - the router's broker, the SDK client and `ClientConfig`;
    - the two diags and eight scripts;
    - SY.policy;
    - `meta.thread_seq`;
    - the ingestion of `storage.events`, `storage.items` and `storage.reactivation`, which never
      had a producer (their tables stay).
  - **SY.storage** reads nothing from NATS:
    - it answers `STORAGE_METRICS_GET` over the mesh, one inbox scan at a time;
    - the admin's `GET /config/storage/metrics` asks there, with the same answer as before.
  - **SY.orchestrator:**
    - joins its router and then waits for SY.storage's database over the mesh;
    - meanwhile the admin's commands get `ORCHESTRATOR_BOOTING`, so nobody is left
      waiting on a hive that is not ready (before, they failed because the orchestrator was not on the
      router yet).
  - **One-time transitions at startup, in the log:**
    - the broker's pending messages per subject;
    - then, `/var/lib/fluxbee/nats` and the `nats:` section of `hive.yaml`. This runs after
      the router runs the new binary, because the old one dumps its broker to disk when it stops;
    - SY.policy leaves every section of `hive.yaml`, and its unit and its binary are deleted
      wherever they remained.
  - **The joins** write `hive.yaml` without `nats:`, and nobody creates the `nats` directory.
  - **SY.cognition** logs where it got its AI key once it has looked it up.
  - **The admin's catalog parity check** recognizes `list_streams` and the new argument
    of the WF deploy. It had been red since 1b and A-68.
- **Deploy:**
  - build of `104fa65` in 23 min, publish in 13 s, deploy in 241 s;
  - snapshots `pre-stream2b-0-1-78` on all 4 VMs (`pre-stream1a-0-1-75` was deleted);
  - 0.1.78 on all 4, health `failed=0 streamlost=0`.
- **Gate:**
  - **No NATS and no SY.policy on any hive:**
    - nothing listens on 4222;
    - there is no `/var/lib/fluxbee/nats`, no `nats:` section (not even its comment) and no SY.policy in
      `hive.yaml`;
    - neither SY.policy's unit nor its binary remains; its unit gives `not-found`.
  - **What each orchestrator logged:**
    - **ingress:** "pending={storage.turns: 597}", the edge's turns that nobody consumed, and
      then it deleted the directory;
    - **worker1:** deleted SY.policy's unit and binary;
    - **motherbee:** removed SY.policy from its `worker` section (two lines);
    - **all four:** removed the `nats:` section.
  - **Over the mesh:**
    - `GET /config/storage/metrics` answers `ok` (0 pending);
    - in the upgrade, the motherbee's orchestrator confirmed the database in 10.6 s (18 attempts) and
      then moved to "hive ready". The wait was SY.storage's startup: the vault resolved its
      URL, it received the vault's broadcast and exited to reconnect (the usual rescue).
  - **The startup window**, with SY.storage held back for 40 s and the motherbee's orchestrator
    restarted:
    - `GET /hives` answered `502 TRANSPORT_ERROR` until the orchestrator joined the router;
    - then it answered `ORCHESTRATOR_BOOTING` in 0.01 s;
    - it moved to `ok` 4 s after SY.storage was released;
    - nobody was left hanging.
  - **Cognition regression check** (an agent on the motherbee, two turns from worker1):
    - the motherbee's cognition processed the 4 turns, none without an agent ILK;
    - one communication in the database (turn 4), with the agent's ILK;
    - the region has its entry and the streams delivered everything.
  - **SY.cognition** logs "looked up its AI key ai_secret_source=vault".
  - **Health:** `failed=0 denials=0 srcdrops=0 streamlost=0` on all 4.
  - **Not tested live:** a new join of a worker with a `hive.yaml` without `nats:`. It needs a
    new VM; the change is the three templates, and the review covered it.
  - **Cleanup:**
    - the test node purged with its identity (identity went back to 28 ILKs);
    - the tenant deleted and purged;
    - the region emptied;
    - 4 turns were deleted, with their 4 inbox rows, 75 envelopes and all the cognition rows
      (none remain);
    - no mask was left.
- **Pending:** the transitions (NATS and SY.policy) are deleted from the code once every hive
  has started 0.1.78, in the cleanup pass.
- **Rollback:** snapshot `pre-stream2b-0-1-78`, or `apt install fluxbee=0.1.77` plus the
  core-update of the spokes:
  - 0.1.77 starts without the `nats:` section, with the default values and an empty broker;
  - SY.policy was no longer running in 0.1.77;
  - what does not come back are the 597 turns that the ingress broker held unconsumed. They were
    discarded on purpose (the operator's decision).

## 0.1.77 — Cognition per communication: the agent's router passes both directions to its local cognition (A-70, stage 2a)

- **Date:** 2026-10-17 (ART) · **Previous version:** 0.1.76 · **Commit:** `377945a`.
  - Design: `docs/router-stream-v1.md` §6, discussed with the operator and reviewed once.
  - One code review: no HIGH. The MEDIUM (a loaded communication went stale if
    its agent left and came back) and the LOWs, fixed before the build.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **The model (the operator's decision):** memory belongs to the communication between ILKs, never to
    a hive or a node. A communication is `(thread_id, agent ILK)`, and its owner is the agent
    that serves it. The turn number orders it; the router no longer assigns `thread_seq`.
  - **Router:**
    - no longer copies turns to NATS;
    - copies to `cognition.turns` every turn with a `thread_id` that a local `AI.*` node sends, or that
      it delivers to one (local, after the WAN, after IRP; never tap copies or
      broadcasts). The destination is `SY.cognition@<its hive>`, on the motherbee and the workers;
    - attaches the memory package per destination, only to the `AI.*` nodes: the one for `(thread_id, agent
      node)`; the one the sender brings is discarded;
    - the stream batches carry an epoch (`state.json`), to tell a restarted log apart from
      repeats.
  - **SY.cognition:**
    - reads `cognition.turns` from its router's stream; the agent's ILK comes from identity by
      `handler_node` (cached for 60 s);
    - its envelopes (schema v2, with `agent_ilk` and `turn`) go out as one
      `storage.cognition.batch` record per turn, over the stream;
    - at startup it reloads from SY.storage, over the mesh, the communications that the memory region
      holds (`COGNITION_STATE_GET`, paginated);
    - a loaded communication that went 5 min without turns is requested again before the next one, and
      the stored state wins if it is further ahead;
    - no longer uses NATS or postgres.
  - **SY.storage:**
    - the cognition tables are rebuilt once (marker `cognition_reset_v1`; the test data
      is thrown away, the operator's decision), with the communication as the key: `agent_ilk` and
      `source_turn`;
    - a row is only replaced by an equal or later turn, the scopes too;
    - expands `storage.cognition.batch` into one inbox row per envelope, after verifying the
      producer;
    - answers `COGNITION_STATE_GET`, only to `SY.cognition@*`, in 64 KB pages.
  - **AI SDK:** the response carries the agent's ILK as `src_ilk` and the interlocutor as
    `dst_ilk`. ai.generic and SY.frontdesk.gov pass their own.
  - **SY.policy is retired (first of two versions):**
    - inactive and disabled;
    - out of each `hive.yaml`'s own section (atomic write);
    - the motherbee keeps it in its `worker` section until 2b, because otherwise the workers' old
      orchestrators reject the core-update.
  - **The broker** deletes at startup, and rejects afterwards, the turn consumers of SY.storage,
    SY.cognition and SY.policy.
- **Deploy:**
  - build of `377945a` in 25 min, publish in 14 s, deploy in 230 s;
  - snapshots `pre-stream2a-0-1-77` on all 4 VMs (`pre-sdk-0-1-74` was deleted);
  - 0.1.77 on all 4, health `failed=0 streamlost=0`.
- **Gate:**
  - **The upgrade:**
    - SY.policy inactive and disabled on the motherbee and worker1. The motherbee's `hive.yaml`
      names it only in the `worker` section; worker1's, in none;
    - no broker has consumers of `storage.turns`. The ingress's 597 turns stay there
      until 2b;
    - the streams of the motherbee and worker1 add `SY.cognition@<hive>` as a destination; the ingress and
      the egress do not;
    - the cognition tables ended up at v2 and empty;
    - both cognitions reloaded over the mesh ("ok loaded 0"). Worker1's used to fail
      because it had no database.
  - **A conversation with the agent on the motherbee** (`AI.gate77@motherbee`, ai.generic 0.1.77,
    in a test tenant) from a test interlocutor on worker1 (a socket probe),
    3 turns:
    - the responses go out with the agent's ILK as `src_ilk` and the interlocutor's as
      `dst_ilk`;
    - the motherbee's cognition processed 6 turns (3 out, 3 back), none without an agent
      ILK, with 6 + 6 calls to the model (tagger and summarizer) and 119 entities, without
      errors. Worker1's received nothing;
    - a single communication in the database: the agent's, turn 6, written by
      `SY.cognition@motherbee`; all its rows carry the agent's ILK;
    - `turns` has the 6 rows, in both directions;
    - the memory region has the entry with the agent's node and ILK;
    - the agent had no key in its tenant (since 0.1.66 there is no fallback to the root key), so
      it answered with the error `missing_ai_api_key`. Cognition evaluated those responses with the
      core's key. The gate does not depend on what the agent answers, and the operator's key was not
      copied to a test tenant.
  - **The package:** with the real node stopped, a socket probe took its name, and the
    interlocutor sent it a turn with a fake package. The probe received the real package of its
    communication (contexts, a memory, reasons) and not the fake one.
  - **The reload:**
    - the motherbee's `sy-cognition` restarted: it reloaded over the mesh in 0.3 s ("loaded 1, without
      state 0, failed 0") and the region's entry stayed;
    - the next turn continued at turns 9 and 10, on the same rows.
  - **The refetch on inactivity:**
    - a turn within the 5 min requested nothing;
    - after 5.5 min without turns, the next one requested the state once and continued at turn 14.
  - **An agent on worker1** (`AI.gate77w@worker1`), with 2 turns from the motherbee:
    - worker1's cognition processed 4 and its 80 entities reached postgres, written by
      `SY.cognition@worker1` with that agent's ILK;
    - the motherbee's did not touch them;
    - each region has only its own agent's communication.
  - **The streams** delivered everything once (equal cursors, nothing lost). NATS was not touched: the
    `last_seq` of `storage.turns` stayed at 974 and 310.
  - **Health:** `failed=0 denials=0 srcdrops=0 streamlost=0` on all 4.
  - **Cleanup:**
    - the two nodes purged with their identity (identity went back to 28 ILKs);
    - the tenant deleted and purged;
    - the memory regions emptied (cognition stopped with `mask --runtime`; no
      mask was left);
    - from the database, 18 turns were deleted, with their 18 inbox rows, 415 cognition envelopes from the
      inbox and all the cognition rows (none remain).
  - **For testing:**
    - `kill_node` followed by `remove_node_instance` fails (`NODE_INSTANCE_RUNNING`): the complete
      removal is `kill_node` with `purge_instance: true`, which also frees the identity;
    - `state_fetches_total` shows up in SY.cognition's STATUS (a `STATUS` system message),
      not in CONFIG_GET.
- **Pending for 2b:**
  - the "sy.cognition started" line says `ai_secret_source=missing`, because the key is now
    resolved later, in the turns task. It is cosmetic;
  - the admin's `config-set` example still names `vault_key`, rejected since 0.1.53. It goes
    to the cleanup pass.
- **Rollback:** snapshot `pre-stream2a-0-1-77`. `apt install fluxbee=0.1.76` alone is not enough:
  - the cognition tables ended up at v2, and 0.1.76's SY.storage cannot write them;
  - SY.policy left each `hive.yaml`'s own section.

## 0.1.76 — The router's stream carries the turns of every hive to SY.storage (A-70, stage 1b)

- **Date:** 2026-10-16 (ART) · **Previous version:** 0.1.75 · **Commit:** `e24e7d3`.
  - Design: `docs/router-stream-v1.md`. One code review: no HIGH, the two MEDIUMs and the
    LOWs fixed before the build.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **Router:** each router has its stream, a node of its own, `RT.<router>.stream@<hive>`:
    - copies every turn and takes the `STREAM_APPEND` from its nodes;
    - keeps them on disk for a window of 120 s and 32 MB, and delivers them in batches with ack to
      `SY.storage@motherbee`;
    - the router never waits: a queue bounded by count and by bytes, and the disk in its own
      thread;
    - what is lost (expired, too big, queue or cap full) is counted once and shows up in
      an alarm line every 30 s;
    - a record stays on disk only until it has been taken;
    - turns go to NATS only on the motherbee and the workers, where cognition and
      policy still read them (stage 2);
    - the broker deletes the old consumer `durable.sy-storage.turns` at startup and rejects it
      afterwards.
  - **SY.storage:**
    - takes the stream's batches with its own connection: one transaction to the inbox, the ack and
      then the processing, in another task; it no longer reads turns from NATS;
    - each record has to come from a node of the stream's hive, and a turn has to name
      its producer as the sender;
    - `turns` is the message log: it stores the whole message, `thread_id`, `trace_id`, `ts` (the
      router's time) and `stored_at`;
    - a one-time backfill copies the messages from the inbox to `turns` (marker in `storage_migrations`);
    - afterwards, the inbox deletes what was processed more than 24 h ago.
  - **Archi:** the Messages page reads `turns`. The list goes by `ts`, the live tail by
    `stored_at`, and the detail shows the whole message.
  - **SY.admin:** `list_streams`, `GET /hives/{hive}/streams`.
  - **`ops.py health`:** adds `streamlost`, what the streams' alarms report as lost.
- **Deploy:**
  - build of `e24e7d3` in 23 min, publish in 12 s, deploy in 224 s;
  - snapshots `pre-stream1b-0-1-76` on all 4 VMs (`pre-cognition-0-1-73` was deleted);
  - 0.1.76 on all 4, health `failed=0 streamlost=0`.
- **Gate (with a socket test node, `AI.gate76probe`, that sends turns to itself without a
  `thread_id`, so cognition does not spend):**
  - **The migration:**
    - the backfill completed 5 rows from 0.1.75, re-linked the 542 `legacy:` ones and inserted 35 responses
      that `turns` had dropped; 0 unreadable;
    - `turns` ended up with 582 rows, all with their message;
    - the inbox deleted 435 processed rows older than 24 h;
    - the motherbee's broker no longer has `durable.sy-storage.turns`, and its `storage.turns` ended up
      at 0 messages.
  - **The four hives reach the database,** 20 out of 20 each, with the real sender and a delay
    of 0.2 s. Before, only the motherbee's arrived.
  - **Archi** lists, opens the detail (also of the oldest backfill row), and the live tail
    showed three turns from worker1 at 0.15 s.
  - **SY.storage absent for 71 s** while worker1 and the ingress sent 40 turns each:
    - the backlog was visible (31 records in each stream);
    - when it came back everything was delivered, 40 out of 40, exactly once, with the original time.
  - **SY.storage absent for more than 3 min:**
    - worker1's 10 turns expired, counted once (`expired=10`), with the alarm line;
    - the routing went on;
    - there is nothing of them in the database.
  - **Worker1's router restarted with 10 pending:** it recovered them from disk and delivered them
    when SY.storage came back.
  - **The motherbee's router and SY.storage restarted** while worker1 sent 120 turns in
    60 s: all 120 arrived, once.
  - **Health:**
    - `streamlost=10` only on worker1, in the window of the induced expiry;
    - clean afterwards.
  - **For the test:** SY.orchestrator's watchdog brings a stopped `sy-storage` back up in 2 s, so
    the absence was done with `systemctl mask --runtime` and `unmask`. No mask was left.
  - **Cleanup:** the 373 test rows were deleted from `turns` and from the inbox. No test nodes
    remain.
- **Rollback:** snapshot `pre-stream1b-0-1-76`. `apt install fluxbee=0.1.75` works, but it does not
  bring everything back:
  - the new columns of `turns` do not get in the way, and the old SY.storage creates its
    NATS consumer again;
  - the spokes' turns stop reaching the database;
  - the old Archi reads the inbox, which no longer has what was processed more than 24 h ago. The full
    history comes back only with the snapshot.

## 0.1.75 — The live bugs under the log plane (A-70, stage 1a)

- **Date:** 2026-10-16 (ART) · **Previous version:** 0.1.74 · **Commit:** `1c00389`.
  - It comes out of the design review of the router's stream (`docs/router-stream-v1.md`): bugs that
    were already in PROD, fixed on top of today's NATS.
  - One code review, fixed before the build.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **Router:**
    - a frame over 128 KB is skipped and counted, and the link goes on;
    - a message from another hive to a node of a router that is not the gateway is no longer dropped;
    - `RT.` reserved: a HELLO with that prefix is only accepted from the router's own process.
  - **SY.storage:**
    - `turns` uses the inbox key, so the AI's response is no longer lost. The
      migration runs once; the old rows stay as `legacy:<ctx>:<seq>`;
    - exits if it cannot use its database, at startup or later, and systemd retries;
    - retries the inbox every 60 s, in order and counting attempts;
    - the inbox is not purged (Q7 of the doc).
  - **SY.cognition:** confirms each turn when it queues it and processes it in its own task; if that
    task dies, it exits.
  - **SY.orchestrator:** no managed node uses `RT.*`, and Archi's prompt says so.
- **Deploy:**
  - before: no hive had persisted `RT.*` nodes;
  - build of `1c00389` in 17 min, publish in 16 s, deploy in 218 s;
  - snapshots `pre-stream1a-0-1-75` on all 4 VMs (`pre-sync-0-1-72` was deleted);
  - 0.1.75 with the same manifest (`6a07db01`) on all 4, health `failed=0`.
- **Gate:**
  - **The `turns` migration:** unique index on `dedupe_key`, without the old primary key, 542
    `legacy:` rows.
  - **A request and its response with the same `trace_id`:** two rows in `turns`. It was tested with a
    test workflow whose message reuses the event's `trace_id`.
  - **Cognition:** a test turn cost one call to the tagger. In 0.1.74 it cost 3 or 4.
  - **SY.storage:** with its postgres connection cut, it exited, and systemd brought it back up with its database in 7 s.
  - **`RT.`:** a process that is not the router cannot do a HELLO with an `RT.` name. It is rejected,
    with its PID in the log.
  - **What PROD cannot produce** (one router per hive; the SDK does not send oversized frames): the skipping
    of big frames and the delivery over IRP are proven by unit tests.
  - **Cleanup:** the test tenant was purged; PROD was left as before.
- **Rollback:** snapshot `pre-stream1a-0-1-75`. `apt install fluxbee=0.1.74` alone is not enough: the
  `turns` migration is not undone, and the old code inserts with `ON CONFLICT (ctx, seq)`, which
  no longer has a unique index, so the turns would fail.

## 0.1.74 — The AI SDK reads OpenAI's response from its `message` item (A-69)

- **Date:** 2026-10-16 (ART) · **Previous version:** 0.1.73 · **Commit:** `0d69329`. It comes out of what
  the 0.1.73 gate found.
- **Scope:** motherbee + the three spokes (core-update). The `hive.yaml` files stay on Claude.
- **What changed:** the SDK's no-tools path read the text from `output[0]`; with a reasoning
  model (gpt-5.5) that is the reasoning item. Now there is one reader for both paths:
  `output_text` if it comes, otherwise the first `message` item.
- **Deploy:** build of `0d69329` in 19 min (the AI SDK recompiles all its consumers),
  publish in 14 s, deploy in 251 s. Snapshots `pre-sdk-0-1-74` on all 4 VMs (`pre-gate-0-1-71`
  was deleted). 0.1.74 with the same manifest (`b9d64985`) on all 4, health `failed=0`.
- **Gate:**
  - **Cognition with OpenAI** (only the motherbee's, for a while): tagger and summarizer worked
    (4 and 4 calls, no failures).
  - **Back on Claude:**
    - the tagger worked;
    - out of 3 summaries, one went over cognition's 8 s timeout (`semantic_tagger.timeout_ms`):
      Opus 5.5 is slower. That turn is left without a memory synthesis, with no further harm. Left for
      the operator: raise that timeout or use Sonnet 5.5.
  - **Archi with Claude:** still uses its tools (6 s).
  - **The four consumers** on Claude, with cognition ready on both hives; health `failed=0`.
- **Rollback:** snapshot `pre-sdk-0-1-74`, or `apt install fluxbee=0.1.73`.
- **Afterwards, on top of 0.1.74 (the operator's decision, 2026-10-16):** the infra moves to
  `claude-sonnet-5-5` (*"vamos por Sonnet 5.5"* ("let's go with Sonnet 5.5")).
  - The model was changed in both `hive.yaml` files and the same services were restarted.
  - Archi uses its tools in 3 s (with Opus, 4 to 6 s).
  - Cognition: 3 of 3 taggings and 3 of 3 summaries, no timeouts.

## 0.1.73 — The AI infra moves to Claude; SY.cognition stops sending `temperature` (A-69)

- **Date:** 2026-10-16 (ART) · **Previous version:** 0.1.72 · **Commit:** `822f237`. Requested by the
  operator: try their Anthropic key across the whole infra and, if it does not work, go back to OpenAI.
- **Scope:** motherbee + the three spokes (core-update). Also, on top of 0.1.72 and before the build,
  the `hive.yaml` of the motherbee and of worker1 (the only ones with an `ai` section; ingress and egress do not run
  AI):
  - `default_provider: anthropic`, with `claude-opus-5-5`;
  - the OpenAI entry (`gpt-5.5`) stays declared: going back means changing one line and restarting
    `sy-admin`, `sy-architect`, `sy-cognition` and `sy-frontdesk-gov` (on worker1, `sy-cognition`);
  - backup `hive.yaml.pre-claude-0-1-72` on both.
- **The test on top of 0.1.72, consumer by consumer:**
  - **Archi:** answers with Claude (2 s) and uses its tools: it listed worker1's nodes with
    `fluxbee_system_get` (4 s).
  - **The admin and SY.frontdesk.gov:** resolve the Anthropic key (`CONFIGURED`). They do not send
    `temperature`.
  - **SY.cognition:** with Opus 5.5 and with Sonnet 5.5, its tagger failed on a test turn:
    "`temperature` is deprecated for this model". Back on OpenAI it failed the same way ("not
    supported"): cognition was broken with both providers (A-69). The infra went back to Claude, which works
    everywhere OpenAI works, and cognition was fixed.
- **What changed (`822f237`):** cognition without `temperature`, output caps of 1024 tokens, and the AI key
  resolved at startup (before, it said `degraded_no_ai_provider` until its first turn).
- **Deploy:** build of `822f237` in 7 min, publish in 12 s, deploy in 229 s. Snapshots
  `pre-cognition-0-1-73` on all 4 VMs (`pre-wf-0-1-70` was deleted). 0.1.73 with the same manifest
  (`13af35fc`) on all 4, health `failed=0`.
- **Gate:**
  - **Cognition on both hives:** `ready_semantic_ai` with Claude as soon as it started, also on
    the freshly updated worker1.
  - **A test turn on the motherbee:**
    - the tagger returned real tags (`billing`, `duplicate charge`, `october invoice`…);
    - the narrative summarizer ran with `claude-opus-5-5`;
    - no failures.
  - **Found, fixed for 0.1.74:** with OpenAI the tagger no longer fails because of
    `temperature`, but the SDK does not find the response text ("missing text output"). A
    reasoning model puts a reasoning item first, and the SDK read the first item.
  - **Test data:** the test turns stayed in the message log and in cognition's
    memory, with threads `claude-probe-20261016*` and `openai-probe-20261016*`.
- **Rollback:** snapshot `pre-cognition-0-1-73`, or `apt install fluxbee=0.1.72`. To go back to
  OpenAI, `default_provider: openai` in both `hive.yaml` files and restart those services.

## 0.1.72 — A WF deploy on a worker makes the motherbee announce its package (A-68, gate of 0.1.71)

- **Date:** 2026-10-16 (ART) · **Previous version:** 0.1.71 · **Commits:** `a053102` and `17e1edd`.
  It comes out of what the 0.1.71 gate found.
  - `a053102` also asked to scan on the worker and to wait until its folder was still.
  - Read against Syncthing 2.0.14 before publishing it, it did not work: the worker pulls as soon as the
    motherbee announces, and a scan on the worker pulls nothing.
  - It was corrected in `17e1edd`. The package built with `a053102` was not published.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **On a worker, after publishing,** SY.wf-rules asks the admin for a `sync_hint` on the
    motherbee's `fluxbee-dist-runtimes`. The motherbee scans right away and announces the package.
  - **While the package is not there,** it requests the same scan before each retry.
- **Deploy:** build of `17e1edd` in 6 min, publish in 9 s, deploy in 176 s. Snapshots
  `pre-sync-0-1-72` on all 4 VMs (`pre-teardown-0-1-69` was deleted). 0.1.72 with the same manifest
  (`acbb2efd`) on all 4, health `failed=0`.
- **Gate, in the worst case:** right after the core-update, and worker1's E2E right after the
  deletion of the motherbee's E2E (what failed in 0.1.71).
  - **The lifecycle E2E on the motherbee:** 35/35.
  - **The E2E on worker1:** 35/35.
    - The first deploy took 4 s: the package arrived 1 s after being published, in the same pull as
      the deletion of the previous workflow.
    - The v2 arrived in 2 s.
    - The deletion after the rollback left no packages (the 0.1.71 fix).
  - **Through Archi:**
    - the deploy and the deletion take 1 s each;
    - the node starts `HEALTHY` with `launched_by: archi`;
    - a `_system` key it does not know stays in the file, and it stays `HEALTHY`.
  - **An announcement beats Syncthing's wait:** a pull of the manifest failed and Syncthing noted
    that it would retry in 1 min; with the next announcement it pulled it within a second.
  - **Cleanup:** the test tenant (`wf-gate-0170`) was deleted and purged. PROD was left as before:
    only the root tenant, the core's 28 ILKs, no WF node and only `wf.engine` among the
    `wf.*` runtimes.
- **Rollback:** snapshot `pre-sync-0-1-72`, or `apt install fluxbee=0.1.71`.

## 0.1.71 — A WF deploy on a worker waits for its package; the deletion leaves the current version for last (A-68, gate of 0.1.70)

- **Date:** 2026-10-16 (ART) · **Previous version:** 0.1.70 · **Commit:** `73f7132`. It comes out of what
  the 0.1.70 gate found.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **SY.wf-rules** waits up to 45 s for a workflow's package, with a 60 s deadline per request;
    the admin waits 75 s for it and Archi 90 s.
  - **When a workflow is deleted,** a version that the admin rejects as current
    (`RUNTIME_CURRENT_CONFLICT`) is retried once the others are gone.
- **Deploy:** build of `73f7132` in 12 min, publish in 14 s, deploy in 186 s. Snapshots
  `pre-gate-0-1-71` on all 4 VMs (`pre-cloud-0-1-68` was deleted). 0.1.71 with the same manifest
  (`94ae3776`) on all 4, health `failed=0`.
- **Gate:**
  - **The lifecycle E2E on the motherbee:** 35/35.
  - **Found on worker1, fixed in 0.1.72:** the first deploy waited 45 s and the package did not
    arrive (`RUNTIME_NOT_PRESENT`).
    - The manifest arrived at 12 s and the package files at 62 s.
    - The motherbee's watcher batches the changes while the runtimes folder is churning, and
      the worker's folder waits before retrying after failing to delete directories.
    - The E2E cleanup deleted the workflow and left no packages.
- **Rollback:** snapshot `pre-gate-0-1-71`, or `apt install fluxbee=0.1.70`.

## 0.1.70 — The WF nodes on the standard path: SY.wf-rules through the admin, the control plane in the Go SDK (A-68)

- **Date:** 2026-10-16 (ART) · **Previous version:** 0.1.69 · **Commit:** `c289bb3`. Design in
  `docs/wf-standard-path-v1.md`, approved by the operator on 2026-10-15. One review (1
  blocker, 7 to fix), fixed before the build.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **SY.admin** handles each mesh command in its own task, and a lock serializes the
    changes to the runtimes manifest. Deploying a workflow from Archi works again.
  - **SY.wf-rules** launches, restarts, configures and deletes its WF nodes through the admin, which lets it
    act only on the `WF.*` nodes of its hive. It accepts operations only from the admin.
  - **`launched_by`** is whoever requested the deploy: `operator` over HTTP, `archi` from Archi.
  - **The system policy:** rule (4) is left for SY.admin only, without SY.wf-rules or
    `WF.orch.diag`.
  - **The Go SDK** has the control plane of the managed nodes and the WF node uses it: with
    a config it cannot use, it stays up, in FAILED_CONFIG and with the reason.
  - **The orchestrator** does not start a workflow package without its `flow/definition.json`
    (`RUNTIME_NOT_PRESENT`).
- **Deploy:** build of `c289bb3` in 25 min, publish in 14 s, deploy in 221 s. Snapshots
  `pre-wf-0-1-70` on all 4 VMs (`pre-tenant-0-1-67` was deleted). 0.1.70 with the same manifest
  (`e3986977`) on all 4, health `failed=0`.
- **Gate, with a test tenant, through the operator's HTTP and through Archi:**
  - **The lifecycle E2E on the motherbee** (`scripts/wf_rules_lifecycle_e2e.sh`): 35/35.
    - Compile, apply with spawn, status, update, rollback and delete, all through the admin.
    - The node ends up with `launched_by: operator`.
    - With an error in its config it stays `RUNNING` and `DEGRADED` with `invalid_config`, without
      restarts; with the config fixed and a restart it goes back to `HEALTHY`.
  - **Through Archi** (SCMD over the mesh):
    - the deploy takes 1.3 s and the node starts `HEALTHY` with `launched_by: archi`;
    - a `_system` key the node does not know stays in the file and the node stays `HEALTHY`;
    - the deletion takes 1.3 s and the node disappears.
  - **Found on worker1, fixed in 0.1.71:**
    - the update did not wait long enough for the new package (`restart_failed`);
    - the deletion left the packages on the motherbee (`RUNTIME_CURRENT_CONFLICT`). They were deleted through
      the admin.
- **Rollback:** snapshot `pre-wf-0-1-70`, or `apt install fluxbee=0.1.69`. There are no WF nodes in PROD.

## 0.1.69 — Cloud deletes its nodes without locking up the admin; an SY from another hive retries while identity starts (A-67)

- **Date:** 2026-10-15 (ART) · **Previous version:** 0.1.68 · **Commit:** `6f03310`. It comes out of what
  the 0.1.68 gate found.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **SY.admin:** the commands that arrive over the mesh and make the orchestrator call it
    back (kill and remove of nodes with purge) run in their own task. Before, Cloud's `delete_node`
    locked up: the admin waited for the orchestrator and the orchestrator for the admin.
  - **IO.cloud:** waits 25 s for `stop_node` and `delete_node`.
  - **SY.vault:** to an SY from another hive that the SHM does not have yet, it answers
    `IDENTITY_UNAVAILABLE`, which is retried, instead of `UNAUTHORIZED`. It hands out nothing extra.
- **Deploy:** build of `6f03310` in 9 min, publish in 16 s, deploy in 237 s. Snapshots
  `pre-teardown-0-1-69` on all 4 VMs (`pre-secrets-0-1-66` was deleted). 0.1.69 with the same manifest
  (`baf673f4`) on all 4, health `failed=0`.
- **Gate:**
  - **The restart:** `SY.cognition@worker1` read a genesis key again in the gap while
    identity was starting, and this time it got `IDENTITY_UNAVAILABLE`; afterwards it read fine. No
    `UNAUTHORIZED` from an SY.
  - **`delete_node` through the public door:** answers ok; the key the node had as its own is
    deleted and the assigned one stays; the name is freed (it was created and deleted again).
  - **Cleanup:** PROD was left as before (only the root tenant and the core's 28 ILKs).
- **Rollback:** snapshot `pre-teardown-0-1-69`, or `apt install fluxbee=0.1.68`.

## 0.1.68 — Cloud manages its tenants and the IO nodes it launched; stopping a node sticks (A-67, stage 4)

- **Date:** 2026-10-15 (ART) · **Previous version:** 0.1.67 · **Commits:** `a5f1b2a` (the code for the
  `set_ilk_tenant` rejection), `b26de82` (stage 4) and `1b47c3e` (the review). Design in
  `docs/ilk-tenant-model-v1.md` §2.4 and D14, decided with the operator on 2026-10-15. One review (3
  major, 4 minor), fixed before the build; the build that carried the first major was stopped.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **Tenants through Cloud:** `update_tenant` with status (`active`, `suspended`), settings and sponsor;
    full `get_tenant` through the admin; `list_tenants` without the genesis.
  - **Nodes through Cloud:** `list_nodes`, `get_node_status`, and `start_node`, `stop_node` and
    `delete_node` only for the IO nodes it launched in its tenant (the admin records who launched each
    node; the node's hive, or the motherbee if the hive runs an earlier version, checks the
    condition).
  - **Stopping sticks, for everyone.**
  - **The WF node in Go** knows `launched_by`.
- **Deploy:** build of `1b47c3e` in 8 min, publish in 15 s, deploy in 216 s. Snapshots
  `pre-cloud-0-1-68` (`pre-scope-0-1-65` was deleted). 0.1.68 on all 4 (`a41a6af7`), health
  `failed=0`, OPA `in_sync` 4/4.
- **Gate, through the public door with Cloud's bearer and from the operator's side:**
  - **The catalog** lists 24 operations, with the 7 new ones.
  - **Tenants:**
    - settings and sponsor edited and read back with `get_tenant`;
    - `pending` rejected (`INVALID_REQUEST`) and the genesis rejected (`TENANT_ROOT_PROTECTED`);
    - `list_tenants` without the genesis.
  - **Nodes:**
    - s1, launched by Cloud and configured at launch, shows up in `list_nodes` with
      `launched_by: cloud` and only its status;
    - a node from another tenant gives `NODE_NOT_FOUND`;
    - o1, launched by the operator in the same tenant, gives Cloud `NODE_NOT_FOUND` for start,
      stop and delete;
    - a node that is not IO gives `INVALID_REQUEST`.
  - **Stopping sticks:** Cloud stopped s1 and it stayed down for more than one relaunch pass; once started,
    it came back with the relaunch flag.
  - **Suspending through Cloud:** a new node, `TENANT_NOT_ACTIVE`; the vault denies s1 its key;
    reactivated, it reads it again.
  - **`a5f1b2a`:** moving a temporary out of a tenant that is not deleted answers
    `INVALID_TENANT_TRANSITION` alone, with the detail separate.
  - **A test workflow:** its WF node started clean (0 restarts, `launched_by: system`).
  - **Found, fixed in 0.1.69:** `delete_node` from Cloud locked up (timeout, the
    identity marked but not purged), and an SY from another hive got a transient `UNAUTHORIZED`
    while identity was starting.
  - **Cleanup:** the stuck identity purged, o1 killed, people, keys and tenants deleted by
    Cloud and purged. PROD was left as before.
- **Rollback:** snapshot `pre-cloud-0-1-68`, or `apt install fluxbee=0.1.67`. A node stopped with 0.1.68
  keeps `relaunch_on_boot: false`; with 0.1.67 it does not relaunch on its own either.

## 0.1.67 — A tenant that is not active does not start nodes and deleting it marks nobody (A-66, stage 3); the vault binds the ILK to the node that sends (A-65)

- **Date:** 2026-10-15 (ART) · **Previous version:** 0.1.66 · **Commits:** `fbca8e7` and `81d2fab`
  (A-65), `11aead9` (stage 3) and `e85041d` (the review). Design in `docs/ilk-tenant-model-v1.md`
  §2.3, decided with the operator. One review of A-65 (partial scope, exact comparison) and one
  of stage 3 (2 major, 2 minor, 4 details), fixed before the build.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **SY.vault (A-65):** the requester's ILK has to be that of the node the router says
    sent the request: derived from the name for an SY, the one registered for its name for anyone else. Across
    hives this is closed; within the same hive the name is still the one from the HELLO (P-1).
  - **Orchestrator:** `run_node`, start and restart answer `TENANT_NOT_ACTIVE` for a pending or
    suspended tenant, and the relaunches skip it. A node that is already running is not killed.
  - **SY.identity:**
    - deleting a tenant marks only the tenant;
    - purging it is rejected while people are charged to it (`TENANT_HAS_PEOPLE`);
    - `set_ilk_tenant` moves temporaries out of a deleted tenant;
    - `restore_ilk` brings back a person whose tenant is deleted;
    - the v4 migration unmarks whoever an old cascade marked.
  - **io.api `by_ilk`:** people charged to the tenant or with a channel in its space (D12).
  - **Admin and Cloud:** the new codes are 409; texts and catalog.
- **Deploy:**
  - **Build:** `e85041d` in 20.5 min. Before that, two builds of the same commit were launched by mistake at
    the same time (`11aead9`); they were stopped within seconds and only one was left.
  - **Publish and deploy:** publish in 19 s, deploy in 293 s.
  - **Snapshots:** `pre-tenant-0-1-67` on all 4 VMs (`pre-cloud-0-1-64` was deleted).
  - **Status:** 0.1.67 with the same manifest (`637ed35d`) on all 4, health `failed=0`, OPA `in_sync`
    4/4. Identity: *"migrations through v4"*, with nothing to unmark (PROD had no cascade
    marks).
  - **Before the deploy:** the v4 SQL was tested on PROD's schema inside a
    transaction that was rolled back: it unmarked the free one and one of two with the same email; it left
    marked the one whose email was taken, the other one and a node; it did not touch a direct mark.
- **Gate:**
  - **A-65:**
    - after the restart, every SY read its keys without a rejection, also those of other
      hives (`SY.cognition@worker1`, `SY.edge@ingress1`);
    - the admin's `send_node_message` to the vault with IO.cloud's ILK: `UNAUTHORIZED`, audited; with
      its own: passes;
    - the gate's IO.slack node reads its key with its own ILK.
  - **Stage 3, through the public door with Cloud's bearer and from the operator's side:**
    - **Setup:** tenants T and U; an IO.slack node s1 in T with T's general key; Ana and Bob
      (accounts) and a sign-up without a name, which stays pending (a temporary); Bob deleted.
    - **T suspended:**
      - s1's restart gives `409 TENANT_NOT_ACTIVE` and s1 keeps running;
      - a new node in T gives `TENANT_NOT_ACTIVE`;
      - the vault denies s1 its key (7 `UNAUTHORIZED`);
      - with s1's unit stopped, two passes in a row skip it (*"not relaunched: its tenant
        is not active"*);
      - moving the temporary out of T, which is not deleted, is rejected.
    - **T reactivated:** the next pass (52 s later) relaunched s1, which read again.
    - **Delete:**
      - with s1 alive, `TENANT_HAS_NODES`;
      - with s1 purged, ok and `people_charged: 2`;
      - Ana and the temporary are not marked and stay charged to T, and Ana's account answers by email;
      - Bob comes back with T deleted;
      - restoring T gives `people_charged: 3`.
    - **Purge:** `TENANT_HAS_SECRETS`; without the key, `TENANT_HAS_PEOPLE` with the three; the three to U
      (the temporary out of the deleted T); purge ok without taking anyone along; the three stay in U and the
      temporary stays pending.
    - **Cleanup:** the three people deleted by Cloud, U deleted and purged (the three marked
      ones went with it). PROD was left as before: only the root tenant and the core's 28 ILKs.
  - **Found in the gate:** the rejection of moving a temporary answered
    `INVALID_TENANT_TRANSITION|<detail>` as `error_code`. Fixed in `a5f1b2a`; it ships with the
    next release.
  - **What was not tested live:** io.api `by_ilk` (D12), covered by tests; the v4 on real
    data, because PROD had none (covered by the transaction test).
- **Rollback:**
  - snapshot `pre-tenant-0-1-67`;
  - or `apt install fluxbee=0.1.66`. The v4 is not undone: whoever it unmarked, 0.1.66 sees as active, and
    a tenant deleted without the cascade keeps its people active (0.1.66 does not mark them back).

## 0.1.66 — A secret is used by its owner, its assigned nodes or, if it is general, its tenant's nodes; in the genesis only the core is born (A-64, stage 2)

- **Date:** 2026-10-14 (ART) · **Previous version:** 0.1.65 · **Commits:** `80b479c` (pending
  sign-ups, D11) and `96c8d77` (stage 2). Design in `docs/ilk-tenant-model-v1.md` §2.2, decided with
  the operator. One code review (1 major, 9 minor), fixed before the build.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **SY.vault:**
    - assigned nodes in the secret, and `VAULT_ASSIGN`, which changes them without touching the value;
    - the value goes out only when the secret's tenant is active;
    - a new value keeps who uses it;
    - the change notice reaches whoever had it and whoever has it.
  - **SDK:** the resolution looks first for one of its own, then an assigned one, then the tenant's
    general one; never the root's.
  - **SY.admin:** `vault_assign` and assigned nodes in `vault_put`, always from the secret's tenant and
    never people.
  - **IO.cloud:** `nodes` in `put_token`, the `assign_token` operation and `pending_signup` in the
    reads.
  - **Orchestrator:** in the genesis only the core is born.
  - **SY.identity:** a node's tenant does not change, and pending sign-ups are read as such.
- **Deploy:**
  - **First build:** died of memory. The build VM (4 CPU, 8 GB, no swap) killed a `rustc`;
    0.1.64 and 0.1.65 had barely made it. An 8 GB swapfile (persistent) was added to it.
  - **Second build:** `96c8d77` in 18 min.
  - **Publish and deploy:** publish in 13 s, deploy in 216 s.
  - **Snapshots:** `pre-secrets-0-1-66` on all 4 VMs (`pre-a58-0-1-63` was deleted).
  - **Status:** 0.1.66 with the same manifest (`648d8493`) on all 4, health `failed=0`, OPA `in_sync`
    4/4.
  - **Before the deploy:** it was verified that only the core runs in PROD's genesis, so the new
    rule left nothing out.
- **Gate (measured with the vault's audit, which records every read by every node):**
  - **After the restart:** the core read all its keys (SY.\* the genesis ones, SY.edge its
    own), without a rejection.
  - **Through the public door, with Cloud's bearer: 22 checks, all PASS.**
    - Two companies A and B. Four IO.slack nodes: three in A and one in B, all configured with
      A's key, with fake tokens.
    - One person in A.
    - `put_token` assigned to two nodes; `list_tokens` shows them.
    - Assigning a node from B, or a person, gives `INVALID_REQUEST`; assigning A's key from B gives
      `KEY_NOT_FOUND`.
    - The identity reads bring `pending_signup`.
  - **What each node read:**
    - **Assigned to g1 and g2:** g1 and g2 read; g3 (from A, not assigned) and b1 (from B) get
      `UNAUTHORIZED`.
    - **Assigned only to g1:** g2 was left out as soon as the notice arrived, and it dropped the credential.
    - **General for A:** g1, g2 and g3 read; b1 does not.
    - **A suspended:** the three from A, rejected with *"the secret's tenant … is not active
      (suspended)"*. **Reactivated:** they read again.
    - **A person's secret** (owner Juan, assigned to g4): g4 reads it, and keeps reading it
      after Juan is moved to company B.
  - **From the operator's side:** an AI node in the genesis gives `TENANT_ROOT_NOT_ALLOWED`, and
    `?pending_signup=true` answers (0 pending).
  - **What was not tested live:** changing a node's tenant, which has no API path to
    attempt it. It is covered by tests.
- **Cleanup:** the five nodes purged (purging them deleted no secret, because they did not
  own any), the keys and the person deleted by Cloud, the two tenants purged. Identity
  and the vault were left as before.
- **Fixed afterwards, ships with the next release:** the admin HTTP returned 500 for
  `TENANT_ROOT_NOT_ALLOWED`; now 403.
- **Rollback:**
  - snapshot `pre-secrets-0-1-66`;
  - or `apt install fluxbee=0.1.65`. There is no migration: the secrets that 0.1.66 writes with assigned
    nodes, 0.1.65 sees as general.

## 0.1.65 — One ILK per actor: each channel's scope, one Cloud account per email and `set_ilk_tenant` (A-63, stage 1)

- **Date:** 2026-10-14 (ART) · **Previous version:** 0.1.64 · **Commit:** `8b3e951` (FINDINGS A-63;
  design in `docs/ilk-tenant-model-v1.md`, stage 1). One design review (7 major, 5 minor)
  and one code review (1 major, 8 minor), all fixed before the build.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **SY.identity:**
    - each channel stores its scope (`scope`) and every key comes from it: memory, database, SHM and the fast
      path. Reassigning an ILK moves no key;
    - one Cloud account per email, in the installation's scope, which only IO.cloud writes (through
      provision, add, update, merge and replica push);
    - `ILK_SET_TENANT`, with history in the same transaction (`identity_ilk_tenant_history`);
    - registration no longer changes a person's tenant, and merges stay within a tenant;
    - deleting a tenant with accounts charged to it gives `TENANT_HAS_ACCOUNTS`, and an unfinished sign-up
      neither blocks nor gets marked (`pending_signups`);
    - purging a tenant takes along the channels that other ILKs had in its scope
      (`dropped_channels`);
    - the v3 migration runs on every startup of the primary, before loading memory: it moves the
      unambiguous accounts and reports the rest in the log.
  - **SY.admin:** `set_ilk_tenant` (HTTP `PUT .../identity/ilks/{ilk}/tenant` and Cloud relay),
    with the "for whom" stamped by the admin; Cloud deletes and restores only people.
  - **IO.cloud:** `register_human` returns the existing account (`existing: true`); `set_ilk_tenant`;
    `get_ilk`, `get_ilk_details`, `delete_ilk` and `restore_ilk` without a tenant.
  - **Contract:** `docs/io-cloud-api.md` (§9, 0.1.65).
- **Deploy:**
  - build `8b3e951` in 23 min;
  - publish in 15 s;
  - deploy in 230 s;
  - snapshots `pre-scope-0-1-65` on all 4 VMs (`pre-identity-0-1-62` was deleted);
  - versions 0.1.65 with the same manifest (`7515c798`) on all 4, health `failed=0`, OPA `in_sync`
    4/4.
- **Before the deploy, old data on purpose (on 0.1.64, through Cloud's door):**
  - the same email registered from two tenants (two people);
  - a unique email;
  - a deleted person.
- **Gate:**
  - **The migration, at startup:**
    - v3 recorded;
    - the unique email moved to the installation's scope;
    - the duplicate email stayed where it was, reported in the log (`ambiguous_emails=1` with the two
      ILKs);
    - the deleted person was not touched.
  - **Through the public door, with Cloud's bearer: 30 checks, all PASS.**
    - The duplicate email gives `ACCOUNT_AMBIGUOUS`.
    - The unique one, requested from another tenant, returns its account (`existing: true`, it stays in its tenant).
    - A new account from two tenants is a single ILK.
    - `set_ilk_tenant` moves it (and the second time `changed: false`); the root is protected.
    - The restore of the person deleted before the upgrade leaves them in the installation's scope,
      where `register_human` finds them.
    - Read by id across tenants; `delete_ilk` of a node gives `ILK_TYPE_MISMATCH`; deleting a
      tenant with an account charged to it gives `TENANT_HAS_ACCOUNTS`.
  - **From the operator's side:**
    - the history row says `SY.admin@motherbee for IO.cloud@motherbee`;
    - the replica's SHM on worker1 shows the new tenant and the channel in the installation's
      scope;
    - purging the tenant a person had left worked (`dropped_channels=1`; it was the MAJOR from
      the code review);
    - restarting sy-identity: the keys survived the reload from the database, the report came out
      clean and the email that had become unique moved to the installation's scope;
    - health `failed=0` on all 4 after the restart.
- **Cleanup:** the five people deleted by Cloud, the three tenants purged by the operator,
  the test node purged. Identity was left as before (only the root tenant, no people, no
  history) and the vault with its infrastructure keys plus `anthropic_root_pool`.
- **Fixed afterwards, ships with the next release:**
  - the admin HTTP mapped `TENANT_NOT_FOUND` to 500: now 404, and identity's lifecycle rejections
    (`TENANT_HAS_NODES`, `TENANT_NOT_DELETED`, `ILK_KEY_CONFLICT`, …) give 409;
  - the schema log said "baseline v1" with v3 applied.
- **Rollback:**
  - snapshot `pre-scope-0-1-65`;
  - or `apt install fluxbee=0.1.64`. The v3 migration is not undone, but 0.1.64 recomputes
    the keys from the ILK's tenant and rewrites each channel's scope on its next write.
    The history table stays, unused.

## 0.1.64 — Cloud manages its company's credentials and name; every write to the vault names its tenant (A-61)

- **Date:** 2026-10-13 (ART) · **Previous version:** 0.1.63 · **Commit:** `f8c73c5` (FINDINGS
  A-61, A-62). A single adversarial review: one MAJOR (the factory reset) and six minor, all
  fixed before the build.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **SY.vault, for every caller:**
    - a put of a key from another tenant is `KEY_TAKEN` and never moves it;
    - delete, rotate and roll back carry `tenant_id`, and a key from another tenant answers
      `KEY_NOT_FOUND`, with the same text as a nonexistent one;
    - the admin sets the root if none comes, accepts `?tenant_id=` over HTTP and has the field in Archi's
      plans;
    - the orchestrator and the factory reset delete each key in its tenant.
  - **SY.identity:**
    - ILK_GET with tenant;
    - `update_tenant` rejects the root and a name or domain from another tenant, and validates everything
      before changing anything.
  - **IO.cloud:**
    - rule 3: the tenant goes only in the envelope's root, it is never the root tenant, and everything belongs to that tenant;
    - `list_tokens`, `delete_token` and `update_tenant`;
    - every error with `error_code`.

    SY.admin enforces it again on the server side. Archi and a node's cleanup keep their
    actions over the mesh.
  - **Contract:** `docs/io-cloud-api.md` rewritten.
- **Deploy:**
  - build `f8c73c5` in 28.5 min (it touched the SDK);
  - publish in 12 s;
  - deploy in 233 s;
  - snapshots `pre-cloud-0-1-64` on all 4 VMs (`pre-ssh-0-1-61` was deleted);
  - versions 0.1.64 with the same manifest on all 4, health `failed=0`, OPA `in_sync` 4/4.
- **Before the deploy:** in 30 days PROD had no real Cloud traffic, only the e2e runs of 2026-09-28
  and probes. The contract change (the reads' tenant moves to the envelope's root) broke
  nobody in PROD. The Cloud team's DEV hive has to coordinate before moving to 0.1.64.
- **Gate:**
  - **Through the real public door, from outside, with Cloud's bearer:** 53 checks, all PASS.
    - The catalog offers 16 operations.
    - Rule 3: the tenant in `params`, the root and an uppercase spelling are rejected; without a tenant
      there is an error with a code.
    - Credentials: put from A; the same key from B is `KEY_TAKEN`, also with the same value.
    - Reserved keys: rejected on write and on delete.
    - `list_tokens`: A sees its key with the metadata and without the value, and B sees nothing.
    - Deleting A's key from B gives `KEY_NOT_FOUND`, with the same text as a nonexistent one; its
      own deletion works.
    - `update_tenant`: the rename works; B's name and domain are taken; the status belongs
      to the operator; emptying the domain works; the root is protected.
    - A person in A: B does not see them by id or by email; the first login by email finds them in
      A.
    - `delete_ilk` from B gives `ILK_TENANT_MISMATCH`.
    - Nodes: `provision_node` in the root is protected; a node in A with its own token works.
  - **From the operator's side:**
    - killing the node with purge deleted its secret from tenant A;
    - `DELETE` over HTTP without a tenant gives 404 for a key of A, and with `?tenant_id=` it deletes it;
    - the same root key from A gives 409 `KEY_TAKEN`;
    - Archi ran `vault_list` and `get_ilk` over the mesh. Before this version, `get_ilk` was
      rejected for it.
- **Cleanup:** the two tenants marked by Cloud and purged by the operator (with the person), the
  node purged, the two Archi sessions deleted. The vault was left with its 4 infrastructure
  keys.
- **Seen in passing (minor, not fixed):** `GET` of a purged tenant answers 500
  `TENANT_NOT_FOUND`; the code is not in the admin HTTP's 404 map.
- **Rollback:**
  - snapshot `pre-cloud-0-1-64`, or `apt install fluxbee=0.1.63`;
  - there is no data migration: the vault's records did not change shape.

## 0.1.63 — Syncthing runs as `fluxbee` on every host (A-58); blobs are written and read by descriptor and take the owner of their folder (A-56)

- **Date:** 2026-10-06 (ART) · **Previous version:** 0.1.62 · **Commits:** `02f7fdb`, `506151c`,
  `aab0e3e` (FINDINGS A-56, A-58, A-60).
- **Review:** two adversarial reviews (SDK/io.blob and orchestrator), two rounds each. The
  harness numbers are in A-56.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **Syncthing as `fluxbee`:**
    - the orchestrator creates the `fluxbee` user on each host, and Syncthing always runs as it;
    - on worker1 and egress1 the change is a one-time, visible step: it stops, hands over its trees and
      starts.
  - **Owners of `blob/`:**
    - `blob/` is root:fluxbee;
    - staging and `agent-assets` belong to root;
    - `active/` and `public/` belong to `fluxbee`.
  - **SDK and io.blob:** write by descriptor and hand each blob over to the owner of its folder. The
    readers use `read_blob`, which verifies size and hash. ai.generic verifies the hash of each asset.
  - **Postinst:** the `chown -R`, which hid the problem, is gone.
- **Deploy:**
  - build `aab0e3e` in 21 min, publish 10 s, deploy 193 s;
  - snapshots `pre-a58-0-1-63` on all 4 VMs (`pre-hardening-0-1-60` was deleted);
  - versions 0.1.63 on all 4, health `failed=0`, OPA `in_sync` 4/4.
- **Gate A-58:**
  - worker1 and egress1 created the `fluxbee` user;
  - their Syncthing ended up with a `fluxbee` unit and process since 01:29:27 and 01:29:22, and the
    `syncthing_user_switched` alert came out only once the service was healthy;
  - home, `active/` (worker1) and dist moved to `fluxbee`;
  - the motherbee and the ingress were not restarted (Syncthing up since before the deploy);
  - every folder on the 4 hosts ended up `idle` and without errors.
- **Gate A-56:**
  - Motherbee:
    - `blob/` moved to root:fluxbee 0750;
    - staging (10 entries) and `agent-assets` (5) moved to root;
    - `active/` and `public/` without foreign entries.
  - Ingress: the startup handover transferred root's `.stfolder`, with the alert
    `blob_entries_handed_over:public` (1 entry).
  - A concrete test with `blob_sync_diag` built from the same commit:
    - a blob written as root with the new SDK ended up `fluxbee:fluxbee 0640` (prefix 0750),
      both on worker1 and on the motherbee;
    - it reached the other side in ~12 s and ~10 s, with the same hash;
    - with 0.1.62, the motherbee's would have stayed unreadable for its Syncthing until the next
      install;
    - afterwards the two blobs (the deletion reached worker1 in ~12 s) and the binary were deleted.
- **Rollback:**
  - snapshot `pre-a58-0-1-63`, or `apt install fluxbee=0.1.62`;
  - on a worker that produces blobs, move Syncthing back to root as the HANDBOOK says ("The
    rollback").

## 0.1.62 — The identity replica no longer hangs behind a firewall (P7-1, A-59); Syncthing comes back on its new binary (A-57); D32 follow-up

- **Date:** 2026-10-06 (ART) · **Previous version:** 0.1.61 · **Commits:** `b6435cf`, `c7c7d6d`,
  `b4868e8` (FINDINGS A-59, A-57, A-54). Three adversarial reviews (identity, orchestrator, docs),
  plus a second one on the fix for the identity race.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **sy-identity:**
    - the primary sends a heartbeat on the subscription every 20 s without traffic;
    - the replica cuts and resubscribes after 60 s without hearing anything;
    - the subscriber is registered before answering and before each snapshot, so a delta is no longer
      lost between the snapshot and the stream;
    - dead subscriptions are cleaned up when a new one is registered.
  - **Orchestrator:**
    - Syncthing restarts if its binary or its unit changed, or if its process runs a deleted binary;
    - the vendor update answers what it really did;
    - the join issues the leaf before the first SSH;
    - the revoke deletes the old recovery key only by its comment;
    - the SSH guard test is stricter;
    - a worker without vendor fails the join, as already happened on egress and ingress.
  - **Docs:** drift corrected.
- **Deploy:** build `b4868e8` in 8 min, publish 9 s, deploy 201 s. Snapshots `pre-identity-0-1-62` on
  all 4 VMs (`pre-stage3-0-1-59` was deleted). Versions 0.1.62 on all 4, health `failed=0`.
- **Gate A-59 (P7-1):**
  - Before (0.1.61), on worker1: the subscription had gone 15,929 s without a packet in either direction.
  - After: three samples of `lastrcv` on the subscription gave 8 s, 3 s and 18.5 s, with `lastsnd`
    growing because it does not send. The publishing channel keeps its 30 s cycle.
  - A 100 s cut on worker1, with a test nft table that drops what comes from
    10.10.10.10:9100 and a timer that deletes it anyway:
    - 60 s after the last heartbeat, the replica said "no frame from the primary for 60s
      (heartbeats stopped); resubscribing";
    - 5 s after lifting the cut, "identity full sync applied (delta stream subscribed)";
    - the table ended up deleted.
- **Gate A-57:**
  - No host was running a Syncthing with the deleted binary, and none restarted it when the new
    orchestrator started.
  - `update category=vendor` to worker1, with the same binary 2.0.14, answered `unchanged: [syncthing]`
    and `restarted: []`. Before, it said `restarted` without having restarted.
  - The path with a new binary will be exercised by the next vendor that changes.
  - **The restart, with a concrete test on worker1:**
    - An identical copy of the binary was installed with another inode. The running Syncthing (pid 2507959,
      up since 10:21) went on to run a `(deleted)` file with the same bytes: this is the review's case
      of the missed restart.
    - The first `update category=vendor` answered `unchanged: [syncthing]` and
      `restarted: [fluxbee-syncthing]`. The log says "restarting syncthing onto its installed binary
      and unit (A-57)": a new, healthy pid 4 s later.
    - The second answered `restarted: []`, with no loop.
- **Join gate (VM 104 re-cloned):**
  - It was deleted and cloned from the template. `add_hive worker2` was launched at 22:50:38, with the box still
    in `starting`.
  - The join waited in `waiting_for_host` from 22:51:09 to 22:59:35 (cloud-final) and ended
    `connected` at 23:01:39.
  - Result: `harden_ssh_applied`, `restrict_ssh` `from_only`, `ssh_bootstrap_revoked`, WAN,
    orchestrator and dist ready, and the Syncthing peer linked. That join exercised the leaf issued
    before the first SSH and the vendor push that is now fatal.
  - On the box:
    - password off;
    - only the operator's throwaway key was left in `authorized_keys`;
    - the orchestrator's sudoers was deleted;
    - the TLS material was there;
    - in sshd's journal, the sessions from 10.10.10.10 fall only within the join (22:50:44 to
      23:01:27);
    - the identity subscription was getting heartbeats (`lastrcv` 14.8 s);
    - every component on 0.1.62.
  - Cleanup: throwaway key deleted, `DELETE /hives/worker2` ok over the socket, VM 104 powered off.
  - Seen in passing: Syncthing runs as root on this new worker too (A-58, goes in 0.1.63).
- **Closure:** `ops.py health` at `failed=0` since the deploy, and OPA `in_sync` 4/4.
- **Rollback:**
  - Snapshot `pre-identity-0-1-62`, or `apt install fluxbee=0.1.61`.
  - **The spokes first** (`core_rollback` or update to the old core), then the motherbee: a worker
    on 0.1.62 facing an old motherbee resubscribes every 60 s (HANDBOOK, "The rollback").

## 0.1.61 — SSH only inside `add_hive` (D32, A-54)

- **Date:** 2026-10-06 (ART) · **Previous version:** 0.1.60 · **Commits:** `31dd105`, `3ae2929`
  (FINDINGS A-54; two adversarial reviews).
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:** the TLS reconciliation over SSH at startup and the
  `key_only_persist` mode were deleted; a request with `ssh_access` is rejected; the leaf push is fatal for the join
  (`TLS_PUSH_FAILED`); the revoke deletes an old recovery key; a guard test walks the
  code from each use of SSH up to `accept_add_hive`.
- **Deploy:** build `e0f2d04`, publish 9 s, deploy 198 s; snapshots `pre-ssh-0-1-61` on all 4 VMs
  (`pre-stage2-0-1-58` was deleted). Versions 0.1.61 on all 4, health `failed=0`.
- **Gate D32:** in sshd's journal on the three spokes, from the 0.1.60 deploy to the 0.1.61 one,
  3 SSH attempts from 10.10.10.10 per spoke (one per start of the motherbee's orchestrator, all
  failed at authentication); since the 0.1.61 deploy, **zero**.
- **Gate A-52 + D32 with a new clone:** VM 104 was deleted and cloned again from the template;
  `add_hive worker2` was launched as soon as the guest agent answered (17:28:37, systemd `starting`).
  - The join entered `waiting_for_host` at 17:29:43 with cloud-final `activating` (the dist-upgrade
    of the first boot) and waited 8 min; at 17:37:38 the box went `running` and the join went on.
  - It ended `connected` at 17:39:42: `harden_ssh_applied`, `restrict_ssh`,
    `ssh_bootstrap_revoked`, WAN, orchestrator and dist ready; without `ssh_access` or
    `spoke_key_vault_ref` in the result.
  - Syncthing: the motherbee's static address at 70 s (17:40:38) and the stage 3 options; worker2's
    `posture-check --stage 3` gives ok (the check "a join gives `Static`", moved from
    stage 2, is done).
  - Cleanup: throwaway key deleted (password auth `no`), `DELETE /hives/worker2` ok over the socket,
    VM 104 powered off.

## 0.1.60 — Root writes in `fluxbee` trees; the join waits for the box to settle (A-51, A-52)

- **Date:** 2026-10-06 (ART) · **Previous version:** 0.1.59 · **Commits:** `d3710c4`..`05ac354`,
  merge `0af5469` (FINDINGS A-51, A-52; three adversarial reviews).
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **The motherbee's `dist/` belongs to root** and Syncthing only reads it (`root:fluxbee`, 0750,
    `g+rX,go-w`); the links inside are deleted. The preinst (before the unpack) and the orchestrator
    (on every startup) do it. `blob/`, Syncthing's home and the spokes' `dist/` do not change.
  - Root writes: an `O_EXCL` temporary with a per-run token and a `.syncthing.` prefix, mode set on
    the descriptor; managed directories opened `O_NOFOLLOW` (what is not a directory is left alone
    and reported, without bringing down the startup); the `.stfolder` marker never follows a symlink.
  - The joins wait, before the sudoers, for systemd to finish starting and for no cloud-init stage
    or daily apt job to be running (up to 15 min; phase `waiting_for_host`; `HOST_NOT_SETTLED`).
- **Deploy:** build 8 min (`0af5469`), publish 12 s, deploy 192 s; snapshots `pre-hardening-0-1-60`
  on all 4 VMs (`pre-posture-0-1-57` was deleted). The spokes received the core through Syncthing from the
  `dist/` that already belonged to root: the distribution works.
- **Gate:**
  - Motherbee: `dist/` `root:fluxbee 750`, the 107 entries `root:fluxbee`, 0 links, 0 temporaries;
    `blob/*` and `syncthing/` owned by `fluxbee`; no errors from Syncthing or the orchestrator.
  - Spokes without owner changes; `posture-check --stage 3` ok on all 4; OPA in_sync 4/4; versions
    0.1.60 on all 4; health `failed=0`.
  - A-52 validated with the 0.1.61 join (new clone, see above).
- **Incident during the verification (mine, resolved):** a verification script ran
  `sy-orchestrator --version` and `rt-gateway --version` on the motherbee; those binaries have no
  `--version` and started as second instances.
  - The extra orchestrator (~11 min) was rejected by the router (UUID already connected) and overwrote the PID.
  - The extra router (~84 s) recreated the socket files; when it was killed, the paths were left dead
    (the connected nodes went on; one that restarted would not have been able to come back).
  - Fix: kill only those processes and restart `rt-gateway` and `sy-orchestrator`. Afterwards: sockets
    ok, PID ok, health `failed=0` on all 4, 15 active nodes, OPA 4/4, `--stage 3` ok.
  - Rule: a verification never runs product binaries; the versions come from `/versions` or
    `dpkg-query`.
- **Seen:** on worker1 and egress1 the `fluxbee` user does not exist: Syncthing runs as root (A-58).

## 0.1.59 — Syncthing without public infrastructure (stage 3 of the posture)

- **Date:** 2026-10-06 (ART) · **Previous version:** 0.1.58 · **Commits:** `d55ab73`..`f60eb92`
  (FINDINGS A-47; logbook `2026-10-06`; design `docs/host-posture-and-exposure-spec-v1.md` §3.5,
  "Options (stage 3) — as built").
- **Scope:** motherbee + the three spokes (core-update); `worker2` (VM 104) jumped from 0.1.57 to
  0.1.59 in the gate test.
- **What changed:**
  - **The orchestrator owns Syncthing's options:** no global or local announce, no
    relays, NAT, STUN, usage or crash reports, no auto-upgrade; reconnection every 10 s; a
    single listen (the motherbee `tcp://:22000`, the spokes `tcp://127.0.0.1:22000`). With that,
    Syncthing opens no UDP socket.
  - **The change is one-way and ordered in the code:** each spoke switches when it has the
    motherbee at a fixed, reachable address (facts persisted in
    `/var/lib/fluxbee/orchestrator/syncthing-posture.json` and published in `/versions`); the
    motherbee, when every registered spoke reports it, and meanwhile it names whom it is
    waiting for.
  - **Protected joins:** while an `ADD_HIVE_FINALIZE` runs, the spoke does not restart Syncthing, and
    the convergence poll tolerates a restart.
  - Two adversarial code reviews before the release.
- **Build:** 6.5 min (commit `f60eb92`). **CI:** `rust-tests`, `posture-guards` and
  `router-dispatcher-guards` green. **Publish:** 9 s, 59 packages. **Deploy:** 198 s with
  `ops deploy`; snapshots `pre-stage3-0-1-59` on all 4 VMs (`pre-root-io-0-1-56` was deleted first).
- **Live verification (stage 3 gate):**
  - **PROD spokes:** switched on their own ~3 min after the deploy (ingress1 10:21:19, egress1
    10:21:26, worker1 10:21:30 UTC), with one Syncthing restart each.
  - **The motherbee waited for `worker2`**, naming it in its journal ("no answer: … not reachable
    in LSA"), with discovery on.
  - **Version skipping:** `worker2`, powered off since 0.1.57 with `dynamic` on both sides,
    started, connected through discovery, received the new core and updated from 0.1.57 to 0.1.59 in
    one go (10:24:40). Its first round put the motherbee at a fixed address and changed the options. The
    motherbee registered the change on its next poll (10:24:54) and the watchdog wrote its
    options and restarted Syncthing once (10:25:52).
  - **`lab/posture-check.py -- --stage 3`:** `verdict ok` on the 5 hives: exact options,
    discovery off, no Syncthing UDP socket, the motherbee listening on `*:22000`, the
    spokes on `127.0.0.1:22000`, all connected to the motherbee via `tcp://10.10.10.10:22000`,
    completion 100%.
  - **Reconnection:** after restarting the motherbee's Syncthing, the 4 spokes came back in 10.5 s.
  - **Dist publishing:** a test file in `dist/vendor` reached the 4 spokes in ~1 s
    after the scan, and its deletion in ~3 s.
  - **OPA** `in_sync` 4/4; **health** since 10:18 UTC: 0 units down, 0 denials, 0
    origin drops; `ops versions`: all 5 on 0.1.59, manifest `d0803b54ab5caf58`.
  - **No restart loop:** Syncthing's uptime grows across three samples every ~130 s on all 5
    (motherbee 69 → 203 → 331 s; worker2 218 → 348 → 480 s; the rest the same).
- **Rollback:** `apt install fluxbee=0.1.58` on the motherbee + core-update of the spokes, or the
  snapshot `pre-stage3-0-1-59`. Going back to 0.1.58 does not revert the options (nobody touches them) and the
  links keep working: the spokes dial a fixed address.

## 0.1.58 — Syncthing: the spokes dial the motherbee and the motherbee only accepts (stage 2 of the posture); `blob/active` only for workers

- **Date:** 2026-10-06 (ART) · **Previous version:** 0.1.57 · **Commits:** `0a35329`..`9d9391b`
  (FINDINGS A-47, A-50, A-51, A-52, A-53; logbook `2026-10-06`; design
  `docs/host-posture-and-exposure-spec-v1.md`, revision 8, §3.5 "as built").
- **Scope:** motherbee + the three spokes (core-update). `worker2` (VM 104), joined today on 0.1.57
  for stage 3's version-skipping test, was left **powered off and out of the deploy** on
  purpose.
- **What changed:**
  - **Addresses (A-47, stage 2):** the watchdog reconciles every ~60 s. On each spoke, the motherbee's
    device moves to `tcp://<uplink IP>:22000`. On the motherbee, the hives' devices
    stay `dynamic` (it only accepts), and its device is identified by the ID that each entry records.
    The egress's ID, which had never been registered, is filled in by name.
  - **A-50:** the motherbee was sharing `blob/active` with the egress. The join only shares it with
    workers, and the reconciliation removes each spoke from the folders its role must not have (a rule
    by role, never by flags). New folders are born without members.
  - **A single writer of `config.xml`**, hardened against the Syncthing user's directory
    (without following symlinks, `O_EXCL` temporary, owner and mode by descriptor). CI guard.
  - **A-53:** the local ID comes from `syncthing device-id` (v2 has no `--device-id`).
  - Orphans: deleted only with the complete registry and every hive at rest and registered.
  - An ingress join waits 90 s for the spoke to dial.
  - Four adversarial code reviews before the release.
- **Build:** 7 min (commit `9d9391b`). **CI:** `rust-tests`, `posture-guards` and
  `router-dispatcher-guards` green. **Publish:** 10 s, 58 packages. **Deploy:** 202 s with
  `ops deploy`; snapshots `pre-stage2-0-1-58` on all 4 VMs (`pre-root-tenant-0-1-55` was deleted first).
- **Live verification (stage 2 gate):**
  - **First round, as predicted:** on the motherbee (08:51:10 UTC) ingress1 moved to `dynamic`,
    egress1 left `fluxbee-blob`, its device ID was registered and Syncthing restarted **once**;
    on worker1 (08:51:47) the motherbee moved to `tcp://10.10.10.10:22000`, with one restart.
    ingress1 and egress1 did not change (Syncthing up for 461 k seconds).
  - **`lab/posture-check.py -- --offline worker2`:** `verdict ok` on all 4. Completion 100% on the
    motherbee for the three PROD spokes; the pending offer of `blob/active` disappeared from the
    egress; the 4 registry entries have a device ID.
  - **Listen:** `default` on all 4, unchanged. **OPA:** `in_sync` 4/4. **Warnings:** zero Syncthing WARN
    lines in the 4 orchestrators since the deploy.
  - **No restart loop:** Syncthing's uptime grows across three samples every ~130 s
    (motherbee 99 → 228 → 359 s; worker1 64 → 194 → 326 s; ingress1 and egress1 not restarted).
  - **Health** since 08:48 UTC: 0 units down, 0 denials, 0 origin drops on
    all 4. `ops versions`: all 4 on 0.1.58, manifest `043d3d6ac6f51896`.
- **Rollback:** `apt install fluxbee=0.1.57` on the motherbee + core-update of the spokes, or the
  snapshot `pre-stage2-0-1-58`. The changes in `config.xml` (addresses, the egress's membership) do not
  break 0.1.57: nobody reverts them and they are still correct.

## 0.1.57 — Archi and the admin only on loopback (stage 1 of the posture), no off button on the motherbee, logs without colors

- **Date:** 2026-10-06 (ART) · **Previous version:** 0.1.56 · **Commits:** `d0c957d`..`a703b89`
  (FINDINGS A-31, A-45, A-46, A-48; logbook `2026-10-06`; design
  `docs/host-posture-and-exposure-spec-v1.md`, revision 5).
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **Stage 1 of the posture (A-46):**
    - `architect.listen` moves to `127.0.0.1:3000` in the example and in the dev config;
    - the postinst runs `fluxbee-migrate-config`, which moves to loopback the `0.0.0.0:3000` that
      the installed `hive.yaml` files carried;
    - the orchestrator checks every ~60 s whether Archi or the admin listen outside loopback, and leaves
      a `posture` drift alert per process;
    - docs and firstboot point to loopback plus an SSH tunnel;
    - CI guard on every push.
  - **The motherbee rejects `ADD_HIVE_FINALIZE` and `REMOVE_HIVE_CLEANUP`** (`FORBIDDEN`): they were an
    off button that any orchestrator, including the ingress's, could press (A-48,
    brought forward; DTAP round 3).
  - **A-31:** ANSI colors in the logs only with a terminal.
  - **io.web in the core's IO list** (root tenant).
  - **The Docker lab was deleted** (it was not used), and so was its quickstart on the site. The site changes
    only with the merge to `main`.
- **Build:** 20 min (commit `a703b89`). **Publish:** 10 s, 57 packages. **Deploy:** 218 s with
  `ops deploy`; snapshots `pre-posture-0-1-57` on all 4 VMs (`pre-gov-0-1-54` was deleted first).
- **Live verification (stage 1 validation):**
  - **Migration:** the motherbee's `hive.yaml` ended up at `listen: "127.0.0.1:3000"`, and the postinst
    left its line in the apt log.
  - **Listeners:** `ss` on the motherbee shows 3000 (sy-architect) and 8080 (sy-admin) only on
    `127.0.0.1`.
  - **Ports:** `lab/posture-probe.sh 10.10.10.10 3000 8080 9000` from worker1, ingress,
    egress and fb-build gave `refused`, `refused`, `open` on all 4. In 0.1.56 it was `open`, `refused`,
    `open`: **the ingress no longer reaches Archi**.
  - **Local:** on the motherbee, `curl 127.0.0.1:3000/` and `curl 127.0.0.1:8080/hives` give 200.
  - **Positive control:** a fake listener called `sy-admin` on `10.10.10.10:39555` raised the
    `loopback_service_exposed_sy-admin` alert after 33 s. It is the only `posture` alert: Archi
    raised none after the deploy.
  - **A-45 measured for the first time.** Downtime of each motherbee service during the upgrade:

    | Service | 0.1.55 | 0.1.57 |
    |---|---|---|
    | rt-gateway | 70 s | 0 s |
    | sy-vault | 78 s | 1 s |
    | sy-storage | 84 s | 5 s |
    | sy-identity | 86 s | 5 s |
    | the rest | — | 0 s |

    Only the ones that write the manifest stop: the orchestrator was down for 44 s, and the admin until
    the ordered restart.
  - **A-31:** zero ANSI codes in the new processes on the 4 hosts. Before the upgrade there were
    hundreds per service on the motherbee. The only lines with color are the "SIGTERM received"
    of the old processes.
  - **The 4 hives on 0.1.57** (hash `9e13e6bf…`): the motherbee by dist, the spokes by installed
    hash. Health with 0 failures, 0 denials and 0 srcdrops.
  - **CI:** `rust-tests`, `posture-guards` (first run) and `router-dispatcher-guards` green
    on `a703b89`.
- **Not tested live:** the rejection of the spoke-only actions on the motherbee. Its unit test
  covers it: there is no clean way to send them as if it were the ingress's orchestrator.

## 0.1.56 — one connection per UUID, upgrades without shutting down the core, only io.cloud and io.blob in the root tenant

- **Date:** 2026-10-03 (ART) · **Previous version:** 0.1.55 · **Commits:** `068014d`..`715143a`
  (FINDINGS A-16, A-43, A-44, A-45, B-16; logbook `2026-10-03`).
- **Scope:** motherbee + the three spokes (core-update).
- **Before the deploy, by hand in PROD (the operator, because the permission classifier blocked it
  for the session):** `IO.api@motherbee` and `IO.wapp.default@motherbee` were purged, with their
  ILKs and their UUID files. Their configs were saved outside the repo; they only had `_system` and
  `tenant_id`.
- **What changed:**
  - **A-44:**
    - the router accepts a single live connection per UUID, with a 1 s wait for transient
      duplicates;
    - every connection that ends is cleaned up, even on error (before, it stayed registered with
      nobody reading it).
  - **A-45:** an upgrade only stops the ones that write the runtimes manifest. The new orchestrator
    restarts in order what runs replaced binaries, and needrestart leaves the core to the
    orchestrator.
  - **A-43:** only io.cloud and io.blob run in the root tenant and start by default
    (`TENANT_ROOT_NOT_ALLOWED`).
  - **A-16:** the watchdog reverts the local changes of the receive-only folders.
- **Build:** 20.5 min. **Publish:** 11 s, 56 packages. **Deploy:** 214 s with `ops deploy`;
  snapshots `pre-root-io-0-1-56` on all 4 VMs (`pre-ai-generic-0-1-53` was deleted first).
- **Deploy incident (B-16):**
  - The core updates went out before the motherbee's router had the spokes back.
    All three gave `TRANSPORT_ERROR` and did not arrive.
  - Even so, `ops.py` counted them as updated: it judged by the dist hash, not by the installed one.
  - The binaries check showed it. The update was sent again by hand at 06:39:52 UTC and
    `ops.py` was corrected.
- **Live verification:**
  - **U-8b validated:** the three spokes answered `status=ok phase=restarting` (9, 5 and 4
    components) and ended at `core.last_update` `done ok`. worker1 restarted the services in
    order and then restarted itself.
  - The 4 hives on 0.1.56: the motherbee by dist and the spokes by installed hash (`3260c886…`).
    No `(deleted)` binary and 0 ERROR lines, on all 4.
  - **A-39 still fine:** IO.blob and IO.cloud started only once, on 0.1.56, with zero
    `203/EXEC`. They are the only managed nodes left on the motherbee.
  - **A-44:** 0 rejected HELLOs, 0 connections ended by error and 0 failed handshakes in the
    normal traffic of the 4 hives. The Go nodes started fine with their double HELLO.
  - **A-43:** a `run_node` of `IO.api.a43probe@motherbee` in the root tenant gave
    `TENANT_ROOT_NOT_ALLOWED`, leaving nothing created (no ILK, no UUID file, no unit).
  - **A-45:**
    - the new `prerm` and the needrestart conf were installed;
    - this upgrade still stopped the whole core, between 06:33:26 and 06:34:58, because it runs
      0.1.55's `prerm`;
    - it is measured in the next upgrade.
  - **A-16, validated after the deploy with the operator's OK:** a test file in
    worker1's `dist/vendor` was reverted in 16 s, with its WARN.
  - **Identity and frontdesk:** 0 errors. Worker1's replica did the full sync after its
    restart.
  - **CI:** `rust-tests`, `admin-catalog-guard` and `router-dispatcher-guards` green on `715143a`.
- **My own error, without consequences:**
  - To read the version I ran `/usr/bin/sy-orchestrator --version` on worker1. The binary does not
    have that flag and started as orchestrator.
  - It died before connecting to the router: there was no new registration in worker1's router and the
    real orchestrator stayed reachable.
  - Core binaries must not be run to check versions; `/versions` is used.
- **Rollback:** snapshot `pre-root-io-0-1-56` or `apt install fluxbee=0.1.55` (the spokes, by core
  update or `core_rollback`).

## 0.1.55 — nobody registers in the root tenant, U-8b, io.slack without a base instance

- **Date:** 2026-10-02 (ART) · **Previous version:** 0.1.54 · **Commits:** `a8c6349`..`975fd34`
  (FINDINGS A-37, A-40, A-43, A-44, A-45; PENDING-BUGS U-8b; logbook `2026-10-02`).
- **Scope:** motherbee + the three spokes (core-update).
- **Before the deploy, by hand in PROD (the operator's request):** `IO.slack.default@motherbee` was deleted
  with purge; it ran in the root tenant and did not have its ILK (A-40). Its config was saved outside the
  repo.
- **What changed:**
  - **Root tenant:** nobody registers there. SY.identity rejects it for any caller
    (`TENANT_ROOT_NOT_REGISTRABLE`), the frontdesk answers `TENANT_NOT_REGISTRABLE` without an LLM and
    `register_human` rejects it before provisioning.
  - **U-8b:** a spoke's core update answers `phase: restarting` before restarting, and leaves the
    result in `/versions` as `core.last_update`.
  - **io.slack:** no startup instance; each binding is launched by its tenant.
  - **io.slack/io.wapp frontdesk gate:** the handoff goes as a `user` message; as `data`, the
    frontdesk ignored it.
  - **Router SHM (A-44):** a node that registers again keeps its slot, and the reader no longer
    loses the last node when there is a gap.
  - **Lab:** the identity e2e tests create their tenants through SY.admin.
- **Build:** 17.5 min. **Publish:** 10 s, 55 packages. **Deploy:** 233 s with `ops deploy`;
  snapshots `pre-root-tenant-0-1-55` on all 4 VMs (`pre-cleanup-0-1-52` was deleted first).
- **Live verification:**
  - The 4 hives on 0.1.55 with the same manifest (`852a21cd…`). No `(deleted)` binary and 0
    ERROR lines since the install, on all 4.
  - **A-39 still fine:** IO.api, IO.blob, IO.cloud and IO.wapp.default started only once, on
    0.1.55, with zero `203/EXEC`; the orchestrator repointed them.
  - **Identity and frontdesk:** 0 errors. Worker1's replica did the full sync and subscribed to
    the deltas.
  - **U-8b, not yet:** the spokes received the update with the 0.1.54 orchestrator, so
    ingress1 and egress1 gave `TIMEOUT` as before (worker1 answered in time).
    `core.last_update` is in `/versions`, at `null`. The answer before the restart shows up in the
    next release.
  - **Not tested live:** the root tenant block, which would require registering someone in PROD.
    The tests and the `identity_negative` e2e cover it.
  - **Seen while verifying (A-45, pre-existing):** the motherbee's upgrade leaves the whole core down for
    70–86 s, because the `prerm` stops the services before unpacking. The replicas show it
    as ~2 reconnection warnings per second.
  - **CI:** `rust-tests` and `router-dispatcher-guards` green on `975fd34`.
- **Rollback:** snapshot `pre-root-tenant-0-1-55` or `apt install fluxbee=0.1.54`.

## 0.1.54 — upgrades without downtime for the managed nodes, the .gov path closed, cognition A-38

- **Date:** 2026-10-02 (ART) · **Previous version:** 0.1.53 · **Commits:** `7c9f781`..`6aa4ee4`
  (FINDINGS A-37, A-38, A-39, A-41; logbook `2026-10-02`).
- **Scope:** motherbee + the three spokes (core-update).
- **Before the deploy, by hand in PROD (the operator's request):**
  - `AI.chat@motherbee` was deleted with purge (instance and ILK);
  - IO.slack.default had its `io.dst_node` removed, which pointed to AI.chat (config v4);
  - 12 `.uuid` files of already-deleted nodes were deleted.
- **What changed:**
  - **A-39:** the orchestrator's startup relaunches on the new version the nodes that follow
    `current`, and `needrestart` no longer restarts the `fluxbee-node-*` units.
  - **A-41:** a node's purge deletes its UUID.
  - **A-37, .gov:**
    - registration goes to the case's tenant and the frontdesk does not create tenants;
    - merge by email: fills in only empty fields and moves the channels;
    - `TENANT_SUSPENDED`;
    - `register_human` reports the final ILK.
  - **A-38, cognition:** `context_close`/`reason_close` and the most recent first in the memory region.
- **Build:** 13.5 min. **Publish:** 11 s, 54 packages. **Deploy:** 231 s with `ops deploy`; snapshots
  `pre-gov-0-1-54` on all 4 VMs (`pre-query-decode-0-1-51` was deleted first).
- **Live verification:**
  - The 4 hives on 0.1.54 with the same manifest (`7b87d5c1…`). No `(deleted)` binary, 0 ERROR
    lines since the install and 0 gate rejections and drops by `routing.src`.
  - **A-39 validated:**
    - the five managed nodes started only once, on 0.1.54, with zero `203/EXEC`;
    - the orchestrator repointed them ("running node follows 'current' and the pointer moved");
    - `/etc/needrestart/conf.d/fluxbee.conf` was installed.
  - **Cognition:** rejected the old thresholds of its persisted config (warning) and applies the
    defaults; CONFIG_GET reports `context_close`/`reason_close` 0.25, the same effect as before.
  - **Identity and frontdesk:** 0 errors since the install.
  - **CI:** `rust-tests` and the guards green on `6aa4ee4`.
- **Rollback:** snapshot `pre-gov-0-1-54` or `apt install fluxbee=0.1.53`.

## 0.1.53 — dead code cleanup: the general AI key, no base AI instance, privacy and cognition

- **Date:** 2026-10-02 (ART) · **Previous version:** 0.1.52 · **Commits:** `8c8c0fa`..`26edcd5` (eight,
  one per topic; logbook `2026-10-02`, FINDINGS A-32 to A-38).
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - **ai.generic** takes the general key of the hive's provider from SY.vault (the operator's
    decision D4). `behavior.vault_key` is rejected (A-35). The gov mode left over from the frontdesk
    split goes away.
  - **The base installation** no longer brings up `AI.chat@motherbee`. Everything points to `ai.generic`: admin,
    Archi, cookbook seeds and docs (A-36).
  - **SY.frontdesk.gov** without personal data in the logs (A-32). The identity rejections keep
    their code and only the transient ones are retryable (A-33).
  - **SY.identity:** does not log the address in `ILK_PROVISION` nor return Postgres's DETAIL (A-32).
  - **SY.cognition:** the cold start runs after waiting for the vault and rebuilds with the
    keys of the live path; the state stays bounded and the scopes are trimmed (A-34).
  - **Orchestrator:** 9 fewer dead functions. Workspace warnings: 0.
  - **CI:** the actions on Node 24.
- **Build:** 14 min. **Publish:** 10 s, 53 packages. **Deploy:** 223 s with `ops deploy`; snapshots
  `pre-ai-generic-0-1-53` on all 4 VMs (`pre-config-routes-0-1-50` was deleted first).
- **Live verification:**
  - The 4 hives on 0.1.53 with the same manifest (`dc605aa6…`). No `(deleted)` binary, 0 ERROR
    lines since the install and 0 gate rejections and drops by `routing.src`.
  - **Cognition:** the startup rebuild ran for the first time (`trigger="startup"`, after
    waiting for the vault; 0 threads, PROD has no data). CONFIG_GET reports `storage.db_configured: true`.
  - **AI.chat:** starts in FAILED_CONFIG with *"config.json rejected… send a valid CONFIG_SET"*,
    because its config has `vault_key`. That is expected (A-36).
  - **SY.frontdesk.gov:** starts and stays degraded (Unconfigured): PROD's vault has no AI
    key. The structured handoff works without it.
  - **CI:** `rust-tests`, `go-tests` and the two guards green on `26edcd5`.
- **Seen while validating (A-39, pre-existing):** the motherbee's six managed nodes stayed
  between 20 and 80 s in a `203/EXEC` loop during the update, because the directory of their old version was
  deleted before the unit pointed to the new one.
- **Rollback:** snapshot `pre-ai-generic-0-1-53` or `apt install fluxbee=0.1.52`.

## 0.1.52 — warning cleanup with no behavior change; first deploy with `lab/ops.py`

- **Date:** 2026-10-02 (ART) · **Previous version:** 0.1.51 · **Commit:** `0670184` (the code
  is `e1f0323`; the rest are tools and documents from the batch of small topics, logbook
  `2026-10-02`).
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - No behavior change: removed fields nobody read, unused SHM accessors and imports; three
    test seams move to `cfg(test)`. Root workspace warnings: 64 → 31 (what remains is
    dead code awaiting the operator's approval). The identity region's layout gives the
    same `total_len` in the SDK and in the router.
  - Outside the `.deb`: `lab/ops.py` (build, publish, deploy) and the incremental publish (`fcb5af6`).
- **Build:** 21 min with `ops build 0.1.52 --wait`. **Publish:** 9 s, 52 packages.
- **Deploy:** `ops deploy 0.1.52 --snapshot pre-cleanup-0-1-52 --drop pre-architect-fixes-0-1-49`,
  226 s end to end: snapshots on all 4 VMs, install on the motherbee at 10:24 UTC, spokes in
  parallel, health.
- **Live verification:**
  - The 4 hives on 0.1.52 with the same manifest (`250e0aca…`). No unit runs a
    `(deleted)` binary and all restarted after the install, except `fluxbee-syncthing` (the core-update
    does not touch it).
  - 0 ERROR lines in the journals of the 4 VMs since the install. The WARNs are from the restarts
    (RPC and WAN reconnecting) and the already known ones (io_slack without credentials,
    `EGRESS_MOTHERBEE_BYPASS`).
  - Identity: worker1's replica retried while the motherbee's identity was restarting
    (10:25:21–10:27:03 UTC). Then it applied the full sync, subscribed to the delta stream and resolved
    its ILK.
  - OPA: the 4 hives `in_sync` and the routers `ok` (no user policy loaded). The system
    policy authorized the core-updates.
  - 0 gate rejections and 0 drops by `routing.src`.
  - CI: `rust-tests`, `admin-catalog-guard` and `router-dispatcher-guards` green on `0670184`.
- **Rollback:** snapshot `pre-cleanup-0-1-52` or `apt install fluxbee=0.1.51`.

## 0.1.51 — the admin decodes the query; SQLite waits for the lock on every connection

- **Date:** 2026-10-01 (ART) · **Previous version:** 0.1.50 · **Commits:** `9f9982a` (admin) and
  `f7c2520` (sy-timer, wf-generic) (FINDINGS A-30, A-29). The first build of 0.1.51 (with only the
  admin) was redone before publishing it, to add the SQLite fix.
- **Scope:** motherbee + the three spokes (core-update); wf-generic arrives as the runtime
  `wf.engine/0.1.51`.
- **What changed:**
  - The admin decodes `%xx` in the query (`+` stays literal).
  - sy-timer and wf-generic apply their SQLite pragmas on every connection (in the DSN), not only on the
    pool's first one.
- **Build:** 6 min. **Publish:** 51 packages. Snapshots `pre-query-decode-0-1-51` on all 4 VMs
  (`pre-architect-opa-0-1-48` was deleted first).
- **Install:** motherbee 00:48 UTC on 02/10; spokes right after.
- **Live verification:**
  - The 4 hives with the same binaries; 0 `failed`.
  - Tap created and deleted with `match_src=IO.pct-a%40motherbee...` → `ok`, the tap is gone (in
    0.1.50 it answered `NOT_FOUND`).
  - sy-timer active on the motherbee and worker1; `TIMER_LIST` through the admin answers; 0 errors,
    `locked` or `busy` in its logs.
  - Test WF on worker1: created, the node starts from `wf.engine/0.1.51` in ~10 s, opens its
    database and recovers 0 instances without errors; deleted, and the node disappears.
  - 0 gate rejections and 0 drops by `routing.src`.
  - CI: `go-tests` (with the sy-timer suite), `rust-tests`, `admin-catalog-guard` and
    `router-dispatcher-guards` green on this version's commits.
- **Rollback:** snapshot `pre-query-decode-0-1-51` or `apt install fluxbee=0.1.50`.

## 0.1.50 — config-routes closed (VPN per hive) and what was left of OPA

- **Date:** 2026-10-01 (ART) · **Previous version:** 0.1.49 · **Commit:** `aa206ac` (FINDINGS
  A-18, A-21; DTAP panel D-12). The router (`rt-gateway`), the admin and the system policy change.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - A single surface for routes, VPNs and taps: `/hives/{h}/routes|vpns|taps`. `/routes`, `/vpns`
    and `/taps` with `?hive=` were deleted.
  - Rule 5 of `system.rego` no longer names `SY.config-routes`; `system.wasm` and
    `system_route.wasm` recompiled.
  - The router rereads the routing config on every heartbeat, with version control (D-12).
  - A router without a user policy reports `ok`, as after a clear (A-21).
  - `OPA_RELOAD` is no longer forwarded to every local node: only the routers use it.
- **Build:** 23 min (the router's library changed: everything recompiles). **Publish:** 50 packages.
  Snapshots `pre-config-routes-0-1-50` on all 4 VMs (`pre-opa-blockB-0-1-47` was deleted first).
- **Install:** motherbee 00:04 UTC on 02/10; spokes 00:05–00:07.
- **Live verification:**
  - The 4 hives with the same binaries; 0 `failed`.
  - Freshly started and without a policy, the 4 routers report `load=0 ok` (before, `load=1 error`).
  - `/routes`, `/vpns` and `/taps` → `UNKNOWN_ROUTE`; `/hives/{h}/...` answers.
  - A test route on worker1 and a test tap on the motherbee through the per-hive routes: they are listed, and
    each one shows up in the other hive's LSA. Deleted at the end.
  - Global apply and clear: 4.9 s and 5.0 s, the 4 hives. `OPA_RELOAD` applied on each router and
    no "forwarded to local nodes". The heartbeat refresh only logs when the config
    changes (motherbee: 4 updates in the window; logs at a normal rate).
  - 0 gate rejections and 0 drops by `routing.src`.
  - Seen in passing: a tap DELETE with `@` encoded as `%40` did not find the tap (the admin did not
    decode the query). Fixed in 0.1.51.
- **Rollback:** snapshot `pre-config-routes-0-1-50` or `apt install fluxbee=0.1.49`.

## 0.1.49 — architect: a single admin, the handbook in the `.deb`, the vault awaited at startup

- **Date:** 2026-10-01 (ART) · **Previous version:** 0.1.48 · **Commit:** `c921d1a`
  (FINDINGS A-24, A-25, A-26). `sy-architect` and `build-deb.sh` change.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - The snapshot and the plan compiler's `query_hive` query ask `SY.admin@motherbee`
    with the hive as destination (before, `SY.admin@<hive>`, which only exists on the motherbee).
  - The `.deb` installs `/etc/fluxbee/handbook_fluxbee.md`, like `install.sh`.
  - At startup, the architect retries reading its AI key and the URL of its message database until
    the vault answers (like SY.storage and SY.identity), both at once.
- **Build:** 10 min. **Publish:** 49 packages (the wait in `pve.py` dropped on a connection error; the repo
  ended up with 0.1.49). Snapshots `pre-architect-fixes-0-1-49` on all 4 VMs (`pre-opa-blockA-0-1-46`
  was deleted first).
- **Install:** motherbee 21:59 UTC; spokes 21:59–22:01.
- **Live verification:**
  - The 4 hives with the same binaries; 0 `failed`.
  - Handbook at `/etc/fluxbee/handbook_fluxbee.md` (30940 bytes).
  - The architect's startup: both vault reads gave `vault not reachable yet; retrying` and
    1.2 s later it was listening with `messages_db_configured=true` (in 0.1.48 it started at `false` and
    the vault's notice rescued it). `ai_configured=false`: the 8.x vault has no AI key.
  - The motherbee's admin answers the five snapshot reads for worker1. On ingress1 and
    egress1, `runtimes` and `wf-rules` fail (by role): noted in A-24.
  - Global apply and clear: 5.1 s and 5.3 s, the 4 hives. 0 gate rejections and 0 drops by
    `routing.src`; no user policy at the end.
- **Rollback:** snapshot `pre-architect-fixes-0-1-49` or `apt install fluxbee=0.1.48`.

## 0.1.48 — the architect declares the global OPA policy (one per system, the last one wins)

- **Date:** 2026-10-01 (ART) · **Previous version:** 0.1.47 · **Commit:** `1486807`
  (FINDINGS A-23). Only `sy-architect` changes.
- **Scope:** motherbee + the three spokes (core-update; the architect runs only on the motherbee).
- **What changed:**
  - A solution declares `desired_state.opa` (one policy, no hive) instead of per-hive
    `opa_deployments`. A policy with `hive` does not pass validation.
  - The snapshot reads the running policy once, from the motherbee. If the rego is the same, there is no
    change.
  - A single `opa_compile_apply`. `OPA_REMOVE` is now `opa_clear`.
  - If two solutions declare OPA, the last one wins. The owner of the running policy is the solution
    whose stored manifest declared it most recently. A solution only does a clear if the policy
    is still its own, and the plan (`user_policy` in the confirmation) says whose policy it
    replaces.
  - The plan compiler receives the declared rego and the plan's OPA steps are pinned to it (exact rego and
    entrypoint, no hive).
- **Build:** 12 min. **Publish:** 48 packages. Snapshots `pre-architect-opa-0-1-48` on all 4 VMs
  (`pre-rule3-0-1-45` was deleted first).
- **Install:** motherbee 21:19 UTC; spokes 21:19–21:21.
- **Live verification:**
  - The 4 hives with the same binaries; 0 `failed`; the architect active and `/api/status` ok.
  - The real response of the motherbee's `opa_get_policy`, with and without a policy, was captured and kept as a
    test for the snapshot parser.
  - Global apply and clear: 6.2 s and 4.9 s, the 4 hives. 0 gate rejections and 0 drops by
    `routing.src`; no user policy at the end.
  - **Not tested live:** the full pipeline (the designer and the plan compiler are AI, and the
    architect started without AI: A-26). Covered by tests: validation, snapshot, owner rules,
    step pinning and confirmation.
- **Rollback:** snapshot `pre-architect-opa-0-1-48` or `apt install fluxbee=0.1.47`.

## 0.1.47 — OPA, block B of the DTAP panel: a stuck hive says why, half-done installs are repaired, no race in the state, no old rego

- **Date:** 2026-10-01 (ART) · **Previous version:** 0.1.46 · **Commit:** `652a9c9` (DTAP panel
  2026-10-01: P-6, P-7, P-13, P-15, D-9, D-10). Only `sy-opa-rules` (Go) changes.
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - SY.opa.rules's `get_status` says what the hive runs, what it got published
    (`published_version`/`published_hash`), what the router has loaded (`region_hash`), whether it is
    `in_sync`, and whether it is waiting for something: `waiting {version, hash, since, reason}`. After a minute
    stuck, it logs it once.
  - Each 5 s check (motherbee included) rewrites the router's region if it does not have the policy
    installed (an install cut off halfway).
  - The state has its own lock (before, `lastError` without a lock between two goroutines).
  - Installing without a rego deletes the `policy.rego` that a previous policy had left.
  - The published files keep the owner of `dist/policy`, not a fixed `fluxbee`.
- **Build:** 7 min. **Publish:** 47 packages. Snapshots `pre-opa-blockB-0-1-47` on all 4 VMs
  (`pre-src-binding-0-1-44` was deleted first).
- **Install:** motherbee 19:55 UTC; spokes 19:56–19:57.
- **Live verification:**
  - The 4 hives with the same binaries; 0 `failed`.
  - Without a policy: all 4 with `in_sync: true` and the region zeroed. Global apply: 4.7 s, all 4 with
    `in_sync: true` and the region equal to the published hash.
  - On the motherbee, `dist/policy/opa/*` is `fluxbee:fluxbee` and only the current wasm remains. The
    replicas have no `policy.rego`.
  - Stuck hive, forced on egress1: Syncthing cut (nft on :22000), apply of v18 (12 s,
    `pending: [egress1]`, `unreachable: []`) and the motherbee's manifest copied by hand into the local
    copy (the manifest arrives and the wasm does not). Status: `in_sync: false`,
    `waiting {version: 18, reason: "the wasm the manifest names has not arrived"}`; the log at
    1m0s; on unblocking, Syncthing reconnected in ~1:40 and egress1 installed on its own
    (`installed after waiting 2m51s`). Revert of the folder (`/rest/db/revert`) →
    `receiveOnlyTotalItems: 0`.
  - With the sync cut entirely (without the hand copy), egress1 shows `in_sync: true`: it compares against
    what it got. What says it is behind is the `pending` in the admin's report.
  - Final clear: 5.3 s, all 4 without a policy. 0 gate rejections and 0 drops by `routing.src` (the
    only "matches" in the journal were the guest-agent's log with the counting command itself).
  - Not tested live (covered by tests): the repair of the half-written region and the race
    (`-race`).
- **Rollback:** snapshot `pre-opa-blockB-0-1-47` or `apt install fluxbee=0.1.46`.

## 0.1.46 — OPA, block A of the DTAP panel: architect, honest report, bounded waits, re-publishing, a single write path

- **Date:** 2026-10-01 (ART) · **Previous version:** 0.1.45 · **Commit:** `7371ca1` (DTAP panel
  2026-10-01: D-1…D-8, P-4, P-5, P-12, P-14, A-1…A-3, T-5, T-11, T-13)
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - The architect translates the global OPA writes (`/opa/policy*`, including clear) and gives them 80 s.
  - The admin waits 10 s for the hives' answers (before, 30) and at most 5 s for the scan; if the
    motherbee does not answer the step that changes the policy, it answers `TIMEOUT` (before, `200 ok`).
  - The report waits for every `connected` hive in the registry (reachable or not), marks
    `unreachable` and only counts the answer from `SY.opa.rules@<hive>` with the announced hash.
  - The motherbee re-publishes if the manifest does not name the running policy.
  - `CONFIG_SET` on SY.opa.rules is read-only.
- **Build:** 11 min. **Publish:** 46 packages. Snapshots `pre-opa-blockA-0-1-46` on all 4 VMs
  (`pre-sync-hint-0-1-43` was deleted first).
- **Install:** motherbee 18:47 UTC; spokes 18:48–18:52.
- **Live verification:**
  - The 4 hives with the same binaries; 0 `failed`.
  - `CONFIG_SET` with `compile_apply` → `UNSUPPORTED_OPERATION`; the policy did not change.
  - Global apply and clear: ~5 s, the registry's 4 hives in `running_hives`, `unreachable` empty.
  - With egress1's Syncthing cut (nft on :22000): the write came back in 13.6 s (before, ≥32 s)
    with `pending: [egress1]` and `unreachable: []`; on unblocking, egress1 caught up in 7 s.
  - The motherbee's manifest altered by hand (fake hash): re-published in 5.0 s.
  - 0 gate rejections and 0 drops by `routing.src` on the 4 routers; no user policy at the
    end.
  - Not tested live (covered by tests): the architect's translation, the change step's `TIMEOUT`
    and the `PUBLISH_FAILED` answer.
- **Rollback:** snapshot `pre-opa-blockA-0-1-46` or `apt install fluxbee=0.1.45`.

## 0.1.45 — the orchestrator can only send what it forwards; the dead config signals are gone

- **Date:** 2026-10-01 (ART) · **Previous version:** 0.1.44 · **Commit:** `d6505ff` (FINDINGS A-20)
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - Rule 3 of the system policy: an `SY.orchestrator` can only send the 16 actions that it
    really forwards to another hive (before, all the protected ones except edge). Left out are `CONFIG_SET`,
    `CONFIG_GET`, `CONFIG_CHANGED`, `SYSTEM_UPDATE`, `SYSTEM_SYNC_HINT` and `INVENTORY_REQUEST`.
  - Deleted what nobody used: the orchestrator's `CONFIG_CHANGED {node_config}` and the
    `notify` flag; the extra `CONFIG_RESPONSE` after `set_storage`; sy-wf-rules's CONFIG_CHANGED handler
    (it applied workflows without checking origin); the io-slack branch. CONFIG_CHANGED is left
    with one sender (SY.admin) and one receiver (SY.opa.rules).
- **Build:** 17 min. **Publish:** 45 packages. Snapshots `pre-rule3-0-1-45` on all 4 VMs
  (`pre-opa-fixes-0-1-42` was deleted first).
- **Install:** motherbee 15:22 UTC; spokes 15:25–15:28.
- **Live verification:**
  - The 4 hives with the same binaries; 0 `failed`.
  - WF on worker1 (what exercises the most forwarding between orchestrators): created in 15 s, node HEALTHY;
    clean deletion on the motherbee and worker1 (no directory, no entry in the manifest, no unit).
  - Reads across hives (`nodes`, `versions`) on worker1, ingress1 and egress1: OK.
  - **0 gate rejections and 0 drops by `routing.src`** on the 4 routers since the deploy.
  - OPA: apply, apply and clear `converged` (10 / 6 / 4 s).
- **Rollback:** snapshot `pre-rule3-0-1-45` or `apt install fluxbee=0.1.44`.

## 0.1.44 — a node only sends as itself; the routes notice is gone; faster OPA

- **Date:** 2026-10-01 (ART) · **Previous version:** 0.1.43 · **Commit:** `005d0ad` (FINDINGS A-22,
  A-18; logbook 2026-09-30)
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - Security: the router drops a frame whose `routing.src` is not the UUID that socket
    did its HELLO with. Before, a node that knew another's UUID could send as it (A-22).
  - The CONFIG_CHANGED that the admin sent after each add/remove of a route, VPN or tap was deleted
    (nobody used it), and so was the router's special handling of CONFIG_CHANGED.
  - After an OPA notice, each hive rechecks its copy every 1 s for 30 s.
- **Build:** 17 min. **Publish:** ~6 min (44 packages). Snapshots `pre-src-binding-0-1-44` on all 4
  VMs (`pre-opa-global-0-1-41` was deleted first).
- **Install:** motherbee 03:03 UTC; spokes 03:05–03:08.
- **Live verification:**
  - The 4 hives with the same binaries; 0 `failed`; 0 nodes down.
  - Impersonation probe on the motherbee: with the admin's UUID, the router now drops it
    (`routing.src is not the sending node`) and SY.config.routes answers nothing; with 0.1.43 it answered.
    No drops of legitimate traffic on the 4 hives.
  - OPA: apply A, apply B, rollback and clear in ~5 s each (before, 8–10 s), all `converged`.
  - Routes without the notice: one from the motherbee shows up in worker1's LSA region after ~11 s and goes away after
    ~7 s; one from worker1 reaches the motherbee's LSA after ~6 s, without touching the motherbee's
    config.
  - Final state: no user policy and no test routes.
- **Rollback:** snapshot `pre-src-binding-0-1-44` or `apt install fluxbee=0.1.43`.

## 0.1.43 — the sync hint accepts a specific dist folder (closes the policy scan)

- **Date:** 2026-09-30 (ART) · **Previous version:** 0.1.42 · **Commit:** `2b3abb2` (FINDINGS A-19)
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:** the sync hint's `dist` channel accepts any `fluxbee-dist*`; that way the
  scan of `fluxbee-dist-policy` that the admin requests right after publishing a policy works.
- **Build:** 9 min. **Publish:** ~6 min (43 packages). Snapshots `pre-sync-hint-0-1-43` on all 4 VMs
  (`pre-purge-order-0-1-40` was deleted first).
- **Install:** motherbee 01:43 UTC; this time it waited for the admin to answer before the
  spokes (01:45–01:48).
- **Live verification:**
  - The 4 hives with the same binaries; 0 `failed`.
  - apply A (v9) 8.4 s · apply B (v10) 10.5 s · rollback (back to A) 8.4 s · clear 8.3 s: all
    four `converged: true`, with the right policy on the 4 hives and their routers. The motherbee
    scans ~0.5 s after applying; the rest is the transfer and each hive's 5 s check.
  - config-routes: add and remove of a route on worker1 (v12, v13) with the motherbee untouched (v8); worker1's
    router picks up the change from its SHM instantly.
  - Final state: no hive with a user policy.
- **Rollback:** snapshot `pre-sync-hint-0-1-43` or `apt install fluxbee=0.1.42`.

## 0.1.42 — OPA: scan on publish; only the primary admin writes

- **Date:** 2026-09-30 (ART) · **Previous version:** 0.1.41 · **Commit:** `ac301d9` (FINDINGS
  A-19, A-20)
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:** the admin asks the motherbee's orchestrator to scan `fluxbee-dist-policy`
  before the notice; SY.opa.rules takes CONFIG_CHANGED only from `SY.admin@motherbee`;
  SY.config.routes no longer applies lists that arrive through CONFIG_CHANGED; the answer of
  `POST /opa/policy` says `compile_apply`.
- **Build:** 8 min. **Publish:** ~9 min (42 packages). Snapshots `pre-opa-fixes-0-1-42` on all 4 VMs
  (`pre-identity-baseline-0-1-39` was deleted first).
- **Install:** motherbee 01:16 UTC; spokes 01:18–01:21. A first core-update went out without a hash because
  the admin was still starting: they rejected it, with no effect.
- **Live verification:** identical binaries on the 4 hives, 0 `failed`. **The scan did not work:** the
  orchestrator rejects `folder_id: fluxbee-dist-policy` (`INVALID_REQUEST`, it only accepts
  `fluxbee-dist`) and without a scan the watcher also held back the apply: after 33 s only the motherbee
  was running v8, and the following clear merged with it into a single scan at 64 s → fixed
  in 0.1.43.
- **Rollback:** snapshot `pre-opa-fixes-0-1-42` or `apt install fluxbee=0.1.41`.

## 0.1.41 — a single user OPA policy on every hive, distributed by Syncthing

- **Date:** 2026-09-30 (ART) · **Previous version:** 0.1.40 · **Commit:** `72891be` (FINDINGS A-7;
  logbook 2026-09-30; [`docs/opa-distribution.md`](../docs/opa-distribution.md))
- **Scope:** motherbee + the three spokes (core-update) + `hive.yaml` of the motherbee, ingress1 and
  egress1 (SY.opa.rules on ingress/egress; recipe in HANDBOOK §12).
- **What changed:**
  - SY.opa.rules runs on the 4 hives. Only the motherbee compiles: it applies and publishes the wasm in the
    Syncthing folder `fluxbee-dist-policy`; the other hives install it if the sha256 matches.
  - The OPA writes are global (`/opa/policy*`); those for a specific hive are rejected. The
    answer says which hives already run it and which are still pending.
  - CONFIG_CHANGED travels through normal routing and crosses hives;
    `PUT /config/routes|vpns|taps` were removed.
- **Build:** 17 min. **Publish:** ~9 min (`dpkg-scanpackages` over 41 packages). Snapshots
  `pre-opa-global-0-1-41` on all 4 VMs (`pre-wf-mirror-0-1-38` was deleted first).
- **Migration (00:25–00:39 UTC):** the motherbee's `hive.yaml` edited before the `apt install` (backup
  `hive.yaml.pre-opa-0-1-41`); the orchestrator built `dist/core/ingress` with 5 components and
  `dist/core/egress` with 4, and the binary reached ingress1/egress1 in under a minute; then
  the `hive.yaml` of those two spokes and a core-update to the three (TIMEOUT as always; the binaries
  ended up with the same hash as on the motherbee).
- **Live verification:**
  - SY.opa.rules `running` on the 4 hives (on ingress1/egress1 the unit was created by the orchestrator at
    startup). Folder `fluxbee-dist-policy`: `sendonly` with 4 devices on the motherbee (inherited
    from vendor) and `receiveonly` with 2 on each spoke. 0 `failed` services.
  - `POST /opa/policy` (v6): `converged: true` in 16 s; the 4 routers with v6 loaded.
  - Catching up: with egress1's Syncthing cut (temporary nft on :22000), v7 answered
    `pending: [egress1]` and egress1 stayed on its v6; on unblocking it installed v7 on its own, in 27 s.
  - Clear: the motherbee cleared instantly, but the spokes took ~63 s (Syncthing's watcher
    holds a change made only of renames and deletions for 60 s) and the answer went out with all three
    pending → fixed in 0.1.42.
  - Write for a specific hive → 400; old route `/hives/{h}/opa/policy/clear` → 404. On
    ingress1/egress1: `/var/lib/fluxbee/opa` `700`, SHM `600`.
  - Factory reset in dry-run: it now lists the policy of the 4 hives.
- **Rollback:** snapshot `pre-opa-global-0-1-41`, or `apt install fluxbee=0.1.40` + restore
  `hive.yaml.pre-opa-0-1-41` on the motherbee, ingress1 and egress1.
  - **Note (2026-10-01, DTAP panel P-9):** before the `apt install`, `POST /opa/policy/clear` and
    wait for `converged: true`; otherwise, the last global policy stays applied on the workers and in
    memory in the ingress/egress routers. See HANDBOOK §12, "The rollback".

## 0.1.40 — WF purge on the motherbee in order and tolerant of "no longer exists"

- **Date:** 2026-09-30 (ART) · **Previous version:** 0.1.39 · **Commit:** `43dd174` (FINDINGS A-15)
- **What changed:** on a worker, wf-rules purges on the motherbee leaving the current version for last
  (the admin does not let it be deleted while there are others) and treats `RUNTIME_NOT_FOUND` /
  `RUNTIME_VERSION_NOT_FOUND` as done.
- **Build:** 7 min. **Install:** motherbee 23:03 UTC; spokes 23:05 (only wf-rules changed).
- **Live verification — full cycle of a WF on worker1:**
  - create → node HEALTHY on 0.0.1 (18 s: publishes, waits for the sync, spawns);
  - re-apply with a change → HEALTHY on 0.0.2 (18 s);
  - delete → OK; the motherbee is left without versions or a manifest entry; worker1's mirror
    with 0 local changes (19/19).
  - Cleanup: `AI.vaultprobe@worker1` deleted with its ILK purged (the primary goes back to 24 ILKs,
    as at the start of the day); no test nodes or scripts on the VMs.
- **Rollback:** snapshot `pre-purge-order-0-1-40` or `apt install fluxbee=0.1.39`.

## 0.1.39 — identity does not delete the ILKs of a hive that started without a primary; targeted WF purge

- **Date:** 2026-09-30 (ART) · **Previous version:** 0.1.38 · **Commits:** `2248612`, `85c3244`
  (FINDINGS A-15, A-17). A first build of 0.1.39 without `85c3244` was redone before being published.
- **What changed:** the identity replica does not publish its set of self-owned ILKs until it has a baseline
  from the primary; wf-rules targets `remove_runtime_version` at the motherbee (`target`).
- **Install:** motherbee 22:38 UTC; spokes 22:41 (only identity and wf-rules were restarted, which were
  the changed binaries).
- **Live verification:**
  - Worker1's replica started with the primary blocked (temporary nft): it logged
    `holding its self-owned snapshot` while it had no baseline; when it came back, a snapshot of 25 ILKs. The
    primary **stayed at 25, with the ILK of `AI.vaultprobe@worker1`** (with 0.1.38 it had gone from
    25 to 24).
  - Workflow on worker1: created in 3 s, node HEALTHY. Delete: the motherbee deleted 0.0.1 and the
    sync cleaned worker1 without local changes, but the purge stopped at 0.0.2 (`RUNTIME_NOT_FOUND`:
    orphan directory) → fixed in 0.1.40.
- **Rollback:** snapshot `pre-identity-baseline-0-1-39` or `apt install fluxbee=0.1.38`.

## 0.1.38 — wf-rules does not touch a worker's `dist/` mirror; the orchestrator does not spawn without files

- **Date:** 2026-09-30 (ART) · **Previous version:** 0.1.37 · **Commits:** `676732d`, `20baec3`
  (FINDINGS A-15)
- **What changed:** on a hive that is not the motherbee, wf-rules purges by asking the admin for
  `remove_runtime_version` instead of deleting its mirror; the orchestrator answers
  `RUNTIME_NOT_PRESENT` until the package's `package.json` is on the hive.
- **Build:** 4 min (incremental). **Install:** motherbee 22:07 UTC; spokes 22:10–22:12.
- **One-off repair:** worker1's `dist-runtimes` mirror restored with Syncthing's `POST /rest/db/revert`
  (15 → 0 local changes). Afterwards `WF.w1probe@worker1` was HEALTHY: **the first WF
  running on a worker**.
- **Live verification:** the delete left the mirror clean (0 local changes), but the request to the
  admin went out without `target` (`INVALID_REQUEST`) → fixed in 0.1.39.
- **Rollback:** snapshot `pre-wf-mirror-0-1-38` or `apt install fluxbee=0.1.37`.

## 0.1.37 — what came out of validating 0.1.36: WF spawn on workers, the vault's verdict, OPA permissions

- **Date:** 2026-09-30 (ART) · **Previous version:** 0.1.36 · **Commits:** `3055a40`, `6c708a6`,
  `c09f9af` (FINDINGS A-12 to A-14)
- **Scope:** motherbee + the three spokes (core-update).
- **What changed:**
  - wf-rules waits (up to 20 s) for the freshly published package to reach the hive before spawning.
  - SDK: `VaultClient::get`/`list` keep the vault's verdict (`KEY_NOT_FOUND` no longer arrives
    as a JSON error).
  - SY.opa.rules: SHM `0600` (it was `0666`), policy `0600`, dirs `0700`.
- **Build:** VM110 `build-deb.sh 0.1.37` (22 min) → publish (37 packages). Snapshots
  `pre-followups-0-1-37` on all 4 VMs (the oldest one on each was deleted first).
- **Install:** motherbee 21:37 UTC; spokes 21:40–21:42 (TIMEOUT as always; `rt-gateway` with the
  same hash on the 4 hives).
- **Live verification:**
  - `/dev/shm/jsr-opa-motherbee` and `…-worker1` → `rw-------`; `/var/lib/fluxbee/opa` → `700`.
  - Workflow on worker1: `RUNTIME_NOT_AVAILABLE` at 21:43:39/40/42/46 and spawn OK at 21:43:51,
    when the manifest arrived. **The node ended up in a crash-loop** because of missing package files:
    wf-rules had deleted them from the local mirror (A-15) → fixed in 0.1.38.
- **Rollback:** snapshot `pre-followups-0-1-37` or `apt install fluxbee=0.1.36` + core-update.

## 0.1.36 — config with hive scope, origin control, vault/admin from workers, identity catches up

- **Date:** 2026-09-30 (ART) · **Previous version:** 0.1.35 · **Commits:** `ad48ecb`, `15d53cc`,
  `d24e3aa`
- **Scope:** **motherbee + the three spokes** (core-update to worker1, ingress1 and egress1: the
  router, SY.config.routes, identity, cognition and the Go nodes change).
- **What changed** (logbook 2026-09-30; FINDINGS A-8 to A-11). The four bugs were confirmed
  live on 0.1.35 before touching anything:
  - `ConfigChangedPayload.hive`: an `add_route` on worker1 no longer overwrites the motherbee's routes, and
    an OPA operation targeted at worker1 no longer runs on the motherbee.
  - CONFIG_CHANGED becomes a protected action (gate in the router). SY.config.routes and
    SY.opa.rules only accept mutations and commands from `SY.admin@motherbee`.
  - `VaultClient::for_primary` and wf-rules → `SY.admin@motherbee`: AI, cognition, IO and WF on a
    worker reach the vault and the admin.
  - The identity replica resyncs with a snapshot on every subscription.
- **Build:** VM110 `build-deb.sh 0.1.36` (22 min: the SDK changed) → publish (36 packages).
  Snapshots `pre-config-scope-0-1-36` on all 4 VMs (the oldest one on VM100 was deleted first).
- **Install:** motherbee 20:42→20:43 UTC; core-update of the spokes → `TIMEOUT` as always, but
  applied: `rt-gateway` with the same hash on the 4 hives and services restarted 20:44–20:46.
- **Live verification** (the same steps that confirmed each bug):
  - Two additions on worker1 → the motherbee stays at 0 routes; its SY.config.routes logs
    `config changed addressed to another hive; ignoring`.
  - Fake node: CONFIG_CHANGED → `router dropped CONFIG_CHANGED from unauthorized origin`;
    direct `add_route` → `FORBIDDEN`; `rollback_policy` → `UNAUTHORIZED`. Routes intact.
  - The orchestrator's legitimate `node_config` on worker1 → passes the gate.
  - AI and cognition on worker1 query `SY.vault@motherbee` (before, `NODE_NOT_FOUND` against
    `SY.vault@worker1`).
  - Workflow on worker1 → **publishes** (before, `PACKAGE_PUBLISH_FAILED: UNREACHABLE`). The first
    spawn still collides with Syncthing's sync (~11 s): fixed in 0.1.37.
  - Worker1's replica started with the primary unreachable (temporary nft rule) → DEGRADED →
    when the connection came back, `identity full sync applied (delta stream subscribed)` on its own.
  - OPA clear targeted at worker1 → the motherbee ignores it; the admin reports `pending worker1`
    (reaching the spokes is the pending design, A-7).
- **Rollback:** snapshot `pre-config-scope-0-1-36` (all 4 VMs) or `apt install fluxbee=0.1.35` +
  core-update of the spokes.

## 0.1.35 — admin: the orchestrators can mark a node's ILK again (fix for 0.1.34)

- **Date:** 2026-09-28 (ART) · **Previous version:** 0.1.34 · **Commit:** `5f1cd71`
- **Scope:** **motherbee** (VM100). Only SY.admin and the reset script change; the spokes stay
  on the 0.1.34 core (the admin does not run on them).
- **What changed:** the **0.1.34 regression**. When `delete_ilk` was added to Cloud's surface, the
  relay gate (EDGE-06) started rejecting the **orchestrator's** teardown. The kill with
  `purge_instance` answered ok but left the node's ILK **active and orphaned**. Fix: any
  `SY.orchestrator@*` can use `delete_ilk` (and only that), following the sibling rule of
  `vault_put`. Also, the reset verifies OPA by result, hive by hive.
- **Build:** VM110 `build-deb.sh 0.1.35` (7 min) → publish (35 packages).
- **Live verification:**
  - e2e 27/31. The 4 FAILs are earlier, explained findings: the replica rejects the admin's
    listing and the OPA write does not reach the spokes.
  - The kill+purge was verified: the node's ILK ends up purged and the name free.
  - **Reset installed by the `.deb`** with real data: 1 node, 2 ILKs, 2 secrets, **8 tenants**
    and OPA policy v5, with RC=0 and 0 problems. The second dry-run comes out empty.
  - Cloud's door at 200, with 13 actions.
- **Rollback:** snapshot `pre-teardown-fix-0-1-35` (VM100) or `apt install fluxbee=0.1.34`, which
  reintroduces the regression.

## 0.1.34 — identity: mark / restore / purge · `opa_clear` · full factory reset

- **Date:** 2026-09-28 (ART) · **Previous version:** 0.1.33 · **Commits:** `13f426f`, `60331c5`
  (plus `f47dcb2` and `c1fee0d` for the reset).
- **Scope:** **motherbee + the 3 spokes**, with core update, because the router,
  SY.identity and SY.opa.rules change, and they also run on the spokes.
- **What changed:**
  - **Identity:** deleting an ILK or a tenant only **marks** it. The mark is reversible, hides the
    record and keeps its keys reserved; the **purge** is physical and requires the mark. The tenant
    marks its ILKs in cascade.
  - **DB migration v2.**
  - **Cloud:** marks and restores, always scoped to the tenant that claims; it **cannot purge**.
  - **`opa_clear`:** the routers unload the user policy (before, they ignored it until
    restarted).
  - **`fluxbee-factory-reset`:** ships in the `.deb`.
- **Build:** VM110 `build-deb.sh 0.1.34` (24 min) → publish (34 packages). Snapshots
  `pre-lifecycle-0-1-34` on all 4 VMs.
- **Live verification:**
  - the v2 migration was applied;
  - the spokes did the core update (hash `e67a8815…`) and their services restarted;
  - e2e 26/30 through the real public door: mark, hide, reserve, scope by tenant, cascade,
    restore and purge;
  - the router unloaded the OPA policy (seen in its log).
- **Regression found in the e2e:** the orchestrator's teardown got blocked. It was fixed in
  0.1.35.
- **Rollback:** snapshot `pre-lifecycle-0-1-34` (all 4 VMs) or `apt install fluxbee=0.1.33`. Note:
  the v2 migration only **adds** columns, so 0.1.33 ignores them without a problem.

## 0.1.33 — io.cloud: email-ONLY get_ilk (cross-tenant) — the website login

- **Date:** 2026-08-28 (ART) · **Previous version:** 0.1.32 · **Commit:** `01b6266`
- **Scope:** **motherbee** (VM100). io.cloud + fluxbee_sdk (seqlock warn in the listing reader) + docs.
- **What changed:** the website (Google OAuth) has ONLY the email at first login; `params.tenant_id` is now
  OPTIONAL with `params.email`. With a tenant: the 0.1.32 O(1) probe, unchanged. WITHOUT a tenant: cross-tenant scan of the
  `cloud` channels (`list_ich_options_from_hive_id`, propagates errors) → `{exists, ilk: only if unique match,
  matches:[ONE subset PER tenant where the email exists — each one with its tenant_id]}`. From `matches` the website
  gets the tenant; 0 matches → create_tenant+register_human; N matches → company selector.
- **Review hardening (2 MEDIUM pre-ship):** (1) `tenant_id` PRESENT but malformed (number, empty,
  invalid format) = hard error — it never silently widens a probe with a tenant into a global scan (branch
  on key presence, not on parse); (2) `matches` guarantees one-per-tenant: transient identity states
  (merge-alias window, address takeover) can leave 2 active ilks in the same (cloud,email,tenant) — the
  ambiguous tenants are re-tested with the authoritative O(1) resolver (same answer as the probe with a tenant).
  + LOW: warn on the listing reader's seqlock-timeout (first-login outages diagnosable).
- **Accepted semantics (documented):** disabled channels match (register_human creates them enabled:false — a
  strict filter would break the first-login); the scan is O(hive) per request (accepted at the current size; list_ilks
  already scans the same way). Email→tenants oracle exposed ONLY to the already trusted caller class (the edge's bearer,
  default-deny with no edge configured).
- **Build:** VM110 `build-deb.sh 0.1.33` → publish to the :8900 repo (33 packages).
- **E2E verification (7/7 from the internet):** 1-company login (`ilk` populated with the tenant), register in a 2nd company,
  2-company login (`ilk:null, matches:[2]` one per tenant), unknown email (`exists:false`), `tenant_id:42`
  → hard error (no scan), and email+tenant / ilk_id regressions intact.
- **Rollback:** `apt install fluxbee=0.1.32` (additive; the 0.1.32 selectors did not change).

## 0.1.32 — io.cloud: selector by EMAIL in get_ilk / get_ilk_details

- **Date:** 2026-08-27 (ART) · **Previous version:** 0.1.31 · **Commit:** `90fd64a` (branch `daily_onworking_coa`)
- **Scope:** **motherbee** (VM100). Touches `io.cloud` + `fluxbee_sdk` (identity readers + cloud catalog) + docs.
- **What changed:** Cloud has the human's email (Google login) but not the `ilk_id`; both reads accept
  `params.email` + `params.tenant_id` as an alternative selector to `params.ilk_id` (exactly-one, in both ops).
  The email IS the address of the ilk's `cloud` channel (register_human provisions it that way) → the local `get_ilk`
  resolves with an O(1) probe of the SHM index `(channel, address, tenant)` — io.api inbound pattern; cheaper than
  the by-id path itself (O(n)). `get_ilk_details` pre-resolves email→ilk_id locally and relays the admin's `get_ilk`
  unchanged (admin/identity do not gain an email selector; `ILK_NOT_FOUND` without touching the admin if it does not match).
  `tenant_id` REQUIRED with email (uniqueness by `(channel, address, tenant)` — the same email can be two
  ilks in two companies) and validated as canonical `tnt:<uuid>`, fail-loud. SDK: variants
  `resolve_identity_option_*_strict` (unreadable SHM = `Err`, never a silent miss — the F-09 laundering is for
  io.api's degrade, not for an authoritative read API).
- **Adversarial review (2 lenses) pre-ship:** both MEDIUMs fixed BEFORE the deploy (strict SHM semantics;
  exactly-one in the op with PII); cross-tenant oracle ruled out (the tenant is part of the index key); the request_id
  LOW was a false positive (the run_loop wrapper injects it). Tests: SDK 6/6+6/6, io-cloud 9/9, admin 3/3.
- **Build:** fb-build (VM110), `build-deb.sh 0.1.32` → 245 MB · publish to the :8900 repo (32 packages).
- **Deploy:** reboot (qga down, known pattern) → `apt install fluxbee=0.1.32` → the manual restart of io.cloud
  came before the unit existed, and **0.1.30's liveness-reconcile respawned it on its own with the new
  binary** (~60s) — the previous fix auto-deployed this feature.
- **E2E verification (10/10 from the internet):** hit by email (`exists:true` + subset), case-insensitive, miss,
  wrong tenant → `exists:false` (isolation), exactly-one in both ops, email-without-tenant clear error,
  details by email → full record, `ILK_NOT_FOUND` with request_id, and the regression by `ilk_id` OK.
- **Rollback:** `apt install fluxbee=0.1.31` (additive feature; the by-id selector did not change).

## 0.1.31 — SDK/rpc: fix for the edge poison (family-wide response_only) — the real crearPersona bug

- **Date:** 2026-08-26 (ART) · **Previous version:** 0.1.30 · **Commit:** `862c5e4` (branch `daily_onworking_coa`)
- **Scope:** **motherbee** (VM100). Touches `crates/fluxbee_sdk/src/rpc.rs` — statically linked into ALL the binaries (full rebuild of the .deb; reboots were needed to respawn the runtimes with the new SDK).
- **The bug (prod, deterministic):** `register_human` in io.cloud waits for the frontdesk's verdict with
  `send_with_matcher(frontdesk_reply_matcher())` whose success matcher is `any_msg_type(user)` (unavoidable: the
  verdict is a `user` frame with `meta.msg=None`). `send_with_matcher` registered the success shapes in the
  **PERMANENT** `response_only` registry (insert-only, filled in WHEN SENDING). `classify` checks that registry by
  SHAPE (no trace) BEFORE io.cloud's `Any→Command` catch-all → after ONE `register_human` (success OR timeout),
  EVERY incoming user-kind frame (all of the edge's Cloud requests) was dropped as an "orphaned response"
  silently (debug-level) → edge 504 → Cloud "crearPersona falló (FRONTDESK_REJECTED)" ("crearPersona failed (FRONTDESK_REJECTED)"). Only a restart cured it.
  **Proven 3 ways:** code, a panel of 4 mappers, and a controlled experiment in prod (baseline 200×3 →
  1 register SUCCESS → probe 6s later, permanent timeout). Refutes the "presence decay ~6min" framing:
  12min lists-only monitor = 36/36 OK; VM100 healthy in the middle of the failure (cpu 0%, mem 15%) — it was NOT Proxmox/memory.
- **The fix:** `register_response_only` skips `AnyMsgOfType` (same reason as the `Any` skip: global drops).
  Exact/OneOf are still registered — the orchestrator's AF-P2b protections intact. Family-wide late replies
  stay covered by pending (trace) + stale table (30s TTL) + each node's own gates (io.cloud ignores
  src≠edge, fail-closed). **Defuses 3 bombs: io.cloud (detonated), io.api (identical handoff) and
  `sy_admin::send_admin_request` (`any_msg_type(admin)`).** Dead helper removed; poisonous test inverted into the
  regression `family_wide_success_matcher_never_poisons_command_traffic`; RPC multiplexing doc updated.
- **Review:** 39/39 SDK tests green · adversarial, 3 lenses (blast radius of every caller, protection
  windows, test coherence): **0 HIGH / 0 MEDIUM**, only LOW about metrics/logs drift.
- **Build:** fb-build (VM110), `build-deb.sh 0.1.31` → 234 MB. **Publish:** `apt-repo-publish.sh` → repo :8900
  (note: the `:8900` server is a transient `systemd-run` unit that does NOT survive VM110 reboots — it had to be brought back up).
- **Live verification (E2E from the internet, post-reboot):** **4 consecutive `register_human`** (3 fresh +
  1 idempotent repeat, including the operator's real flow) all `status=ok success=True reg=complete`, with
  `list_cloud_actions` 200 interleaved after EACH one + 200×3 stability — with 0.1.30 the first register killed
  all the later edge traffic.
- **Rollback:** snapshot `pre-rpc-poison-fix-0-1-31` (VM100) or `apt install fluxbee=0.1.30` + reboot (reintroduces the poison).

## 0.1.30 — orchestrator: self-heal of dead managed runtimes + goodbye `is_packaged_singleton`

- **Date:** 2026-08-26 (ART) · **Previous version:** 0.1.29 · **Commit:** `af1166a` (branch `daily_onworking_coa`)
  (+ `9e81687` reword docs "singleton"→"managed runtime").
- **Scope:** **motherbee** (VM100). Touches `sy_orchestrator` + `fluxbee_sdk::managed_node`.
- **The bug (prod):** `IO.cloud@motherbee` was found DEAD (transient unit inactive) with the MB up for 19.8 days, and
  nothing brought it back: the managed runtimes run with `systemd-run --property Restart=always`, but if they exhaust the
  start-limit nobody recreates them — `reconcile_persisted_custom_nodes` ran ONLY at bootstrap, and the 5s watchdog
  only LOGGED them ("node disconnected") while it DOES restart SY.*/rt-gateway → edge 504 until the next boot.
- **The fix:** `run_managed_runtime_reconcile_loop` — its OWN 60s task (NOT the 5s watchdog's hot path: a
  slow systemctl never holds back the self-heal of SY.*) that re-runs the persisted reconcile; the reconcile now does
  `try_lock_node` (SO-04) per node — if an admin-op holds the lock, it skips and retries on the next cycle. It only
  revives `relaunch_on_boot=true` nodes. **Operational note:** `kill_node` without purge of a boot node now revives in
  ≤60s (consistent with SY.*; a durable take-down = purge). Also: deleted the dead mechanism
  `is_packaged_singleton`/`PACKAGED_SINGLETON_NODES` (empty list; the double-owner guard is held by `kind=="SY"`/RT.gateway).
- **Review:** adversarial, 3 lenses — the major finding (the inline reconcile blocked the watchdog) was fixed
  BEFORE the deploy (own task + try_lock).
- **Build:** fb-build (VM110), `build-deb.sh 0.1.30` → 234 MB. **Publish:** repo :8900.
- **Live verification:** boot-reconcile relaunched the 9 runtimes (`started=9 skipped=0 failed=0`); the periodic
  loop runs exactly every 60s (`reconcile completed started=0 skipped=9`); Cloud endpoint 200 post-boot.
- **Rollback:** snapshot `pre-liveness-fix-0-1-30` (VM100) or `apt install fluxbee=0.1.29`.

## 0.1.29 — io.cloud: Cloud's READ path (phase 2) — fast SHM reads + get_ilk_details relay

- **Date:** 2026-08-25 (ART) · **Previous version:** 0.1.28 · **Commit:** `a0bc25d` (branch `daily_onworking_coa`)
- **Scope:** **motherbee** (VM100). Touches `fluxbee_sdk::cloud` + the runtime node `IO.cloud` + the core node `SY.admin`.
- **What changed:** gives Fluxbee Cloud a way to **read** what it created (io.api pattern: existence/subset from the
  local SHM without a round-trip; full data by relay to the admin).
  - **SDK (single source):** `CLOUD_LOCAL_OPS += get_ilk/get_tenant/list_ilks` (SHM reads that io.cloud serves alone);
    `CLOUD_OP_ACTIONS += get_ilk_details → get_ilk` (relay). `CLOUD_EXPOSED_ACTIONS` gains `get_ilk` → the admin's
    `authorize_cloud_relay` + the Cloud catalog auto-allow/publish it (advertised==enforced). `cloud_action_catalog` documents the 4.
  - **io.cloud:** `handle_shm_read` reads the identity SHM via `fluxbee_sdk::identity` (`list_ilks_from_hive_id`/
    `tenant_exists_in_hive_id`, by `config.hive_id`) — the same readers as io.api, **without a round-trip**. Subset
    `{ilk_id, ilk_type, registration_status, tenant_id, display_name}`. `get_ilk_details` → the admin's `get_ilk` (identification PII + channels + tenant).
- **Build:** fb-build (VM110), `build-deb.sh 0.1.29` → 245 MB. **Publish:** `apt-repo-publish.sh` → repo :8900.
- **Live verification (E2E from ingress):** the **4 ops OK** — `get_ilk` `{exists,ilk:subset}`; `get_tenant`
  `{exists,ilk_count:4}`; `list_ilks` `{count:4, ilks:[…pepito…]}`; `get_ilk_details` full record
  (`identification{email,phone,company,attributes}` + `channels` + `tenant{pepito}`). SDK 5/0 · io.cloud 9/0 ·
  admin catalog test updated. **0 units failed**, io.cloud `NRestarts=0` (an initial transient 502 because of the ICH
  re-registering after the restart). **Contract for Cloud dev in `docs/io-cloud-api.md` §4.6–4.9.**
- **Note (owner-deferred):** tenant ownership is still MVP-trusted — a holder of the bearer can read any id
  it names (same posture as the writes).
- **Rollback:** VM100 snapshot `pre-cloud-readpath-0-1-29`, or `apt-get install -y --allow-downgrades fluxbee=0.1.28`.

---

## 0.1.28 — frontdesk: reconcile CONFIG_GET/CONFIG_SET with the autonomous model (Model D', like architect)

- **Date:** 2026-08-25 (ART) · **Previous version:** 0.1.27 · **Commit:** `1438737` (branch `daily_onworking_coa`)
- **Scope:** **motherbee** (VM100). Touches the core node `SY.frontdesk.gov` (`ai_node_runner`).
- **What changed:** a panel of 4 agents confirmed that architect AND the admin's executor are autonomous **and
  KEEP** a reconciled CONFIG_GET/CONFIG_SET — so conforming = **reconcile, not delete** the plane.
  - **`refresh_ai_gate()`**: the single resolve-token-and-set-gate seam (analogous to `refresh_architect_ai_runtime`),
    now used by `boot_self_configure`, `handle_vault_secret_changed` **and** CONFIG_SET.
  - **CONFIG_SET (Fork B, owner-confirmed):** it was a config injector; now the architect model — **rejects EVERY**
    config/secret/behavior field (`frontdesk_rejected_config_field`) and is a **trigger to re-resolve the vault
    token**; it persists nothing.
  - **CONFIG_GET reconciled:** `ok` now reflects the token gate (Configured), not the presence of config;
    `required_fields`/`optional_fields` → `[]`; adds `config.ai {default_provider, model}` (hive-wide); renames
    `secrets[]` → `resources[]` (+required) mirroring architect; autonomous notes.
  - Removed the 5 injection orphans (`ok_response`, `persist_dynamic_config`, `write_json_atomic`,
    `first_secret_bearing_config_field`, `parse_effective_config_doc`; their test repointed). 27/0 tests.
- **Build:** fb-build (VM110), `build-deb.sh 0.1.28` → 245 MB. **Publish:** `apt-repo-publish.sh` → repo :8900.
- **Live verification:** `0.1.28`; **autonomous boot still OK** (degraded → VAULT_SECRET_CHANGED → Configured);
  **deterministic handoff regression** → HTTP 200 `success:true complete`; **0 units failed**. (Note: the operator route
  `GET /nodes/.../config` gives `NODE_CONFIG_NOT_FOUND` because it reads a persisted config FILE that the autonomous node
  no longer has — same as architect; the live CONFIG_GET is served over the mesh channel, verified in code + tests.)
- **DEFERRED (catalogued cleanup pass, flagged by the panel):** the `--config`/`run_one_config` route (YAML,
  DEAD in prod — the systemd unit does not pass `--config`) + its helpers + the YAML input types + the pre-existing
  `with_jitter`/`parse`.
- **Rollback:** VM100 snapshot `pre-frontdesk-configplane-0-1-28`, or `apt-get install -y --allow-downgrades fluxbee=0.1.27`.

---

## 0.1.27 — frontdesk: AUTONOMOUS bootstrap (resolves the vault token at boot + acts on the broadcast)

- **Date:** 2026-08-25 (ART) · **Previous version:** 0.1.26 · **Commit:** `000de90` (branch `daily_onworking_coa`)
- **Scope:** **motherbee** (VM100). Touches the core node `SY.frontdesk.gov` (`ai_node_runner`).
- **What changed:** the frontdesk conforms to the canonical SY.* system node pattern (verified with a panel against
  `SY.architect` `build_architect_ai_runtime`/`refresh_architect_ai_runtime` and the `SY.admin` executor — same
  mechanism, same seam). It is an **autonomous** node: its AI runtime is **baked** (always ai_chat — prompt
  `frontdesk_default_instructions` + engine `load_hive_ai_engine` hive.yaml/fallback), and the **only external input
  is the vault token**.
  - **Boot:** builds the baked behavior, `boot_self_configure` resolves the token (`resolve_ai_api_key`, Model D' root)
    → `Configured` if it is there, otherwise `Unconfigured` (degraded — the deterministic handoff still works). Baked build
    fails (broken hive.yaml) → `FAILED_CONFIG`.
  - **Broadcast:** `handle_vault_secret_changed` was a no-op probe+log (THE bug — it never changed state); now it
    **acts** like `refresh_architect_ai_runtime` — re-resolves and sets `Configured`/`Unconfigured` live.
  - Reuses only existing seams (no new builder or vault path). 27/0 tests.
- **Build:** fb-build (VM110), `build-deb.sh 0.1.27` → 245 MB. **Publish:** `apt-repo-publish.sh` → repo :8900.
- **Live verification:** `0.1.27` installed; **the frontdesk moved to `Configured` from the vault token** at
  startup (degraded boot 00:52:19 → `VAULT_SECRET_CHANGED` op=put openai_api_key 00:52:20 → **Configured, LLM
  path live**) — without CONFIG_SET. **Deterministic handoff regression OK** (register_human from ingress → HTTP 200
  `success:true registration_status:complete`; an initial transient 502 because io.cloud was re-registering its ICH after
  the restart). frontdesk + io.cloud `active`, `NRestarts=0`, **0 units failed**.
- **DEFERRED (EDIT 3, owner-confirmed, to a catalogued cleanup pass):** remove the CONFIG_SET/spawn plane
  (`apply_config_set` + `load_persisted_dynamic_config` in BOTH boot routes + ~6 helpers) — a tangled cascade;
  under the "no borrar a ciegas" ("do not delete blindly") rule it is left for a dedicated pass. `apply_config_set` still works (nobody
  sends CONFIG_SET to the frontdesk in practice). Pre-existing warnings `with_jitter`/`parse` also go to that pass.
- **Rollback:** VM100 snapshot `pre-frontdesk-autonomous-0-1-27`, or `apt-get install -y --allow-downgrades fluxbee=0.1.26`.

---

## 0.1.26 — frontdesk: the deterministic handoff (JSON) runs without the Configured/LLM gate (register_human fix)

- **Date:** 2026-08-24 (ART) · **Previous version:** 0.1.25 · **Commit:** `cb2d192` (branch `daily_onworking_coa`)
- **Scope:** **motherbee** (VM100). Touches the core node `SY.frontdesk.gov` (`ai_node_runner`).
- **Root cause (found with 0.1.25's observability):** `register_human` never completed because the frontdesk
  **is UNCONFIGURED on every boot** (it was never seeded nor received CONFIG_SET) and `on_message` rejected
  **EVERY** `user` message with `node_not_configured` **before** looking at the payload → io.cloud saw it as
  `FRONTDESK_REJECTED` → the ilk stayed `temporary`. (Confirmed by the line `Cloud op completed error_code=FRONTDESK_REJECTED` + the frontdesk without handoff logs.)
- **What changed:** human sign-up has TWO methods, distinguished by the **method**, not by being human: **auto**
  (a `frontdesk_handoff` JSON arrives → deterministic, ILK_REGISTER, no LLM) and **conversational** (the human chats
  and the LLM gathers the data). The deterministic method is handled **before** the Configured gate → `register_human`
  registers even if the frontdesk has no LLM. The conversational/LLM path still requires Configured.
  `handle_frontdesk_handoff` is config-independent. New test `frontdesk_handoff_runs_deterministically_even_when_unconfigured`.
- **Build:** fb-build (VM110), `build-deb.sh 0.1.26` → 245 MB. **Publish:** `apt-repo-publish.sh` → repo :8900.
- **Live verification:** `fluxbee 0.1.26` installed; **frontdesk restarted (18:40) + `active`**, io.cloud `active`
  `NRestarts=0`, **0 units `failed`**. Pre-deploy: sy-frontdesk-gov 27/0 tests green. **Pending:** E2E of
  register_human from the screen (it should register now → ilk `complete`).
- **Topic 2 (separate):** the openai secret was NOT lost; the frontdesk is UNCONFIGURED only because it was never
  configured (peer AI.chat has config v2). The conversational/LLM path needs the frontdesk configured — a separate matter.
- **Rollback:** VM100 snapshot `pre-frontdesk-handoff-0-1-26`, or `apt-get install -y --allow-downgrades fluxbee=0.1.25`.

---

## 0.1.25 — observability: outcome of every Cloud op + the frontdesk's verdict (phase 1 of the tenant/ILK consolidation)

- **Date:** 2026-08-24 (ART) · **Previous version:** 0.1.24 · **Commit:** `69b1c46` (branch `daily_onworking_coa`)
- **Scope:** **motherbee** (VM100). Touches the runtime node `IO.cloud` + the core node `SY.frontdesk.gov` (`ai_node_runner`). **Logging only, zero behavior change.**
- **What changed (operational impact):** make the round-trip visible to diagnose why a `register_human` does not complete (today the frontdesk processes+answers but logs nothing at INFO → the verdict is invisible).
  - **io.cloud:** the missing **egress/outcome** line — every Cloud op logs `{status, error_code, registration_status, ilk_id, tenant_id, elapsed_ms}` at INFO, with the **same `trace_id`** as the ingress → the full round-trip edge→io.cloud→admin/identity/frontdesk becomes greppable by `trace_id`. (Detail: inside the `tracing::*` macros a bare `Value` resolves to `tracing::Value`, so the serde reads use closures.)
  - **frontdesk (Gov):** promote to INFO/WARN the **handoff decision** at each exit: parsed-as-handoff vs fell-to-conversational (**WARN** when a handoff-shaped payload does NOT parse — the silent failure we are hunting), unsupported operation, incomplete→needs_input (ilk NOT registered), REGISTERED (complete), or register FAILED.
- **Build:** fb-build (VM110), `build-deb.sh 0.1.25` → 245 MB. **Publish:** `apt-repo-publish.sh` → repo :8900.
- **Live verification:** `fluxbee 0.1.25` installed; **io.cloud + sy-frontdesk-gov + sy-admin + sy-identity `active`**, io.cloud `NRestarts=0`, **0 units `failed`**. Pre-deploy: io-cloud 8/0 + sy-frontdesk-gov 26/0 tests green.
- **Next:** reproduce `register_human` from the Cloud screen → the new logs show LIVE why it does not complete (handoff parsing or missing fields) → fix at the source. Then, phase 2 = reads (SHM E/!E + `get_ilk_details` relay).
- **Rollback:** VM100 snapshot `pre-observability-0-1-25`, or `apt-get install -y --allow-downgrades fluxbee=0.1.24`.

---

## 0.1.24 — security: reserve the vault's infra namespaces against Cloud's `put_token` relay

- **Date:** 2026-08-23 (ART) · **Previous version:** 0.1.23 · **Commit:** `35349ef` (branch `daily_onworking_coa`)
- **Scope:** **motherbee** (VM100). Touches `fluxbee_sdk::vault` + the core node `SY.admin` (systemd) + the runtime node `IO.cloud`.
- **What changed (operational impact):** closes the **MEDIUM** from the audit of io.cloud's external surface.
  `put_token`→`vault_put` had no key namespace guard: a semi-trusted (or compromised) Cloud relay
  could **overwrite any key** in the vault by charset — including `edge_channel_secret:<ich>` (the bearer
  that protects an externalized endpoint, its own included), `edge_tls`, or `ssh:<hive_id>` (the spoke's
  recovery key). That is a **DoS/takeover** surface, not "storing a provider token".
  - Single-source + defense-in-depth fix: `fluxbee_sdk::vault::CLOUD_RESERVED_VAULT_KEY_PREFIXES`
    (`edge_channel_secret:`, `edge_tls`, `ssh:`) + `is_cloud_reserved_vault_key`. The peer-auth keys
    (mesh-HMAC / WAN-mTLS) live in the **filesystem**, not in the vault, so they were already out of reach.
  - **Authoritative server-side** enforcement in `SY.admin::enforce_cloud_relay_content` (only `IO.cloud@hive` origin,
    right after `authorize_cloud_relay`, no bypass) + mirror in `io.cloud::translate_cloud_op` (clean early
    error). Only the Cloud relay origin is bound; the internal SY.* nodes keep writing those keys as usual.
- **Build:** fb-build (VM110), `build-deb.sh 0.1.24` → 245 MB. **Publish:** `apt-repo-publish.sh` → repo :8900.
- **Live verification:** `fluxbee 0.1.24` installed; **io.cloud + sy-admin + sy-identity + sy-vault `active`**,
  io.cloud `NRestarts=0`, **0 units `failed`**. Pre-deploy: tests green in all 3 layers (SDK vault, io.cloud
  translate, admin enforce) + wiring verification (enforce always runs after authorize, no bypass).
- **Pending (not from this deploy):** diagnosing the `create_tenant` error from Cloud (to be looked at **tomorrow with
  the dev** — the sign-up works on the backend side; the error is in the cross-hive edge↔io.cloud response round-trip).
- **Rollback:** VM100 snapshot `pre-vault-guard-0-1-24`, or `apt-get install -y --allow-downgrades fluxbee=0.1.23`.

---

## 0.1.23 — io.cloud: first-class Cloud actions framework (relay + local) + `register_human` with the tenant at the root

- **Date:** 2026-08-21 (ART) · **Previous version:** 0.1.22 · **Commit:** `4abad1b` (branch `daily_onworking_coa`)
- **Scope:** **motherbee** (VM100). Touches `fluxbee_sdk::cloud` (the shared Cloud vocabulary) + the runtime node `IO.cloud`.
- **What changed (operational impact):**
  - `register_human` stops being an ad-hoc branch (`op == "register_human"`) and becomes a **first-class Cloud
    action**, dispatched by the **declared set** in the SDK (`CLOUD_LOCAL_OPS`), not by a magic string.
    Two categories: **relay** (the usual 3 → `SY.admin`) and **local** (`register_human`, `list_cloud_actions`
    → io.cloud resolves them, they **never** touch the admin), disjoint by design (a test pins it — a local op cannot
    leak into the `authorize_cloud_relay` gate).
  - **New action `list_cloud_actions`** (local): returns the action catalog (relay + local) with help,
    so that Fluxbee Cloud **discovers the surface** without depending on the doc. Closes the "no discovery API".
  - **`register_human` envelope aligned:** the `tenant_id` now goes at the **root** of the envelope (like
    put_token/provision_node), no longer in `params`; io.cloud injects it into the `frontdesk_handoff` for the frontdesk.
    It is **breaking** vs 0.1.22, but Cloud has nothing firm built yet and adapts.
- **Build:** fb-build (VM110), `build-deb.sh 0.1.23` → 245 MB. **Publish:** `apt-repo-publish.sh` → repo :8900.
- **Live verification:** `fluxbee 0.1.23` installed; **io.cloud `active/running`, `NRestarts=0`, `ExecMainStatus=0`**
  (connected to the router, own ilk, ICH `ich:14b66389…` enabled — no FAILED_CONFIG); `sy-admin` +
  `sy-orchestrator` + `sy-frontdesk-gov` + the 13 `sy-*` + `rt-gateway` `active/running`; the 9 `fluxbee-node-*`
  `active/running`; **0 units `failed`**. Pre-deploy: SDK cloud tests + io workspace green; adversarial review
  (2 lenses + verify) → **0 confirmed defects** (+ 1 catalog drift hardening applied).
- **Pending:** **functional E2E** of `register_human` from Fluxbee Cloud dev (tomorrow) — not runnable live
  from here (no bearer). Final contract for Cloud in `docs/io-cloud-api.md` §4.4 (`register_human`) / §4.5
  (`list_cloud_actions`).
- **Rollback:** VM100 snapshot `pre-cloud-actions-0-1-23`, or `apt-get install -y --allow-downgrades fluxbee=0.1.22`.

---

## 0.1.22 — frontdesk: fix for the conversational bug + extension of the human ilk's data

- **Date:** 2026-08-20 (ART) · **Previous version:** 0.1.21 · **Commit:** `15fc77f` (branch `daily_onworking_coa`)
- **Scope:** **motherbee** (VM100). Touches the core node `sy-frontdesk-gov` (systemd) + `io_common` (comment).
- **What changed (operational impact):**
  - **BUG fixed:** the frontdesk's conversational path (reachable — the 0.1.20 force rule sends the
    plain message of a first-contact human to the frontdesk) reported `REGISTERED`/`complete`
    **without having registered** when the LLM's turn did not write `thread_state` (a chat turn, or
    register-and-delete, ambiguous). Now: `None` → `needs_input`/`IN_CONVERSATION` (no false REGISTERED),
    and the prompt persists `status=completed` on success (instead of deleting) to disambiguate. The
    deterministic path (io.cloud `register_human`) **is not touched** (it returns the direct registration result).
  - **Human ilk schema extended (additive, ZERO change in identity — `identification` is free JSONB
    stored verbatim):** `company_name` (typed) + `attributes` (free) flow end-to-end to
    `ILK_REGISTER` through the shared tool → it serves both paths. `handle_frontdesk_handoff` used to
    **drop** `company_name`; now it forwards it + merges multi-turn `attributes` (symmetric with company_name).
- **Build:** fb-build (VM110), `build-deb.sh 0.1.22` → 245 MB, 118 entries.
- **Publish:** `apt-repo-publish.sh` → repo :8900 (22 versions).
- **Live verification:** `fluxbee 0.1.22` installed; **`sy-frontdesk-gov` restarted + `running`**
  (02:31 UTC, with the fix+schema); rt-gateway + the 13 `sy-*` `active`; io.cloud `active`; **0 `failed` nodes**.
  Pre-deploy: `sy-frontdesk-gov` tests green (26/0, including the test that encoded the bug, corrected) +
  adversarial review (clean bug-fix; 1 LOW about multi-turn `attributes` symmetry, fixed).
- **Rollback:** VM100 snapshot `pre-frontdesk-0-1-22`, or `apt-get install -y fluxbee=0.1.21`.
- **Pending / known:** the conversational path depends on the LLM following the prompt (same
  reliability as the whole flow); a free `attributes` without a size bound could put large blobs
  into the JSONB (size validation = future improvement if needed). Closes the two follow-ups from 0.1.21.

## 0.1.21 — io.cloud `register_human`: automatic registration of humans, Cloud→frontdesk

- **Date:** 2026-08-20 (ART) · **Previous version:** 0.1.20 · **Commit:** `2f60403` (branch `daily_onworking_coa`)
- **Scope:** **motherbee** (VM100). io.cloud is a motherbee-only managed runtime; the spokes do not run it.
- **What changed (operational impact):**
  - New inbound op `register_human` in io.cloud (it is NOT a relay to SY.admin): Fluxbee Cloud sends the human's
    data as `frontdesk_handoff` JSON; io.cloud **provisions** a temporary human ilk (same
    `strict_provision_ilk` as io.api) and **Unicasts** the handoff **verbatim** to the configured frontdesk
    (`government.identity_frontdesk`). The frontdesk (deterministic path) registers (temporary→complete) and
    answers; io.cloud **relays the structured verdict** to Cloud, stamped with the `ilk_id` it minted.
  - **Unicast, not the router's force rule**: an explicit handoff reaches the frontdesk with ANY state
    of the ilk, so a re-registration of an already `complete` human still lands (`ILK_REGISTER` idempotent).
    io.cloud does not choose the target (it uses the frontdesk from the config); the 0.1.20 force stays as a containment net for
    implicit senders (io.slack/io.wapp).
  - Strict gate (type + schema_version + operation + canonical tenant `tnt:<uuid>` + real email) and
    `response_envelope` (so that the frontdesk emits the structured verdict, not plain text).
  - De-diverge: `frontdesk_response_contract` shared in io_common; io.api de-diverged.
- **Build:** fb-build (VM110), `build-deb.sh 0.1.21` → 245 MB, 118 entries.
- **Publish:** `apt-repo-publish.sh` → repo :8900 (21 versions indexed).
- **Live verification:** `fluxbee 0.1.21` installed; runtime **io.cloud moved 0.1.20→0.1.21 + restarted
  + healthy** (connected to the router as `IO.cloud@motherbee`, self-ilk, ICH enabled); rt-gateway routing;
  13 `sy-*` + rt-gateway `active`; **0 `failed` nodes**. Pre-deploy: io workspace green (rust 1.92) +
  **double adversarial review** (10 findings in the 1st pass, all fixed at the source; clean re-review).
- **Rollback:** VM100 snapshot `pre-register-human-0-1-21`, or `apt-get install -y fluxbee=0.1.20`.
- **Pending / known:** (a) **functional E2E test** of `register_human` (Cloud really calling it) —
  the binary runs healthy; the trigger from Fluxbee Cloud is missing. (b) 🔖 bug in the frontdesk's conversational
  path (it reports REGISTERED without registering). (c) 🔖 `company_name`/`attributes` that the deterministic path drops
  today (extension of the human ilk's schema). (b)+(c) are the next step.

## 0.1.20 — router: routing to the frontdesk as an OPA policy (no Rust fallback)

- **Date:** 2026-08-20 (ART) · **Previous version:** 0.1.19 · **Commit:** `1297ba7` (branch `daily_onworking_coa`)
- **Scope:** **motherbee** (VM100) only. The spokes (worker1/ingress/egress) stay on
  **0.1.19** — the `.deb` only updates the motherbee and the core-update to spokes is optional (same authority
  wasm ⇒ identical decisions; the routing to the frontdesk happens on the motherbee, where identity lives).
- **What changed (operational impact):**
  - The "unidentified sender → frontdesk" routing stopped being a hardcoded `if` in the router
    (`apply_identity_pre_resolve`) and became a **visible** rule in `policy/system.rego`
    (new entrypoint `fluxbee/system/frontdesk_route`). Now **both** the `temporary` ilks **and** the
    messages **without an ilk** fall to the frontdesk (before, the no-ilk case was lost in `OpaError::NotLoaded`).
  - The Rust `authority()` fallback was **removed** (it duplicated the SYSTEM authority policy):
    **single source = the rego**, and the router **fails closed at startup** if a baked `.wasm` does not
    load (`ensure_system_policy_loaded` → `RouterError::Startup`).
  - The orchestrator's `SO-05` re-check now uses `authorize_system` (same policy, not a Rust twin).
- **Build:** fb-build (VM110), `packaging/build-deb.sh 0.1.20` → `fluxbee_0.1.20_amd64.deb`, 245 MB,
  118 entries; the `.wasm` files go **baked inside `rt-gateway`** (`include_bytes!`), not as files.
- **Publish:** `scripts/apt-repo-publish.sh --deb …0.1.20….deb` → `/var/lib/fluxbee-apt` served at
  `10.10.10.50:8900` (with `-m`, keeps versions for rollback).
- **Live verification (post-`apt install`):**
  - `rt-gateway.service` `active (running)` — **started fail-closed OK** (`ensure_system_policy_loaded`
    passed: both baked wasm files loaded) and **routes real traffic** (ADMIN_COMMAND / INVENTORY / VAULT_GET).
  - 13 `sy-*` + `rt-gateway` `running`; **0 `failed` nodes**.
  - Router `/status` **without a user-OPA catchall** ⇒ None→frontdesk is a strict improvement (it does not redirect existing traffic).
  - Pre-deploy: lib+bins tests green (rust **1.92.0**) + **adversarial review** (4 lenses + verification): **0 confirmed defects**.
- **Rollback:** VM100 snapshot `pre-router-0-1-20`, or `apt-get install -y fluxbee=0.1.19`.
- **Pending / known:** the frontdesk still **cannot MINT** an ilk for a fully
  ilk-less sender (`ILK_PROVISION` is IO-only; `ILK_REGISTER` only COMPLETES an existing temporary) — the
  ilk-less sender reaches the frontdesk but is not onboarded yet. Separate fast-follow.

---

<!-- TEMPLATE for the next entry (copy above this line, most recent first):

## 0.1.N — <short title of the change>

- **Date:** YYYY-MM-DD (ART) · **Previous version:** 0.1.N-1 · **Commit:** `<sha>` (branch `<branch>`)
- **Scope:** motherbee | + spokes (worker1/ingress/egress)
- **What changed (operational impact):** <1-3 bullets, in terms of what the system does differently>
- **Build:** fb-build (VM110), `build-deb.sh 0.1.N` → size / entries / preflight OK
- **Publish:** `apt-repo-publish.sh` → repo :8900
- **Live verification:** <services `running`, 0 `failed`, functional check specific to the change>
- **Rollback:** snapshot `pre-<something>` · `apt install fluxbee=0.1.N-1`
- **Pending / known:** <what is left>

-->
