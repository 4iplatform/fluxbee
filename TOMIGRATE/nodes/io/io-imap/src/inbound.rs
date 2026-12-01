//! A received mail as the message the conscious gets (docs/digital-executive-v1-stage-4.md §3.4):
//! its text/v1 payload, its `meta.context.io`, its notice, and who wrote it, for io-common's
//! inbound processor to provision the sender and stamp the person the node carries.

use std::time::Instant;

use fluxbee_sdk::blob::BlobToolkit;
use fluxbee_sdk::protocol::Message;
use fluxbee_sdk::DEFAULT_ROOT_TENANT_ID;
use io_common::identity::{IdentityResolver, ResolveOrCreateInput};
use io_common::reliability::dedup_key;
use io_common::text_v1_blob::{build_text_v1_inbound_payload, IoTextBlobConfig};
use io_mail::attachments::{store_attachments, SkippedAttachment};
use io_mail::content::agent_content;
use io_mail::context::{
    mail_io_context, mail_people, notice_for, reply_target_of, LoopBoundHit, MailContextFacts,
};
use io_mail::loop_bound::LoopBound;
use io_mail::place::place_of;
use io_mail::thread::{thread_id, thread_root};
use io_mail::{NoticeKind, ParsedMail, MAIL_CHANNEL};
use serde_json::{json, Value};

/// The identity channel of a Fluxbee Cloud login, whose address is an email.
const CLOUD_CHANNEL: &str = "cloud";

/// The names identity's shared memory holds for addresses (§3.2: "with the names that identity's
/// shared memory already holds; no temporary person is made for them"), read without asking
/// identity: an ED's address (the installation's scope), a Cloud login, a person of the tenant.
pub struct People<'a> {
    pub identity: &'a dyn IdentityResolver,
    pub tenant: Option<&'a str>,
}

impl People<'_> {
    fn ilk_of(&self, channel: &str, address: &str, scope: &str) -> Option<String> {
        self.identity
            .lookup(&ResolveOrCreateInput {
                channel: channel.to_string(),
                external_id: address.to_string(),
                src_ilk_override: None,
                tenant_id: Some(scope.to_string()),
                tenant_hint: None,
                attributes: json!({}),
                ilk_type: None,
            })
            .ok()
            .flatten()
    }

    /// The name identity holds for `address`, if it knows the address.
    pub fn name_of(&self, address: &str) -> Option<String> {
        let mut found = vec![
            self.ilk_of(MAIL_CHANNEL, address, DEFAULT_ROOT_TENANT_ID),
            self.ilk_of(CLOUD_CHANNEL, address, DEFAULT_ROOT_TENANT_ID),
        ];
        if let Some(tenant) = self.tenant.filter(|tenant| !tenant.trim().is_empty()) {
            found.push(self.ilk_of(MAIL_CHANNEL, address, tenant));
        }
        found.into_iter().flatten().find_map(|ilk| {
            self.identity
                .ilk_entry(&ilk)
                .ok()
                .flatten()
                .and_then(|entry| entry.display_name)
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty())
        })
    }

    /// Whether `ilk` is an ED: identity's virtual flag.
    pub fn is_ed(&self, ilk: &str) -> bool {
        self.identity
            .ilk_entry(ilk)
            .ok()
            .flatten()
            .is_some_and(|entry| entry.is_virtual)
    }
}

/// A mail ready for the inbound processor, or the notice of a reply's refused recipient
/// (`crate::outbound::refusal_notices`).
#[derive(Debug, Clone)]
pub struct InboundMail {
    pub identity_input: ResolveOrCreateInput,
    pub dedup_key: String,
    /// `{"io": {...}}`.
    pub meta_context: Value,
    pub payload: Value,
    pub notice: Option<NoticeKind>,
    pub thread_id: String,
    pub skipped: Vec<SkippedAttachment>,
}

/// Why a mail cannot become a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unmappable {
    /// It names no sender: there is nobody to provision.
    NoSender,
    /// Its text/v1 payload could not be built.
    Payload(String),
}

