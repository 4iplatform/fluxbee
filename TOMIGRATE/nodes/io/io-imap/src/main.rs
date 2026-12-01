#![forbid(unsafe_code)]

//! io.imap (docs/io/io-imap.md; docs/digital-executive-v1-stage-4.md §3.3): an ED's mailbox, one
//! node per credential. It reads the inbox over IMAP (IDLE, or a poll), takes nothing until
//! identity confirms the person it carries, hands each mail to the ED's conscious as a text/v1
//! message (io-mail's shape), marks it once the router took it, and sends the conscious's replies
//! over SMTP with a copy in Sent, telling the conscious of each recipient the server refused. It
//! keeps no state of its own: its marks live in the mailbox, its threads in the headers, and what
//! a reply needs travels in the message.

mod config;
mod control;
mod failure;
mod inbound;
mod mailbox;
mod outbound;
mod smtp;
mod status;
mod tls;
mod when;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use fluxbee_sdk::blob::BlobToolkit;
use fluxbee_sdk::protocol::{is_system_kind, Message, MSG_VAULT_SECRET_CHANGED, SYSTEM_KIND};
use fluxbee_sdk::{
    NodeConfig, NodeUuidMode, OperationalRouteProfile, RouteMatch, RouteTarget, RouterDispatcher,
    VaultCallerOwned, VaultClient, VaultError, FLUXBEE_NODE_NAME_ENV,
};
use io_common::connection_status::{ConnectionState, ConnectionStatus};
use io_common::identity::{
    IdentityError, IdentityProvisioner, IdentityResolver, ShmIdentityResolver,
};
use io_common::inbound::{InboundConfig, InboundOutcome, InboundProcessor};
use io_common::io_adapter_config::IoAdapterConfigContract;
use io_common::io_control_plane::{IoControlPlaneState, IoNodeLifecycleState};
use io_common::io_control_plane_bootstrap::bootstrap_io_control_plane_state;
use io_common::io_control_plane_metrics::IoControlPlaneMetrics;
use io_common::person_assignment::{extract_runtime_person_ilk, PERSON_RECHECK_INTERVAL};
use io_common::provision::{
    register_own_address, FluxbeeIdentityProvisioner, IdentityProvisionConfig,
};
use io_common::text_v1_blob::{
    resolve_text_v1_text_only_for_outbound, IoBlobRuntimeConfig, IoTextBlobConfig,
};
use io_mail::loop_bound::LoopBound;
use io_mail::reply::{BuiltReply, ReplyQuote};
use io_mail::{parse_mail, MAIL_CHANNEL};
use serde_json::Value;
use tokio::sync::{Mutex, Notify, RwLock};

use config::{IoImapAdapterConfigContract, MailSettings, IMAP_RESOURCE_TYPE};
use control::{handle_control_plane, is_node_status_request, node_status_reply};
use failure::MailError;
use inbound::{finish_message, map_mail, People, Unmappable};
use mailbox::{ImapSession, Inbox, Login, Woken, IDLE_RENEWAL, TAKE_WINDOW_DAYS};
use outbound::{compose, finish_refusal, plan_reply, record_answers, refusal_notices, ReplyPlan};
use smtp::Submission;
use status::{node_status_payload, OwnAddressState, OwnAddressStatus, StatusView};
use when::takes;

const RPC_CH_SYSTEM: &str = "system";
const RPC_CH_OUTBOUND: &str = "outbound";
/// The password is read again this often, and on `VAULT_SECRET_CHANGED`.
const VAULT_REFRESH_INTERVAL: Duration = Duration::from_secs(60);
/// The first wait before a session is opened again; it doubles up to [`RECONNECT_MAX`].
const RECONNECT_FIRST: Duration = Duration::from_secs(5);
const RECONNECT_MAX: Duration = Duration::from_secs(60);
/// A mail larger than this is read by its header only, its body named as not read.
const MAX_MAIL_BYTES: u32 = 64 * 1024 * 1024;
/// A failed registration of the mailbox's address is tried again this often.
const OWN_ADDRESS_RETRY: Duration = Duration::from_secs(60);
/// A failing SMTP server is checked again this often.
const SMTP_RECHECK: Duration = Duration::from_secs(60);
/// A reply's sending is tried at most this many times while the failure may pass.
const SEND_ATTEMPTS: u32 = 3;
/// A mail the router did not take is offered again after this long.
const RETRY_UNTAKEN: Duration = Duration::from_secs(30);

/// The node's environment, as the orchestrator launches it.
struct Env {
    node_name: String,
    node_version: String,
    router_socket: PathBuf,
    uuid_persistence_dir: PathBuf,
    config_dir: PathBuf,
    /// The hive of `<name>@<hive>`: the identity SHM's.
    hive: String,
    ttl: u32,
    dedup_ttl_ms: u64,
    dedup_max_entries: usize,
    /// Where provisions and the address's registration go: the primary's identity.
    identity_target: String,
    identity_timeout_ms: u64,
    blob_root: Option<PathBuf>,
}

