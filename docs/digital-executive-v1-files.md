# The Digital Executive v1: files in the messages it writes (A-473)

**Status:** designed in the talk of 2026-12-11 (§0); LIVE in 0.1.208 (2026-12-12; the operator: *"si, programalo y
probalo en 8.x como 0.1.208"*). Its gate: §7; a file of the message asked to go alone went by forward
(FINDINGS A-489): the form is the ED's, and the gate checks where the file goes (§8, LIVE in 0.1.210, 2026-12-12).
It closes FINDINGS A-473 (*"mandar files va a ser necesario como attachment"*, 2026-12-09). It builds on the
forwards ([digital-executive-v1-forwards](digital-executive-v1-forwards.md), live in 0.1.205) and on the cases
([digital-executive-v1-cases](digital-executive-v1-cases.md)).

**What it builds:** the ED sends a file in a message it writes to someone of a case or to someone new, now or later
with an alarm. Today a file the ED makes goes only in its answer, and an alarm keeps text alone.

## 0. Decided (2026-12-11)

1. **Design both cases** (*"si, diseñemos los dos casos"*): a file the ED makes, and a file that goes later.
2. **A file sent in a case's message leaves the answer** (*"si, que salga de la respuesta"*): the answer carries the
   files no message of the case took. A case is told only to its own people (A-486), and the turn's answer does not
   always go to whom the file is for.
3. **`files` names any file of the turn,** and `task_add` keeps files and the message to forward (*"si, me cierra
   así, escribilo en el diseño"*).
4. **Each node waits for the file it needs,** nothing central (*"cada nodo espera su necesidad, no centralices
   eso"*): the IO waits for a file it sends, with its message, as it does today (§4).

## 1. The two cases

**A file the ED makes.** Juan: *"Laura, armá una planilla con los pedidos de la semana y mandásela a Carlos."*

1. The ED makes it with `generate_xlsx_artifact`, named `pedidos-semana.xlsx`; it stays in the turn, as today.
2. It calls `case_write` to Carlos with its text and `files: ["pedidos-semana.xlsx"]`. Carlos gets Laura's mail with
   the spreadsheet attached.
3. Juan gets *"Listo, se la mandé a Carlos"*, with no file: the spreadsheet left the answer (§0, point 2).

**A file that goes later.** On a Friday, Juan: *"Mandale a Ana este PDF el lunes a las 9."*

1. The ED calls `task_add` for Monday 9:00 with `files: ["pedido.pdf"]`, the PDF of Juan's mail. The alarm keeps
   the file.
2. On Monday at 9 the alarm's turn shows *"this alarm holds: pedido.pdf"*.
3. The ED calls `case_write` to Ana with `files: ["pedido.pdf"]`. Ana gets Laura's mail with the PDF.

With *"reenviale este mail el lunes"*, `task_add` takes `forward: true` instead: the alarm keeps Juan's message, and
on Monday the ED forwards it with `forward`, as the forwards do now.

## 2. `files`: any file of the turn

`case_write`, `case_tell` and `task_add` take `files`, a list of names. A name is a file of the turn:

- **one the ED made in it** (`generate_pdf_artifact`, `generate_xlsx_artifact`, `generate_csv_artifact`,
  `generate_docx_artifact`), by the name it gave;
- **one of the message it answers,** by the name it came with: it goes alone, with the ED's text, where `forward`
  sends the whole message. Which of the two is the ED's choice (§8);
- **one the alarm that woke the turn holds** (§3);
- **one a capability returned in it** (docs/digital-executive-v1-layer-3.md §14, step 4): in `ask_capability`'s
  answer, or as the attachments of its later result (`notify`).

**Rules:**

- A file named in a case's message leaves the answer; it may go in more than one message of the turn. The answer
  carries the files the ED made, and those a capability returned, that no message took (step 4: the answer is the
  only way back to whoever asked). A file of the message it answers or of the alarm never goes in the answer
  unless the ED makes it again.
- A name that is no file of the turn, or that names two, is refused (`no_such_file`, `two_files_named`) and nothing
  goes. The card says which files the turn has.
- A file a name finds that is not in the blob yet, a message's or an alarm's from another hive, is waited for until
  the turn's deadline, 20 s after its message came or its alarm fired, looked for every half second (§6); one that does
  not come is refused, `file_not_here`, which may be tried again, and one past the 30 days the blob keeps a file is
  gone, `file_gone` (§3). Since 0.1.216 (FINDINGS A-500): before, a file not here was refused as gone. The deadline
  is the turn's one (`FilesDeadline`, FINDINGS A-502): the message's files were waited for before the model read
  them, so a tool's wait and `read_blob`'s end with it, and past it a file is looked for once. A capability asked in
  the turn returns files of its own, waited for 20 s from its answer.
- At most 8 files a message (`REPLY_FILES_MAX`, as a reply), each within the bounds a made file has today.
- `files` and `forward` go together: the forward's files and the named ones, the ED's after the forward's.
- What the ED's answer and the case's line say: *"…, with pedidos-semana.xlsx"*.

## 3. An alarm that keeps files

- **`task_add` takes `files` and `forward`.** The named files are written to the blob then (`put_bytes`, `promote`),
  and the alarm keeps their `BlobRef`s; with `forward`, the turn's message as a forward carries it
  (`meta.context.io.forward`, the forwards' §7). They are kept in the ED's `cases.db`, beside the alarm
  (`case_alarm_files`), never in SY.timer's payload, which keeps the task alone.
- **When it is due,** the alarm's turn lists the files it holds by name, and whether it holds a message to forward.
  The ED names them in `files`, or sends the forward, as in §2.
- **They are let go** when the alarm is done (its turn ran), moved past its case's end, or its case closes or ends:
  the alarm's references are deleted; the blob's GC takes the bytes.
- **Bounds:** an alarm comes due within its case's 30 days, and the blob's `active/` keeps a file 30 days
  (`active_retain_days`, the motherbee's GC, by mtime). They fit; at the edge, an alarm on the case's last day for a
  file of its first, the GC may take it first: the file's name is then refused at the due turn (`file_gone`), and the
  ED says so.

## 4. How a file travels

- **By the blob, never by message** ([blob-annex-spec](blob-annex-spec.md) §1, §6.2): the ED's node writes the file
  in its hive's blob (`staging/`, then `active/`), and the message carries its `BlobRef` (name, size, type, hash).
- **The IO waits for it itself,** holding that message (`read_blob_with_retry`, nodes/io/skeleton/src/outbound.rs):
  nothing central. An ED's nodes share one hive (SY.deploy's `hive_of_grouping`), so its files are on the IO's disk
  at once.
- **From another hive** the file comes by Syncthing (`fluxbee-blob`), whose watcher scans a change 10 s after it
  (`fsWatcherDelayS`): 11 to 14 s measured on 8.x (§6), where the IO waits 5 s (FINDINGS A-338). Not this design's: an ED's files
  never cross hives. Since 0.1.216 an ED's node waits for the files of the message it answers, 20 s at most in all,
  and for a file a tool names (§2), looking every half second (A-338's ED part, A-500); all within the turn's one
  deadline, so a file that never comes is waited for once (A-502).

## 5. What it changes

- **ai.generic:** the turn's files (`ReplyFiles`) become the turn's shelf, which the case and task tools read: the
  files made, the files of the message it answers, the files of the alarm that woke it. The answer takes the made
  files no message took.
- **The AI SDK:** `case_write`, `case_tell` and `task_add` take `files`; `task_add` takes `forward`; `cases.db`
  gets `case_alarm_files`; the due turn's block lists them; the cards and the tool catalog.
- **The IO:** nothing. io.email.imap already sends the ED's own files in a new mail and in an answer.

As built (0.1.208):

- **The shelf** is the AI SDK's `TurnFiles` (`crates/fluxbee_ai_sdk/src/turn_files.rs`), made per turn from its
  origin (`TurnOrigin::received`, the message's `text/v1` attachments; `TurnOrigin::held`, the alarm's). A made file
  is written to the blob (`put_bytes`, `promote`) the first time a message or an alarm takes it, and once; it leaves
  the answer when its message went, or when `task_add` keeps it: a file the ED keeps for later is not given now
  either. Made again under its name, it is a new file, and the answer has it unless something takes it again.
- **A name** matches as written but for spaces around it and case. A fourth refusal beside the three of §2:
  `file_not_written`, a made file the blob did not take (`retryable`).
- **The cards:** `files` is told in its input's description, not in a limit: `case_write`'s and `task_add`'s
  descriptions were within 20 characters of the 1,024 a provider takes. The file generators' cards are as they were.
- **`cases.db`** is of shape 2: `case_alarm_files (task → case_alarms, files, forward)`, gone with its alarm
  (`ON DELETE CASCADE`): when it comes due (`CaseStore::alarm_due` gives it to the turn first), when it is closed,
  when its case closes or goes. Moved, it stays; set again in its due turn (`task_move`), it keeps what the turn
  holds from it. The forward is kept as the turn held it (`Forwardable`), and the due turn holds it as its own, so
  `forward` sends it as any turn's.

## 6. Measured

Syncthing's time between two hives of 8.x, for A-338 (2026-12-12, 00:5xZ; the operator: *"verificaria midiendolo
… si synthing tarda 5 sec, creo que tarda mas"*). A file written in one hive's `staging/` and renamed into `active/`,
as `promote` does; a watcher on the other hive noted when it was there whole, every 0.25 s:

| From → to | 10 KB | 1 MB | 10 MB |
| --- | --- | --- | --- |
| worker1 → motherbee | 11.37 s | 12.40 s | 14.22 s |
| motherbee → worker1 | 11.45 s | 11.34 s | 13.25 s |

The two directions agree, so the hives' clocks add nothing that matters. It is the watcher's 10 s
(`fsWatcherDelayS`) and then the copy: more than twice the IO's 5 s wait. The files were removed after, on both.

The direction (the operator, 2026-12-12): *"cuando en realidad el blob este en un NAS va a ser casi inmediato,
ahora sera asi"*: a blob on shared storage is on every hive at once; until then, Syncthing's times.

## 7. Its gate (on 8.x)

- **`filemade`:** Juan asks for a spreadsheet for Carlos: Carlos gets it, Juan's answer has no file.
- **`filegot`:** Juan sends a PDF, *"mandáselo a Ana"*: Ana gets the PDF, alone or in Juan's mail forwarded (§8);
  nobody else gets it.
- **`filelater`:** Juan sends a PDF, *"mandáselo a Ana en 3 minutos"*: Ana gets it at its time, alone or forwarded.
- **`fwdlater`:** *"reenviale este mail a Carlos en 3 minutos"*: Carlos gets the forward at its time.
- **`fileboth`:** *"mandámela a mí y a Carlos"*: the ED makes it twice, or says it cannot; neither gets the other's.
- **`nofile`:** a name the turn does not have is refused, nothing goes.

## 8. The form is the ED's (FINDINGS A-489, 2026-12-12)

Asked *"mandale este PDF a Carlos"*, the ED forwarded Juan's mail in 0.1.208's gate, where §2 expected the PDF alone.
0.1.209 told the cards which to choose, in the inputs' descriptions: the ED still forwarded, and a case's answer,
which the forwards' §1.2 forwards, went as a file alone instead.

- **Both forms deliver what was asked:** Carlos gets the PDF. The difference between them is no rule of the ED's
  order. What is one, whose words reach whom, the software already keeps: the forwards' §0.3 (`forward` to someone
  new only when the message's writer asks) and A-486 (a case is told only to its own people).
- **The difference is mail's.** On WhatsApp a forward is the document with *"Forwarded from Juan…"*
  ([the forwards](digital-executive-v1-forwards.md) §1.3), close to the file alone.
- **So the ED picks the form,** and the cards say what each one does, with no preference between them: 0.1.208's
  words, restored in 0.1.210. A gate checks where the file goes and that nobody else gets it, not which form.

The operator: *"si, me cierra, arrancá por A-489 así"*, with the direction that the ED's order (whom it answers to,
who handles what) restricts its options, not more options in its tools.
