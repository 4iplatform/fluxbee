# The Digital Executive v1: forwards

> **Replaced in part (the operator's decisions of 2026-12-19; not built yet):** §7's shape of a forward (the
> turn's `channel`, `entrypoint` and `sender`, with the writer's address). A forward carries the ICH the
> message came by, its id, and its writer's ILK and name. See [the ICH and a person's
> identifiers](ich-and-identifiers-v1.md) §7.2 and §10.

**Status:** the four points were decided in the talk of 2026-12-11 (§0), built the same day and **live in
0.1.205** (2026-12-11; the operator: *"si, arrancá así con A-483 y A-487 en la misma versión"*); what reading
the code settled is in §7. Its gate on 8.x passed but for one forward's subject (FINDINGS A-488), fixed and
live in 0.1.206. It is stage 3 of the mail threads
([io-email-threads-v1](io/io-email-threads-v1.md) §5, §8 point 6). It is not a mail feature alone: it works
the same for every channel.

**What it builds:** the ED forwards the message it is answering. A forward carries that message as it came:
its words, who wrote it, when, and its files.

**It sends it two ways:**
- to someone new, in a new conversation (`case_write`);
- to someone of a case, in the conversation the case has with them (`case_tell`).

It works across channels too: a mail can be forwarded to someone the ED speaks with on another channel.

**What it leaves working:** the cases, their routes and the tasks; the reply kinds and their params; the
index of the mail threads; identity, the router and SY.admin. Fluxbee Cloud's API does not change.

---

## 0. Decided (the operator, 2026-12-11)

1. **Which message:** the one of the turn, alone.
   - The operator: *"si, vamos con (a), solo el mail del turno, sino tendriamos que usar casilla de correos de
     gmail para eso, seguramente el MCP tiene esas capacidades, me parece bien para dejarlo hasta aca con esto
     de reenviar"*.
   - An older mail would need the ED to search its mailbox. That waits for the way into Gmail (Google's MCP
     servers, [the mail threads](io/io-email-threads-v1.md) §8).
2. **Where it goes:** an option `forward` of `case_write` and `case_tell`, not a tool of its own.
   - The operator: *"si, va así, como opción forward de case_write y case_tell"*.
   - **To someone new** (`case_write`): a new conversation, with `Fwd: ` and the forwarded message's subject.
   - **To someone the case has** (`case_tell`): in their conversation, as `case_tell` writes today. One matter
     keeps one thread ([the cases](digital-executive-v1-cases.md) §0, A-485).
3. **Who may ask:** the operator: *"si, va así, solo que tiene que valer igual para mensajes.."*.
   - **The message's writer asks:** `case_write` forwards it to whomever `case_write` takes today: a
     registered name, or an address written in the message.
   - **The ED, on its own:** only to the people of the case, with `case_tell`. A case is told only to its own
     people ([the cases](digital-executive-v1-cases.md) §0, A-486).
   - **Never forwarded:** a bounce, a machine's message (an out-of-office answer, a `no-reply` sender), or a
     notice of the skeleton's. None of them is anyone's own words, and none takes an answer today.
4. **Across channels:** the operator: *"si, va (ii), entre canales también, si.. va a ser lo mas normal"*.
   - The skeleton carries the turn's message as the ED got it to the IO that sends: who wrote it, when, on which
     channel, its text and its files. The files are blobs already, since that is how they reached the ED.
   - Each IO makes a forward of its channel's kind.
   - A mail forwarded by the same mailbox takes the original from the mailbox: the text the ED got may lack the
     quoted history its memory holds ([the mail threads](io/io-email-threads-v1.md) §3.3).

## 1. What it looks like

### 1.1 The writer asks

Juan writes to Laura, with a PDF: *"Laura, reenviale este mail a Carlos, que lo necesita para el viernes"*.

- Laura calls `case_write {to: "Carlos Medina", text: "Carlos, te reenvío lo que mandó Juan…", forward: true}`.
- Carlos gets a new mail from Laura. Its subject is `Fwd: ` and Juan's subject, and its body has:
  - her lines;
  - the block of the forwarded message: `From`, `Date`, `Subject`, `To` and `Cc`;
  - Juan's mail whole, never cut;
  - Juan's PDF attached.
- Laura answers Juan in his thread, as she does today, and the case holds both conversations.

### 1.2 Within a case