fn env(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

impl Env {
    fn read() -> Self {
        let node_name = env(FLUXBEE_NODE_NAME_ENV).unwrap_or_else(|| "IO.imap.local".to_string());
        let hive = node_name
            .split_once('@')
            .map(|(_, hive)| hive.trim().to_string())
            .filter(|hive| !hive.is_empty())
            .unwrap_or_else(|| "motherbee".to_string());
        Self {
            node_version: env("NODE_VERSION").unwrap_or_else(|| "0.1".to_string()),
            router_socket: PathBuf::from(
                env("ROUTER_SOCKET").unwrap_or_else(|| "/var/run/fluxbee/routers".to_string()),
            ),
            uuid_persistence_dir: PathBuf::from(
                env("UUID_PERSISTENCE_DIR")
                    .unwrap_or_else(|| "/var/lib/fluxbee/state/nodes".to_string()),
            ),
            config_dir: PathBuf::from(
                env("CONFIG_DIR").unwrap_or_else(|| "/etc/fluxbee".to_string()),
            ),
            ttl: env("IO_IMAP_TTL")
                .and_then(|value| value.parse().ok())
                .unwrap_or(16),
            dedup_ttl_ms: env("IO_IMAP_DEDUP_TTL_MS")
                .and_then(|value| value.parse().ok())
                .unwrap_or(600_000),
            dedup_max_entries: env("IO_IMAP_DEDUP_MAX_ENTRIES")
                .and_then(|value| value.parse().ok())
                .unwrap_or(50_000),
            // A provision is the primary's to answer (FINDINGS A-372), as io.wapp asks it.
            identity_target: env("IO_IMAP_IDENTITY_TARGET")
                .unwrap_or_else(|| "SY.identity@motherbee".to_string()),
            identity_timeout_ms: env("IO_IMAP_IDENTITY_TIMEOUT_MS")
                .and_then(|value| value.parse().ok())
                .unwrap_or(10_000),
            blob_root: env("BLOB_ROOT").map(PathBuf::from),
            hive,
            node_name,
        }
    }
}

/// The host the node runs on, as `EHLO` names it.
fn ehlo_name() -> String {
    let raw = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .ok()
        .or_else(|| env("HOSTNAME"))
        .unwrap_or_default();
    let name: String = raw
        .trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '.')
        .collect();
    if name.is_empty() {
        "localhost".to_string()
    } else {
        name
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or_default()
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}

/// Where the mailbox's history ends for the ED, as the log says it.
fn take_bound(settings: &MailSettings) -> String {
    match settings.take_since {
        Some(take_since) => format!("io.take_since {}", take_since.to_rfc3339()),
        None => format!("the last {TAKE_WINDOW_DAYS} days (no io.take_since)"),
    }
}

/// The log line that says which mails the node takes: at start, and at each new config.
fn log_take_bound(settings: Option<&MailSettings>) {
    match settings {
        Some(settings) if settings.take_since.is_some() => tracing::info!(
            take_since = %take_bound(settings),
            "the node takes the mails that arrived at or after io.take_since"
        ),
        Some(settings) => tracing::info!(
            take_since = %take_bound(settings),
            "no io.take_since: the node takes the mails of the last {TAKE_WINDOW_DAYS} days"
        ),
        None => {}
    }
}

/// The mailbox's password, as the vault holds it.
#[derive(Clone, PartialEq, Eq)]
struct Password(String);

impl std::fmt::Debug for Password {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Password(<redacted>)")
    }
}

/// What a mail became.
enum Taken {
    /// The router took its message.
    Sent,
    /// It was taken before (the dedup cache knows it).
    Duplicate,
    /// It cannot become a message: no sender, or unreadable.
    Unusable,
    /// The person is not confirmed: left untaken.
    Waiting,
    /// The router did not take its message: left untaken.
    NotSent,
}

struct Node {
    env: Env,
    dispatcher: Arc<RouterDispatcher>,
    control_plane: RwLock<IoControlPlaneState>,
    control_metrics: IoControlPlaneMetrics,
    contract: Arc<dyn IoAdapterConfigContract>,
    password: RwLock<Option<Password>>,
    /// Bumped by a new config or a new password: a reading session opened before ends.
    generation: AtomicU64,
    status: StatusView,
    identity: Arc<dyn IdentityResolver>,
    provisioner: Arc<dyn IdentityProvisioner>,
    provision_config: IdentityProvisionConfig,
    inbound: Mutex<InboundProcessor>,
    loop_bound: std::sync::Mutex<LoopBound>,
    blob: BlobToolkit,
    blob_bounds: IoTextBlobConfig,
    /// Wakes the reading session: a new config or password, the person confirmed.
    reader_wake: Notify,
    vault_wake: Notify,
    /// The ILK this node runs as: the writer of the notices it writes itself.
    self_ilk_id: Option<String>,
    self_tenant_id: Option<String>,
    ehlo_name: String,
    /// The last registration of the mailbox's address: when it was tried.
    own_address_tried: std::sync::Mutex<Option<Instant>>,
    /// The last SMTP check: the generation it ran under, and when.
    smtp_checked: std::sync::Mutex<Option<(u64, Instant)>>,
}

impl Node {
    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// A new config or password: the reading session starts again with it.
    fn changed(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.reader_wake.notify_one();
    }

    /// The settings of the effective config, while the node is configured.
    async fn settings(&self) -> Option<MailSettings> {
        let state = self.control_plane.read().await;
        if state.current_state != IoNodeLifecycleState::Configured {
            return None;
        }
        state
            .effective_config
            .as_ref()
            .and_then(|effective| MailSettings::from_effective(effective).ok())
    }

    async fn password(&self) -> Option<String> {
        self.password
            .read()
            .await
            .as_ref()
            .map(|password| password.0.clone())
    }

