//! A DM's way through the node (docs/io/io-slack-v1.md §9, part 3). A message comes by the
//! channel's door, or is read from its DM's history when the door did not bring it. The door
//! brings every node of the channel every call (§12.14), so the node first tells whose the DM is:
//! its account's, or another account's of the workspace, whose messages it drops. Then the node
//! asks Slack who wrote it, turns Slack's codes into words, reads its files (§11), and
//! hands it to the skeleton, where it waits in its writer's window. Once the skeleton took it, it
//! gets the `eyes` reaction. The word
//! of its window moves the DM's mark: the last message at or before which everything reached the
//! ED, or never will. What a window did not bring to the ED for the moment is read again from the
//! mark, in its order. The ED's answer goes in the DM's main flow as Markdown, its files with it
//! in one message (§11), and takes the reaction off the messages it answers. When the ED writes
//! first (§10), the node opens the DM,
//! or finds the member by their email (`first`), and the ED's message goes as an answer does.
//!
//! A group DM, a DM of several people, goes the same way (§12.17): every message of it reaches the
//! ED, whoever of the group wrote it; the whole group DM is one conversation for all its writers,
//! each in their own window; its messages say who else reads it, by the names Slack shows; and the
//! ED's answer goes in its main flow. The ED does not write first in one.
//!
//! One worker takes every message, one at a time, so a DM's messages keep their order: `intake`.
//! `words` reads the windows' words. What the door did not bring is caught up three ways (§12.14
//! point 3): `sweep` asks for a reading of each of the account's DMs after a wait at the run's
//! start, and again each hour at the node's own minute; and a message that comes by the door has
//! its DM read from its mark when the last reading of it is ten minutes old.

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
/// A DM with no mark is read from when the node's last whole reading of its DMs began, less this
/// margin for the hive's clock and Slack's.
const WHOLE_MARGIN_S: u64 = 120;
/// A DM read from its mark longer ago than this is read again when a message of it comes by the
/// door: the door may have lost one before it.
const READ_AGAIN_AFTER: Duration = Duration::from_secs(600);
/// A node's own number is one of this many: the seconds it waits at a run's start before it reads
/// its DMs, and its minute of each hour for reading them again. The nodes of a workspace share
/// what Slack lets its app call, so they do not all read at once.
const OWN_OF: u64 = 60;
const HOUR_S: u64 = 3600;
/// The hourly reading that would come sooner than this after the last one waits an hour more.
const SWEEP_GAP_S: u64 = 600;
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
/// How long who is in a group DM is kept before Slack is asked again.
const MEMBERS_KEPT: Duration = Duration::from_secs(60 * 60);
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
    /// The DMs read from their mark in this run of `listen`, each with when it last was.
    read: Mutex<HashMap<String, Instant>>,
    /// The DMs this instance knows to be the account's: Slack listed them, said so, or the node
    /// opened them or keeps them.
    own: Mutex<HashSet<String>>,
    /// The conversations this instance knows to be group DMs: Slack listed them so, a call of the
    /// door said so, or the file keeps them so. A history says nothing of its conversation's kind.
    groups: Mutex<HashSet<String>>,
    /// Who is in each group DM, as Slack last said, and when.
    members: Mutex<HashMap<String, (Vec<String>, Instant)>>,
    /// The messages a reading brought that no event had brought.
    read_again: AtomicU64,
    /// The messages the door brought of DMs of other accounts of the workspace: dropped.
    others: AtomicU64,
    /// When this instance last ended a reading of all the account's DMs with none left waiting.
    whole_at: Mutex<Option<Instant>>,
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
    /// Each of the account's DMs was asked to be read, in a reading of them all that began at
    /// this second.
    Whole(u64),
}

/// One run of `listen`, as its tasks share it.
pub struct Run {
    io: Listen,
    me: Whoami,
    queue: UnboundedSender<Job>,
    /// A DM with no mark is read from here: when the node's last whole reading of its DMs began,
    /// and before its first one its first login, less a margin. Nothing older is read.
    whole_until: Ts,
}

/// Whose a DM is.
#[derive(Debug, PartialEq, Eq)]
enum Whose {
    /// The node's account's.
    Own,
    /// Another account's of the workspace.
    Other,
    /// Slack could not be asked for the moment: asked again after this wait.
    Later(Duration),
    /// Slack answered, and does not say.
    Unsaid,
}