/// `parsed`, received in `mailbox`, as the processor's inputs: its sender to look up or
/// provision (`email`, the address, a human), its context and notice (the loop bound read at
/// `now`), its attachments stored as blobs and the rest named, its text.
pub fn map_mail(
    parsed: &ParsedMail,
    mailbox: &str,
    people: &People<'_>,
    loop_bound: &mut LoopBound,
    now: Instant,
    blob: &BlobToolkit,
    bounds: &IoTextBlobConfig,
) -> Result<InboundMail, Unmappable> {
    let sender = parsed.from.as_ref().ok_or(Unmappable::NoSender)?;
    let place = place_of(parsed, mailbox);
    let thread_id = thread_id(mailbox, &thread_root(parsed));
    let hit = loop_bound
        .is_bound(&thread_id, &sender.address, now)
        .then(|| {
            let config = loop_bound.config();
            LoopBoundHit {
                address: sender.address.clone(),
                answers: config.answers,
                minutes: config.minutes,
            }
        });
    let notice = notice_for(parsed, place, hit.as_ref());
    let stored = store_attachments(blob, parsed, bounds);
    let content = agent_content(parsed, &stored.skipped);
    let payload = build_text_v1_inbound_payload(blob, bounds, &content, stored.inputs())
        .map_err(|error| Unmappable::Payload(error.to_string()))?;
    let (to, cc) = mail_people(parsed, &|address| people.name_of(address));
    let reply_target = notice.is_none().then(|| reply_target_of(parsed, mailbox));
    let notice_kind = notice.as_ref().map(|notice| notice.kind);
    let io = mail_io_context(
        parsed,
        &MailContextFacts {
            mailbox: mailbox.to_string(),
            thread_id: thread_id.clone(),
            sender_is_ed: false,
            to,
            cc,
            notice,
            reply_target,
        },
    );
    Ok(InboundMail {
        identity_input: ResolveOrCreateInput {
            channel: MAIL_CHANNEL.to_string(),
            external_id: sender.address.clone(),
            src_ilk_override: None,
            // The processor fills in the node's own tenant.
            tenant_id: None,
            tenant_hint: None,
            attributes: json!({"name": sender.name}),
            ilk_type: Some("human".to_string()),
        },
        dedup_key: dedup_key(MAIL_CHANNEL, &mailbox.to_ascii_lowercase(), &parsed.id()),
        meta_context: json!({"io": io}),
        payload,
        notice: notice_kind,
        thread_id,
        skipped: stored.skipped,
    })
}

/// The message the processor built, finished: its `meta.ich` is the mailbox's channel
/// (`email://<address>`), and its context says whether the sender identity names is an ED.
pub fn finish_message(message: &mut Message, mailbox: &str, people: &People<'_>) {
    let sender = message.meta.src_ilk.clone();
    finish_mail_message(message, mailbox, people, sender.as_deref());
}