    fn people(&self) -> People<'_> {
        People {
            identity: self.identity.as_ref(),
            tenant: self.self_tenant_id.as_deref(),
        }
    }

    fn login<'a>(&self, settings: &'a MailSettings, password: &'a str) -> Login<'a> {
        Login {
            server: &settings.imap,
            username: &settings.username,
            password,
            tls_fingerprint: settings.tls_fingerprint.as_deref(),
        }
    }

    fn submission<'a>(&'a self, settings: &'a MailSettings, password: &'a str) -> Submission<'a> {
        Submission {
            server: &settings.smtp,
            username: &settings.username,
            password,
            tls_fingerprint: settings.tls_fingerprint.as_deref(),
            ehlo_name: &self.ehlo_name,
        }
    }

    async fn wait(&self, at_most: Duration) {
        tokio::select! {
            _ = tokio::time::sleep(at_most) => {}
            _ = self.reader_wake.notified() => {}
        }
    }

    // --- The password (the family's vault_ref pattern) ---

    async fn refresh_password(&self, vault: &VaultClient) {
        let key = self.settings().await.map(|settings| settings.vault_key);
        let Some(key) = key else {
            return;
        };
        let password = match vault.get(&key, Duration::from_secs(5)).await {
            Ok(response) => {
                let resource_type = response
                    .metadata
                    .as_ref()
                    .and_then(|metadata| metadata.resource_type.as_deref());
                let password = response
                    .value
                    .as_ref()
                    .and_then(|value| value.get("password"))
                    .and_then(Value::as_str)
                    .filter(|password| !password.is_empty())
                    .map(|password| Password(password.to_string()));
                if resource_type != Some(IMAP_RESOURCE_TYPE) {
                    tracing::warn!(vault_key = %key, resource_type = ?resource_type, "the vault key is not of resource_type imap; no password");
                    None
                } else if password.is_none() {
                    tracing::warn!(vault_key = %key, "the vault's imap secret has no password; no password");
                    None
                } else {
                    password
                }
            }
            Err(VaultError::Service { code, .. }) if code == "KEY_NOT_FOUND" => {
                tracing::warn!(vault_key = %key, "the vault holds no such key; no password");
                None
            }
            Err(error) => {
                tracing::warn!(vault_key = %key, error = %error, "the vault did not answer; the password stays");
                return;
            }
        };
        let mut held = self.password.write().await;
        if *held != password {
            tracing::info!(vault_key = %key, present = password.is_some(), "the mailbox's password changed");
            *held = password;
            drop(held);
            self.changed();
        }
    }

    // --- The person, and the mailbox's address on it ---

    async fn sync_person(&self) {
        let person =
            extract_runtime_person_ilk(self.control_plane.read().await.effective_config.as_ref());
        let before = self.status.confirmed_person();
        let status = {
            let mut processor = self.inbound.lock().await;
            processor.set_person_ilk(person);
            processor.refresh_person_ilk(self.identity.as_ref())
        };
        self.status.set_person(status);
        let after = self.status.confirmed_person();
        if after.is_some() && after != before {
            self.reader_wake.notify_one();
        }
    }

    /// The mailbox's address registered on the person once identity confirms it, and again for
    /// another person or address; a failure tried again, a refusal not.
    async fn register_own_address_when_due(&self) {
        let Some(settings) = self.settings().await else {
            self.status.set_own_address(None);
            return;
        };
        let Some(person) = self.status.confirmed_person() else {
            let configured = self.status.person();
            self.status
                .set_own_address(configured.map(|configured| OwnAddressStatus {
                    address: settings.address.clone(),
                    person_ilk: configured.ilk,
                    state: OwnAddressState::Pending,
                    detail: Some("waiting for identity to confirm the person".to_string()),
                }));
            return;
        };
        let current = self.status.own_address();
        let same = current
            .as_ref()
            .is_some_and(|own| own.person_ilk == person && own.address == settings.address);
        let due = match current.as_ref().map(|own| own.state) {
            Some(OwnAddressState::Registered | OwnAddressState::Refused) if same => false,
            Some(OwnAddressState::Failed) if same => self
                .own_address_tried
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_none_or(|at| at.elapsed() >= OWN_ADDRESS_RETRY),
            _ => true,
        };
        if !due {
            return;
        }
        *self
            .own_address_tried
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        let outcome = register_own_address(
            &self.dispatcher,
            &self.provision_config,
            &person,
            MAIL_CHANNEL,
            &settings.address,
        )
        .await;
        let (state, detail) = match outcome {
            Ok(registered) => {
                tracing::info!(
                    person_ilk = %person,
                    ich_id = %registered.ich_id,
                    owner = ?registered.owner_l2_name,
                    "the mailbox's address is registered on the person it carries"
                );
                (OwnAddressState::Registered, None)
            }
            Err(IdentityError::Other(reason)) if reason.contains("rejected") => {
                tracing::warn!(person_ilk = %person, reason = %reason, "identity refused the mailbox's address on the person; it is not tried again until the person or the address changes");
                (OwnAddressState::Refused, Some(reason))
            }
            Err(error) => {
                tracing::warn!(person_ilk = %person, error = %error, "the mailbox's address could not be registered on the person; it is tried again");
                (OwnAddressState::Failed, Some(error.to_string()))
            }
        };
        self.status.set_own_address(Some(OwnAddressStatus {
            address: settings.address,
            person_ilk: person,
            state,
            detail,
        }));
    }

    // --- Reading ---

    /// SMTP checked once per config and password, and again while it fails.
    async fn check_smtp(&self, settings: &MailSettings, password: &str, generation: u64) {
        let smtp_ok = self
            .status
            .smtp()
            .is_some_and(|smtp| smtp.state == ConnectionState::Connected);
        let last = *self
            .smtp_checked
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let due = match last {
            None => true,
            Some((checked, _)) if checked != generation => true,
            Some((_, at)) => !smtp_ok && at.elapsed() >= SMTP_RECHECK,
        };
        if !due {
            return;
        }
        *self
            .smtp_checked
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some((generation, Instant::now()));
        match smtp::probe(&self.submission(settings, password)).await {
            Ok(()) => {
                if !smtp_ok {
                    tracing::info!(host = %settings.smtp.host, port = settings.smtp.port, "the SMTP server takes the login");
                }
                self.status
                    .set_smtp(Some(ConnectionStatus::new(ConnectionState::Connected)));
            }
            Err(error) => {
                tracing::warn!(host = %settings.smtp.host, port = settings.smtp.port, error = ?error, "the SMTP server does not take the login");
                self.status.set_smtp(Some(error.status("SMTP")));
            }
        }
    }

    fn smtp_failing(&self) -> bool {
        self.status
            .smtp()
            .is_some_and(|smtp| smtp.state != ConnectionState::Connected)
    }

    /// One reading session: opened, the inbox selected, its new mail taken whenever the person is
    /// confirmed, then IDLE (or a poll), until the config or the password changes. An error ends
    /// it.
    async fn read_session(
        &self,
        settings: &MailSettings,
        password: &str,
        generation: u64,
    ) -> Result<(), MailError> {
        self.status.set_imap(ConnectionStatus {
            detail: Some(format!(
                "connecting to {}:{}",
                settings.imap.host, settings.imap.port
            )),
            ..ConnectionStatus::new(ConnectionState::Connecting)
        });
        let mut session = mailbox::open(&self.login(settings, password)).await?;
        let inbox = mailbox::select_inbox(&mut session).await?;
        self.status
            .set_imap(ConnectionStatus::new(ConnectionState::Connected));
        self.status.set_inbox(inbox.idle, inbox.keywords);
        tracing::info!(
            host = %settings.imap.host,
            port = settings.imap.port,
            idle = inbox.idle,
            keywords = inbox.keywords,
            take_since = %take_bound(settings),
            "the mailbox is open"
        );
        // The UIDs the search finds that arrived before io.take_since: left unmarked, and not
        // looked at again in this session.
        let mut before_take_since: HashSet<u32> = HashSet::new();
        loop {
            self.check_smtp(settings, password, generation).await;
            if self.generation() != generation {
                mailbox::logout(session).await;
                return Ok(());
            }
            let mut look_again_soon = false;
            if self.status.confirmed_person().is_some() {
                look_again_soon = self
                    .take_new_mail(
                        &mut session,
                        settings,
                        inbox,
                        generation,
                        &mut before_take_since,
                    )
                    .await?;
            }
            let at_most = if look_again_soon {
                RETRY_UNTAKEN
            } else if self.smtp_failing() {
                SMTP_RECHECK
            } else {
                IDLE_RENEWAL
            };
            if inbox.idle {
                let (back, woken) = mailbox::idle(session, &self.reader_wake, at_most).await?;
                session = back;
                tracing::debug!(woken = ?woken, "the IDLE ended");
                if woken == Woken::Node && self.generation() != generation {
                    mailbox::logout(session).await;
                    return Ok(());
                }
            } else {
                let poll = Duration::from_secs(settings.poll_seconds).min(at_most);
                self.wait(poll).await;
                mailbox::noop(&mut session).await?;
            }
        }
    }

    /// The inbox's new mail taken, oldest first, each marked once the router took it: with
    /// `io.take_since`, the search asks from the day before it and each mail's INTERNALDATE makes
    /// the exact cut; without it, the search asks for the last `TAKE_WINDOW_DAYS` days. True when
    /// the router took one not, so the session looks again soon.
    async fn take_new_mail(
        &self,
        session: &mut ImapSession,
        settings: &MailSettings,
        inbox: Inbox,
        generation: u64,
        before_take_since: &mut HashSet<u32>,
    ) -> Result<bool, MailError> {
        let since = match settings.take_since {
            Some(take_since) => take_since.coarse_since(),
            None => mailbox::imap_date(SystemTime::now(), TAKE_WINDOW_DAYS),
        };
        self.status.checked(now_ms());
        let uids: Vec<u32> = mailbox::new_mail(session, inbox.keywords, &since)
            .await?
            .into_iter()
            .filter(|uid| !before_take_since.contains(uid))
            .collect();
        let facts = mailbox::mail_facts(session, &uids).await?;
        for uid in uids {
            if self.generation() != generation {
                return Ok(false);
            }
            let Some(facts) = facts.get(&uid) else {
                continue;
            };
            if settings.take_since.is_some() && facts.internal_secs.is_none() {
                tracing::warn!(
                    uid,
                    "the server names no INTERNALDATE for a mail; it is taken"
                );
            }
            if !takes(settings.take_since, facts.internal_secs) {
                tracing::debug!(uid, internal_secs = ?facts.internal_secs, "a mail that arrived before io.take_since; it is left");
                before_take_since.insert(uid);
                continue;
            }
            // A server that names no size: the mail is read whole.
            let size = facts.size.unwrap_or_default();
            let header_only = size > MAX_MAIL_BYTES;
            let Some(raw) = mailbox::fetch_mail(session, uid, header_only).await? else {
                continue;
            };
            match self.take_one(&raw, header_only, size, settings).await {
                Taken::Sent | Taken::Duplicate | Taken::Unusable => {
                    mailbox::mark_taken(session, uid, inbox.keywords).await?;
                }
                Taken::Waiting => break,
                Taken::NotSent => return Ok(true),
            }
        }
        Ok(false)
    }

    /// One mail to the conscious.
    async fn take_one(
        &self,
        raw: &[u8],
        header_only: bool,
        size: u32,
        settings: &MailSettings,
    ) -> Taken {
        let Some(mut parsed) = parse_mail(raw) else {
            tracing::warn!(
                bytes = raw.len(),
                "a mail that reads as no mail; it is marked and left"
            );
            return Taken::Unusable;
        };
        if header_only {
            parsed.text = format!(
                "[the mail's body was not read: it has {} MiB, above the {} MiB a mail may have]",
                u64::from(size) / (1024 * 1024),
                u64::from(MAX_MAIL_BYTES) / (1024 * 1024)
            );
            parsed.attachments.clear();
            parsed.html = None;
        }
        let people = self.people();
        let mapped = {
            let mut bound = self
                .loop_bound
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            map_mail(
                &parsed,
                &settings.address,
                &people,
                &mut bound,
                Instant::now(),
                &self.blob,
                &self.blob_bounds,
            )
        };
        let mapped = match mapped {
            Ok(mapped) => mapped,
            Err(Unmappable::NoSender) => {
                tracing::warn!("a mail with no sender; it is marked and left");
                return Taken::Unusable;
            }
            Err(Unmappable::Payload(error)) => {
                // Its text goes to a blob when it is long: a blob store that fails now may not
                // later.
                tracing::warn!(error = %error, "a mail whose message could not be built; it stays unmarked");
                return Taken::NotSent;
            }
        };
        let notice = mapped.notice;
        let thread_id = mapped.thread_id.clone();
        let skipped = mapped.skipped.len();
        let outcome = {
            let mut processor = self.inbound.lock().await;
            let outcome = processor
                .process_inbound_with_context(
                    self.identity.as_ref(),
                    Some(self.provisioner.as_ref()),
                    mapped.identity_input,
                    settings.dst_node.clone(),
                    &mapped.dedup_key,
                    mapped.meta_context,
                    mapped.payload,
                )
                .await;
            self.status.set_person(processor.person_ilk_status());
            outcome
        };
        match outcome {
            InboundOutcome::SendNow(mut message) => {
                finish_message(&mut message, &settings.address, &people);
                let trace_id = message.routing.trace_id.clone();
                match self.dispatcher.sender_snapshot().send(message).await {
                    Ok(()) => {
                        tracing::info!(%trace_id, %thread_id, notice = ?notice, skipped_attachments = skipped, "a mail went to the conscious");
                        Taken::Sent
                    }
                    Err(error) => {
                        tracing::error!(%trace_id, error = ?error, "the router did not take a mail's message; the mail stays unmarked");
                        Taken::NotSent
                    }
                }
            }
            InboundOutcome::DroppedDuplicate => {
                tracing::debug!(%thread_id, "a mail taken before; it is marked");
                Taken::Duplicate
            }
            InboundOutcome::PersonUnconfirmed { reason } => {
                tracing::debug!(%reason, "the person is not confirmed; the mail stays unmarked");
                Taken::Waiting
            }
        }
    }

    // --- Sending ---

    /// The ED's name, as identity holds it.
    async fn person_name(&self) -> Option<String> {
        let person = self
            .status
            .confirmed_person()
            .or_else(|| self.status.person().map(|configured| configured.ilk))?;
        self.identity
            .ilk_entry(&person)
            .ok()
            .flatten()
            .and_then(|entry| entry.display_name)
            .filter(|name| !name.trim().is_empty())
    }

    /// The conscious's reply, as a mail: the previous mail quoted, sent over SMTP, its copy in
    /// Sent, its answers counted in the loop bound.
    async fn send_reply(&self, message: &Message) {
        let trace_id = message.routing.trace_id.clone();
        let resolved = match resolve_text_v1_text_only_for_outbound(
            &self.blob,
            &message.payload,
            true,
        )
        .await
        {
            Ok(resolved) => resolved,
            Err(error) => {
                tracing::warn!(%trace_id, code = %error.canonical_code(), "a reply whose text/v1 payload does not read is dropped");
                return;
            }
        };
        let (target, markdown, attachments_left) =
            match plan_reply(message, &resolved.text, resolved.attachment_count) {
                ReplyPlan::Send {
                    target,
                    markdown,
                    attachments_left,
                } => (target, markdown, attachments_left),
                ReplyPlan::Drop { reason } => {
                    tracing::warn!(%trace_id, %reason, "a reply is dropped");
                    return;
                }
            };
        if attachments_left > 0 {
            tracing::warn!(%trace_id, attachments = attachments_left, "a reply's attachments are not sent: sending attachments is left for later");
        }
        let (Some(settings), Some(password)) = (self.settings().await, self.password().await)
        else {
            tracing::error!(%trace_id, "a reply is lost: the node has no config or no password");
            return;
        };

        // The sending side's own session: IDLE is not disturbed.
        let mut session = match mailbox::open(&self.login(&settings, &password)).await {
            Ok(mut session) => match mailbox::examine_inbox(&mut session).await {
                Ok(()) => Some(session),
                Err(error) => {
                    tracing::warn!(%trace_id, error = ?error, "the inbox could not be examined: no quote and no copy in Sent");
                    mailbox::logout(session).await;
                    None
                }
            },
            Err(error) => {
                tracing::warn!(%trace_id, error = ?error, "no IMAP session for the reply: no quote and no copy in Sent");
                None
            }
        };
        let quote = match session.as_mut() {
            Some(session) => match mailbox::find_by_message_id(session, &target.message_id).await {
                Ok(Some(raw)) => parse_mail(&raw).and_then(|mail| ReplyQuote::of(&mail)),
                Ok(None) => {
                    tracing::info!(%trace_id, "the answered mail is not in the inbox; the reply quotes nothing");
                    None
                }
                Err(error) => {
                    tracing::warn!(%trace_id, error = ?error, "the answered mail could not be read; the reply quotes nothing");
                    None
                }
            },
            None => None,
        };
        let from_name = self.person_name().await;
        let built = match compose(
            &settings.address,
            from_name.as_deref(),
            &target,
            &markdown,
            quote.as_ref(),
            now_secs(),
        ) {
            Ok(built) => built,
            Err(error) => {
                tracing::warn!(%trace_id, error = %error, "a reply is dropped");
                if let Some(session) = session {
                    mailbox::logout(session).await;
                }
                return;
            }
        };

        let submission = self.submission(&settings, &password);
        let mut attempt = 0;
        let sent = loop {
            attempt += 1;
            match smtp::send(
                &submission,
                &settings.address,
                &built.recipients,
                &built.raw,
            )
            .await
            {
                Ok(delivered) => {
                    self.status
                        .set_smtp(Some(ConnectionStatus::new(ConnectionState::Connected)));
                    break Ok(delivered);
                }
                Err(error) => {
                    if error.is_connection_failure() {
                        self.status.set_smtp(Some(error.status("SMTP")));
                    }
                    if error.is_transient() && attempt < SEND_ATTEMPTS {
                        tracing::warn!(%trace_id, attempt, error = ?error, "a reply was not sent; it is tried again");
                        tokio::time::sleep(Duration::from_secs(5 * u64::from(attempt))).await;
                        continue;
                    }
                    tracing::error!(%trace_id, attempt, error = ?error, "a reply was not sent");
                    break Err(error);
                }
            }
        };
        // The recipients the server refused at `RCPT TO`: some of them, when the others got the
        // reply, or every one, when nobody did. Each is told to the conscious.
        let refused: &[(String, String)] = match &sent {
            Ok(delivered) => &delivered.refused,
            Err(MailError::RecipientsRefused(refused)) => refused,
            Err(_) => &[],
        };
        for (recipient, reply) in refused {
            tracing::warn!(%trace_id, %recipient, %reply, "the SMTP server refused a recipient of a reply");
        }
        self.tell_refusals(&settings, &built, refused, &trace_id)
            .await;
        let Ok(delivered) = sent else {
            if let Some(session) = session {
                mailbox::logout(session).await;
            }
            return;
        };
        let accepted: Vec<String> = built
            .recipients
            .iter()
            .filter(|recipient| {
                !delivered
                    .refused
                    .iter()
                    .any(|(refused, _)| refused == *recipient)
            })
            .cloned()
            .collect();
        record_answers(
            &mut self
                .loop_bound
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            &settings.address,
            &target,
            &accepted,
            Instant::now(),
        );
        match session.as_mut() {
            Some(open) => {
                let appended = match mailbox::sent_mailbox(open).await {
                    Ok(sent) => mailbox::append_seen(open, &sent, &built.raw).await,
                    Err(error) => Err(error),
                };
                if let Err(error) = appended {
                    tracing::warn!(%trace_id, error = ?error, "a reply was sent and its copy is not in Sent");
                }
            }
            None => {
                tracing::warn!(%trace_id, "a reply was sent and its copy is not in Sent: no IMAP session");
            }
        }
        if let Some(session) = session {
            mailbox::logout(session).await;
        }
        tracing::info!(%trace_id, message_id = %built.message_id, recipients = accepted.len(), quoted = quote.is_some(), "a reply was sent");
    }

    /// The conscious told of each recipient of `built` the server refused at the send (FINDINGS
    /// A-380), as it is of a delivery report: a `bounce` notice for each, in the reply's thread,
    /// through the inbound processor as a received mail's message goes, written by the node
    /// itself. A refusal told before is not told again.
    async fn tell_refusals(
        &self,
        settings: &MailSettings,
        built: &BuiltReply,
        refused: &[(String, String)],
        trace_id: &str,
    ) {
        if refused.is_empty() {
            return;
        }
        let Some(io_ilk) = self
            .self_ilk_id
            .as_deref()
            .filter(|ilk| !ilk.trim().is_empty())
        else {
            tracing::warn!(%trace_id, refused = refused.len(), "the node runs with no ILK of its own: the ED is not told of the recipients the server refused");
            return;
        };
        let people = self.people();
        let notices = match refusal_notices(
            built,
            refused,
            &settings.address,
            io_ilk,
            &people,
            &self.blob,
            &self.blob_bounds,
        ) {
            Ok(notices) => notices,
            Err(error) => {
                tracing::error!(%trace_id, %error, "the notices of the refused recipients could not be built; the ED is not told of them");
                return;
            }
        };
        for ((recipient, _), notice) in refused.iter().zip(notices) {
            let thread_id = notice.thread_id.clone();
            let outcome = {
                let mut processor = self.inbound.lock().await;
                let outcome = processor
                    .process_inbound_with_context(
                        self.identity.as_ref(),
                        // The node writes it: nobody to look up or provision.
                        None,
                        notice.identity_input,
                        settings.dst_node.clone(),
                        &notice.dedup_key,
                        notice.meta_context,
                        notice.payload,
                    )
                    .await;
                self.status.set_person(processor.person_ilk_status());
                outcome
            };
            match outcome {
                InboundOutcome::SendNow(mut message) => {
                    finish_refusal(&mut message, &settings.address, &people);
                    let notice_trace_id = message.routing.trace_id.clone();
                    match self.dispatcher.sender_snapshot().send(message).await {
                        Ok(()) => {
                            tracing::info!(%trace_id, %notice_trace_id, %recipient, %thread_id, "the conscious was told of a recipient the server refused");
                        }
                        Err(error) => {
                            tracing::error!(%trace_id, %recipient, error = ?error, "the router did not take the notice of a refused recipient; the ED is not told of it");
                        }
                    }
                }
                InboundOutcome::DroppedDuplicate => {
                    tracing::debug!(%trace_id, %recipient, "a refused recipient told before");
                }
                InboundOutcome::PersonUnconfirmed { reason } => {
                    tracing::warn!(%trace_id, %recipient, %reason, "the person is not confirmed: the ED is not told of a recipient the server refused");
                }
            }
        }
    }
}