Laura asked Carlos for the signed delivery note, for Juan (the case of §1.1 of
[the cases](digital-executive-v1-cases.md)). Carlos answers with the PDF.

- Laura calls `case_tell {whom: "Juan", text: "Juan, Carlos mandó el remito firmado.", forward: true}`.
- Juan gets it in his thread: `Re: ` and his subject, her lines, Carlos's mail below and the PDF.
- Today Juan gets only her words, and the PDF stays in Laura's mailbox.

### 1.3 Across channels

The case has Carlos on WhatsApp, and Juan asks by mail to forward his mail to Carlos.

- Laura calls `case_tell {whom: "Carlos", …, forward: true}`.
- WhatsApp's IO gets Juan's mail as Laura got it: who wrote it, when, its text and its PDF.
- It sends Carlos a message of its channel's kind: *"Forwarded from Juan Perez (email), Thu 11/12 10:30:"*,
  the text, and the PDF as a document.
- **Not proven yet:** WhatsApp's and Slack's IOs are not written on the skeleton yet. Each brings its own forward
  when it ships, and until then this is proven by tests alone.

## 2. The ED's side (AI SDK)

- **The option:** `forward: true` on `case_write` and `case_tell`. Everything else of each tool stays: its
  `to` or `whom`, its `case`, its checks and its outcomes.
- **Its card:**
  - *Forward the message you are answering, with its files: the person it goes to gets it whole, below your
    text.*
  - *With case_write, forward only when the message's writer asks you to. With case_tell, it goes to someone of
    the case.*
- **Refused by the code** (`not_forwardable`, nothing sent):
  - a turn with no message to forward: a task's due turn, a capability's result, a turn with no conversation;
  - a bounce, a notice of the skeleton's, a machine's message: the turn carries a notice, or no way to answer
    it.