/// `finish_message` with the ILK of the mail's sender given: a received mail's is the message's
/// `src_ilk`, and a refusal's, whose mail is the ED's own reply, its `dst_ilk`
/// (`crate::outbound::finish_refusal`).
pub(crate) fn finish_mail_message(
    message: &mut Message,
    mailbox: &str,
    people: &People<'_>,
    sender_ilk: Option<&str>,
) {
    message.meta.ich = Some(format!("{MAIL_CHANNEL}://{}", mailbox.to_ascii_lowercase()));
    let is_ed = sender_ilk.is_some_and(|ilk| people.is_ed(ilk));
    if let Some(sender) = message
        .meta
        .context
        .as_mut()
        .and_then(|context| context.pointer_mut("/io/sender"))
    {
        sender["ed"] = json!(is_ed);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use fluxbee_sdk::identity::IdentityIlkOption;
    use fluxbee_sdk::protocol::Destination;
    use io_common::identity::{IdentityError, IdentityProvisioner};
    use io_common::inbound::{InboundConfig, InboundOutcome, InboundProcessor};
    use io_mail::loop_bound::LoopBoundConfig;
    use io_mail::parse_mail;
    use std::any::Any;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::Duration;

    pub(crate) const ED: &str = "ilk:9c4e2a10-0000-4b1c-8d2e-0000000000ed";
    pub(crate) const OTHER_ED: &str = "ilk:9c4e2a10-0000-4b1c-8d2e-0000000000ee";
    pub(crate) const IO_ILK: &str = "ilk:9c4e2a10-0000-4b1c-8d2e-000000000010";
    pub(crate) const JUAN: &str = "ilk:9c4e2a10-0000-4b1c-8d2e-00000000000a";
    pub(crate) const TENANT: &str = "tnt:9c4e2a10-0000-4b1c-8d2e-0000000000aa";
    pub(crate) const CONSCIOUS: &str = "AI.laura@worker1";
    pub(crate) const MAILBOX: &str = "laura@lab.test";

    fn entry(
        ilk: &str,
        name: Option<&str>,
        works_for: Option<&str>,
        virtual_: bool,
    ) -> IdentityIlkOption {
        IdentityIlkOption {
            ilk_id: ilk.to_string(),
            tenant_id: TENANT.to_string(),
            display_name: name.map(str::to_string),
            handler_node: None,
            registration_status: "complete".to_string(),
            ilk_type: "human".to_string(),
            role_hash: None,
            skill_hashes: Vec::new(),
            handbook_hashes: Vec::new(),
            personality_hash: None,
            is_virtual: virtual_,
            works_for: works_for.map(str::to_string),
            work_role: works_for.map(|_| "channel".to_string()),
            document_hash: None,
        }
    }

    /// Identity's shared memory, as a test sets it: channels by (scope, type, address), and
    /// entries. The IO works for the ED, as its channel.
    pub(crate) struct Region {
        channels: Mutex<HashMap<(String, String, String), String>>,
        entries: Mutex<HashMap<String, IdentityIlkOption>>,
    }

    impl Region {
        pub(crate) fn new() -> Self {
            let region = Self {
                channels: Mutex::new(HashMap::new()),
                entries: Mutex::new(HashMap::new()),
            };
            region.put(entry(IO_ILK, None, Some(ED), false));
            region.put(entry(ED, Some("Laura"), None, true));
            region.channel(DEFAULT_ROOT_TENANT_ID, "email", MAILBOX, ED);
            region
        }

        pub(crate) fn put(&self, entry: IdentityIlkOption) {
            self.entries
                .lock()
                .unwrap()
                .insert(entry.ilk_id.clone(), entry);
        }

        pub(crate) fn channel(&self, scope: &str, channel: &str, address: &str, ilk: &str) {
            self.channels.lock().unwrap().insert(
                (scope.to_string(), channel.to_string(), address.to_string()),
                ilk.to_string(),
            );
        }
    }

    impl IdentityResolver for Region {
        fn as_any(&self) -> &dyn Any {
            self
        }

        fn lookup(&self, input: &ResolveOrCreateInput) -> Result<Option<String>, IdentityError> {
            Ok(self
                .channels
                .lock()
                .unwrap()
                .get(&(
                    input.tenant_id.clone().unwrap_or_default(),
                    input.channel.clone(),
                    input.external_id.clone(),
                ))
                .cloned())
        }

        fn ilk_entry(&self, ilk_id: &str) -> Result<Option<IdentityIlkOption>, IdentityError> {
            Ok(self.entries.lock().unwrap().get(ilk_id).cloned())
        }
    }

    /// Identity's provisioning, as §1.3 answers it: an ED's address in the installation's scope
    /// finds the ED; anybody else is a new person, Juan here.
    struct Provisioning<'a>(&'a Region);

    #[async_trait::async_trait]
    impl IdentityProvisioner for Provisioning<'_> {
        async fn provision(
            &self,
            input: &ResolveOrCreateInput,
        ) -> Result<Option<String>, IdentityError> {
            let installation = ResolveOrCreateInput {
                tenant_id: Some(DEFAULT_ROOT_TENANT_ID.to_string()),
                ..input.clone()
            };
            Ok(Some(
                self.0
                    .lookup(&installation)?
                    .unwrap_or_else(|| JUAN.to_string()),
            ))
        }
    }

    pub(crate) fn blob() -> (BlobToolkit, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "io-imap-blobs-{}-{}",
            std::process::id(),
            uuid_like()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let blob = BlobToolkit::new(fluxbee_sdk::blob::BlobConfig {
            blob_root: root.clone(),
            name_max_chars: fluxbee_sdk::blob::BLOB_NAME_MAX_CHARS,
            max_blob_bytes: None,
        })
        .unwrap();
        (blob, root)
    }

    fn uuid_like() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    pub(crate) fn processor() -> InboundProcessor {
        InboundProcessor::new(
            "uuid-io",
            InboundConfig {
                dst_node: Some(CONSCIOUS.to_string()),
                person_ilk: Some(ED.to_string()),
                self_ilk_id: Some(IO_ILK.to_string()),
                self_tenant_id: Some(TENANT.to_string()),
                require_person: true,
                ..InboundConfig::default()
            },
        )
    }

    fn raw(lines: &[&str]) -> Vec<u8> {
        lines.join("\r\n").into_bytes()
    }

    /// The mail through the mapping and the processor, as the node runs them.
    async fn message_of(raw_mail: &[u8], region: &Region, loop_bound: &mut LoopBound) -> Message {
        let parsed = parse_mail(raw_mail).unwrap();
        let people = People {
            identity: region,
            tenant: Some(TENANT),
        };
        let (blob, root) = blob();
        let mapped = map_mail(
            &parsed,
            MAILBOX,
            &people,
            loop_bound,
            Instant::now(),
            &blob,
            &IoTextBlobConfig::default(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(root);
        let mut processor = processor();
        let outcome = processor
            .process_inbound_with_context(
                region,
                Some(&Provisioning(region)),
                mapped.identity_input,
                None,
                &mapped.dedup_key,
                mapped.meta_context,
                mapped.payload,
            )
            .await;
        let InboundOutcome::SendNow(mut message) = outcome else {
            panic!("unexpected outcome: {outcome:?}");
        };
        finish_message(&mut message, MAILBOX, &people);
        message
    }

    fn client_mail() -> Vec<u8> {
        raw(&[
            "From: Juan Perez <juan@lab.test>",
            "To: Laura <laura@lab.test>",
            "Cc: ana@lab.test",
            "Subject: March delivery",
            "Message-ID: <abc@lab.test>",
            "Date: Sat, 28 Nov 2026 11:02:11 -0300",
            "",
            "Is the delivery ready?",
        ])
    }

    #[tokio::test]
    async fn a_clients_mail_goes_to_the_conscious_with_its_context_and_reply_target() {
        let region = Region::new();
        let mut bound = LoopBound::new(LoopBoundConfig::default());
        let message = message_of(&client_mail(), &region, &mut bound).await;

        assert!(matches!(
            message.routing.dst,
            Destination::Unicast(ref dst) if dst == CONSCIOUS
        ));
        assert_eq!(message.meta.src_ilk.as_deref(), Some(JUAN));
        assert_eq!(message.meta.dst_ilk.as_deref(), Some(ED));
        assert_eq!(message.meta.ich.as_deref(), Some("email://laura@lab.test"));
        let io = &message.meta.context.as_ref().unwrap()["io"];
        assert_eq!(io["channel"], "email");
        assert_eq!(io["entrypoint"], json!({"mailbox": MAILBOX}));
        assert_eq!(
            io["sender"],
            json!({"address": "juan@lab.test", "name": "Juan Perez", "ed": false})
        );
        assert_eq!(
            message.meta.thread_id.as_deref(),
            io["conversation"]["thread_id"].as_str()
        );
        assert_eq!(
            message.meta.thread_id,
            Some(thread_id(MAILBOX, "abc@lab.test"))
        );
        assert_eq!(io["conversation"]["subject"], "March delivery");
        assert_eq!(
            io["message"],
            json!({"id": "<abc@lab.test>", "date": "2026-11-28T14:02:11Z"})
        );
        // Laura's name is identity's; Ana is unknown to it, and stays an address.
        assert_eq!(
            io["people"],
            json!({
                "to": [{"address": "laura@lab.test", "name": "Laura"}],
                "cc": [{"address": "ana@lab.test"}]
            })
        );
        assert!(io["notice"].is_null());
        assert_eq!(
            io["reply_target"],
            json!({
                "kind": "mail_reply",
                "params": {
                    "message_id": "<abc@lab.test>",
                    "references": [],
                    "to": ["juan@lab.test"],
                    "cc": ["ana@lab.test"],
                    "subject": "Re: March delivery"
                }
            })
        );
        assert_eq!(
            message.payload["content"],
            "Subject: March delivery\nFrom: Juan Perez <juan@lab.test>\nTo: Laura \
             <laura@lab.test>\nCc: ana@lab.test\n\nIs the delivery ready?"
        );
    }

    #[tokio::test]
    async fn a_copy_a_machines_mail_and_a_bounce_are_notices_with_no_reply_target() {
        let region = Region::new();
        let mut bound = LoopBound::new(LoopBoundConfig::default());
        for (mail, kind) in [
            (
                raw(&[
                    "From: juan@lab.test",
                    "To: pedro@lab.test",
                    "Cc: laura@lab.test",
                    "Subject: For Pedro",
                    "Message-ID: <cc1@lab.test>",
                    "",
                    "Pedro, the delivery.",
                ]),
                "copy",
            ),
            (
                raw(&[
                    "From: robot@lab.test",
                    "To: laura@lab.test",
                    "Subject: Out of office",
                    "Message-ID: <auto1@lab.test>",
                    "Auto-Submitted: auto-replied",
                    "",
                    "I am away.",
                ]),
                "machine",
            ),
            (io_mail_bounce(), "bounce"),
        ] {
            let message = message_of(&mail, &region, &mut bound).await;
            let io = &message.meta.context.as_ref().unwrap()["io"];
            assert_eq!(io["notice"]["kind"], kind, "{io}");
            assert!(io.get("reply_target").is_none(), "{kind}: no reply target");
            assert_eq!(message.meta.dst_ilk.as_deref(), Some(ED));
        }
    }

    fn io_mail_bounce() -> Vec<u8> {
        raw(&[
            "Return-Path: <>",
            "From: MAILER-DAEMON@lab.test",
            "To: laura@lab.test",
            "Subject: Undelivered Mail Returned to Sender",
            "Message-ID: <dsn9@lab.test>",
            "Content-Type: multipart/report; report-type=delivery-status; boundary=\"d\"",
            "",
            "--d",
            "Content-Type: text/plain",
            "",
            "Your mail could not be delivered.",
            "--d",
            "Content-Type: message/delivery-status",
            "",
            "Final-Recipient: rfc822; nobody@far.example",
            "Action: failed",
            "Status: 5.1.1",
            "--d--",
            "",
        ])
    }

    #[tokio::test]
    async fn past_the_loop_bound_the_senders_mail_is_a_notice() {
        let region = Region::new();
        let mut bound = LoopBound::new(LoopBoundConfig {
            answers: 2,
            minutes: 10,
        });
        let robot = raw(&[
            "From: robot@lab.test",
            "To: laura@lab.test",
            "Subject: Re: Ping",
            "Message-ID: <r3@lab.test>",
            "References: <ping@lab.test>",
            "",
            "Pong.",
        ]);
        let thread = thread_id(MAILBOX, "ping@lab.test");
        let start = Instant::now() - Duration::from_secs(60);
        bound.record_answer(&thread, "robot@lab.test", start);
        let message = message_of(&robot, &region, &mut bound).await;
        assert!(message.meta.context.as_ref().unwrap()["io"]["notice"].is_null());
        bound.record_answer(&thread, "robot@lab.test", start);
        let message = message_of(&robot, &region, &mut bound).await;
        let io = &message.meta.context.as_ref().unwrap()["io"];
        assert_eq!(
            io["notice"],
            json!({"kind": "loop_bound", "detail": {"address": "robot@lab.test", "answers": 2, "minutes": 10}})
        );
        assert!(io.get("reply_target").is_none());
    }

    #[tokio::test]
    async fn another_eds_mail_names_its_sender_an_ed() {
        let region = Region::new();
        region.put(entry(OTHER_ED, Some("Pedro"), None, true));
        region.channel(DEFAULT_ROOT_TENANT_ID, "email", "pedro@lab.test", OTHER_ED);
        let mut bound = LoopBound::new(LoopBoundConfig::default());
        let message = message_of(
            &raw(&[
                "From: Pedro <pedro@lab.test>",
                "To: laura@lab.test",
                "Subject: Hello",
                "Message-ID: <p1@lab.test>",
                "",
                "Hello Laura.",
            ]),
            &region,
            &mut bound,
        )
        .await;
        assert_eq!(message.meta.src_ilk.as_deref(), Some(OTHER_ED));
        let io = &message.meta.context.as_ref().unwrap()["io"];
        assert_eq!(io["sender"]["ed"], true);
    }

    #[test]
    fn a_mail_with_no_sender_cannot_be_mapped() {
        let region = Region::new();
        let parsed = parse_mail(&raw(&["To: laura@lab.test", "Subject: ?", "", "x"])).unwrap();
        let (blob, root) = blob();
        let result = map_mail(
            &parsed,
            MAILBOX,
            &People {
                identity: &region,
                tenant: Some(TENANT),
            },
            &mut LoopBound::new(LoopBoundConfig::default()),
            Instant::now(),
            &blob,
            &IoTextBlobConfig::default(),
        );
        let _ = std::fs::remove_dir_all(root);
        assert_eq!(result.unwrap_err(), Unmappable::NoSender);
    }
}
