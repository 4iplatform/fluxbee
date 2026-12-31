//! A DM's way through the node (docs/io/io-slack-v1.md §9, part 3). A person's message comes by
//! the channel's door, or is read from its DM's history when the node was not there to hear it.
//! The node asks Slack who wrote it, turns Slack's codes into words, reads its files (§11), and
//! hands it to the skeleton, where it waits in its writer's window. Once the skeleton took it, it
//! gets the `eyes` reaction. The word
//! of its window moves the DM's mark: the last message at or before which everything reached the
//! ED, or never will. What a window did not bring to the ED for the moment is read again from the
//! mark, in its order. The ED's answer goes in the DM's main flow as Markdown, its files with it
//! in one message (§11), and takes the reaction off the messages it answers. When the ED writes
//! first (§10), the node opens the DM,
//! or finds the member by their email (`first`), and the ED's message goes as an answer does.
//!
//! One worker takes every message, one at a time, so a DM's messages keep their order: `intake`.
//! `words` reads the windows' words, and `sweep` asks, once connected, for a reading of each DM.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use io_skeleton::serde_json::{json, Map, Value};
use io_skeleton::{
    Arrival, ChannelProblem, Conversation, Listen, Opening, Outbound, Reply, Sent, Went, Writer,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::time::Instant;

use crate::event::{self, Piece, Read, SLACKBOT};
use crate::files::{self, Brought};
use crate::first;
use crate::people::People;
use crate::store::Store;
use crate::text;
use crate::ts::Ts;
use crate::web::{Trouble, Web, Whoami};

/// How a message of this channel is answered: in its DM.
const REPLY_KIND: &str = "dm";
/// The wait before a DM is read again when Slack was not reached and asked for none.
const AGAIN_WAIT: Duration = Duration::from_secs(30);
/// The wait before a DM is read again when Slack refused the member's token: a person mends that.
const REFUSED_WAIT: Duration = Duration::from_secs(300);
/// The pace at which the DMs are read once connected: one call each.
const SWEEP_PACE: Duration = Duration::from_millis(1500);
/// How many times a page of the account's DMs is asked for when Slack does not give it.
const SWEEP_TRIES: u32 = 5;
/// The messages one reading of a DM takes at most, the newest; and the pages it asks for at most.
const READ_MAX: usize = 1000;
const READ_PAGES_MAX: usize = 20;
/// A DM with no mark is read from when the node last listened, less this margin.
const HEARD_MARGIN_S: u64 = 120;
/// A message owed for longer than this that its DM no longer holds was deleted there.
const STALE_OWED_S: u64 = 600;
/// A message that comes by the door at or before its DM's mark, and that the node never met, is
/// one Slack brought late: taken, when it is no older than this. Slack's last try of an event comes
/// some six minutes after the first.
const LATE_MAX_S: u64 = 900;
/// How long a message the skeleton took is remembered as met.
const MET_KEPT_S: u64 = 30 * 24 * 60 * 60;
/// The users a text names whose names are asked of Slack, at most.
const NAMES_MAX: usize = 10;
/// The pace of the parts of a long answer.
const PART_PACE: Duration = Duration::from_millis(1100);
/// How many readings of a message wait for a file Slack does not give for the moment. At the
/// last, the file is named as one that could not be read, and the message goes on without it: a
/// file that never comes does not hold its DM for good.
const FILE_TRIES_MAX: u32 = 5;

/// The node's DMs: what it took of each, and who writes in them.
pub struct Dms {
    web: Web,
    token: String,
    store: Store,
    people: People,
    /// Who the node is in its workspace, as the last run of `listen` learned it: what a DM the ED
    /// opens is checked against.
    me: Mutex<Option<Whoami>>,
    /// The DMs read from their mark since this instance began to listen.
    read: Mutex<HashSet<String>>,
    /// The messages a reading brought that no event had brought.
    read_again: AtomicU64,
    /// The messages whose files Slack did not give for the moment, each with how many readings
    /// found it so.
    file_tries: Mutex<HashMap<String, u32>>,
}

/// What the worker is given to do.
pub enum Job {
    /// A person's message, as a call of the door brought it.
    Event(Piece),
    /// A DM to read from its mark, unless this run of `listen` read it already.
    Missed(String),
    /// A DM to read again from its mark after a wait: something of it was not taken for the moment.
    Again(String, Duration),
}

/// One run of `listen`, as its tasks share it.
pub struct Run {
    io: Listen,
    me: Whoami,
    queue: UnboundedSender<Job>,
    /// Up to when the node listened before this run, less a margin: a DM with no mark is read from
    /// there. None on a node that never listened: nothing older than its first connection is read.
    heard_until: Option<Ts>,
}

/// The line of a DM's reading that went through messages no event of the door had just brought:
/// those that came while the node was not listening, and those that waited (FINDINGS A-563). It
/// names no DM.
fn caught_line(messages: u32) {
    if messages > 0 {
        tracing::info!(
            messages,
            "a DM was read from its mark: it held messages the door had not just brought"
        );
    }
}

/// How taking a message went.
enum Taken {
    /// Handed to the skeleton, or left alone for good.
    Done,
    /// Not for the moment: its DM is read again after this wait, and nothing of it goes before.
    Later(Duration),
}

/// The DMs that wait to be read again, each with when.
#[derive(Default)]
struct Agenda {
    waits: Vec<(Instant, String)>,
}

impl Agenda {
    /// A DM is read again after `after`: at the earliest of the times asked for it.
    fn add(&mut self, channel: &str, after: Duration) {
        let at = Instant::now() + after;
        match self.waits.iter_mut().find(|(_, held)| held == channel) {
            Some(wait) => wait.0 = wait.0.min(at),
            None => self.waits.push((at, channel.to_string())),
        }
    }

    fn holds(&self, channel: &str) -> bool {
        self.waits.iter().any(|(_, held)| held == channel)
    }

    /// The next DM whose wait is over. With none it never answers.
    async fn due(&mut self) -> String {
        let next = (0..self.waits.len()).min_by_key(|index| self.waits[*index].0);
        let Some(index) = next else {
            return std::future::pending().await;
        };
        tokio::time::sleep_until(self.waits[index].0).await;
        self.waits.swap_remove(index).1
    }
}

impl Dms {
    /// The DMs of the node whose own directory is `dir`.
    pub fn new(web: Web, token: String, dir: &Path) -> Self {
        Self {
            web,
            token,
            store: Store::open(dir),
            people: People::default(),
            me: Mutex::new(None),
            read: Mutex::new(HashSet::new()),
            read_again: AtomicU64::new(0),
            file_tries: Mutex::new(HashMap::new()),
        }
    }

    /// A run of `listen` begins: who the node is, and where its tasks leave their work. Asked
    /// before the run listens, so it says up to when the node listened before it.
    pub fn run(&self, io: Listen, me: Whoami, queue: UnboundedSender<Job>) -> Arc<Run> {
        *self.me.lock().unwrap_or_else(PoisonError::into_inner) = Some(me.clone());
        let heard_until = self
            .store
            .heard_until()
            .map(|at| Ts::at_second(at.secs().saturating_sub(HEARD_MARGIN_S)));
        Arc::new(Run {
            io,
            me,
            queue,
            heard_until,
        })
    }

    /// The node listens now: said once its login passed, and at each beat after.
    pub fn heard(&self) {
        self.store.heard(&Ts::at_second(now()));
    }

    /// What the status says of the DMs, and the store's trouble when it has one.
    pub fn status(&self, data: &mut Map<String, Value>) -> Option<ChannelProblem> {
        data.insert("conversations".to_string(), json!(self.store.count()));
        data.insert(
            "read_again".to_string(),
            json!(self.read_again.load(Ordering::Relaxed)),
        );
        (!self.store.available()).then(|| ChannelProblem {
            code: "store_unavailable".to_string(),
            detail: "the node's store of its conversations cannot be opened in its directory: \
                     after a restart it would not find what it missed"
                .to_string(),
        })
    }

    /// The worker: every message is taken here, one at a time. It ends with its run of `listen`.
    pub async fn intake(self: Arc<Self>, run: Arc<Run>, mut jobs: UnboundedReceiver<Job>) {
        // A new run reads each DM from its mark again.
        self.read_set().clear();
        let mut agenda = Agenda::default();
        loop {
            let job = tokio::select! {
                job = jobs.recv() => match job {
                    Some(job) => job,
                    None => return,
                },
                channel = agenda.due() => Job::Again(channel, Duration::ZERO),
            };
            match job {
                Job::Event(piece) => self.event(&run, &piece, &mut agenda).await,
                Job::Missed(channel) => {
                    if !agenda.holds(&channel) && !self.was_read(&channel) {
                        self.read_dm(&run, &channel, None, &mut agenda).await;
                    }
                }
                Job::Again(channel, after) if after.is_zero() => {
                    self.read_dm(&run, &channel, None, &mut agenda).await;
                }
                Job::Again(channel, after) => agenda.add(&channel, after),
            }
        }
    }

    /// Reads the windows' words, for as long as its run of `listen` goes on.
    pub async fn words(self: Arc<Self>, run: Arc<Run>) {
        loop {
            let went = run.io.went().await;
            self.word(&run, went).await;
        }
    }

    /// Once logged in: asks for a reading of each of the account's DMs, at a pace, so what came
    /// while the node was not there is taken. One the worker already read in this run is not read
    /// twice.
    pub async fn sweep(self: Arc<Self>, run: Arc<Run>) {
        self.store
            .forget_eyes(&Ts::at_second(now().saturating_sub(MET_KEPT_S)));
        let mut cursor: Option<String> = None;
        let mut tries = 0;
        loop {
            let (dms, next) = match self.web.dms(&self.token, cursor.as_deref()).await {
                Ok(page) => page,
                Err(trouble) if trouble.passes() && tries < SWEEP_TRIES => {
                    tries += 1;
                    tokio::time::sleep(wait_of(&trouble)).await;
                    continue;
                }
                Err(trouble) => {
                    tracing::warn!(error = %trouble.why(),
                        "the account's DMs could not be listed: each is read from its mark when \
                         its person writes again");
                    return;
                }
            };
            tries = 0;
            for dm in dms {
                if dm.closed || dm.user == SLACKBOT {
                    continue;
                }
                if run.queue.send(Job::Missed(dm.channel)).is_err() {
                    return;
                }
                tokio::time::sleep(SWEEP_PACE).await;
            }
            match next {
                Some(next) => cursor = Some(next),
                None => return,
            }
        }
    }

    /// The ED's message for a DM: its text as Markdown in the DM's main flow, in parts when it is
    /// longer than one message holds, and its files with the last part, in one message (§11). An
    /// answer takes the reaction off the messages it answers.
    pub async fn post(self: &Arc<Self>, out: Outbound) -> Sent {
        if out.reply.kind != REPLY_KIND {
            return Sent::Failed(format!(
                "io.chat.slack writes in a DM alone: it has no way of kind '{}'",
                out.reply.kind
            ));
        }
        let channel = out.reply.address.as_str();
        let parts = text::parts(&out.text, text::PART_MAX_BYTES);
        if parts.is_empty() && out.files.is_empty() {
            return Sent::Failed("a message with no text is not sent".to_string());
        }
        // The files first: uploaded, they are nobody's to see until the last part shares them, so
        // one that does not go leaves nothing of the message sent.
        let began = Instant::now();
        let bytes: usize = out.files.iter().map(|file| file.bytes.len()).sum();
        let count = out.files.len();
        let mut uploaded: Vec<(String, String)> = Vec::new();
        for file in out.files {
            let name = files::name_of(&file.name);
            match self.upload(&name, file.bytes).await {
                Ok(id) => uploaded.push((id, name)),
                Err(trouble) => return files_not_sent(&trouble),
            }
        }
        // The parts that go as text alone: all of them with no file, all but the last with files.
        let (alone, with_files) = match (uploaded.is_empty(), parts.split_last()) {
            (true, _) => (parts.as_slice(), None),
            (false, Some((last, before))) => (before, Some(Some(last.as_str()))),
            (false, None) => (parts.as_slice(), Some(None)),
        };
        let whole = alone.len() + usize::from(with_files.is_some());
        let mut first: Option<String> = None;
        for (index, part) in alone.iter().enumerate() {
            if index > 0 {
                tokio::time::sleep(PART_PACE).await;
            }
            match self.web.post(&self.token, channel, part).await {
                Ok(ts) if index == 0 => first = ts,
                Ok(_) => {}
                Err(trouble) if index == 0 => return not_sent(&trouble),
                // Given back, its first parts would go twice.
                Err(trouble) => {
                    return Sent::Failed(format!(
                        "only {index} of the message's {whole} parts went: {}",
                        trouble.why()
                    ))
                }
            }
        }
        if let Some(markdown) = with_files {
            if !alone.is_empty() {
                tokio::time::sleep(PART_PACE).await;
            }
            let shared = self
                .web
                .share(&self.token, channel, &uploaded, markdown)
                .await;
            match shared {
                Ok(ts) if alone.is_empty() => first = ts,
                Ok(_) => {}
                Err(trouble) if alone.is_empty() => return files_not_sent(&trouble),
                // Given back, its first parts would go twice.
                Err(trouble) => {
                    return Sent::Failed(format!(
                        "only {} of the message's {whole} parts went, and none of its files: {}",
                        alone.len(),
                        files_why(&trouble)
                    ))
                }
            }
            tracing::info!(
                files = count,
                bytes,
                ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX),
                "a message's files were sent to Slack"
            );
        }
        if let Some(answered) = out.answers.as_deref() {
            self.answered(channel, answered);
        }
        Sent::Done(first)
    }

    /// Uploads one file to Slack: asks where its bytes go, and sends them there. Slack's id for
    /// it, to share it by.
    async fn upload(&self, name: &str, bytes: Vec<u8>) -> Result<String, Trouble> {
        let (url, id) = self
            .web
            .upload_place(&self.token, name, bytes.len())
            .await?;
        if !files::slacks(&url) {
            return Err(Trouble::Unreachable(
                "Slack named an address for a file's bytes that is not of its files".to_string(),
            ));
        }
        self.web.upload(&url, bytes).await?;
        Ok(id)
    }

    /// Opens the DM with the person at `address`, their workspace and their user, so the ED can
    /// write first (§10): the conversation their answers arrive in, the pair's, and the DM as the
    /// way to write in it. Nothing is sent. The DM is kept with its writer, as one a person wrote
    /// in is.
    pub async fn open(&self, address: &str) -> Result<Opening, String> {
        let own_team = self.own_team()?;
        let user = first::user_of(address, &own_team)?;
        let channel = first::open(&self.web, &self.token, user).await?;
        self.store.dm(&channel, &format!("{own_team}/{user}"));
        Ok(Opening {
            conversation: Conversation::pair(),
            reply: Reply {
                kind: REPLY_KIND.to_string(),
                address: channel,
                params: json!({}),
            },
        })
    }

    /// Who a person the node has no address of is in the workspace, by their emails (§10): the
    /// member Slack answers for by one of them. Nothing is sent.
    pub async fn find(&self, known: &[String]) -> Result<Option<Writer>, String> {
        let own_team = self.own_team()?;
        first::find(&self.web, &self.token, &self.people, &own_team, known).await
    }

    /// The node's workspace, once a run of `listen` learned who the node is.
    fn own_team(&self) -> Result<String, String> {
        self.me
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|me| me.team_id.clone())
            .ok_or_else(|| {
                "the node has not reached Slack yet: it does not know its workspace".to_string()
            })
    }

    /// A message a call of the door brought.
    async fn event(&self, run: &Run, piece: &Piece, agenda: &mut Agenda) {
        let channel = piece.channel.as_str();
        // Its DM is read again soon: it comes with that reading, in its order.
        if agenda.holds(channel) {
            return;
        }
        // What its DM holds since its mark goes first; this message may be among it.
        if !self.was_read(channel) && !self.read_dm(run, channel, Some(&piece.ts), agenda).await {
            return;
        }
        let (settled, owed) = self.known(channel, &piece.ts);
        // Handed already: its window's word is to come.
        if owed {
            return;
        }
        if settled && !self.late(channel, &piece.ts) {
            return;
        }
        if let Taken::Later(wait) = self.take(run, piece).await {
            agenda.add(channel, wait);
        }
    }

    /// Reads a DM from its mark and takes what it holds since, the oldest first. `live` is the
    /// message whose event asked for the reading. False when the reading could not be done for the
    /// moment: the DM is read again later, and nothing of it is taken before.
    async fn read_dm(
        &self,
        run: &Run,
        channel: &str,
        live: Option<&Ts>,
        agenda: &mut Agenda,
    ) -> bool {
        let (mark, first_owed) = self.store.progress(channel, |dm| {
            (dm.mark().cloned(), dm.owed().next().cloned())
        });
        let before_owed = first_owed.map(|ts| Ts::at_second(ts.secs().saturating_sub(1)));
        let from = mark.or_else(|| match (run.heard_until.clone(), before_owed) {
            (Some(heard), Some(owed)) => Some(heard.min(owed)),
            (heard, owed) => heard.or(owed),
        });
        let Some(from) = from else {
            // Nothing was taken from it, and the node never listened before: nothing older than
            // its first connection is read.
            self.read_set().insert(channel.to_string());
            return true;
        };
        let (messages, whole) = match self.history(channel, &from).await {
            Ok(read) => read,
            Err(trouble) if trouble.passes() => {
                tracing::warn!(error = %trouble.why(),
                    "a DM could not be read from its mark: it is read again later");
                agenda.add(channel, wait_of(&trouble));
                return false;
            }
            Err(trouble) => {
                tracing::warn!(error = %trouble.why(),
                    "Slack does not give a DM's messages: what the door brings is taken alone");
                self.read_set().insert(channel.to_string());
                return true;
            }
        };
        if !whole {
            tracing::warn!(
                read = messages.len(),
                "a DM holds more since its mark than one reading takes: its oldest are left"
            );
        }
        let mut held: BTreeSet<Ts> = BTreeSet::new();
        // The messages this reading goes through that the door's event did not bring.
        let mut caught = 0u32;
        for message in messages.iter().rev() {
            let ts = message["ts"].as_str().and_then(Ts::read);
            if let Some(ts) = &ts {
                held.insert(ts.clone());
            }
            match event::message(message, channel, &run.me.user_id) {
                Read::Piece(piece) => {
                    let (settled, owed) = self.known(channel, &piece.ts);
                    if settled {
                        continue;
                    }
                    let again = live != Some(&piece.ts);
                    if !owed && again {
                        self.read_again.fetch_add(1, Ordering::Relaxed);
                    }
                    if let Taken::Later(wait) = self.take(run, &piece).await {
                        agenda.add(channel, wait);
                        caught_line(caught);
                        return false;
                    }
                    caught += u32::from(again);
                }
                // The node's own, and whatever else is no person's: the mark passes it.
                Read::Not(_) => {
                    if let Some(ts) = &ts {
                        self.store.progress(channel, |dm| dm.settle(ts));
                    }
                }
            }
        }
        if whole {
            let now = now();
            let gone = self.store.progress(channel, |dm| {
                let gone: Vec<Ts> = dm
                    .owed()
                    .filter(|ts| {
                        !held.contains(*ts) && now.saturating_sub(ts.secs()) > STALE_OWED_S
                    })
                    .cloned()
                    .collect();
                for ts in &gone {
                    dm.settle(ts);
                }
                gone.len()
            });
            if gone > 0 {
                tracing::info!(
                    messages = gone,
                    "messages that waited are no longer in their DM: deleted there, they are left"
                );
            }
        }
        caught_line(caught);
        self.read_set().insert(channel.to_string());
        true
    }

    /// What a DM holds after `from`, the newest first, and whether that is all of it.
    async fn history(&self, channel: &str, from: &Ts) -> Result<(Vec<Value>, bool), Trouble> {
        let mut messages: Vec<Value> = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..READ_PAGES_MAX {
            let (page, next) = self
                .web
                .history(&self.token, channel, from, cursor.as_deref())
                .await?;
            messages.extend(page);
            match next {
                None => return Ok((messages, true)),
                Some(_) if messages.len() >= READ_MAX => break,
                Some(next) => cursor = Some(next),
            }
        }
        Ok((messages, false))
    }

    /// Takes a person's message: who wrote it, its text as words, its files read from Slack, and
    /// the hand-off to the skeleton, where it waits in its writer's window. It is owed from here
    /// until its window's word comes.
    async fn take(&self, run: &Run, piece: &Piece) -> Taken {
        let (channel, ts) = (piece.channel.as_str(), &piece.ts);
        let asked = self
            .people
            .of(&self.web, &self.token, &run.me.team_id, &piece.user)
            .await;
        let person = match asked {
            Ok(person) => person,
            // Slack answered, and does not say who: asked again it would say the same.
            Err(trouble) if trouble.error().is_some() && !trouble.passes() => {
                tracing::warn!(error = %trouble.why(),
                    "Slack does not say who wrote a message: it is left alone");
                self.pass(channel, ts, "Slack does not say who wrote it");
                return Taken::Done;
            }
            Err(trouble) => {
                tracing::warn!(error = %trouble.why(),
                    "who wrote a message could not be asked of Slack: its DM is read again later");
                self.store.know(channel);
                self.store.progress(channel, |dm| dm.owe(ts));
                return Taken::Later(wait_of(&trouble));
            }
        };
        if person.program {
            self.pass(channel, ts, "a bot's");
            return Taken::Done;
        }
        if person.gone {
            self.pass(channel, ts, "a deactivated account's");
            return Taken::Done;
        }
        self.store.dm(channel, &person.address);
        let brought = match self.files_of(piece).await {
            Ok(brought) => brought,
            Err(wait) => {
                self.store.progress(channel, |dm| dm.owe(ts));
                return Taken::Later(wait);
            }
        };
        let text = self.text_of(run, piece, &brought.lines).await;
        let mut writer = Writer::person(&person.address);
        if let Some(name) = &person.name {
            writer = writer.named(name);
        }
        if let Some(email) = &person.email {
            writer = writer.proven("email", email);
        }
        let mut arrival = Arrival::new(writer, Conversation::pair(), ts.as_str(), &text)
            .reply(REPLY_KIND, channel)
            .at(&ts.utc());
        for file in brought.files {
            arrival = arrival.file(file);
        }
        self.store.progress(channel, |dm| dm.owe(ts));
        match run.io.arrived(arrival).await {
            Ok(()) => {
                self.eyes(channel, ts).await;
                Taken::Done
            }
            Err(refusal) if refusal.lasting => {
                self.pass(channel, ts, &refusal.reason);
                Taken::Done
            }
            Err(refusal) => Taken::Later(refusal.wait.max(Duration::from_secs(1))),
        }
    }

    /// The files of a message, read from Slack (§11): those the ED gets, and a line for each it
    /// does not. Err when Slack does not give one for the moment: the wait before its DM is read
    /// again. After `FILE_TRIES_MAX` readings such a file is named as one that could not be read.
    async fn files_of(&self, piece: &Piece) -> Result<Brought, Duration> {
        if piece.files.is_empty() {
            return Ok(Brought::default());
        }
        let key = format!("{}/{}", piece.channel, piece.ts.as_str());
        let tried = self.file_tries().get(&key).copied().unwrap_or(0);
        let patient = tried + 1 < FILE_TRIES_MAX;
        let began = Instant::now();
        match files::bring(&self.web, &self.token, &piece.files, patient).await {
            Ok(brought) => {
                self.file_tries().remove(&key);
                tracing::info!(
                    files = piece.files.len(),
                    read = brought.files.len(),
                    bytes = brought.bytes,
                    ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX),
                    "a message's files were read from Slack"
                );
                Ok(brought)
            }
            Err(not_now) => {
                self.file_tries().insert(key, tried + 1);
                tracing::warn!(reason = %not_now.why, readings = tried + 1,
                    "Slack does not give a message's file for the moment: its DM is read again \
                     later");
                Err(not_now.wait.unwrap_or(AGAIN_WAIT))
            }
        }
    }

    /// A message's text as the ED reads it: Slack's codes as words, with the names of the people
    /// it names, and a line for each file that came with it and was not read (`lines`).
    async fn text_of(&self, run: &Run, piece: &Piece, lines: &[String]) -> String {
        for user in text::named_users(&piece.text).iter().take(NAMES_MAX) {
            let asked = self
                .people
                .of(&self.web, &self.token, &run.me.team_id, user)
                .await;
            if let Err(trouble) = asked {
                tracing::debug!(error = %trouble.why(),
                    "Slack did not give the name of someone a message names");
            }
        }
        let mut text = text::words(&piece.text, &|user: &str| self.people.name_of(user));
        for line in lines {
            if !text.trim().is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(line);
        }
        text
    }

    /// The word of a window: its messages reached the ED, never will, or did not for the moment.
    async fn word(&self, run: &Run, went: Went) {
        let ids: Vec<Ts> = went.ids.iter().filter_map(|id| Ts::read(id)).collect();
        let Some(channel) = self.store.channel_of(&went.from) else {
            tracing::warn!(
                messages = ids.len(),
                "the word of a window names a writer whose DM the node does not know: its mark \
                 stays"
            );
            return;
        };
        match went.reached {
            Ok(()) => {
                if let Some(first) = ids.first() {
                    self.store.window(&channel, &ids, first);
                }
                self.settle(&channel, &ids);
            }
            Err(refusal) if refusal.lasting => {
                self.settle(&channel, &ids);
                for ts in &ids {
                    if self.store.met(&channel, ts) {
                        self.no_eyes(&channel, ts).await;
                    }
                }
            }
            // They stay owed: read again from the mark, in their order.
            Err(refusal) => {
                let wait = refusal.wait.max(Duration::from_secs(1));
                if run.queue.send(Job::Again(channel, wait)).is_err() {
                    tracing::debug!("the worker is gone: its next run reads the DM again");
                }
            }
        }
    }

    /// An answer went: the messages of the window it answers lose their reaction.
    fn answered(self: &Arc<Self>, channel: &str, window: &str) {
        let seen = self.store.eyes_of(channel, window);
        if seen.is_empty() {
            return;
        }
        let (dms, channel) = (Arc::clone(self), channel.to_string());
        tokio::spawn(async move {
            for ts in seen {
                dms.no_eyes(&channel, &ts).await;
            }
        });
    }

    /// The skeleton took a message: it gets the reaction, once.
    async fn eyes(&self, channel: &str, ts: &Ts) {
        if self.store.met(channel, ts) {
            return;
        }
        self.store.eyes(channel, ts);
        if let Err(trouble) = self.web.seen(&self.token, channel, ts, true).await {
            tracing::debug!(error = %trouble.why(), "the reaction was not put on a message");
        }
    }

    async fn no_eyes(&self, channel: &str, ts: &Ts) {
        self.store.no_eyes(channel, ts);
        if let Err(trouble) = self.web.seen(&self.token, channel, ts, false).await {
            tracing::debug!(error = %trouble.why(), "the reaction was not taken off a message");
        }
    }

    /// A message the node leaves alone for good: its DM's mark passes it.
    fn pass(&self, channel: &str, ts: &Ts, why: &str) {
        tracing::debug!(reason = %why, "a message is left alone");
        self.settle(channel, std::slice::from_ref(ts));
    }

    fn settle(&self, channel: &str, messages: &[Ts]) {
        self.store.progress(channel, |dm| {
            for ts in messages {
                dm.settle(ts);
            }
        });
    }

    /// Whether a message is settled, and whether it is owed.
    fn known(&self, channel: &str, ts: &Ts) -> (bool, bool) {
        self.store.progress(channel, |dm| {
            (dm.settled(ts), dm.owed().any(|owed| owed == ts))
        })
    }

    /// Whether a message at or before its DM's mark is one Slack brought late, after later ones
    /// went: the node never met it, and it is recent. It is taken then, out of its order.
    fn late(&self, channel: &str, ts: &Ts) -> bool {
        let late = self.store.available()
            && !self.store.met(channel, ts)
            && now().saturating_sub(ts.secs()) <= LATE_MAX_S;
        if late {
            tracing::info!("Slack brought a message after later ones of its DM went: it is taken");
        }
        late
    }

    fn was_read(&self, channel: &str) -> bool {
        self.read_set().contains(channel)
    }

    fn read_set(&self) -> MutexGuard<'_, HashSet<String>> {
        self.read.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn file_tries(&self) -> MutexGuard<'_, HashMap<String, u32>> {
        self.file_tries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// How long to wait before the same call is made again.