/// How a reading of all the account's DMs went.
enum Swept {
    /// Each was asked to be read.
    Whole,
    /// Slack did not list them.
    Not,
    /// The run's worker is gone.
    Gone,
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

    fn is_empty(&self) -> bool {
        self.waits.is_empty()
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
            read: Mutex::new(HashMap::new()),
            own: Mutex::new(HashSet::new()),
            groups: Mutex::new(HashSet::new()),
            members: Mutex::new(HashMap::new()),
            read_again: AtomicU64::new(0),
            others: AtomicU64::new(0),
            whole_at: Mutex::new(None),
            file_tries: Mutex::new(HashMap::new()),
        }
    }

    /// A run of `listen` begins, its login passed: who the node is, and where its tasks leave
    /// their work. A node made anew notes its first login here: nothing older is read.
    pub fn run(&self, io: Listen, me: Whoami, queue: UnboundedSender<Job>) -> Arc<Run> {
        *self.me.lock().unwrap_or_else(PoisonError::into_inner) = Some(me.clone());
        let whole_until = self.store.whole_until().unwrap_or_else(|| {
            let first = Ts::at_second(now());
            self.store.whole(&first);
            first
        });
        Arc::new(Run {
            io,
            me,
            queue,
            whole_until: Ts::at_second(whole_until.secs().saturating_sub(WHOLE_MARGIN_S)),
        })
    }

    /// What the status says of the DMs, and the store's trouble when it has one.
    pub fn status(&self, data: &mut Map<String, Value>) -> Option<ChannelProblem> {
        data.insert("conversations".to_string(), json!(self.store.count()));
        data.insert("group_dms".to_string(), json!(self.store.groups()));
        data.insert(
            "read_again".to_string(),
            json!(self.read_again.load(Ordering::Relaxed)),
        );
        data.insert(
            "events_of_other_accounts".to_string(),
            json!(self.others.load(Ordering::Relaxed)),
        );
        // How long ago the account's DMs were last read whole: what the door did not bring comes
        // in by that reading. Null until this instance ended its first one.
        let whole_at = *self.whole_at.lock().unwrap_or_else(PoisonError::into_inner);
        data.insert(
            "read_whole_ms_ago".to_string(),
            json!(
                whole_at.map(|at| Instant::now().saturating_duration_since(at).as_millis() as u64)
            ),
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
                    if !agenda.holds(&channel) && !self.was_read(&channel, Instant::now()) {
                        self.read_dm(&run, &channel, None, &mut agenda).await;
                    }
                }
                // Every job of that reading came before this one. With a DM still waiting to be
                // read again, the next whole reading says it.
                Job::Whole(began) => {
                    if agenda.is_empty() {
                        self.whole(began);
                    }
                }
                Job::Again(channel, after) if after.is_zero() => {
                    self.read_dm(&run, &channel, None, &mut agenda).await;
                }
                Job::Again(channel, after) => agenda.add(&channel, after),
            }
        }
    }

    /// A reading of all the account's DMs that began at `began` ended with none left waiting:
    /// the file keeps where the next one reads from, and the status says when this one ended.
    fn whole(&self, began: u64) {
        self.store.whole(&Ts::at_second(began));
        *self.whole_at.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    }

    /// Reads the windows' words, for as long as its run of `listen` goes on.
    pub async fn words(self: Arc<Self>, run: Arc<Run>) {
        loop {
            let went = run.io.went().await;
            self.word(&run, went).await;
        }
    }

    /// For as long as its run goes on, asks for a reading of each of the account's DMs, so what
    /// the door did not bring is taken (§12.14 point 3): once after a wait of the node's own at
    /// the run's start, then each hour at the node's own minute.
    pub async fn sweep(self: Arc<Self>, run: Arc<Run>) {
        let own = spread(&run.me.address(), OWN_OF);
        tokio::time::sleep(Duration::from_secs(own)).await;
        loop {
            let began = now();
            match self.sweep_once(&run).await {
                Swept::Whole => {
                    if run.queue.send(Job::Whole(began)).is_err() {
                        return;
                    }
                }
                Swept::Not => {}
                Swept::Gone => return,
            }
            tokio::time::sleep(until_minute(now(), own)).await;
        }
    }

    /// One reading of all the account's DMs, its group DMs among them: each that Slack lists is
    /// the account's, and is asked to be read at a pace, one call each. One the worker read in the
    /// last ten minutes is not read twice.
    async fn sweep_once(&self, run: &Run) -> Swept {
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
                        "the account's DMs could not be listed: they are asked for again within \
                         the hour, and each is read from its mark when its person writes");
                    return Swept::Not;
                }
            };
            tries = 0;
            for dm in dms {
                self.own_set().insert(dm.channel.clone());
                if dm.group {
                    self.group(&dm.channel);
                }
                if dm.closed || dm.user == SLACKBOT {
                    continue;
                }
                if run.queue.send(Job::Missed(dm.channel)).is_err() {
                    return Swept::Gone;
                }
                tokio::time::sleep(SWEEP_PACE).await;
            }
            match next {
                Some(next) => cursor = Some(next),
                None => return Swept::Whole,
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
        self.own_set().insert(channel.clone());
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
        if piece.group {
            self.group(channel);
        }
        // Its DM is read again soon: it comes with that reading, in its order.
        if agenda.holds(channel) {
            return;
        }
        match self.whose(channel).await {
            Whose::Own => {}
            // Another node's of the channel: dropped without a word, and counted.
            Whose::Other => {
                self.others.fetch_add(1, Ordering::Relaxed);
                return;
            }
            Whose::Later(wait) => {
                again(run, piece, wait);
                return;
            }
            Whose::Unsaid => return,
        }
        // What its DM holds since its mark goes first, when its last reading is old; this message
        // may be among it.
        if !self.was_read(channel, Instant::now())
            && !self.read_dm(run, channel, Some(&piece.ts), agenda).await
        {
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

    /// Whose a DM is: the account's, or another account's of the workspace. One this instance
    /// knows, the file keeps or the file noted as another's is told with no call; one never met is
    /// asked of Slack once with the member's token, and another account's is noted for good.
    async fn whose(&self, channel: &str) -> Whose {
        if self.is_own(channel) {
            return Whose::Own;
        }
        if self.store.holds(channel) {
            self.own_set().insert(channel.to_string());
            return Whose::Own;
        }
        if self.store.is_other(channel) {
            return Whose::Other;
        }
        match self.web.own(&self.token, channel).await {
            Ok(true) => {
                self.own_set().insert(channel.to_string());
                Whose::Own
            }
            Ok(false) => {
                tracing::debug!(
                    "a DM of another account of the workspace is noted: what the door brings of \
                     it is dropped"
                );
                self.store.other(channel);
                Whose::Other
            }
            // For the moment, or a token a person mends: the node's own check stops the run then.
            Err(trouble) if trouble.passes() || matches!(trouble, Trouble::Refused(_)) => {
                tracing::warn!(error = %trouble.why(),
                    "whose a DM is could not be asked of Slack: its message is taken up again later");
                Whose::Later(wait_of(&trouble))
            }
            Err(trouble) => {
                tracing::warn!(error = %trouble.why(),
                    "Slack does not say whose a DM is: its message is left, and the next reading \
                     of the account's DMs takes it if the DM is one of them");
                Whose::Unsaid
            }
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
        // Nothing was taken from a DM with no mark: it is read from the node's last whole reading
        // of its DMs, or from before the first message it owes.
        let from = mark.unwrap_or_else(|| match before_owed {
            Some(owed) => run.whole_until.clone().min(owed),
            None => run.whole_until.clone(),
        });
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
                self.read_at(channel, Instant::now());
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
        let group = self.is_group(channel);
        for message in messages.iter().rev() {
            let ts = message["ts"].as_str().and_then(Ts::read);
            if let Some(ts) = &ts {
                held.insert(ts.clone());
            }
            match event::message(message, channel, group, &run.me.user_id) {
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
        self.read_at(channel, Instant::now());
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
    /// the hand-off to the skeleton, where it waits in its writer's window. One of a group DM is
    /// the group DM's, one conversation for all its writers, and says who else reads it (§12.17).
    /// It is owed from here until its window's word comes.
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
        // A program that writes in the DM is taken as anyone (§12.14 point 1): the ED decides.
        if person.gone {
            self.pass(channel, ts, "a deactivated account's");
            return Taken::Done;
        }
        let others = if piece.group {
            self.store.group(channel);
            match self.others_of(run, channel, &piece.user).await {
                Ok(others) => Some(others),
                // Slack answered, and does not say who: asked again it would say the same.
                Err(trouble) if trouble.error().is_some() && !trouble.passes() => {
                    tracing::warn!(error = %trouble.why(),
                        "Slack does not say who is in a group DM: its message is left alone");
                    self.pass(channel, ts, "Slack does not say who is in its group DM");
                    return Taken::Done;
                }
                Err(trouble) => {
                    tracing::warn!(error = %trouble.why(),
                        "who is in a group DM could not be asked of Slack: it is read again later");
                    self.store.progress(channel, |dm| dm.owe(ts));
                    return Taken::Later(wait_of(&trouble));
                }
            }
        } else {
            self.store.dm(channel, &person.address);
            None
        };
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
        // A DM is the pair's; a group DM is one conversation, whoever of it writes.
        let conversation = if piece.group {
            Conversation::channel(channel)
        } else {
            Conversation::pair()
        };
        let mut arrival = Arrival::new(writer, conversation, ts.as_str(), &text)
            .reply(REPLY_KIND, channel)
            .at(&ts.utc());
        if let Some((count, names)) = &others {
            arrival = arrival.read_by(*count, names);
        }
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
        let Some(channel) = self.channel_of(&went) else {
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

    /// Whether a DM was read from its mark in this run, and not longer ago than ten minutes at
    /// `now`.
    fn was_read(&self, channel: &str, now: Instant) -> bool {
        self.read_set()
            .get(channel)
            .is_some_and(|at| now.saturating_duration_since(*at) < READ_AGAIN_AFTER)
    }

    /// A DM was read from its mark at `at`.
    fn read_at(&self, channel: &str, at: Instant) {
        self.read_set().insert(channel.to_string(), at);
    }

    fn read_set(&self) -> MutexGuard<'_, HashMap<String, Instant>> {
        self.read.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where a window's messages were written: a group DM is its conversation itself, and a DM is
    /// its writer's.
    fn channel_of(&self, went: &Went) -> Option<String> {
        match &went.conversation {
            Conversation::Channel { id } => Some(id.clone()),
            _ => self.store.channel_of(&went.from),
        }
    }

    /// Who else reads a group DM beside the node's account and the message's writer `user`: how
    /// many, and the names Slack shows for them (§12.17, detail 8). A deactivated account reads
    /// nothing; one Slack does not tell of for the moment is counted with no name.
    async fn others_of(
        &self,
        run: &Run,
        channel: &str,
        user: &str,
    ) -> Result<(u32, Vec<String>), Trouble> {
        let members = self.members_of(channel).await?;
        let (mut count, mut names) = (0u32, Vec::new());
        for member in readers(&members, user, &run.me.user_id) {
            let asked = self
                .people
                .of(&self.web, &self.token, &run.me.team_id, member)
                .await;
            match asked {
                Ok(person) if person.gone => {}
                Ok(person) => {
                    count += 1;
                    if let Some(name) = person.name {
                        names.push(name);
                    }
                }
                Err(trouble) => {
                    count += 1;
                    tracing::debug!(error = %trouble.why(),
                        "Slack did not give the name of someone of a group DM");
                }
            }
        }
        Ok((count, names))
    }

    /// Who is in a group DM, the account among them: as Slack said within the hour, or asked of
    /// Slack (`conversations.members`).
    async fn members_of(&self, channel: &str) -> Result<Vec<String>, Trouble> {
        let kept = self
            .members_set()
            .get(channel)
            .filter(|(_, at)| at.elapsed() < MEMBERS_KEPT)
            .map(|(members, _)| members.clone());
        if let Some(members) = kept {
            return Ok(members);
        }
        let members = self.web.members(&self.token, channel).await?;
        self.members_set()
            .insert(channel.to_string(), (members.clone(), Instant::now()));
        Ok(members)
    }

    fn members_set(&self) -> MutexGuard<'_, HashMap<String, (Vec<String>, Instant)>> {
        self.members.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a conversation is a group DM, as this instance knows or the file keeps.
    fn is_group(&self, channel: &str) -> bool {
        if self.groups_set().contains(channel) {
            return true;
        }
        let kept = self.store.is_group(channel);
        if kept {
            self.group(channel);
        }
        kept
    }

    /// A conversation is a group DM: Slack listed it so, or a call of the door said so.
    fn group(&self, channel: &str) {
        self.groups_set().insert(channel.to_string());
    }

    fn groups_set(&self) -> MutexGuard<'_, HashSet<String>> {
        self.groups.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_own(&self, channel: &str) -> bool {
        self.own_set().contains(channel)
    }

    fn own_set(&self) -> MutexGuard<'_, HashSet<String>> {
        self.own.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn file_tries(&self) -> MutexGuard<'_, HashMap<String, u32>> {
        self.file_tries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Those of a group DM's `members` who read a message beside its writer and the node's own
/// account.
fn readers<'a>(
    members: &'a [String],
    writer: &'a str,
    own: &'a str,
) -> impl Iterator<Item = &'a String> {
    members
        .iter()
        .filter(move |member| member.as_str() != writer && member.as_str() != own)
}

/// A message whose DM Slack could not be asked about comes back to the worker after a wait. With
/// the run over nothing takes it: the next run reads what the account's DMs hold.
fn again(run: &Run, piece: &Piece, wait: Duration) {
    let (queue, piece) = (run.queue.clone(), piece.clone());
    tokio::spawn(async move {
        tokio::time::sleep(wait).await;
        if queue.send(Job::Event(piece)).is_err() {
            tracing::debug!("the worker is gone: its next run reads the account's DMs");
        }
    });
}

/// A node's own number among `among`, by its address in Slack: the same at every start, and
/// different between the nodes of a workspace as far as a hash tells them apart (FNV-1a).
fn spread(address: &str, among: u64) -> u64 {
    let hash = address
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    hash % among
}

/// The wait from `now_s`, a second since 1970, until the clock's minute is next `minute`. One that
/// would come within ten minutes is the next hour's: the reading before it has just been done.
fn until_minute(now_s: u64, minute: u64) -> Duration {
    let wait = (minute * 60 + HOUR_S - now_s % HOUR_S) % HOUR_S;
    Duration::from_secs(if wait < SWEEP_GAP_S {
        wait + HOUR_S
    } else {
        wait
    })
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
            group: false,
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
    async fn a_dm_the_node_knows_is_told_whose_it_is_with_no_call_to_slack() {
        let Some(dms) = dms("dm-whose", Some("T0123")) else {
            return;
        };
        // The token here is none of Slack's: each of these is told before Slack would be asked.
        dms.store.dm("D1", "T0123/U1");
        assert!(!dms.is_own("D1"));
        assert_eq!(dms.whose("D1").await, Whose::Own, "the file keeps it");
        assert!(dms.is_own("D1"), "and this instance knows it from then on");
        dms.own_set().insert("D2".to_string());
        assert_eq!(dms.whose("D2").await, Whose::Own, "Slack listed it");
        dms.store.other("D8");
        assert_eq!(dms.whose("D8").await, Whose::Other);
        assert_eq!(dms.whose("D8").await, Whose::Other);
        assert!(!dms.is_own("D8"));
    }

    /// docs/io/io-slack-v1.md §12.17, details 3, 5 and 7: a group DM is known by what Slack or the
    /// file said, counted in the status, and the word of a window of it names the group DM.
    #[tokio::test]
    async fn a_group_dm_is_known_counted_and_named_by_its_windows_word() {
        let Some(dms) = dms("dm-group", Some("T0123")) else {
            return;
        };
        assert!(!dms.is_group("G1"), "never met");
        dms.group("G1");
        assert!(
            dms.is_group("G1"),
            "Slack listed it so, or a call of the door said so"
        );
        // Kept once a message of it is taken: another instance of the node reads it so.
        dms.store.group("G2");
        assert!(dms.is_group("G2") && !dms.is_group("D1"));
        dms.store.dm("D1", "T0123/U1");
        let mut data = Map::new();
        dms.status(&mut data);
        assert_eq!(data["conversations"], 2);
        assert_eq!(data["group_dms"], 1);
        // A window's word: a group DM's names the group DM, a DM's its writer.
        let word = |conversation: Conversation| Went {
            from: "T0123/U1".to_string(),
            conversation,
            ids: vec!["1700000000.000100".to_string()],
            reached: Ok(()),
        };
        assert_eq!(
            dms.channel_of(&word(Conversation::channel("G2")))
                .as_deref(),
            Some("G2")
        );
        assert_eq!(
            dms.channel_of(&word(Conversation::pair())).as_deref(),
            Some("D1"),
            "the same writer's own DM"
        );
        // Who else reads a message of it: its members but its writer and the node's account.
        let members = ["U1", "U2", "U0BOT", "U3"].map(String::from);
        let others: Vec<&String> = readers(&members, "U1", "U0BOT").collect();
        assert_eq!(others, ["U2", "U3"]);
        assert_eq!(readers(&members[..1], "U1", "U0BOT").count(), 0);
    }

    #[tokio::test]
    async fn the_status_says_how_long_ago_the_dms_were_last_read_whole() {
        let Some(dms) = dms("dm-whole-status", Some("T0123")) else {
            return;
        };
        let mut data = Map::new();
        dms.status(&mut data);
        assert_eq!(
            data["read_whole_ms_ago"],
            Value::Null,
            "no whole reading yet"
        );
        dms.whole(1_800_000_000);
        let mut data = Map::new();
        dms.status(&mut data);
        assert!(data["read_whole_ms_ago"].is_u64(), "{data:?}");
        assert_eq!(
            dms.store.whole_until().map(|until| until.secs()),
            Some(1_800_000_000),
            "and the file keeps where the next one reads from"
        );
    }

    #[tokio::test]
    async fn a_dm_is_read_again_once_its_last_reading_is_ten_minutes_old() {
        let Some(dms) = dms("dm-read-again", Some("T0123")) else {
            return;
        };
        let read = Instant::now();
        assert!(!dms.was_read("D1", read), "never read in this run");
        dms.read_at("D1", read);
        assert!(dms.was_read("D1", read));
        assert!(dms.was_read("D1", read + Duration::from_secs(599)));
        // Ten minutes on, a message of it that comes by the door has it read from its mark.
        assert!(!dms.was_read("D1", read + READ_AGAIN_AFTER));
        assert!(!dms.was_read("D2", read), "each DM has its own time");
        // Read again, it is fresh from then.
        dms.read_at("D1", read + READ_AGAIN_AFTER);
        assert!(dms.was_read("D1", read + READ_AGAIN_AFTER + Duration::from_secs(1)));
    }

    #[test]
    fn a_nodes_own_number_is_the_same_at_every_start_and_differs_between_nodes() {
        // FNV-1a of each address, of sixty.
        for (address, own) in [
            ("T0123/U0AAA", 58),
            ("T0123/U0BBB", 53),
            ("T0123/U0CCC", 56),
            ("T0123/U0DDD", 55),
            ("T9999/U0AAA", 2),
            ("", 17),
        ] {
            assert_eq!(spread(address, OWN_OF), own, "{address}");
            assert_eq!(spread(address, OWN_OF), own, "the same when asked again");
        }
    }

    #[test]
    fn the_hourly_reading_waits_for_the_nodes_own_minute() {
        // 2026-01-01T00:00:00Z, the top of an hour.
        let top = 1_767_225_600;
        let wait = |after_s: u64, minute: u64| until_minute(top + after_s, minute).as_secs();
        assert_eq!(wait(0, 30), 30 * 60);
        assert_eq!(
            wait(31 * 60, 30),
            59 * 60,
            "past its minute: the next hour's"
        );
        assert_eq!(wait(30 * 60, 30), 3600, "at its minute: the next hour's");
        // Its minute within ten minutes of now: the reading before it was just done.
        assert_eq!(wait(29 * 60, 30), 60 + 3600);
        assert_eq!(wait(20 * 60, 30), 600, "ten minutes away is far enough");
        assert_eq!(wait(20 * 60 - 1, 30), 601);
        // A minute at the top of the hour, across it.
        assert_eq!(wait(59 * 60 + 59, 0), 1 + 3600);
        assert_eq!(wait(50 * 60, 0), 600);
        for minute in 0..OWN_OF {
            let secs = wait(1234, minute);
            assert!(
                (SWEEP_GAP_S..SWEEP_GAP_S + HOUR_S).contains(&secs),
                "{minute}"
            );
            assert_eq!((top + 1234 + secs) % HOUR_S, minute * 60, "{minute}");
        }
    }

    #[tokio::test]
    async fn a_dm_waits_once_in_the_agenda_at_its_earliest_time() {
        let mut agenda = Agenda::default();
        assert!(!agenda.holds("D1") && agenda.is_empty());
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