- **What travels with the ED's message:**
  - its payload has the ED's text, and the turn's files, the same blobs the ED got;
  - its context has `forward`: who wrote the message (their label and address), when, the channel and IO node
    it came by, its id there, and its text as the ED got it (by blob when long, as a turn's text is).
- **The case's log:** the software's line, *"Forwarded Juan Perez's message to Carlos Medina"*, beside
  *"Wrote to …"*.
- **The tools get the turn's message:** today they get its conversation. They also need its text, files,
  writer and time.

## 3. The skeleton

- **What an IO is given to send** gains an optional forward: who wrote the message, when, the channel and node
  it came by, its id, its text and its files, read from their blobs as a send's own files are.
- **The IO makes it:** each IO turns it into its channel's forward. The skeleton names when the forward is of the
  same node, so an IO can take the original from its own source.
- **An IO that has no forward of its own** gets the skeleton's plain one: a line *"Forwarded from <writer>
  (<channel>), <date>:"*, the text, and the files beside the ED's.
- **Outcomes:** as a send's today: sent, refused with its reason, or may have gone. A forward that cannot be
  made is refused, and nothing goes (`not_forwardable`, with why).
- **Where it is written:** a section of [the skeleton's stage 2](io/io-skeleton-v1-stage-2.md). A gap of the
  skeleton is redefined in the skeleton, never patched in an IO (the operator, 2026-12-06).

## 4. io.email.imap

- **The mail:**
  - **Subject:** with `case_write`, a new conversation: always `Fwd: ` and the forwarded message's subject;
    a `Subject:` line at the head of the ED's text is left out (A-488, the operator: *"si, que el IO ponga
    siempre Fwd: y el asunto"*). A message with no subject of its own (another channel's) takes the ED's
    line, or its first line, after the `Fwd: `. With `case_tell`, a mail of the conversation: `Re: ` and its
    subject ([the mail threads](io/io-email-threads-v1.md) §4.3).
  - **Body:** the ED's text, then the block *"---------- Forwarded message ---------"*: `From`, `Date`,
    `Subject`, `To` and `Cc` as the message had them. Then the forwarded body whole, never cut.
  - **Files:** the forwarded message's files and the ED's own, together.
- **A mail of the same mailbox:**
  - The original is read from INBOX by its `Message-ID`, as the quote is read today
    ([the mail threads](io/io-email-threads-v1.md) §4.5): 10 s at most. The body and files are taken from it.
  - When it cannot be read in time, the forward takes what the skeleton carried, and the log says so.
- **A message of another channel:** its writer, with the channel, in `From`; its time in `Date`; its text as the
  body; its files attached.
- **The index:** the forward is a mail of its conversation, recorded before it goes and settled after it, as any
  send ([the mail threads](io/io-email-threads-v1.md) §4.4). Someone's reply to it falls in that conversation.

## 5. What it does not do

- **An older message:** it waits for the way into Gmail (§0, point 1). Meanwhile, the person forwards it to the
  ED, and the ED forwards it on.
- **A forward as an attachment** (`message/rfc822`): the body and files go inline, as mail clients forward by
  default.
- **Forwarding by rule,** with nobody asking: no.
- **A file of a task** (A-473): a task keeps text alone still. A forward is sent now, in the turn, so it needs no
  task.

## 6. The plan

- **To settle while reading the code, before building:**
  - **A turn whose window holds several messages** (several mails that came at once): the turn's reply names the
    last one. Proposed: a forward carries each of them, each with its own block. This is to be confirmed in the
    skeleton's window.
  - **The size:** a mail's limits as today. One past them is refused, and nothing goes.
- **Three parts, three branches:**
  1. the skeleton's forward;
  2. the AI SDK's option, its card and refusals;
  3. io.email.imap's mail.

  They go in one release: none works without the other two.
- **The gate, on 8.x:**
  - **`fwdask`** (§1.1): Juan asks for his mail with a PDF to go to Carlos. Carlos gets `Fwd:` with the block,
    the body whole and the PDF, and one case holds both.
  - **`fwdcase`** (§1.2): Carlos answers in a case with a PDF. It reaches Juan in his thread, `Re:`, with the PDF.
  - **`fwdnot`:** to a bounce and to an out-of-office answer, the ED forwards nothing.
  - **`fwdgmail`:** a forward reaches the gate's Gmail with its PDF and the block as Gmail shows a forward.
  - **`fwdlong`:** a mail of 150 KiB forwarded whole.
  - **Again:** the cases' steps (`toname`, `several`, `samecompany`) and the release's smoke.
- **The operator's Gmail, once:** a forward the ED makes, read in Gmail on the web.

## 7. Built (2026-12-11, for 0.1.205)

Three parts on one branch, `coa/forwards`, since none works without the other two.

- **Settled while reading the code:**
  - **A window of several messages:** none. A mail arrives whole, so each mail is one message and one
    turn; a chat's pieces from one writer make one message. The forward carries the turn's message.
  - **With `case_tell`, the forward takes the quote's place.** A mail of the conversation quotes the mail it
    answers; with a forward, the forwarded message goes below the ED's text instead, so the mail carries one
    history, not two.
  - **The subject with `case_write`:** the card asks for a `Subject:` line, which won in 0.1.205. So
    `forward`'s own description tells the ED to leave it out on mail: the mail then goes as `Fwd: ` and the
    forwarded subject (a `Fwd:` or `Fw:` it carried is not repeated). 0.1.205's gate saw the ED write one in 1
    forward of 3, so the mail went under the original subject without `Fwd: ` (FINDINGS A-488); since 0.1.206
    the IO leaves the ED's line out and always gives `Fwd: ` and the forwarded subject (§4).
  - **The size:** the forwarded text goes inline up to 16 KiB and by its blob past it, so the ED's message
    stays within a router frame (128 KiB). No new bound on a mail.
- **The skeleton** ([stage 2](io/io-skeleton-v1-stage-2.md) §10): `meta.context.io.forward` carries the
  turn's `channel`, `entrypoint`, `sender`, `message` (`id`, `timestamp`) and `payload`, copied from the
  turn by the AI SDK. The IO gets `Outbound.forward`, or the plain forward folded into the text when its
  channel makes none (`Channel::forwards`). One it cannot read is refused `not_forwardable`.
- **The AI SDK:** `TurnOrigin.forwardable`, set only from a person's message an IO wrote that takes an
  answer and is no notice. `case_write` and `case_tell` take `forward`, refuse `not_forwardable` before
  anything goes or opens, and their answer and the case's line end *", forwarding the message of Juan Perez
  (juan@acme.example)"*.
- **io.email.imap:** Gmail's block, `---------- Forwarded message ---------` with `From`, `Date`, `Subject`,
  `To` and `Cc`, then the body whole, its HTML too, and the files after the ED's. A mail of the same mailbox
  is read from INBOX by its Message-ID (10 s); otherwise, or when it is not found, the text the ED got, whose
  `Subject`, `To` and `Cc` lines fill the block. Another channel's writer goes in `From` with the channel.