// --- The tasks ---

async fn run_reader(node: Arc<Node>) {
    let mut delay = RECONNECT_FIRST;
    loop {
        let generation = node.generation();
        let (settings, password) = (node.settings().await, node.password().await);
        let (Some(settings), Some(password)) = (settings, password) else {
            let detail = if node.settings().await.is_none() {
                "the node is not configured"
            } else {
                "waiting for the mailbox's password in the vault"
            };
            node.status.set_imap(ConnectionStatus {
                detail: Some(detail.to_string()),
                ..ConnectionStatus::new(ConnectionState::Connecting)
            });
            node.wait(Duration::from_secs(30)).await;
            continue;
        };
        match node.read_session(&settings, &password, generation).await {
            Ok(()) => delay = RECONNECT_FIRST,
            Err(error) => {
                tracing::warn!(error = ?error, retry_in_secs = delay.as_secs(), "the mailbox's session ended");
                node.status.set_imap(error.status("IMAP"));
                node.wait(delay).await;
                delay = (delay * 2).min(RECONNECT_MAX);
            }
        }
    }
}

async fn run_person_loop(node: Arc<Node>) {
    loop {
        node.sync_person().await;
        node.register_own_address_when_due().await;
        tokio::time::sleep(PERSON_RECHECK_INTERVAL).await;
    }
}