fn wait_of(trouble: &Trouble) -> Duration {
    match trouble {
        Trouble::Wait(wait) => *wait,
        Trouble::Refused(_) => REFUSED_WAIT,
        Trouble::Unreachable(_) | Trouble::Answered { .. } => AGAIN_WAIT,
    }
}

/// What the skeleton is told of a message none of whose parts went.
fn not_sent(trouble: &Trouble) -> Sent {
    match trouble {
        Trouble::Wait(wait) => Sent::Retry(Some(*wait)),
        Trouble::Unreachable(_) => Sent::Retry(None),
        Trouble::Refused(why) => Sent::Later(why.clone()),
        Trouble::Answered { .. } if trouble.passes() => Sent::Retry(None),
        Trouble::Answered { .. } => Sent::Failed(trouble.why()),
    }
}

/// What the skeleton is told of a message with files none of which went, and nothing else of it.
/// Slack's refusal of a file is said in words; the rest is `not_sent`'s.
fn files_not_sent(trouble: &Trouble) -> Sent {
    match trouble {
        Trouble::Answered { .. } if !trouble.passes() => Sent::Failed(format!(
            "{}: nothing of the message was sent",
            files_why(trouble)
        )),
        _ => not_sent(trouble),
    }
}

/// Why Slack did not take a message's files, in words when Slack's error is one a person reads
/// in them.
fn files_why(trouble: &Trouble) -> String {
    let words = match trouble.error() {
        Some("storage_limit_reached") => "the Slack workspace holds no more files",
        Some("file_upload_size_restricted" | "file_too_large") => {
            "a file is larger than the Slack workspace takes"
        }
        Some("file_upload_quota_exceeded") => "the Slack workspace's quota of uploads is spent",
        Some("malware_detected") => "Slack found malware in a file",
        Some("blocked_file_type") => "the Slack workspace does not take files of this type",
        _ => return format!("Slack did not take the message's files ({})", trouble.why()),
    };
    format!("{words} ({})", trouble.why())
}