async fn run_vault_loop(node: Arc<Node>, vault: Arc<VaultClient>) {
    let mut ticker = tokio::time::interval(VAULT_REFRESH_INTERVAL);
    ticker.tick().await;
    loop {
        tokio::select! {
            _ = ticker.tick() => {}
            _ = node.vault_wake.notified() => {}
        }
        node.refresh_password(&vault).await;
    }
}

async fn run_outbound_loop(node: Arc<Node>) -> Result<()> {
    let mut outbound = node
        .dispatcher
        .take_command_receiver(RPC_CH_OUTBOUND)
        .await
        .map_err(|error| anyhow::anyhow!("io-imap outbound receiver: {error}"))?;
    while let Some(message) = outbound.recv().await {
        node.send_reply(&message).await;
    }
    tracing::warn!("io-imap outbound channel closed");
    Ok(())
}

async fn run_control_loop(node: Arc<Node>) -> Result<()> {
    let control_src = node.dispatcher.sender_snapshot().uuid().to_string();
    let mut system = node
        .dispatcher
        .take_command_receiver(RPC_CH_SYSTEM)
        .await
        .map_err(|error| anyhow::anyhow!("io-imap system receiver: {error}"))?;
    while let Some(message) = system.recv().await {
        let sender = node.dispatcher.sender_snapshot();
        if is_node_status_request(&message) {
            let payload = node_status_payload(&*node.control_plane.read().await, &node.status);
            sender
                .send(node_status_reply(&control_src, &message, payload))
                .await?;
            continue;
        }
        if is_system_kind(&message.meta.msg_type)
            && message
                .meta
                .msg
                .as_deref()
                .is_some_and(|msg| msg.eq_ignore_ascii_case(MSG_VAULT_SECRET_CHANGED))
        {
            let ours = message
                .payload
                .get("resource_type")
                .and_then(Value::as_str)
                .is_some_and(|resource| resource.eq_ignore_ascii_case(IMAP_RESOURCE_TYPE));
            if ours {
                tracing::info!(trace_id = %message.routing.trace_id, "VAULT_SECRET_CHANGED (imap): the password is read again");
                node.vault_wake.notify_one();
            }
            continue;
        }
        let answer = handle_control_plane(
            &message,
            &node.env.node_name,
            &control_src,
            &node.control_plane,
            &node.control_metrics,
            node.contract.as_ref(),
            &node.status,
        )
        .await;
        if let Some(answer) = answer {
            sender.send(answer.reply).await?;
            if answer.config_applied {
                let settings = node.settings().await;
                log_take_bound(settings.as_ref());
                if let Some(settings) = settings {
                    node.loop_bound
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .set_config(settings.loop_bound);
                }
                node.changed();
                node.vault_wake.notify_one();
                let node = node.clone();
                tokio::spawn(async move {
                    node.sync_person().await;
                    node.register_own_address_when_due().await;
                });
            }
        }
    }
    tracing::warn!("io-imap system channel closed");
    Ok(())
}

fn rpc_profile() -> Result<OperationalRouteProfile, fluxbee_sdk::RpcError> {
    OperationalRouteProfile::builder()
        .command_channel(RPC_CH_SYSTEM)
        .command_channel(RPC_CH_OUTBOUND)
        .post_pending_rule(
            RouteMatch::any_msg_type(SYSTEM_KIND),
            RouteTarget::Command(RPC_CH_SYSTEM),
        )
        // Everything else that comes to the node is a reply to send.
        .post_pending_rule(RouteMatch::Any, RouteTarget::Command(RPC_CH_OUTBOUND))
        .build()
}

#[tokio::main]
async fn main() -> Result<()> {
    let env = Env::read();
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new("info,io_imap=info,io_common=info,fluxbee_sdk=info")
    });
    fluxbee_sdk::logging::fmt().with_env_filter(filter).init();

    let self_ilk_id = fluxbee_sdk::read_self_ilk_from_env();
    let self_tenant_id = fluxbee_sdk::read_self_tenant_from_env();
    tracing::info!(node_name = %env.node_name, self_ilk_id = ?self_ilk_id, self_tenant_id = ?self_tenant_id, "io-imap starting");

    let dispatcher = RouterDispatcher::connect_with_retry(
        NodeConfig {
            name: env.node_name.clone(),
            router_socket: env.router_socket.clone(),
            uuid_persistence_dir: env.uuid_persistence_dir.clone(),
            uuid_mode: NodeUuidMode::Persistent,
            config_dir: env.config_dir.clone(),
            version: env.node_version.clone(),
        },
        Duration::from_secs(1),
        rpc_profile().map_err(|error| anyhow::anyhow!("io-imap rpc profile: {error}"))?,
    )
    .await?;
    tracing::info!(full_name = %dispatcher.sender_snapshot().full_name(), "connected to router");

    let contract: Arc<dyn IoAdapterConfigContract> = Arc::new(IoImapAdapterConfigContract);
    let boot = bootstrap_io_control_plane_state(&env.node_name, contract.as_ref()).unwrap_or_else(
        |error| {
            tracing::warn!(error = %error, "the control plane did not boot; UNCONFIGURED");
            IoControlPlaneState::default()
        },
    );
    let boot_person = extract_runtime_person_ilk(boot.effective_config.as_ref());
    let boot_settings = boot
        .effective_config
        .as_ref()
        .and_then(|effective| MailSettings::from_effective(effective).ok());
    log_take_bound(boot_settings.as_ref());
    let loop_bound = boot_settings
        .as_ref()
        .map(|settings| settings.loop_bound)
        .unwrap_or_default();

    let mut blob_runtime = IoBlobRuntimeConfig::default();
    if let Some(root) = env.blob_root.clone() {
        blob_runtime.blob_root = root;
    }
    let blob = blob_runtime
        .build_toolkit()
        .map_err(|error| anyhow::anyhow!("io-imap blob toolkit: {error}"))?;
    let provision_config = IdentityProvisionConfig {
        target: env.identity_target.clone(),
        timeout: Duration::from_millis(env.identity_timeout_ms),
    };
    let identity: Arc<dyn IdentityResolver> = Arc::new(ShmIdentityResolver::new(&env.hive));
    let provisioner: Arc<dyn IdentityProvisioner> = Arc::new(FluxbeeIdentityProvisioner::new(
        dispatcher.clone(),
        provision_config.clone(),
    ));
    let inbound = InboundProcessor::new(
        dispatcher.sender_snapshot().uuid().to_string(),
        InboundConfig {
            ttl: env.ttl,
            dedup_ttl: Duration::from_millis(env.dedup_ttl_ms),
            dedup_max_entries: env.dedup_max_entries,
            dst_node: None,
            person_ilk: boot_person,
            self_ilk_id: self_ilk_id.clone(),
            // A mail stays in its mailbox until the node can say whose mailbox it is.
            require_person: true,
            provision_on_miss: true,
            blob_runtime: Some(blob_runtime.clone()),
            self_tenant_id: self_tenant_id.clone(),
        },
    );
    let vault = match (
        self_ilk_id.as_deref(),
        env.node_name
            .split('@')
            .nth(1)
            .filter(|hive| !hive.is_empty()),
    ) {
        (Some(ilk), Some(_)) => Some(Arc::new(VaultClient::for_primary(
            dispatcher.clone(),
            VaultCallerOwned::new(ilk.to_string(), env.node_name.clone()),
        ))),
        _ => {
            tracing::warn!("FLUXBEE_NODE_ILK_ID or the hive is missing: no vault, no password");
            None
        }
    };

    let node = Arc::new(Node {
        control_metrics: IoControlPlaneMetrics::with_initial_state(
            boot.current_state.as_str(),
            boot.config_version,
        ),
        control_plane: RwLock::new(boot),
        contract,
        password: RwLock::new(None),
        generation: AtomicU64::new(0),
        status: StatusView::default(),
        identity,
        provisioner,
        provision_config,
        inbound: Mutex::new(inbound),
        loop_bound: std::sync::Mutex::new(LoopBound::new(loop_bound)),
        blob,
        blob_bounds: blob_runtime.text_v1.clone(),
        reader_wake: Notify::new(),
        vault_wake: Notify::new(),
        self_ilk_id,
        self_tenant_id,
        ehlo_name: ehlo_name(),
        own_address_tried: std::sync::Mutex::new(None),
        smtp_checked: std::sync::Mutex::new(None),
        dispatcher,
        env,
    });

    if let Some(vault) = vault.as_ref() {
        node.refresh_password(vault).await;
    }
    node.sync_person().await;
    if let Some(vault) = vault {
        tokio::spawn(run_vault_loop(node.clone(), vault));
    }
    tokio::spawn(run_person_loop(node.clone()));
    tokio::spawn(run_reader(node.clone()));
    tokio::spawn(run_outbound_loop(node.clone()));
    run_control_loop(node).await
}