/// Now, in seconds since 1970, by the hive's clock.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answered(error: &str) -> Trouble {
        Trouble::Answered {
            method: "chat.postMessage",
            error: error.to_string(),
        }
    }

    #[test]
    fn a_message_that_did_not_go_is_given_back_only_when_it_may_go_later() {
        assert_eq!(
            not_sent(&Trouble::Wait(Duration::from_secs(7))),
            Sent::Retry(Some(Duration::from_secs(7)))
        );
        assert_eq!(
            not_sent(&Trouble::Unreachable("no route".to_string())),
            Sent::Retry(None)
        );
        assert_eq!(not_sent(&answered("internal_error")), Sent::Retry(None));
        // A person mends a refused token: it is sent again once they did.
        assert_eq!(
            not_sent(&Trouble::Refused(
                "the authorization was revoked".to_string()
            )),
            Sent::Later("the authorization was revoked".to_string())
        );
        // An error of the message's own: sent again it would fail the same.
        assert_eq!(
            not_sent(&answered("channel_not_found")),
            Sent::Failed("chat.postMessage: channel_not_found".to_string())
        );
    }

    #[test]
    fn a_refusal_of_a_messages_files_is_said_in_words_and_a_failure_is_tried_again() {
        let refused = |error: &str| Trouble::Answered {
            method: "files.getUploadURLExternal",
            error: error.to_string(),
        };
        // Slack refuses the files: nothing went, and the ED reads why.
        let Sent::Failed(why) = files_not_sent(&refused("storage_limit_reached")) else {
            panic!("a refusal");
        };
        assert_eq!(
            why,
            "the Slack workspace holds no more files (files.getUploadURLExternal: \
             storage_limit_reached): nothing of the message was sent"
        );
        let Sent::Failed(why) = files_not_sent(&refused("invalid_arguments")) else {
            panic!("a refusal");
        };
        assert!(
            why.starts_with("Slack did not take the message's files (files.getUploadURLExternal")
                && why.ends_with("nothing of the message was sent"),
            "{why}"
        );
        // For the moment, or a token to mend: as a message of text alone.
        assert_eq!(
            files_not_sent(&Trouble::Wait(Duration::from_secs(9))),
            Sent::Retry(Some(Duration::from_secs(9)))
        );
        assert_eq!(
            files_not_sent(&Trouble::Unreachable("no route".to_string())),
            Sent::Retry(None)
        );
        assert_eq!(
            files_not_sent(&refused("internal_error")),
            Sent::Retry(None)
        );
        assert_eq!(
            files_not_sent(&Trouble::Refused(
                "the authorization was revoked".to_string()
            )),
            Sent::Later("the authorization was revoked".to_string())
        );
    }

    #[test]
    fn the_wait_is_slacks_when_it_asks_for_one() {
        assert_eq!(
            wait_of(&Trouble::Wait(Duration::from_secs(42))),
            Duration::from_secs(42)
        );
        assert_eq!(wait_of(&Trouble::Refused("no".to_string())), REFUSED_WAIT);
        assert_eq!(wait_of(&Trouble::Unreachable("no".to_string())), AGAIN_WAIT);
        assert_eq!(wait_of(&answered("internal_error")), AGAIN_WAIT);
    }

    #[tokio::test]
    async fn a_message_with_no_file_asks_slack_for_none() {
        let Some(dms) = dms("dm-files-none", Some("T0123")) else {
            return;
        };
        let piece = Piece {
            channel: "D1".to_string(),
            user: "U1".to_string(),
            ts: Ts::read("1700000000.000100").expect("a ts"),
            text: "hola".to_string(),
            files: Vec::new(),
        };
        assert_eq!(dms.files_of(&piece).await, Ok(Brought::default()));
        assert!(dms.file_tries().is_empty());
        // What is no file uploaded to the workspace is named, with no call to Slack and no wait.
        let link = Piece {
            files: vec![event::Attached {
                name: "plan.gdoc".to_string(),
                mode: Some("external".to_string()),
                external: true,
                ..event::Attached::default()
            }],
            ..piece
        };
        let brought = dms.files_of(&link).await.expect("nothing waits");
        assert!(brought.files.is_empty());
        assert_eq!(brought.lines, vec![files::not_held_line("plan.gdoc")]);
        assert!(dms.file_tries().is_empty());
    }

    /// The node's DMs, in a directory of their own; `team` is the node's workspace once a run of
    /// `listen` learned it. None on a machine where the Web client cannot be made.
    fn dms(label: &str, team: Option<&str>) -> Option<Dms> {
        let web = Web::new().ok()?;
        let dir = crate::store::tests::dir(label);
        let dms = Dms::new(web, "xoxp-1".to_string(), &dir);
        *dms.me.lock().unwrap() = team.map(|team| Whoami {
            team_id: team.to_string(),
            team: "Fluxbee".to_string(),
            user_id: "U0BOT".to_string(),
        });
        Some(dms)
    }

    #[tokio::test]
    async fn the_ed_writes_first_only_once_the_node_knows_its_workspace() {
        let Some(dms) = dms("dm-first-fresh", None) else {
            return;
        };
        let why = dms.open("T0123/U1").await.expect_err("not yet");
        assert!(why.contains("has not reached Slack yet"), "{why}");
        let why = dms
            .find(&["ana@lab.test".to_string()])
            .await
            .expect_err("not yet");
        assert!(why.contains("has not reached Slack yet"), "{why}");
    }

    #[tokio::test]
    async fn an_address_that_is_not_the_workspaces_is_refused_before_slack_is_asked() {
        let Some(dms) = dms("dm-first-address", Some("T0123")) else {
            return;
        };
        // Each is refused with no call to Slack: the token here is none of Slack's.
        let other = dms.open("T9999/U1").await.expect_err("another workspace");
        assert!(other.contains("another Slack workspace"), "{other}");
        let several = dms.open("T0123/U1,U2").await.expect_err("a list");
        assert!(several.contains("no workspace and user"), "{several}");
        assert_eq!(dms.store.count(), 0, "nothing was kept");
        // What is no email is not asked of Slack, and finds nobody.
        assert_eq!(dms.find(&[]).await, Ok(None));
        assert_eq!(
            dms.find(&["+5491100000000".to_string(), " ".to_string()])
                .await,
            Ok(None)
        );
    }

    #[tokio::test]
    async fn a_dm_waits_once_in_the_agenda_at_its_earliest_time() {
        let mut agenda = Agenda::default();
        assert!(!agenda.holds("D1"));
        agenda.add("D1", Duration::from_secs(300));
        agenda.add("D2", Duration::from_secs(600));
        agenda.add("D1", Duration::ZERO);
        assert!(agenda.holds("D1") && agenda.holds("D2"));
        assert_eq!(agenda.waits.len(), 2);
        // The one whose wait is over comes, and waits no more.
        assert_eq!(agenda.due().await, "D1");
        assert!(!agenda.holds("D1"));
        assert!(agenda.holds("D2"));
    }
}
