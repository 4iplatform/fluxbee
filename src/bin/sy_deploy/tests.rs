//! The orders and the runner end to end, against an SY.admin and a world in memory
//! (`world::fake`): an ED born with its email and no connector (docs/digital-executive-v1.md §61),
//! its mailbox added later (the IO first, then its relation), the request key, the checks, the
//! tenant scope, a failure and its resume, a restart in the middle, the removal and its refusals,
//! the catalog and the tree; the catalog from the package stores (docs/package-catalog-one-store-v1.md):
//! a version shipped, released, withdrawn, deleted, dropped or changed, and the copy an order pins;
//! stage 3's: the catalog's offer, the tenant's grouping, and a capability's deployment and
//! removal; and stage 4's connections: an
//! address another holds, a connection that does not connect, one email per ED, one that did not
//! connect sent again (FINDINGS A-393), and a credential key that is one node's (A-395).

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::mpsc;

use json_router::package_store::{
    OfferOutcome, PackageStore, PackageStores, Released, WithdrawOutcome,
};
use json_router::solution_package::{parse_package_value, rfc3339_utc};

use crate::fixtures::{
    billing_blanks, billing_responsible_value, billing_value, chat_slack_value, ed_blanks,
    email_imap_value, every_ed_value, mailbox_blanks, plain_ed, plain_ed_value,
};
use crate::service::{Deployer, Job, Timings};
use crate::steps::NodePresence;
use crate::store::tests::temp_store;
use crate::store::{DeploymentRecord, DeploymentState, Store};
use crate::world::fake::{Fake, FakeIdentifier, OTHER_TENANT, TENANT};
use crate::world::{AdminApi, AdminCall, AdminOutcome, World};

fn timings() -> Timings {
    Timings {
        retry_backoff: vec![Duration::ZERO; 3],
        status_budget: Duration::from_secs(2),
        status_call: Duration::from_secs(1),
        check_call: Duration::from_secs(1),
        connection_wait: Duration::from_millis(200),
        connection_poll: Duration::from_millis(1),
        person_wait: Duration::from_millis(100),
        person_poll: Duration::from_millis(1),
    }
}

/// The package stores of a test's state, beside SY.deploy's own files: the .deb's
/// (`solutions/`) and Archi's (`packages/`).
fn packages_of(store: &Store) -> PackageStores {
    PackageStores::new(
        store.root().join("solutions"),
        store.root().join("packages"),
    )
}

/// SY.deploy as it starts, from its state and the package stores alone.
fn open_empty(fake: &Arc<Fake>, store: &Store) -> (Arc<Deployer>, mpsc::UnboundedReceiver<Job>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let admin: Arc<dyn AdminApi> = fake.clone();
    let world: Arc<dyn World> = fake.clone();
    let deployer = Deployer::open(
        admin,
        world,
        store.clone(),
        packages_of(store),
        timings(),
        tx,
    )
    .expect("opened");
    (deployer, rx)
}

/// SY.deploy started on an installation that ships plain-ed 7, and the connection email-imap 2,
/// io.email.imap's mailbox.
async fn open(fake: &Arc<Fake>, store: &Store) -> (Arc<Deployer>, mpsc::UnboundedReceiver<Job>) {
    ship(store, plain_ed_value());
    ship(store, email_imap_value());
    open_empty(fake, store)
}

/// A package the .deb ships: its file in the .deb's store, as an update writes it.
fn ship(store: &Store, package: Value) {
    let id = package["id"].as_str().expect("an id");
    let version = package["version"].as_str().expect("a version");
    let path = packages_of(store).place(PackageStore::System, id, version);
    std::fs::create_dir_all(path.parent().expect("a dir")).expect("the dir");
    std::fs::write(
        &path,
        serde_json::to_vec_pretty(&package).expect("serializes"),
    )
    .expect("written");
}

/// A package Archi releases: written once in its store, offered from that moment.
fn release(store: &Store, package: Value) -> Released {
    packages_of(store)
        .write_release(&package)
        .expect("released")
}

async fn drain(deployer: &Deployer, rx: &mut mpsc::UnboundedReceiver<Job>) {
    while let Ok(job) = rx.try_recv() {
        deployer.run_job(job).await;
    }
}

fn operator() -> Value {
    json!({"by": "operator", "tenant_id": null})
}

fn cloud(tenant: &str) -> Value {
    json!({"by": "cloud", "tenant_id": tenant})
}

/// The ED's system mailbox, on the fake's mail server (`lab.test`'s), named `laura` by Cloud.
const LAURA: &str = "laura@lab.test";

/// A customer's own mailbox, an email connection of the ED: never its system mailbox
/// (docs/ed-system-mailbox-v1.md §1.8).
const LAURA_MAIL: &str = "laura@acme.test";

/// An email-imap connection with its mailbox at `address`.
fn mailbox(address: &str) -> Value {
    json!({"source": {"id": "email-imap", "version": "2"}, "blanks": mailbox_blanks(address)})
}

/// Another ED's mailbox password's key, in the tenant's vault (`add_secret`): each connection's
/// credential goes under a key of its own (FINDINGS A-395).
const ANA_KEY: &str = "acme-ana-imap";

/// An email-imap connection with its mailbox at `address`, its password under `key`.
fn mailbox_keyed(address: &str, key: &str) -> Value {
    let mut connection = mailbox(address);
    connection["blanks"]["credential_key"] = json!(key);
    connection
}

/// A key of the tenant's vault, of its resource type, assigned to no node, as Cloud's put_token
/// writes one.
fn add_secret(fake: &Fake, key: &str, resource_type: &str) {
    fake.state.lock().expect("fake").secrets.insert(
        key.to_string(),
        (
            TENANT.to_string(),
            resource_type.to_string(),
            None,
            Vec::new(),
        ),
    );
}

/// An ED's birth, as Cloud orders it (docs/digital-executive-v1.md §61): plain-ed 7 with its system
/// mailbox's name, the part of `email` before the `@` (the fake's mail domain is `lab.test`).
fn birth(key: &str, email: &str) -> Value {
    json!({
        "tenant_id": TENANT,
        "request_key": key,
        "source": {"id": "plain-ed", "version": "7"},
        "grouping": {"kind": "ed"},
        "blanks": ed_blanks(email),
        "_caller": cloud(TENANT),
    })
}

/// An ED's birth with its system mailbox `LAURA`.
fn order(key: &str) -> Value {
    birth(key, LAURA)
}

/// A connection's order into an ED's grouping, always after its birth.
fn connection_order(key: &str, connection: &Value, ed: &str) -> Value {
    json!({
        "tenant_id": TENANT,
        "request_key": key,
        "source": connection["source"],
        "grouping": {"kind": "ed", "id": ed},
        "blanks": connection["blanks"],
        "_caller": cloud(TENANT),
    })
}

fn code(answer: &Value) -> &str {
    answer["error_code"].as_str().unwrap_or("")
}

/// A birth's writes, from nothing: its system mailbox first, the ED with its address, its
/// document, its conscious, and the mailbox's IO with its key (docs/ed-system-mailbox-v1.md §3).
const BIRTH_WRITES: [&str; 9] = [
    "ed_mailbox_make laura@lab.test",
    "create_virtual_person",
    "set_person_document",
    "run_node AI.",
    "set_ilk_works_for",
    "set_ilk_definition",
    "run_node IO.imap.",
    "set_ilk_works_for",
    "vault_assign ed_mailbox:",
];

/// A birth's steps, from nothing, as its progress names them.
const BIRTH_STEPS: [&str; 12] = [
    "ed_mailbox_make",
    "create_virtual_person",
    "set_person_document",
    "write_assets:conscious",
    "run_node:conscious",
    "set_ilk_works_for:conscious",
    "set_ilk_definition:conscious",
    "run_node:mailbox",
    "set_ilk_works_for:mailbox",
    "vault_assign:mailbox",
    "check_person:mailbox",
    "record_active",
];

/// A mailbox's writes when it is added: its IO and its key (its connection is read in between, a
/// read), then its relation.
const MAILBOX_WRITES: [&str; 3] = [
    "run_node IO.imap.",
    "vault_assign acme-laura-imap",
    "set_ilk_works_for",
];

fn assert_writes(fake: &Fake, expected: &[&str]) {
    let writes = fake.writes();
    assert_eq!(writes.len(), expected.len(), "{writes:#?}");
    for (write, expected) in writes.iter().zip(expected) {
        assert!(
            write.starts_with(expected),
            "{write} is not {expected}: {writes:#?}"
        );
    }
}

/// The personality hash an ILK's definition names, as identity holds it.
fn conscious_personality(fake: &Fake, ilk_id: &str) -> Option<String> {
    let state = fake.state.lock().expect("fake");
    state.ilks.get(ilk_id)?.personality_hash.clone()
}

/// The document a capability's door's ILK holds (docs/digital-executive-v1-layer-3.md §14, step
/// 4): the one the identity SHM's hash names.
fn door_document(fake: &Fake, ilk_id: &str) -> Option<Value> {
    let state = fake.state.lock().expect("fake");
    let hash = state.ilks.get(ilk_id)?.document_hash.clone()?;
    state.documents.get(&format!("{ilk_id}/{hash}")).cloned()
}

fn lock_records(deployer: &Deployer) -> usize {
    deployer.inner.lock().expect("inner").records.len()
}

/// The record an order's answer names.
fn record_of(deployer: &Deployer, answer: &Value) -> DeploymentRecord {
    deployer
        .record(answer["deployment_id"].as_str().expect("its deployment id"))
        .expect("its record")
}

/// The plain ED born with its system mailbox `LAURA`, active: its order's answer.
async fn born(deployer: &Deployer, rx: &mut mpsc::UnboundedReceiver<Job>, key: &str) -> Value {
    born_as(deployer, rx, key, LAURA).await
}

/// The plain ED born with `email`, active: its order's answer.
async fn born_as(
    deployer: &Deployer,
    rx: &mut mpsc::UnboundedReceiver<Job>,
    key: &str,
    email: &str,
) -> Value {
    let answer = deployer
        .handle("command", "cd_deploy", birth(key, email))
        .await;
    assert_eq!(answer["accepted"], json!(true), "{answer}");
    drain(deployer, rx).await;
    let founding = record_of(deployer, &answer);
    assert_eq!(founding.state, DeploymentState::Active, "{founding:#?}");
    answer
}

/// The customer's mailbox `LAURA_MAIL` added to the ED `ed` names (a birth's answer), active: its
/// record.
async fn with_mailbox(
    deployer: &Deployer,
    rx: &mut mpsc::UnboundedReceiver<Job>,
    ed: &Value,
    key: &str,
) -> DeploymentRecord {
    let short_id = ed["grouping"]["short_id"].as_str().expect("a short id");
    let answer = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order(key, &mailbox(LAURA_MAIL), short_id),
        )
        .await;
    assert_eq!(answer["accepted"], json!(true), "{answer}");
    drain(deployer, rx).await;
    let record = record_of(deployer, &answer);
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    record
}

/// The plain ED born, then a customer's mailbox added: the birth's answer and the mailbox's record.
async fn born_with_mailbox(
    deployer: &Deployer,
    rx: &mut mpsc::UnboundedReceiver<Job>,
    key: &str,
) -> (Value, DeploymentRecord) {
    let ed = born(deployer, rx, key).await;
    let mailbox = with_mailbox(deployer, rx, &ed, &format!("{key}-mail")).await;
    (ed, mailbox)
}

// --- an ED born with its system mailbox, a customer's mailbox added later ------------------------

#[tokio::test]
async fn an_ed_is_born_with_its_system_mailbox_and_a_customer_s_mailbox_is_added_later() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let answer = deployer
        .handle("command", "cd_deploy", order("cloud-ed-1"))
        .await;
    assert_eq!(answer["status"], json!("ok"), "{answer}");
    assert_eq!(answer["accepted"], json!(true));
    assert_eq!(answer["state"], json!("deploying"));
    assert_eq!(answer["source"]["version"], json!("7"));
    assert_eq!(answer["email"], json!(LAURA));
    assert!(answer.get("connections").is_none(), "{answer}");
    let short_id = answer["grouping"]["short_id"]
        .as_str()
        .expect("a short id")
        .to_string();
    assert!(crate::ids::is_short_id(&short_id, "ed"));
    let person = answer["grouping"]["id"]
        .as_str()
        .expect("the ED")
        .to_string();
    // One grouping, one deployment: the executive's, founding, with its system mailbox, its
    // address the ED's email, its key the ED's, and the server's data SY.admin named.
    let founding = record_of(&deployer, &answer);
    assert!(founding.founding && founding.connection.is_none());
    assert_eq!(founding.email.as_deref(), Some(LAURA));
    let system = founding.mailbox.clone().expect("its system mailbox");
    assert_eq!(system.name, "laura");
    assert_eq!(system.address, LAURA);
    assert_eq!(system.credential_key, format!("ed_mailbox:{short_id}"));
    assert_eq!(system.server, crate::fixtures::mail_server());
    assert_eq!(founding.nodes.len(), 2);
    assert_eq!(lock_records(&deployer), 1);
    // Journaled before any step; the checks wrote nothing.
    let journal = store.read_journal(&founding.deployment_id);
    assert_eq!(journal[0]["event"], json!("accepted"), "{journal:?}");
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());

    drain(&deployer, &mut rx).await;
    let founding = record_of(&deployer, &answer);
    assert_eq!(founding.state, DeploymentState::Active, "{founding:#?}");
    assert_writes(&fake, &BIRTH_WRITES);
    let create = fake
        .calls()
        .into_iter()
        .find(|call| call.action == "create_virtual_person")
        .expect("the ED");
    assert_eq!(
        create.params,
        json!({
            "tenant_id": TENANT,
            "display_name": "Laura Gómez",
            "company_name": "Acme",
            "ilk_id": person,
            "email": LAURA,
        })
    );
    {
        let state = fake.state.lock().expect("fake");
        let ed = &state.ilks[&person];
        assert!(ed.is_virtual && ed.tenant_id == TENANT);
        // The ED's address in identity, its own identifier in the installation's scope.
        assert!(state.identifiers.iter().any(|held| held.ilk_id == person
            && held.id_type == "email"
            && held.identifier == LAURA
            && held.scope == fluxbee_sdk::identity::INSTALLATION_SCOPE));
        // The document lists no channels; its conscious and its mailbox's IO run.
        let document = state.documents.values().next().expect("the ED's document");
        assert!(document.get("channels").is_none(), "{document}");
        assert_eq!(document["short_id"], json!(short_id));
        assert_eq!(state.nodes.len(), 2);
        // The mailbox on the server, its password in the ED's key, assigned to its IO alone.
        assert_eq!(state.mailboxes.get(LAURA), Some(&TENANT.to_string()));
        // Named by its address (FINDINGS A-516), as any mailbox's IO.
        let io = &state.nodes[&format!("IO.imap.{short_id}.laura_lab.test@worker1")];
        assert_eq!(io.runtime, "io.email.imap");
        assert_eq!(io.config["email"]["address"], json!(LAURA));
        assert_eq!(
            io.config["email"]["password"],
            json!({"type": "vault_ref", "resource_type": "imap", "key": system.credential_key})
        );
        assert_eq!(
            state.secrets[&system.credential_key],
            (
                TENANT.to_string(),
                "imap".to_string(),
                None,
                vec![io.ilk_id.clone()]
            )
        );
        assert!(!state.reserved.contains(&system.credential_key));
        let channel = &state.ilks[&io.ilk_id];
        assert_eq!(channel.works_for.as_deref(), Some(person.as_str()));
        assert_eq!(channel.work_role.as_deref(), Some("channel"));
    }
    let got = deployer
        .handle(
            "query",
            "cd_get",
            json!({"deployment_id": founding.deployment_id, "_caller": cloud(TENANT)}),
        )
        .await;
    assert_eq!(
        progress_steps(&deployer, &founding.deployment_id).await,
        BIRTH_STEPS,
        "{got}"
    );
    assert_eq!(got["deployment"]["email"], json!(LAURA));
    assert!(got["deployment"].get("connections").is_none(), "{got}");
    assert!(got["deployment"].get("request_hash").is_none());

    // A connection of one ED names its ED, one there is.
    let mut nameless = connection_order("cloud-ed-1-mail-0", &mailbox(LAURA_MAIL), &short_id);
    nameless["grouping"] = json!({"kind": "ed"});
    assert_eq!(
        code(&deployer.handle("command", "cd_deploy", nameless).await),
        "INVALID_REQUEST"
    );
    let nowhere = connection_order("cloud-ed-1-mail-0", &mailbox(LAURA_MAIL), "ed5aaaaaaa");
    assert_eq!(
        code(&deployer.handle("command", "cd_deploy", nowhere).await),
        "NOT_FOUND"
    );

    // A customer's mailbox, a later order into its grouping, with its own address.
    fake.clear_calls();
    let added = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("cloud-ed-1-mail", &mailbox(LAURA_MAIL), &short_id),
        )
        .await;
    assert_eq!(added["accepted"], json!(true), "{added}");
    let connection = record_of(&deployer, &added);
    assert!(!connection.founding && connection.email.is_none());
    assert_eq!(connection.grouping.short_id, short_id);
    assert_eq!(connection.grouping.id, person);
    assert_eq!(
        connection.grouping.conscious.as_deref(),
        Some(format!("AI.{short_id}@worker1").as_str())
    );
    assert_eq!(connection.source.id, "email-imap");
    assert_eq!(
        connection.nodes[0].node_name,
        format!("IO.imap.{short_id}.laura_acme.test@worker1")
    );
    assert_eq!(connection.vault[0].key, "acme-laura-imap");
    drain(&deployer, &mut rx).await;
    let connection = record_of(&deployer, &added);
    assert_eq!(connection.state, DeploymentState::Active, "{connection:#?}");
    assert_writes(&fake, &MAILBOX_WRITES);
    let calls = fake.calls();
    // Its IO follows its runtime's current version: SY.deploy pins none (FINDINGS A-417).
    let run = calls
        .iter()
        .find(|call| call.action == "run_node")
        .expect("the launch");
    assert_eq!(run.params["runtime_version"], json!("current"));
    // The IO's status was read for its connection once it works for its ED, and not between its
    // key and its relation: it says `connected` only once identity holds its channel, which it
    // writes for the ED it works for (FINDINGS A-537).
    let assigned_at = calls
        .iter()
        .position(|call| call.action == "vault_assign")
        .expect("the key");
    let related_at = calls
        .iter()
        .position(|call| call.action == "set_ilk_works_for")
        .expect("the relation");
    let reads_its_io = |call: &AdminCall| {
        call.action == "get_node_status"
            && call.params["node_name"] == json!(connection.nodes[0].node_name)
    };
    assert!(
        !calls[assigned_at..related_at].iter().any(reads_its_io),
        "the connection is not checked before the relation"
    );
    assert!(
        calls[related_at..].iter().any(reads_its_io),
        "the connection is checked after the relation"
    );
    {
        let state = fake.state.lock().expect("fake");
        let io = &state.nodes[&connection.nodes[0].node_name];
        assert_eq!(io.runtime, "io.email.imap");
        assert_eq!(
            (io.hive.as_str(), io.tenant_id.as_str()),
            ("worker1", TENANT)
        );
        assert_eq!(
            io.config,
            json!({
                "io": {
                    "dst_node": format!("AI.{short_id}@worker1"),
                    "person_ilk": person,
                },
                "email": {
                    "address": LAURA_MAIL,
                    "imap_host": "mail.lab.test", "imap_port": 993, "imap_security": "tls",
                    "smtp_host": "mail.lab.test", "smtp_port": 465,
                    "tls_fingerprint": "2e83aa0ce66dc5107f1c26fdb0bfda4413b238ea42a252d8c797c2f60efe4af0",
                    "take_since": rfc3339_utc(connection.created_at_ms),
                    "password": {"type": "vault_ref", "resource_type": "imap", "key": "acme-laura-imap"}
                }
            })
        );
        let mailbox = &state.ilks[&connection.nodes[0].ilk_id];
        assert_eq!(mailbox.works_for.as_deref(), Some(person.as_str()));
        assert_eq!(mailbox.work_role.as_deref(), Some("channel"));
        assert_eq!(
            state.secrets["acme-laura-imap"].3,
            vec![connection.nodes[0].ilk_id.clone()]
        );
    }
    // The mailbox's progress, its own; what its check read, recorded in its record.
    let got = deployer
        .handle(
            "query",
            "cd_get",
            json!({"deployment_id": connection.deployment_id, "_caller": cloud(TENANT)}),
        )
        .await;
    assert_eq!(
        progress_steps(&deployer, &connection.deployment_id).await,
        [
            "run_node:mailbox",
            "vault_assign:mailbox",
            "set_ilk_works_for:mailbox",
            "check_connection:mailbox",
            "check_person:mailbox",
            "record_active",
        ],
        "{got}"
    );
    assert_eq!(
        got["deployment"]["connection"],
        json!({"family": "email", "address": LAURA_MAIL})
    );
    assert_eq!(
        got["deployment"]["connection_check"]["state"],
        json!("connected"),
        "{got}"
    );
    assert!(
        got["deployment"]["connection_check"]["at_ms"].is_u64(),
        "{got}"
    );
    assert!(got["deployment"].get("birth").is_none(), "{got}");
    assert_eq!(
        got["deployment"]["nodes"][0]["status"]["extensions"]["connection"]["state"],
        json!("connected")
    );
    let _ = std::fs::remove_dir_all(store.root());
}

/// A birth whose system mailbox's name the mail server holds already: its run fails at its first
/// step and nothing is made; its removal deletes no mailbox (its birth made none), and the
/// server's stays with whoever holds it.
#[tokio::test]
async fn a_birth_whose_mailbox_name_is_taken_fails_at_its_first_step_with_nothing_made() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    fake.state
        .lock()
        .expect("fake")
        .mailboxes
        .insert(LAURA.to_string(), OTHER_TENANT.to_string());
    let answer = deployer
        .handle("command", "cd_deploy", order("cloud-ed-taken"))
        .await;
    assert_eq!(answer["accepted"], json!(true), "{answer}");
    drain(&deployer, &mut rx).await;
    let founding = record_of(&deployer, &answer);
    assert_eq!(founding.state, DeploymentState::Failed, "{founding:#?}");
    let failure = founding.failure.as_ref().expect("its failure");
    assert_eq!(
        (failure.step.as_str(), failure.error_code.as_str()),
        ("ed_mailbox_make", "MAILBOX_TAKEN")
    );
    assert_writes(&fake, &["ed_mailbox_make laura@lab.test"]);
    let key = format!("ed_mailbox:{}", founding.grouping.short_id);
    {
        let state = fake.state.lock().expect("fake");
        assert!(!state.ilks.values().any(|ilk| ilk.is_virtual));
        assert!(state.nodes.is_empty());
        assert!(!state.secrets.contains_key(&key));
    }
    fake.clear_calls();
    let removing = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"deployment_id": founding.deployment_id}),
        )
        .await;
    assert_eq!(removing["accepted"], json!(true), "{removing}");
    drain(&deployer, &mut rx).await;
    assert_eq!(
        record_of(&deployer, &answer).state,
        DeploymentState::Removed
    );
    let writes = fake.writes();
    assert!(
        !writes
            .iter()
            .any(|write| write.starts_with("ed_mailbox_delete")),
        "{writes:?}"
    );
    assert!(store
        .read_journal(&founding.deployment_id)
        .iter()
        .any(|entry| entry["event"] == json!("skipped")
            && entry["step"] == json!("ed_mailbox_delete")));
    assert_eq!(
        fake.state.lock().expect("fake").mailboxes.get(LAURA),
        Some(&OTHER_TENANT.to_string())
    );
    let _ = std::fs::remove_dir_all(store.root());
}

/// An installation whose SY.admin names no mail server for the EDs' mailboxes: a birth is refused
/// before anything, nothing recorded.
#[tokio::test]
async fn a_birth_where_no_mail_server_is_configured_is_refused_before_anything() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, _rx) = open(&fake, &store).await;
    fake.state.lock().expect("fake").mail_domain = None;
    let answer = deployer
        .handle("command", "cd_deploy", order("cloud-ed-nomail"))
        .await;
    assert_eq!(code(&answer), "MAILBOX_NOT_CONFIGURED", "{answer}");
    assert!(answer.get("retryable").is_none(), "{answer}");
    assert_eq!(lock_records(&deployer), 0);
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());
    // SY.admin unanswered: BUSY, tried again later.
    fake.state.lock().expect("fake").mail_domain = Some(crate::fixtures::MAIL_DOMAIN.to_string());
    fake.state
        .lock()
        .expect("fake")
        .unanswered
        .insert("ed_mailbox_status".to_string(), 1);
    let busy = deployer
        .handle("command", "cd_deploy", order("cloud-ed-nomail"))
        .await;
    assert_eq!(code(&busy), "BUSY", "{busy}");
    assert_eq!(lock_records(&deployer), 0);
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn the_same_request_key_gives_the_same_birth_and_other_content_is_refused() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let first = deployer
        .handle("command", "cd_deploy", order("cloud-ed-2"))
        .await;
    let again = deployer
        .handle("command", "cd_deploy", order("cloud-ed-2"))
        .await;
    assert_eq!(again["deployment_id"], first["deployment_id"], "{again}");
    assert_eq!(again["email"], first["email"]);
    assert_eq!(again["accepted"], json!(true));
    // A field sent as null is one left out, at every depth.
    let mut nulls = order("cloud-ed-2");
    nulls["hive"] = Value::Null;
    nulls["grouping"]["id"] = Value::Null;
    nulls["blanks"]["personality"]["region_code"] = Value::Null;
    let same = deployer.handle("command", "cd_deploy", nulls).await;
    assert_eq!(same["deployment_id"], first["deployment_id"], "{same}");
    drain(&deployer, &mut rx).await;
    // Once active, the same order reads it back: no new run.
    fake.clear_calls();
    let active = deployer
        .handle("command", "cd_deploy", order("cloud-ed-2"))
        .await;
    assert_eq!(active["deployment_id"], first["deployment_id"]);
    assert_eq!(active["state"], json!("active"));
    assert_eq!(active["accepted"], json!(false));
    assert!(rx.try_recv().is_err());
    assert!(fake.writes().is_empty());
    // The hash covers the blanks: another mailbox name or name under the key is another order.
    let mut other = order("cloud-ed-2");
    other["blanks"]["mailbox_name"] = json!("ana");
    let reused = deployer.handle("command", "cd_deploy", other).await;
    assert_eq!(code(&reused), "REQUEST_KEY_REUSED", "{reused}");
    let mut other = order("cloud-ed-2");
    other["blanks"]["display_name"] = json!("Ana");
    let reused = deployer.handle("command", "cd_deploy", other).await;
    assert_eq!(code(&reused), "REQUEST_KEY_REUSED", "{reused}");
    assert_eq!(lock_records(&deployer), 1);
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn the_checks_come_before_any_step_and_record_nothing() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, _rx) = open(&fake, &store).await;
    release(&store, billing_value());
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut order = order("cloud-ed-check");
        change(&mut order);
        order
    };
    let cases: Vec<(Value, &str)> = vec![
        (
            refused(&|o| o["source"]["version"] = json!("9")),
            "SOURCE_NOT_FOUND",
        ),
        (
            refused(&|o| o["source"]["id"] = json!("nope")),
            "SOURCE_NOT_FOUND",
        ),
        (
            refused(&|o| o["blanks"]["personality"]["mood"] = json!("calm")),
            "BLANK_INVALID",
        ),
        (
            refused(&|o| o["blanks"]["extra"] = json!(1)),
            "BLANK_INVALID",
        ),
        (
            refused(&|o| o["grouping"]["kind"] = json!("infra")),
            "INVALID_REQUEST",
        ),
        (
            refused(&|o| o["grouping"]["id"] = json!("ilk:550e8400-e29b-41d4-a716-446655440001")),
            "INVALID_REQUEST",
        ),
        (
            refused(&|o| o["hive"] = json!("worker9")),
            "HIVE_UNAVAILABLE",
        ),
        (refused(&|o| o["color"] = json!("red")), "INVALID_REQUEST"),
        (
            refused(&|o| o["request_key"] = json!("has space")),
            "INVALID_REQUEST",
        ),
        (
            refused(&|o| o["tenant_id"] = json!(fluxbee_sdk::identity::DEFAULT_ROOT_TENANT_ID)),
            "NOT_FOUND",
        ),
        // The ED's system mailbox's name, Cloud's: a blank, always filled, the part before the
        // @ in lowercase; an email of the ED's own is no blank of plain-ed's.
        (
            refused(&|o| o["blanks"]["mailbox_name"] = json!("Laura")),
            "BLANK_INVALID",
        ),
        (
            refused(&|o| o["blanks"]["mailbox_name"] = json!(LAURA)),
            "BLANK_INVALID",
        ),
        (
            refused(&|o| {
                o["blanks"]
                    .as_object_mut()
                    .expect("o")
                    .remove("mailbox_name");
            }),
            "BLANK_INVALID",
        ),
        (
            refused(&|o| o["blanks"]["email"] = json!(LAURA)),
            "BLANK_INVALID",
        ),
        // A birth carries no connection: every one is a later order into the ED's grouping.
        (
            refused(&|o| o["connections"] = json!([mailbox(LAURA_MAIL)])),
            "INVALID_REQUEST",
        ),
        (
            refused(&|o| o["connections"] = json!([])),
            "INVALID_REQUEST",
        ),
    ];
    for (order, expected) in cases {
        let answer = deployer.handle("command", "cd_deploy", order.clone()).await;
        assert_eq!(code(&answer), expected, "{order} -> {answer}");
        // A refusal names what is wrong, never a value.
        assert!(
            !answer["message"].as_str().unwrap_or("").contains(LAURA),
            "{answer}"
        );
    }
    // The mailbox name's blank refused names it, never its value.
    let mut bad_name = order("cloud-ed-check");
    bad_name["blanks"]["mailbox_name"] = json!("laura sur");
    let answer = deployer.handle("command", "cd_deploy", bad_name).await;
    assert!(
        answer["message"]
            .as_str()
            .is_some_and(|message| message.contains("mailbox_name") && !message.contains("laura")),
        "{answer}"
    );
    // A capability's order takes no connections either.
    let capability = json!({
        "tenant_id": TENANT, "request_key": "cap-c", "source": {"id": "billing"},
        "grouping": {"kind": "ed", "id": "ed5aaaaaaa"}, "blanks": billing_blanks(),
        "connections": [mailbox(LAURA_MAIL)], "_caller": cloud(TENANT),
    });
    assert_eq!(
        code(&deployer.handle("command", "cd_deploy", capability).await),
        "INVALID_REQUEST"
    );
    // The operator (no claimed tenant) on the root tenant, and a tenant not active.
    let mut root = order("cloud-ed-root");
    root["tenant_id"] = json!(fluxbee_sdk::identity::DEFAULT_ROOT_TENANT_ID);
    root["_caller"] = operator();
    assert_eq!(
        code(&deployer.handle("command", "cd_deploy", root).await),
        "INVALID_REQUEST"
    );
    fake.state
        .lock()
        .expect("fake")
        .tenants
        .insert(TENANT.to_string(), "suspended".to_string());
    assert_eq!(
        code(&deployer.handle("command", "cd_deploy", order("k")).await),
        "INVALID_REQUEST"
    );
    fake.state
        .lock()
        .expect("fake")
        .tenants
        .insert(TENANT.to_string(), "active".to_string());
    // No AI key of the agent's provider, then no live worker.
    fake.state
        .lock()
        .expect("fake")
        .secrets
        .remove("pruebas-anthropic");
    let answer = deployer.handle("command", "cd_deploy", order("k")).await;
    assert_eq!(code(&answer), "AI_KEY_MISSING", "{answer}");
    fake.state.lock().expect("fake").workers[0].alive = false;
    let answer = deployer.handle("command", "cd_deploy", order("k")).await;
    assert_eq!(code(&answer), "HIVE_UNAVAILABLE");
    assert_eq!(answer["retryable"], json!(true));
    fake.state.lock().expect("fake").workers[0].alive = true;
    // A runtime the manifest does not hold (FINDINGS A-414): not retryable, nothing recorded.
    let ai = fake
        .state
        .lock()
        .expect("fake")
        .runtimes
        .remove("ai.generic")
        .expect("ai.generic");
    let answer = deployer.handle("command", "cd_deploy", order("k")).await;
    assert_eq!(code(&answer), "RUNTIME_NOT_AVAILABLE", "{answer}");
    assert!(answer.get("retryable").is_none(), "{answer}");
    assert!(
        answer["message"]
            .as_str()
            .unwrap_or("")
            .contains("ai.generic"),
        "{answer}"
    );
    fake.state
        .lock()
        .expect("fake")
        .runtimes
        .insert("ai.generic".to_string(), ai);
    // Room for one node, not the ED's two (its conscious and its mailbox's IO).
    fake.state.lock().expect("fake").workers[0] = crate::world::HiveRoom {
        hive_id: "worker1".to_string(),
        alive: true,
        node_count: crate::world::MAX_NODES_PER_HIVE - 1,
    };
    assert_eq!(
        code(&deployer.handle("command", "cd_deploy", order("k")).await),
        "HIVE_UNAVAILABLE"
    );
    assert_eq!(lock_records(&deployer), 0);
    assert!(fake.writes().is_empty());
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn an_email_address_is_one_ed_s_and_identity_answers_for_its_own_holders() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let first = born(&deployer, &mut rx, "cloud-ed-a").await;
    // Another ED with the same system mailbox's name: SY.deploy's records hold its address, as the
    // first ED's email.
    let second = deployer
        .handle("command", "cd_deploy", birth("cloud-ed-b", LAURA))
        .await;
    assert_eq!(code(&second), "ADDRESS_TAKEN", "{second}");
    assert!(second["message"]
        .as_str()
        .is_some_and(|message| message.contains("another deployment")));
    // Another deployment's connection holds its address too, whatever its family: another ED's
    // mailbox, alone here (its ED's founding record left out), so that only the connection holds
    // the address.
    let mut other = record_of(&deployer, &first);
    other.deployment_id = "dp2otherrr".to_string();
    other.grouping.id = "ilk:550e8400-e29b-41d4-a716-446655440030".to_string();
    other.grouping.short_id = "ed6otherrr".to_string();
    other.founding = false;
    other.email = None;
    other.request_key = "other-mail".to_string();
    other.connection = Some(crate::store::RecordConnection {
        family: "email".to_string(),
        address: Some("pedro@lab.test".to_string()),
    });
    other.nodes.clear();
    deployer
        .inner
        .lock()
        .expect("inner")
        .records
        .insert(other.deployment_id.clone(), other);
    let taken = deployer
        .handle(
            "command",
            "cd_deploy",
            birth("cloud-ed-p", "pedro@lab.test"),
        )
        .await;
    assert_eq!(code(&taken), "ADDRESS_TAKEN", "{taken}");
    assert!(taken["message"]
        .as_str()
        .is_some_and(|message| message.contains("another deployment")));
    // Both refused before anything: the first ED's birth is all that was written.
    assert_writes(&fake, &BIRTH_WRITES);
    // Who else holds an email is identity's to answer (docs/ich-and-identifiers-v1.md §5.6):
    // SY.deploy reads no address there. An order with an email some ILK holds in identity (a
    // Fluxbee Cloud account's verified email, a person's in a tenant, an ED's that SY.deploy holds
    // no record of) is taken, and its run fails at the person's creation with identity's code.
    {
        let mut state = fake.state.lock().expect("fake");
        for (ilk, id_type, identifier, scope) in [
            (
                "ilk:550e8400-e29b-41d4-a716-446655440020",
                "email",
                "ana@lab.test",
                fluxbee_sdk::identity::INSTALLATION_SCOPE,
            ),
            (
                "ilk:550e8400-e29b-41d4-a716-446655440021",
                "email",
                "juan@lab.test",
                OTHER_TENANT,
            ),
            (
                "ilk:550e8400-e29b-41d4-a716-446655440023",
                "email",
                "rosa@lab.test",
                fluxbee_sdk::identity::INSTALLATION_SCOPE,
            ),
            // An identifier of another type holds no email, whatever it reads.
            (
                "ilk:550e8400-e29b-41d4-a716-446655440022",
                "phone",
                "marta@lab.test",
                TENANT,
            ),
        ] {
            state.ilks.insert(
                ilk.to_string(),
                crate::world::IlkView {
                    ilk_id: ilk.to_string(),
                    ilk_type: "human".to_string(),
                    tenant_id: TENANT.to_string(),
                    ..crate::world::IlkView::default()
                },
            );
            state.identifiers.push(FakeIdentifier {
                ilk_id: ilk.to_string(),
                id_type: id_type.to_string(),
                identifier: identifier.to_string(),
                scope: scope.to_string(),
            });
        }
    }
    for (key, address) in [
        ("cloud-ed-ana", "ana@lab.test"),
        ("cloud-ed-juan", "juan@lab.test"),
        ("cloud-ed-rosa", "rosa@lab.test"),
    ] {
        fake.clear_calls();
        let answer = deployer
            .handle("command", "cd_deploy", birth(key, address))
            .await;
        assert_eq!(answer["accepted"], json!(true), "{address}: {answer}");
        drain(&deployer, &mut rx).await;
        let failure = record_of(&deployer, &answer).failure.expect("its failure");
        assert_eq!(
            (failure.step.as_str(), failure.error_code.as_str()),
            ("create_virtual_person", "ADDRESS_TAKEN"),
            "{address}"
        );
        // Identity refused the person, the run's first write after the system mailbox: nothing
        // else was written (the ED stays failed with its mailbox, which its removal deletes).
        let writes = fake.writes();
        assert_eq!(writes.len(), 2, "{writes:?}");
        assert_eq!(
            writes[0],
            format!("ed_mailbox_make {address}"),
            "{writes:?}"
        );
        assert!(writes[1].starts_with("create_virtual_person"), "{writes:?}");
    }
    // An identifier of another type with that text holds no email: the ED is born.
    fake.clear_calls();
    born_as(&deployer, &mut rx, "cloud-ed-m", "marta@lab.test").await;
    let _ = std::fs::remove_dir_all(store.root());
}

// --- FINDINGS A-395: one credential key, one node -------------------------------------------------

#[tokio::test]
async fn a_credential_key_another_deployment_holds_or_two_blanks_name_is_refused_before_anything() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    add_secret(&fake, ANA_KEY, "imap");
    let (first, first_mailbox) = born_with_mailbox(&deployer, &mut rx, "cloud-ed-k1").await;
    let first_io = first_mailbox.nodes[0].ilk_id.clone();
    let assigned = |key: &str| fake.state.lock().expect("fake").secrets[key].3.clone();
    assert_eq!(assigned("acme-laura-imap"), vec![first_io.clone()]);
    let second = born_as(&deployer, &mut rx, "cloud-ed-k2", "ana@lab.test").await;
    let second_short = second["grouping"]["short_id"]
        .as_str()
        .expect("short id")
        .to_string();
    fake.clear_calls();
    // A second ED, born with its own email, whose mailbox names the first's key: refused before
    // anything, the blank and the deployment that holds the key named, never the key; the
    // first's assignment untouched.
    let taken = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("mail-k2", &mailbox("ana@acme.test"), &second_short),
        )
        .await;
    assert_eq!(code(&taken), "CREDENTIAL_IN_USE", "{taken}");
    assert_eq!(taken["blank"], json!("blanks.credential_key"));
    assert_eq!(taken["held_by"], json!(first_mailbox.deployment_id));
    assert!(taken.get("retryable").is_none(), "{taken}");
    let message = taken["message"].as_str().expect("its message");
    assert!(
        message.starts_with("the blank 'credential_key'")
            && message.contains(&first_mailbox.deployment_id),
        "{message}"
    );
    assert!(
        !message.contains("acme-laura-imap") && !message.contains("ana@acme.test"),
        "{message}"
    );
    assert_eq!(lock_records(&deployer), 3);
    assert!(fake.calls().is_empty(), "{:?}", fake.calls());
    assert_eq!(assigned("acme-laura-imap"), vec![first_io.clone()]);
    // The first's own order again is its replay, never refused for its own key.
    let first_short = first["grouping"]["short_id"].as_str().expect("short id");
    let replay = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("cloud-ed-k1-mail", &mailbox(LAURA_MAIL), first_short),
        )
        .await;
    assert_eq!(
        replay["deployment_id"],
        json!(first_mailbox.deployment_id),
        "{replay}"
    );
    assert_eq!(replay["accepted"], json!(false));
    // With a key of its own the second ED's mailbox is added. Both consciouses read the tenant's
    // general AI key, which is no blank's.
    let added = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order(
                "mail-k4",
                &mailbox_keyed("ana@acme.test", ANA_KEY),
                &second_short,
            ),
        )
        .await;
    assert_eq!(added["accepted"], json!(true), "{added}");
    drain(&deployer, &mut rx).await;
    let second_mailbox = record_of(&deployer, &added);
    assert_eq!(second_mailbox.state, DeploymentState::Active);
    assert_eq!(
        assigned(ANA_KEY),
        vec![second_mailbox.nodes[0].ilk_id.clone()]
    );
    assert_eq!(assigned("acme-laura-imap"), vec![first_io.clone()]);
    // The first's mailbox removed holds its key no more: added again, it takes it back, on its
    // ILK (FINDINGS A-373).
    let removing = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"deployment_id": first_mailbox.deployment_id}),
        )
        .await;
    assert_eq!(removing["accepted"], json!(true), "{removing}");
    drain(&deployer, &mut rx).await;
    let back = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("mail-back", &mailbox(LAURA_MAIL), first_short),
        )
        .await;
    assert_eq!(back["accepted"], json!(true), "{back}");
    drain(&deployer, &mut rx).await;
    let back = record_of(&deployer, &back);
    assert_eq!(back.state, DeploymentState::Active, "{back:#?}");
    assert_eq!(back.nodes[0].ilk_id, first_io);
    assert_eq!(assigned("acme-laura-imap"), vec![first_io.clone()]);
    let _ = std::fs::remove_dir_all(store.root());
}

/// The billing capability with a second connector, to an ERP, whose key a blank of its own names.
fn billing_erp_value() -> Value {
    let mut value = billing_value();
    value["id"] = json!("billing-erp");
    value["blanks"].as_array_mut().expect("blanks").push(json!({
        "name": "erp_key",
        "type": "vault_key",
        "resource_type": "api_key",
        "description": "The ERP's key, by its name in the tenant's vault."
    }));
    value["nodes"].as_array_mut().expect("nodes").insert(
        2,
        json!({
            "role": "erp",
            "kind": "IO",
            "middle": "erp",
            "runtime": "io.erp",
            "work_role": "connector",
            "config": {
                "auth": {"type": "vault_ref", "resource_type": "api_key", "key": {"$blank": "erp_key"}},
                "dst_node": {"$ref": "nodes.billing.node_name"}
            }
        }),
    );
    value["vault"].as_array_mut().expect("vault").push(json!({
        "key": {"$blank": "erp_key"},
        "resource_type": "api_key",
        "to": "erp"
    }));
    value
}

#[tokio::test]
async fn a_package_whose_two_blanks_name_one_key_is_refused_and_each_key_goes_to_its_node() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    release(&store, billing_erp_value());
    let ed = born(&deployer, &mut rx, "cloud-ed-erp").await;
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    let grouping = json!({"kind": "ed", "id": short_id});
    fake.clear_calls();
    // Its CRM's and its ERP's blanks name one key: refused before anything.
    let mut shared = capability_order("cap-erp-1", "billing-erp", grouping.clone());
    shared["blanks"]["erp_key"] = json!("acme-crm");
    let refused = deployer.handle("command", "cd_deploy", shared).await;
    assert_eq!(code(&refused), "CREDENTIAL_IN_USE", "{refused}");
    assert_eq!(refused["blank"], json!("blanks.erp_key"));
    assert_eq!(refused["same_key_as"], json!("blanks.crm_key"));
    assert_eq!(lock_records(&deployer), 1);
    assert!(fake.calls().is_empty(), "{:?}", fake.calls());
    // A key each: each connector is given its own.
    add_secret(&fake, "acme-erp", "api_key");
    let mut own = capability_order("cap-erp-2", "billing-erp", grouping);
    own["blanks"]["erp_key"] = json!("acme-erp");
    let answer = deployer.handle("command", "cd_deploy", own).await;
    assert_eq!(answer["accepted"], json!(true), "{answer}");
    drain(&deployer, &mut rx).await;
    let record = deployer
        .record(answer["deployment_id"].as_str().expect("id"))
        .expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    let ilk_of = |role: &str| record.node(role).expect("node").ilk_id.clone();
    let state = fake.state.lock().expect("fake");
    assert_eq!(state.secrets["acme-crm"].3, vec![ilk_of("crm")]);
    assert_eq!(state.secrets["acme-erp"].3, vec![ilk_of("erp")]);
    drop(state);
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn another_tenant_s_deployments_read_as_not_found() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let answer = deployer
        .handle("command", "cd_deploy", order("cloud-ed-3"))
        .await;
    drain(&deployer, &mut rx).await;
    let id = answer["deployment_id"].clone();
    let other = cloud(OTHER_TENANT);
    let got = deployer
        .handle(
            "query",
            "cd_get",
            json!({"deployment_id": id, "_caller": other}),
        )
        .await;
    assert_eq!(code(&got), "NOT_FOUND", "{got}");
    let listed = deployer
        .handle("query", "cd_list", json!({"_caller": other}))
        .await;
    assert_eq!(listed["deployments"], json!([]), "{listed}");
    let listed = deployer
        .handle(
            "query",
            "cd_list",
            json!({"tenant_id": TENANT, "_caller": other}),
        )
        .await;
    assert_eq!(listed["deployments"], json!([]));
    let tree = deployer
        .handle("query", "cd_tree", json!({"_caller": other}))
        .await;
    assert_eq!(tree["eds"], json!([]), "{tree}");
    let removed = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"deployment_id": id, "_caller": other}),
        )
        .await;
    assert_eq!(code(&removed), "NOT_FOUND");
    let mut deploy = order("cloud-ed-4");
    deploy["_caller"] = other.clone();
    assert_eq!(
        code(&deployer.handle("command", "cd_deploy", deploy).await),
        "NOT_FOUND"
    );
    // The operator reads every tenant's: the ED's one deployment.
    let listed = deployer
        .handle("query", "cd_list", json!({"_caller": operator()}))
        .await;
    assert_eq!(listed["count"], json!(1), "{listed}");
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_failed_step_fails_the_birth_and_the_same_order_resumes_with_only_what_is_missing() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    fake.state.lock().expect("fake").refused.insert(
        "set_ilk_definition".to_string(),
        "INVALID_DEFINITION".to_string(),
    );
    let answer = deployer
        .handle("command", "cd_deploy", order("cloud-ed-5"))
        .await;
    drain(&deployer, &mut rx).await;
    let founding = record_of(&deployer, &answer);
    assert_eq!(founding.state, DeploymentState::Failed, "{founding:#?}");
    let failure = founding.failure.as_ref().expect("its failure");
    assert_eq!(failure.step, "set_ilk_definition:conscious");
    assert_eq!(failure.error_code, "INVALID_DEFINITION");
    assert_eq!(failure.operation, "deploy");

    fake.state.lock().expect("fake").refused.clear();
    fake.clear_calls();
    let resumed = deployer
        .handle("command", "cd_deploy", order("cloud-ed-5"))
        .await;
    assert_eq!(resumed["deployment_id"], json!(founding.deployment_id));
    assert_eq!(resumed["accepted"], json!(true), "{resumed}");
    drain(&deployer, &mut rx).await;
    assert_eq!(record_of(&deployer, &answer).state, DeploymentState::Active);
    // Its system mailbox, made by the failed try, is not made again (its key holds its password):
    // the definition, then the mailbox's IO and its relation.
    assert_writes(
        &fake,
        &[
            "set_ilk_definition",
            "run_node IO.imap.",
            "set_ilk_works_for",
        ],
    );
    assert_eq!(
        fake.state
            .lock()
            .expect("fake")
            .mailboxes
            .keys()
            .collect::<Vec<_>>(),
        [LAURA]
    );
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_step_with_no_answer_is_tried_again_after_reading_the_state() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    fake.state
        .lock()
        .expect("fake")
        .unanswered
        .insert("set_ilk_works_for".to_string(), 1);
    let ed = born(&deployer, &mut rx, "cloud-ed-6").await;
    // The conscious was not launched twice: the second try read it running.
    let launches = fake
        .writes()
        .iter()
        .filter(|w| w.starts_with("run_node AI."))
        .count();
    assert_eq!(launches, 1);
    // A step that never answers fails the deployment after its tries: a mailbox whose key is
    // never given. Its IO never had its key, so its connection was never checked; the ED stays.
    fake.state
        .lock()
        .expect("fake")
        .unanswered
        .insert("vault_assign".to_string(), 100);
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    let answer = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("cloud-ed-7", &mailbox(LAURA_MAIL), short_id),
        )
        .await;
    drain(&deployer, &mut rx).await;
    let connection = record_of(&deployer, &answer);
    assert_eq!(connection.state, DeploymentState::Failed);
    assert_eq!(
        connection.failure.as_ref().expect("failure").error_code,
        "NO_ANSWER"
    );
    assert!(!progress_steps(&deployer, &connection.deployment_id)
        .await
        .iter()
        .any(|step| step.starts_with("check_connection")));
    assert_eq!(record_of(&deployer, &ed).state, DeploymentState::Active);
    let _ = std::fs::remove_dir_all(store.root());
}

/// FINDINGS A-501: a run's desired state that fails says why, with its own code:
/// `SOURCE_NOT_FOUND` when SY.deploy holds no copy of its package, `DESIRED_STATE_INVALID` when
/// the copy and its record make none.
#[tokio::test]
async fn a_runs_desired_state_names_why_it_fails() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, _rx) = open(&fake, &store).await;
    let answer = deployer
        .handle("command", "cd_deploy", order("cloud-ed-a501"))
        .await;
    let founding = record_of(&deployer, &answer);
    assert!(deployer.desired_for(&founding).is_ok());

    let mut no_copy = founding.clone();
    no_copy.source.version = "9".to_string();
    let (code, detail) = deployer.desired_for(&no_copy).expect_err("no copy");
    assert_eq!(code, "SOURCE_NOT_FOUND", "{detail}");

    let mut no_node = founding;
    no_node.nodes.clear();
    let (code, detail) = deployer.desired_for(&no_node).expect_err("no node");
    assert_eq!(code, "DESIRED_STATE_INVALID", "{detail}");
    assert!(detail.contains("holds no node of the role"), "{detail}");
}

#[tokio::test]
async fn a_restart_in_the_middle_of_a_birth_resumes_its_run_and_converges_on_one_ed() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let answer = deployer
        .handle("command", "cd_deploy", order("cloud-ed-8"))
        .await;
    let founding = record_of(&deployer, &answer);
    // The first SY.deploy made the ED's system mailbox, created the ED and wrote its document,
    // then stopped.
    let job = rx.try_recv().expect("its job");
    assert_eq!(job, Job::Deploy(founding.deployment_id.clone()));
    let desired = deployer.desired_for(&founding).expect("desired");
    let steps = crate::steps::build_steps(&desired, &crate::steps::Observed::default());
    let labels: Vec<&str> = steps.iter().map(|step| step.label.as_str()).collect();
    assert_eq!(
        labels[..3],
        [
            "ed_mailbox_make",
            "create_virtual_person",
            "set_person_document"
        ]
    );
    for step in steps.iter().take(3) {
        if let Some(call) = &step.call {
            fake.call(call).await;
        }
    }
    drop(deployer);
    drop(rx);
    fake.clear_calls();
    let (deployer, mut rx) = open(&fake, &store).await;
    assert_eq!(
        rx.try_recv().ok(),
        Some(Job::Deploy(founding.deployment_id.clone())),
        "a deploying birth resumes"
    );
    assert!(rx.try_recv().is_err(), "one run");
    deployer
        .run_job(Job::Deploy(founding.deployment_id.clone()))
        .await;
    let founding = record_of(&deployer, &answer);
    assert_eq!(founding.state, DeploymentState::Active, "{founding:#?}");
    // The rest, the mailbox not made again (its key holds its password, assigned to its IO).
    assert_writes(
        &fake,
        &[
            "run_node AI.",
            "set_ilk_works_for",
            "set_ilk_definition",
            "run_node IO.imap.",
            "set_ilk_works_for",
        ],
    );
    assert_eq!(fake.state.lock().expect("fake").mailboxes.len(), 1);
    // One ED, with its email once; one ILK per node.
    let state = fake.state.lock().expect("fake");
    assert_eq!(state.ilks.values().filter(|ilk| ilk.is_virtual).count(), 1);
    assert_eq!(
        state
            .identifiers
            .iter()
            .filter(|held| held.identifier == LAURA)
            .count(),
        1
    );
    assert_eq!(state.nodes.len(), 2);
    drop(state);
    let _ = std::fs::remove_dir_all(store.root());
}

// --- a connection's check (docs/io/io-email-imap-v1.md §4) ---------------------------------------

/// A connection of the ED `ed` names (a birth's answer) ordered, its IO's status saying `script`,
/// read after read: its record once its run ended.
async fn connection_saying(
    fake: &Fake,
    deployer: &Deployer,
    rx: &mut mpsc::UnboundedReceiver<Job>,
    ed: &Value,
    connection: &Value,
    script: Vec<Value>,
) -> DeploymentRecord {
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    {
        let mut state = fake.state.lock().expect("fake");
        if script.is_empty() {
            state.connection_script.remove("io.email.imap");
        } else {
            state
                .connection_script
                .insert("io.email.imap".to_string(), script);
        }
    }
    fake.clear_calls();
    let key = format!("{short_id}-mail");
    let answer = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order(&key, connection, short_id),
        )
        .await;
    assert_eq!(answer["accepted"], json!(true), "{answer}");
    drain(deployer, rx).await;
    record_of(deployer, &answer)
}

/// What a connection's check read, without when.
fn check_read(record: &DeploymentRecord) -> Value {
    let mut check = record.connection_check.clone().expect("its check");
    assert!(check["at_ms"].is_u64(), "{check}");
    check.as_object_mut().expect("an object").remove("at_ms");
    check
}

#[tokio::test]
async fn a_mailbox_whose_password_is_refused_goes_active_with_its_state_and_keeps_its_io() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-wrong").await;
    let refused = json!({
        "state": "auth_failed",
        "detail": "IMAP: [AUTHENTICATIONFAILED] Authentication failed.",
    });
    let connection = connection_saying(
        &fake,
        &deployer,
        &mut rx,
        &ed,
        &mailbox(LAURA_MAIL),
        vec![
            json!({"state": "connecting", "detail": "connecting to mail.lab.test:993"}),
            refused.clone(),
        ],
    )
    .await;
    // The first state past connecting, recorded; no state retires the IO, which waits for a new
    // credential (A-441), and the deployment goes active.
    assert_eq!(connection.state, DeploymentState::Active, "{connection:#?}");
    assert_eq!(check_read(&connection), refused);
    assert_writes(&fake, &MAILBOX_WRITES);
    assert!(fake
        .state
        .lock()
        .expect("fake")
        .nodes
        .contains_key(&connection.nodes[0].node_name));
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn an_untrusted_certificate_is_recorded_with_its_fingerprint_subject_and_issuer() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-cert").await;
    let certificate = json!({
        "state": "untrusted_certificate",
        "detail": "IMAP: the certificate is signed by no public authority",
        "fingerprint": "9f0c3c1b6a4e0b8f2c7d5e1a3b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b1c",
        "subject": "CN=mail.lab.test",
        "issuer": "CN=Lab Authority",
        "extra": "not a connection's field"
    });
    let mut unpinned = mailbox(LAURA_MAIL);
    unpinned["blanks"]
        .as_object_mut()
        .expect("o")
        .remove("tls_fingerprint");
    let connection = connection_saying(
        &fake,
        &deployer,
        &mut rx,
        &ed,
        &unpinned,
        vec![certificate.clone()],
    )
    .await;
    assert_eq!(connection.state, DeploymentState::Active, "{connection:#?}");
    let mut expected = certificate;
    expected.as_object_mut().expect("o").remove("extra");
    assert_eq!(check_read(&connection), expected);
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn past_the_wait_the_check_records_what_the_io_last_said_or_unknown() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-slow").await;
    let connecting = json!({"state": "connecting", "detail": "connecting to mail.lab.test:993"});
    let connection = connection_saying(
        &fake,
        &deployer,
        &mut rx,
        &ed,
        &mailbox(LAURA_MAIL),
        vec![connecting.clone()],
    )
    .await;
    assert_eq!(connection.state, DeploymentState::Active, "{connection:#?}");
    assert_eq!(check_read(&connection), connecting);
    // An IO whose status says nothing of its connection: SY.deploy's word, unknown. Another ED,
    // its mailbox's key of its own.
    let ana = born_as(&deployer, &mut rx, "cloud-ed-mute", "ana@lab.test").await;
    let connection = connection_saying(
        &fake,
        &deployer,
        &mut rx,
        &ana,
        &mailbox_keyed("ana@acme.test", ANA_KEY),
        Vec::new(),
    )
    .await;
    assert_eq!(connection.state, DeploymentState::Active, "{connection:#?}");
    let check = check_read(&connection);
    assert_eq!(check["state"], json!("unknown"), "{check}");
    assert!(
        check["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("said nothing")),
        "{check}"
    );
    let _ = std::fs::remove_dir_all(store.root());
}

// --- a connection added later ---------------------------------------------------------------------

#[tokio::test]
async fn an_ed_holds_an_email_connection_per_address_each_its_own_node_and_never_its_system_mailbox(
) {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (ed, mailbox_record) = born_with_mailbox(&deployer, &mut rx, "cloud-ed-e").await;
    let person = ed["grouping"]["id"].as_str().expect("ED").to_string();
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    let founding = record_of(&deployer, &ed);
    assert_eq!(
        mailbox_record.nodes[0].node_name,
        format!("IO.imap.{short_id}.laura_acme.test@worker1")
    );
    // A second mailbox of the customer's, the same package with another address and its own
    // key: its own IO, named by its address (FINDINGS A-516).
    add_secret(&fake, ANA_KEY, "imap");
    fake.clear_calls();
    let second = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order(
                "mail-1",
                &mailbox_keyed("Ventas-ED@acme.test", ANA_KEY),
                &person,
            ),
        )
        .await;
    assert_eq!(second["accepted"], json!(true), "{second}");
    drain(&deployer, &mut rx).await;
    let second = record_of(&deployer, &second);
    assert_eq!(second.state, DeploymentState::Active, "{second:#?}");
    let ventas = format!("IO.imap.{short_id}.ventas-ed_acme.test@worker1");
    assert_eq!(second.nodes[0].node_name, ventas);
    assert_ne!(second.nodes[0].ilk_id, mailbox_record.nodes[0].ilk_id);
    assert_writes(
        &fake,
        &[
            &format!("run_node {ventas}"),
            "vault_assign acme-ana-imap",
            "set_ilk_works_for",
        ],
    );
    // The same address once more, in any case: taken, the ED's own mailboxes too.
    add_secret(&fake, "acme-third-imap", "imap");
    let again = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order(
                "mail-2",
                &mailbox_keyed("LAURA@Acme.test", "acme-third-imap"),
                &person,
            ),
        )
        .await;
    assert_eq!(code(&again), "ADDRESS_TAKEN", "{again}");
    // Another address whose node's name is the same, its `+` turned into `-`: taken too.
    let alike = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order(
                "mail-3",
                &mailbox_keyed("ventas+ed@acme.test", "acme-third-imap"),
                &person,
            ),
        )
        .await;
    assert_eq!(code(&alike), "ADDRESS_TAKEN", "{alike}");
    assert!(
        alike["message"]
            .as_str()
            .is_some_and(|message| message.contains(&ventas)),
        "{alike}"
    );
    // An email connection never carries the ED's system mailbox, in any case: its own IO reads
    // it (docs/ed-system-mailbox-v1.md §1.8).
    let own = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order(
                "mail-4",
                &mailbox_keyed("LAURA@lab.test", "acme-third-imap"),
                &person,
            ),
        )
        .await;
    assert_eq!(code(&own), "ADDRESS_TAKEN", "{own}");
    // The first mailbox removed: its IO alone retired; the ED keeps its system mailbox, its
    // other mailbox and stays active.
    fake.clear_calls();
    let removing = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"deployment_id": mailbox_record.deployment_id}),
        )
        .await;
    assert_eq!(removing["accepted"], json!(true), "{removing}");
    drain(&deployer, &mut rx).await;
    assert_eq!(
        fake.writes(),
        [format!("kill_node {}", mailbox_record.nodes[0].node_name)]
    );
    for id in [&founding.deployment_id, &second.deployment_id] {
        assert_eq!(
            deployer.record(id).expect("record").state,
            DeploymentState::Active
        );
    }
    assert!(fake
        .state
        .lock()
        .expect("fake")
        .identifiers
        .iter()
        .any(|held| held.ilk_id == person && held.identifier == LAURA));
    // A mailbox of another address takes a new IO and a new ILK, never the removed one's: only
    // the same address takes back its IO (the revive's tests, FINDINGS A-373).
    fake.clear_calls();
    let other = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order(
                "mail-5",
                &mailbox_keyed("soporte@acme.test", "acme-third-imap"),
                &person,
            ),
        )
        .await;
    assert_eq!(other["accepted"], json!(true), "{other}");
    drain(&deployer, &mut rx).await;
    let other = record_of(&deployer, &other);
    assert_eq!(other.state, DeploymentState::Active, "{other:#?}");
    assert_eq!(
        other.nodes[0].node_name,
        format!("IO.imap.{short_id}.soporte_acme.test@worker1")
    );
    assert!(other.nodes[0].revived_from.is_none());
    assert_ne!(other.nodes[0].ilk_id, mailbox_record.nodes[0].ilk_id);
    assert_writes(
        &fake,
        &[
            "run_node IO.imap.",
            "vault_assign acme-third-imap",
            "set_ilk_works_for",
        ],
    );
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn an_address_too_long_for_its_node_s_name_is_refused_before_anything() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-long").await;
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    // `IO.imap.<short id>.` and `@worker1` are 27 bytes: an address of 102 passes the 128 (its
    // local part at most 64, the email blank's).
    let long = format!("{}@{}.acme.test", "v".repeat(60), "d".repeat(31));
    assert_eq!(long.len(), 102);
    fake.clear_calls();
    let refused = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("mail-long", &mailbox(&long), short_id),
        )
        .await;
    assert_eq!(code(&refused), "BLANK_INVALID", "{refused}");
    assert!(fake.writes().is_empty(), "{:#?}", fake.writes());
    // One byte less fits.
    let fits = format!("{}@{}.acme.test", "v".repeat(60), "d".repeat(30));
    let accepted = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("mail-fits", &mailbox(&fits), short_id),
        )
        .await;
    assert_eq!(accepted["accepted"], json!(true), "{accepted}");
    drain(&deployer, &mut rx).await;
    let record = record_of(&deployer, &accepted);
    assert_eq!(record.nodes[0].node_name.len(), 128);
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_connection_whose_order_carries_no_address_keeps_its_short_id_s_name_and_runs_once() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    ship(&store, chat_slack_value());
    fake.state
        .lock()
        .expect("fake")
        .runtimes
        .insert("io.chat.slack".to_string(), "0.1.223".to_string());
    add_secret(&fake, "acme-laura-slack", "slack");
    add_secret(&fake, "acme-other-slack", "slack");
    let ed = born(&deployer, &mut rx, "cloud-ed-slack").await;
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    let slack = |key: &str| json!({"source": {"id": "chat-slack", "version": "2"}, "blanks": {"credential_key": key}});
    let added = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("slack-1", &slack("acme-laura-slack"), short_id),
        )
        .await;
    assert_eq!(added["accepted"], json!(true), "{added}");
    drain(&deployer, &mut rx).await;
    let record = record_of(&deployer, &added);
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    // Its IO learns its workspace and its account once logged in: its name is its short id's
    // (FINDINGS A-516), and the record holds no address.
    assert_eq!(
        record.nodes[0].node_name,
        format!("IO.slack.{short_id}@worker1")
    );
    assert_eq!(
        record.connection.as_ref().map(|held| held.address.clone()),
        Some(None)
    );
    // With no address to tell two apart, the ED holds one, as any package runs once in it.
    let second = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("slack-2", &slack("acme-other-slack"), short_id),
        )
        .await;
    assert_eq!(code(&second), "INVALID_REQUEST", "{second}");
    assert!(
        second["message"]
            .as_str()
            .is_some_and(|message| message.contains("runs the package chat-slack already")),
        "{second}"
    );
    let _ = std::fs::remove_dir_all(store.root());
}

/// A connection whose channel is called in: its IO's status says its channel's shared door
/// (docs/io/io-skeleton-v1.md row 11), and `cd_get` shows that door beside the status as
/// SY.admin's `get_channel_door` reads it, with the address Fluxbee Cloud gives the channel's
/// provider (docs/edge-ingress-spec-v6.md §18.12). Nothing keeps the address, and a listing
/// reads no door.
#[tokio::test]
async fn cd_get_shows_the_shared_door_of_a_connection_whose_channel_is_called_in() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    ship(&store, chat_slack_value());
    {
        let mut state = fake.state.lock().expect("fake");
        state
            .runtimes
            .insert("io.chat.slack".to_string(), "0.1.241".to_string());
        state.called_in.insert("io.chat.slack".to_string());
    }
    add_secret(&fake, "acme-laura-slack", "slack");
    let ed = born(&deployer, &mut rx, "cloud-ed-door").await;
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    let slack = json!({
        "source": {"id": "chat-slack", "version": "2"},
        "blanks": {"credential_key": "acme-laura-slack"},
    });
    let added = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("slack-door", &slack, short_id),
        )
        .await;
    assert_eq!(added["accepted"], json!(true), "{added}");
    drain(&deployer, &mut rx).await;
    let record = record_of(&deployer, &added);
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    let id = record.deployment_id.clone();
    let get = || {
        deployer.handle(
            "query",
            "cd_get",
            json!({"deployment_id": id, "_caller": cloud(TENANT)}),
        )
    };
    let door_reads = || -> Vec<AdminCall> {
        fake.calls()
            .into_iter()
            .filter(|call| call.action == "get_channel_door")
            .collect()
    };

    // Its door not open on the edge: said so, with no address.
    fake.clear_calls();
    let got = get().await;
    let node = &got["deployment"]["nodes"][0];
    assert_eq!(
        node["node_name"],
        json!(format!("IO.slack.{short_id}@worker1"))
    );
    assert!(node["status"]["extensions"]["door"].is_object(), "{got}");
    assert_eq!(
        node["door"],
        json!({"channel": "slack", "open": false, "url": null, "public_url": null}),
        "{got}"
    );
    // One read, for the channel of the node's name, with a status read's wait.
    let reads = door_reads();
    assert_eq!(reads.len(), 1, "{reads:?}");
    assert_eq!(reads[0].params, json!({"channel": "slack"}));
    assert_eq!(reads[0].timeout, timings().status_call);

    // Open: its path on the edge and its public address.
    fake.state
        .lock()
        .expect("fake")
        .doors
        .insert("slack".to_string(), "/e/door-key-1".to_string());
    let got = get().await;
    assert_eq!(
        got["deployment"]["nodes"][0]["door"],
        json!({
            "channel": "slack",
            "open": true,
            "url": "/e/door-key-1",
            "public_url": "https://hive.lab.test/e/door-key-1",
        }),
        "{got}"
    );
    // The address is the answer's alone: neither the record nor its journal keeps it.
    let kept = format!(
        "{}{}",
        serde_json::to_string(&record_of(&deployer, &added)).expect("the record"),
        json!(store.read_journal(&id))
    );
    assert!(!kept.contains("door-key-1"), "{kept}");

    // A read SY.admin refuses shows its code, and one with no answer says why.
    fake.state.lock().expect("fake").refused.insert(
        "get_channel_door".to_string(),
        "EDGE_NOT_CONFIGURED".to_string(),
    );
    let got = get().await;
    assert_eq!(
        got["deployment"]["nodes"][0]["door"],
        json!({
            "channel": "slack",
            "open": null,
            "error_code": "EDGE_NOT_CONFIGURED",
            "error": "get_channel_door refused",
        }),
        "{got}"
    );
    {
        let mut state = fake.state.lock().expect("fake");
        state.refused.remove("get_channel_door");
        state.unanswered.insert("get_channel_door".to_string(), 1);
    }
    let got = get().await;
    assert_eq!(
        got["deployment"]["nodes"][0]["door"],
        json!({"channel": "slack", "open": null, "error": "get_channel_door timed out"}),
        "{got}"
    );

    // A read that does not come within its time is named so: the answer does not wait for it,
    // and the node's status is there all the same.
    let gate = Arc::new(tokio::sync::Notify::new());
    fake.state.lock().expect("fake").held =
        Some(("get_channel_door".to_string(), Arc::clone(&gate)));
    let got = get().await;
    assert_eq!(
        got["deployment"]["nodes"][0]["door"],
        json!({
            "channel": "slack",
            "open": null,
            "error": "not read within the answer's time",
        }),
        "{got}"
    );
    assert_eq!(
        got["deployment"]["nodes"][0]["status"]["lifecycle_state"],
        json!("RUNNING"),
        "{got}"
    );
    fake.state.lock().expect("fake").held = None;

    // A listing shows each node's status and reads no door: the address is in `cd_get` alone.
    fake.clear_calls();
    let listed = deployer
        .handle("query", "cd_list", json!({"_caller": cloud(TENANT)}))
        .await;
    assert_eq!(listed["status"], json!("ok"), "{listed}");
    assert!(door_reads().is_empty());
    assert!(!listed.to_string().contains("door-key-1"), "{listed}");

    // A connection whose channel dials out says no door: none is read, none is shown.
    let mail = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("door-mail", &mailbox(LAURA_MAIL), short_id),
        )
        .await;
    assert_eq!(mail["accepted"], json!(true), "{mail}");
    drain(&deployer, &mut rx).await;
    fake.clear_calls();
    let got = deployer
        .handle(
            "query",
            "cd_get",
            json!({"deployment_id": mail["deployment_id"], "_caller": cloud(TENANT)}),
        )
        .await;
    assert_eq!(
        got["deployment"]["nodes"][0]["status"]["lifecycle_state"],
        json!("RUNNING"),
        "{got}"
    );
    assert!(got["deployment"]["nodes"][0].get("door").is_none(), "{got}");
    assert!(door_reads().is_empty());
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_mailbox_ordered_before_its_password_reserves_its_key_and_goes_active_waiting_for_it() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-early").await;
    // The tenant holds no key of its name: no CREDENTIAL_MISSING, its IO waits for it.
    fake.state
        .lock()
        .expect("fake")
        .secrets
        .remove("acme-laura-imap");
    let waiting = json!({"state": "waiting_credential", "detail": "the secret 'acme-laura-imap' has no value yet"});
    let connection = connection_saying(
        &fake,
        &deployer,
        &mut rx,
        &ed,
        &mailbox(LAURA_MAIL),
        vec![waiting.clone()],
    )
    .await;
    assert_eq!(connection.state, DeploymentState::Active, "{connection:#?}");
    assert_eq!(check_read(&connection), waiting);
    assert_writes(&fake, &MAILBOX_WRITES);
    // Its key reserved for its IO by the assignment that names the credential's type.
    let assign = fake
        .calls()
        .into_iter()
        .find(|call| call.action == "vault_assign")
        .expect("the key");
    assert_eq!(assign.params["resource_type"], json!("imap"));
    {
        let state = fake.state.lock().expect("fake");
        assert!(state.reserved.contains("acme-laura-imap"));
        let (_, resource_type, _, assigned) = &state.secrets["acme-laura-imap"];
        assert_eq!(resource_type, "imap");
        assert_eq!(assigned, &vec![connection.nodes[0].ilk_id.clone()]);
    }
    // Its person is not waited for: the IO confirms it once its channel runs.
    let person_check = store
        .read_journal(&connection.deployment_id)
        .into_iter()
        .rfind(|entry| {
            entry["step"] == json!("check_person:mailbox") && entry["phase"] == json!("done")
        })
        .expect("the person's check");
    assert_eq!(
        person_check["answer"]["connection"]["state"],
        json!("waiting_credential"),
        "{person_check}"
    );

    // A key of its name of another type refuses the order before anything, naming the blank.
    let ana = born_as(&deployer, &mut rx, "cloud-ed-typed", "ana@lab.test").await;
    let ana_id = ana["grouping"]["short_id"].as_str().expect("short id");
    add_secret(&fake, ANA_KEY, "api_key");
    fake.clear_calls();
    let mismatch = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order(
                "mail-typed",
                &mailbox_keyed("ana@acme.test", ANA_KEY),
                ana_id,
            ),
        )
        .await;
    assert_eq!(code(&mismatch), "RESOURCE_TYPE_MISMATCH", "{mismatch}");
    assert_eq!(mismatch["blank"], json!("blanks.credential_key"));
    assert!(!mismatch.to_string().contains(ANA_KEY), "{mismatch}");
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());

    // A key reserved with no value is no other node's credential: CREDENTIAL_MISSING.
    release(&store, billing_value());
    fake.state
        .lock()
        .expect("fake")
        .reserved
        .insert("acme-crm".to_string());
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    let billing = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order(
                "cap-early",
                "billing",
                json!({"kind": "ed", "id": short_id}),
            ),
        )
        .await;
    assert_eq!(code(&billing), "CREDENTIAL_MISSING", "{billing}");
    let _ = std::fs::remove_dir_all(store.root());
}

/// A chat connection whose channel learns its address once connected, as an ED's Slack account:
/// email-imap made into one (`chat-learned`), with no address.
fn learned_value() -> Value {
    let mut value = email_imap_value();
    value["id"] = json!("chat-learned");
    value["family"] = json!("chat");
    value.as_object_mut().expect("an object").remove("address");
    value
}

#[tokio::test]
async fn a_connection_whose_channel_learns_its_address_holds_none_and_identity_keeps_it_one_eds() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    ship(&store, learned_value());
    let (deployer, mut rx) = open(&fake, &store).await;
    let laura = born(&deployer, &mut rx, "cloud-ed-chat").await;
    let chat = json!({"source": {"id": "chat-learned", "version": "2"}, "blanks": mailbox_blanks(LAURA_MAIL)});
    let record = connection_saying(&fake, &deployer, &mut rx, &laura, &chat, Vec::new()).await;
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    assert_eq!(
        record.connection,
        Some(crate::store::RecordConnection {
            family: "chat".to_string(),
            address: None,
        })
    );

    // Another ED's order with the same channel is not SY.deploy's to refuse: it knows no address,
    // and identity refuses the second registration, which stops that IO (FINDINGS A-512).
    let ana = born_as(&deployer, &mut rx, "cloud-ed-chat-ana", "ana@lab.test").await;
    add_secret(&fake, ANA_KEY, "imap");
    let mut ana_chat = chat.clone();
    ana_chat["blanks"]["credential_key"] = json!(ANA_KEY);
    let ana_record =
        connection_saying(&fake, &deployer, &mut rx, &ana, &ana_chat, Vec::new()).await;
    assert_eq!(ana_record.state, DeploymentState::Active, "{ana_record:#?}");
    let _ = std::fs::remove_dir_all(store.root());
}

// --- the removal ----------------------------------------------------------------------------------

#[tokio::test]
async fn a_grouping_s_removal_takes_its_connection_first_then_the_ed() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let answer = deployer
        .handle("command", "cd_deploy", order("cloud-ed-9"))
        .await;
    // A removal while the birth runs is refused, nothing changed.
    let person = answer["grouping"]["id"].as_str().expect("ed").to_string();
    let busy = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"grouping_id": person, "_caller": cloud(TENANT)}),
        )
        .await;
    assert_eq!(code(&busy), "BUSY", "{busy}");
    drain(&deployer, &mut rx).await;
    let short_id = answer["grouping"]["short_id"]
        .as_str()
        .expect("short")
        .to_string();
    let mailbox_record = with_mailbox(&deployer, &mut rx, &answer, "mail-r").await;
    let founding = record_of(&deployer, &answer);
    // The executive alone, while its ED has a connection, is not removable.
    let alone = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"deployment_id": founding.deployment_id}),
        )
        .await;
    assert_eq!(code(&alone), "DEPLOYMENT_NOT_REMOVABLE", "{alone}");
    fake.clear_calls();
    let removing = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"grouping_id": person, "_caller": cloud(TENANT)}),
        )
        .await;
    assert_eq!(removing["accepted"], json!(true), "{removing}");
    assert_eq!(
        removing["deployment_ids"],
        json!([mailbox_record.deployment_id, founding.deployment_id]),
        "the connection first: {removing}"
    );
    drain(&deployer, &mut rx).await;
    for id in [&mailbox_record.deployment_id, &founding.deployment_id] {
        assert_eq!(
            deployer.record(id).expect("record").state,
            DeploymentState::Removed
        );
    }
    // The connection's IO, the ED's own nodes last first, its person, then its system mailbox
    // with its password's key (FINDINGS A-540).
    assert_eq!(
        fake.writes(),
        [
            format!("kill_node IO.imap.{short_id}.laura_acme.test@worker1"),
            format!("kill_node IO.imap.{short_id}.laura_lab.test@worker1"),
            format!("kill_node AI.{short_id}@worker1"),
            format!("delete_ilk {person}"),
            format!("ed_mailbox_delete {LAURA}"),
        ]
    );
    // The person's mark names the removal, which frees its addresses (FINDINGS A-535); the
    // mailbox's delete names its key.
    let calls = fake.calls();
    let mark = calls
        .iter()
        .find(|call| call.action == "delete_ilk" && call.params["ilk_id"] == json!(person))
        .expect("the person's mark");
    assert_eq!(
        mark.params,
        json!({"ilk_id": person, "tenant_id": TENANT, "reason": "ed_removed"})
    );
    // A node's mark names no reason: it is SY.deploy's for the person alone.
    assert!(calls
        .iter()
        .filter(|call| call.action == "delete_ilk" && call.params["ilk_id"] != json!(person))
        .all(|call| call.params.get("reason").is_none()));
    let deleted = calls
        .iter()
        .find(|call| call.action == "ed_mailbox_delete")
        .expect("the mailbox's delete");
    assert_eq!(
        deleted.params,
        json!({
            "tenant_id": TENANT,
            "address": LAURA,
            "credential_key": format!("ed_mailbox:{short_id}"),
        })
    );
    {
        let state = fake.state.lock().expect("fake");
        assert!(state.mailboxes.is_empty(), "{:?}", state.mailboxes);
        assert!(!state
            .secrets
            .contains_key(&format!("ed_mailbox:{short_id}")));
        // The person stays marked, never purged, and holds no address.
        assert!(state.marked.contains_key(&person));
        assert!(
            !state.identifiers.iter().any(|held| held.ilk_id == person),
            "{:?}",
            state.identifiers
        );
    }
    // Asked again: already removed.
    let again = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"deployment_id": founding.deployment_id}),
        )
        .await;
    assert_eq!(again["state"], json!("removed"), "{again}");
    assert_eq!(again["accepted"], json!(false));
    // A removed ED's name is free (FINDINGS A-535): its removal's mark freed its addresses in
    // identity, so a new ED is born with the same mailbox name and no purge. It is another
    // person, and its mailbox a new one under a key of its own.
    let reborn = deployer
        .handle("command", "cd_deploy", order("cloud-ed-9b"))
        .await;
    assert_eq!(reborn["accepted"], json!(true), "{reborn}");
    drain(&deployer, &mut rx).await;
    let reborn = record_of(&deployer, &reborn);
    assert_eq!(reborn.state, DeploymentState::Active, "{reborn:#?}");
    assert_ne!(reborn.grouping.id, person);
    {
        let state = fake.state.lock().expect("fake");
        assert_eq!(state.mailboxes.get(LAURA), Some(&TENANT.to_string()));
        assert!(state
            .secrets
            .contains_key(&format!("ed_mailbox:{}", reborn.grouping.short_id)));
        assert!(state
            .identifiers
            .iter()
            .any(|held| held.ilk_id == reborn.grouping.id && held.identifier == LAURA));
        assert!(state.marked.contains_key(&person));
    }
    let _ = std::fs::remove_dir_all(store.root());
}

/// An ED's person marked before its removal, as the operator's own delete marks it (`direct`): it
/// keeps its address reserved, and the ED's removal frees it all the same (FINDINGS A-535), its
/// mark sent though the SHM holds the person no more; a new ED is then born with the name. The
/// removal of an ED whose person identity holds no more (purged) ends as well.
#[tokio::test]
async fn the_removal_of_an_ed_marked_before_frees_its_name_too() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-mb").await;
    let person = ed["grouping"]["id"].as_str().expect("ED").to_string();
    // The operator's delete of the person: no reason, so its address stays reserved.
    let marked = fake
        .call(&AdminCall {
            action: "delete_ilk".to_string(),
            target: "motherbee".to_string(),
            params: json!({"ilk_id": person}),
            timeout: Duration::from_secs(1),
        })
        .await;
    assert!(matches!(marked, AdminOutcome::Ok(_)), "{marked:?}");
    {
        let state = fake.state.lock().expect("fake");
        assert!(state.marked.contains_key(&person));
        assert!(state.identifiers.iter().any(|held| held.ilk_id == person));
    }
    fake.clear_calls();
    let removing = deployer
        .handle("command", "cd_remove", json!({"grouping_id": person}))
        .await;
    assert_eq!(removing["accepted"], json!(true), "{removing}");
    drain(&deployer, &mut rx).await;
    assert_eq!(record_of(&deployer, &ed).state, DeploymentState::Removed);
    let mark = fake
        .calls()
        .into_iter()
        .find(|call| call.action == "delete_ilk" && call.params["ilk_id"] == json!(person))
        .expect("the person's mark, sent though the SHM holds it no more");
    assert_eq!(mark.params["reason"], json!("ed_removed"));
    assert!(!fake
        .state
        .lock()
        .expect("fake")
        .identifiers
        .iter()
        .any(|held| held.ilk_id == person));
    // The name is free: a new ED is born with it.
    let reborn = born(&deployer, &mut rx, "cloud-ed-mb2").await;
    let reborn_person = reborn["grouping"]["id"].as_str().expect("ED").to_string();
    assert_ne!(reborn_person, person);
    // That one's person purged by the operator before its removal: the mark finds no ILK, which
    // is done, and the removal ends.
    fake.call(&AdminCall {
        action: "delete_ilk".to_string(),
        target: "motherbee".to_string(),
        params: json!({"ilk_id": reborn_person}),
        timeout: Duration::from_secs(1),
    })
    .await;
    fake.purge(&reborn_person);
    let removing = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"grouping_id": reborn_person}),
        )
        .await;
    assert_eq!(removing["accepted"], json!(true), "{removing}");
    drain(&deployer, &mut rx).await;
    assert_eq!(
        record_of(&deployer, &reborn).state,
        DeploymentState::Removed
    );
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_retire_whose_mark_failed_is_marked_by_sy_deploy() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (answer, mailbox_record) = born_with_mailbox(&deployer, &mut rx, "cloud-ed-10").await;
    let founding = record_of(&deployer, &answer);
    fake.state.lock().expect("fake").retire_marks = false;
    fake.clear_calls();
    deployer
        .handle(
            "command",
            "cd_remove",
            json!({"grouping_id": founding.grouping.short_id}),
        )
        .await;
    drain(&deployer, &mut rx).await;
    assert_eq!(
        deployer
            .record(&founding.deployment_id)
            .expect("record")
            .state,
        DeploymentState::Removed
    );
    assert_eq!(
        fake.writes(),
        [
            format!("kill_node {}", mailbox_record.nodes[0].node_name),
            format!("delete_ilk {}", mailbox_record.nodes[0].ilk_id),
            format!("kill_node {}", founding.nodes[1].node_name),
            format!("delete_ilk {}", founding.nodes[1].ilk_id),
            format!("kill_node {}", founding.nodes[0].node_name),
            format!("delete_ilk {}", founding.nodes[0].ilk_id),
            format!("delete_ilk {}", founding.grouping.id),
            format!("ed_mailbox_delete {LAURA}"),
        ]
    );
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn the_founding_deployment_alone_is_not_removable_while_others_exist() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (answer, mailbox_record) = born_with_mailbox(&deployer, &mut rx, "cloud-ed-11").await;
    let founding = record_of(&deployer, &answer);
    let id = founding.deployment_id.clone();
    // A later deployment in the grouping (a responsibility, in a later stage), recorded so.
    let mut later = founding.clone();
    later.deployment_id = "dp2laterrr".to_string();
    later.founding = false;
    later.email = None;
    later.request_key = "later".to_string();
    later.created_at_ms += 1000;
    for (n, node) in later.nodes.iter_mut().enumerate() {
        node.role = format!("{}x", node.role);
        node.node_name = format!("AI.collections{n}.{}@worker1", later.grouping.short_id);
        node.ilk_id = crate::ids::mint_ilk_id();
    }
    deployer
        .inner
        .lock()
        .expect("inner")
        .records
        .insert(later.deployment_id.clone(), later.clone());
    let refused = deployer
        .handle("command", "cd_remove", json!({"deployment_id": id}))
        .await;
    assert_eq!(code(&refused), "DEPLOYMENT_NOT_REMOVABLE", "{refused}");
    let all = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"grouping_id": later.grouping.short_id}),
        )
        .await;
    assert_eq!(
        all["deployment_ids"],
        json!(["dp2laterrr", mailbox_record.deployment_id, id]),
        "newest first: {all}"
    );
    let one = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"deployment_id": id, "grouping_id": "x"}),
        )
        .await;
    assert_eq!(code(&one), "INVALID_REQUEST");
    let _ = std::fs::remove_dir_all(store.root());
}

// --- the catalog and the tree ---------------------------------------------------------------------

#[tokio::test]
async fn the_catalog_lists_the_shipped_packages_and_each_connection_with_its_sheet() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, _rx) = open(&fake, &store).await;
    let catalog = deployer.handle("query", "cd_catalog", json!({})).await;
    let sources = catalog["sources"].as_array().expect("sources");
    let ids: Vec<&str> = sources.iter().filter_map(|s| s["id"].as_str()).collect();
    assert_eq!(ids, ["email-imap", "plain-ed"], "{catalog}");
    let plain = &sources[1];
    assert_eq!(plain["kind"], json!("executive"));
    assert_eq!(plain["origin"], json!("system"));
    assert_eq!(plain["offered_to"], json!({"tenants": "all"}));
    assert_eq!(plain["deploys_into"], json!("ed"));
    assert_eq!(plain["newest"], json!("7"));
    assert_eq!(plain["founds"], json!(true));
    assert!(plain.get("family").is_none());
    assert_eq!(plain["blanks"], plain["versions"][0]["blanks"]);
    let names = |blanks: &Value| -> Vec<String> {
        blanks
            .as_array()
            .expect("blanks")
            .iter()
            .filter_map(|blank| blank["name"].as_str().map(str::to_string))
            .collect()
    };
    assert_eq!(
        names(&plain["blanks"]),
        [
            "display_name",
            "company_name",
            "mailbox_name",
            "personality"
        ]
    );
    // The ED's system mailbox's name, Cloud's, always filled.
    assert_eq!(plain["blanks"][2]["type"], json!("mailbox_name"));
    assert_eq!(plain["blanks"][2]["optional"], json!(false));
    assert_eq!(plain["versions"].as_array().map(Vec::len), Some(1));
    // A connection's sheet: its family, address, credential, and its blanks, Cloud's form.
    let email = &sources[0];
    assert_eq!(
        (email["kind"].clone(), email["deploys_into"].clone()),
        (json!("connection"), json!("ed"))
    );
    assert_eq!(email["family"], json!("email"));
    assert_eq!(email["address"], json!("address"));
    assert_eq!(email["reports_connection"], json!(true));
    assert_eq!(
        email["credential"],
        json!({"kind": "password", "resource_type": "imap",
               "fields": [{"name": "password", "description": "The mailbox's password, for IMAP and SMTP."}]})
    );
    assert_eq!(email["versions"][0]["family"], json!("email"));
    let security = &email["blanks"][3];
    assert_eq!(
        (
            security["name"].clone(),
            security["type"].clone(),
            security["optional"].clone(),
            security["options"].clone()
        ),
        (
            json!("imap_security"),
            json!("choice"),
            json!(true),
            json!(["tls", "starttls"])
        )
    );
    assert_eq!(email["blanks"][9]["resource_type"], json!("imap"));
    // By kind.
    let connections = deployer
        .handle(
            "query",
            "cd_catalog",
            json!({"kind": "connection", "_caller": cloud(TENANT)}),
        )
        .await;
    let ids: Vec<&str> = connections["sources"]
        .as_array()
        .expect("sources")
        .iter()
        .filter_map(|s| s["id"].as_str())
        .collect();
    assert_eq!(ids, ["email-imap"]);
    // A copy is pinned by an order alone.
    assert!(store.source_copies().is_empty());
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_version_the_deb_drops_leaves_the_catalog_and_its_eds_run_on_their_copies() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-up").await;
    // An update ships plain-ed 8 and drops 7.
    let mut eight = plain_ed_value();
    eight["version"] = json!("8");
    ship(&store, eight);
    std::fs::remove_file(
        deployer
            .packages
            .place(PackageStore::System, "plain-ed", "7"),
    )
    .expect("dropped");
    let catalog = deployer
        .handle("query", "cd_catalog", json!({"kind": "executive"}))
        .await;
    let versions: Vec<&str> = catalog["sources"][0]["versions"]
        .as_array()
        .expect("versions")
        .iter()
        .filter_map(|version| version["version"].as_str())
        .collect();
    assert_eq!(versions, ["8"], "{catalog}");
    let mut seven = birth("cloud-ed-up-7", "ana@lab.test");
    let refused = deployer.handle("command", "cd_deploy", seven.clone()).await;
    assert_eq!(code(&refused), "SOURCE_NOT_FOUND", "{refused}");
    // A new ED is born of 8, which its order pins.
    seven["source"]["version"] = json!("8");
    let newer = deployer.handle("command", "cd_deploy", seven).await;
    assert_eq!(newer["accepted"], json!(true), "{newer}");
    drain(&deployer, &mut rx).await;
    let copies: Vec<String> = store
        .source_copies()
        .into_iter()
        .map(|(id, version, _)| format!("{id}/{version}"))
        .collect();
    assert_eq!(copies, ["plain-ed/7", "plain-ed/8"]);
    // The ED of 7 runs on its copy: it is removed with it, after a restart too.
    drop(deployer);
    let (deployer, mut rx) = open_empty(&fake, &store);
    let removing = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"grouping_id": ed["grouping"]["id"]}),
        )
        .await;
    assert_eq!(removing["accepted"], json!(true), "{removing}");
    drain(&deployer, &mut rx).await;
    assert_eq!(record_of(&deployer, &ed).state, DeploymentState::Removed);
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn the_tree_shows_the_ed_its_three_parts_and_its_two_deployments() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (answer, _) = born_with_mailbox(&deployer, &mut rx, "cloud-ed-12").await;
    let tree = deployer
        .handle(
            "query",
            "cd_tree",
            json!({"tenant_id": TENANT, "_caller": cloud(TENANT)}),
        )
        .await;
    assert_eq!(tree["status"], json!("ok"), "{tree}");
    let ed = &tree["eds"][0];
    assert_eq!(ed["ilk_id"], answer["grouping"]["id"]);
    assert_eq!(ed["email"], json!(LAURA));
    assert_eq!(ed["document_state"], json!("ok"));
    assert_eq!(ed["document"]["short_id"], answer["grouping"]["short_id"]);
    let roles: Vec<&str> = ed["parts"]
        .as_array()
        .expect("parts")
        .iter()
        .filter_map(|part| part["work_role"].as_str())
        .collect();
    // Its conscious, its system mailbox's IO and its customer's mailbox's.
    assert_eq!(roles.len(), 3);
    assert_eq!(
        (
            roles.iter().filter(|role| **role == "conscious").count(),
            roles.iter().filter(|role| **role == "channel").count()
        ),
        (1, 2),
        "{roles:?}"
    );
    assert_eq!(
        ed["parts"][0]["status"]["lifecycle_state"],
        json!("RUNNING")
    );
    let deployments = ed["deployments"].as_array().expect("deployments");
    assert_eq!(deployments.len(), 2);
    assert_eq!(deployments[0]["state"], json!("active"));
    assert_eq!(deployments[1]["source"]["id"], json!("email-imap"));
    assert_eq!(
        deployments[1]["connection"],
        json!({"family": "email", "address": LAURA_MAIL})
    );
    assert!(deployments[1].get("birth").is_none());
    assert_eq!(
        deployments[1]["credentials"][0]["key"],
        json!("acme-laura-imap")
    );
    assert_eq!(
        code(
            &deployer
                .handle("query", "cd_tree", json!({"_caller": {"by": "operator"}}))
                .await
        ),
        "INVALID_REQUEST"
    );
    let _ = std::fs::remove_dir_all(store.root());
}

/// Skipping live status keeps the deployment page (including its cursor) and the whole tree
/// apart from each node's status. In particular, no request goes to SY.admin for either read.
#[tokio::test]
async fn the_list_and_tree_can_skip_the_node_status_reads() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (ed, _) = born_with_mailbox(&deployer, &mut rx, "cloud-ed-reads").await;
    let got = deployer
        .handle(
            "query",
            "cd_get",
            json!({"_caller": cloud(TENANT), "deployment_id": ed["deployment_id"]}),
        )
        .await;
    assert_eq!(got["deployment"]["email"], json!(LAURA));
    for (action, path) in [
        ("cd_list", "/deployments/0/nodes"),
        ("cd_tree", "/eds/0/parts"),
    ] {
        let mut params = json!({"_caller": cloud(TENANT), "tenant_id": TENANT});
        if action == "cd_list" {
            params["limit"] = json!(1);
            params["grouping_id"] = ed["grouping"]["id"].clone();
        }
        fake.clear_calls();
        let mut expected = deployer.handle("query", action, params.clone()).await;
        assert_eq!(expected["status"], "ok", "{expected}");
        assert!(fake
            .calls()
            .iter()
            .any(|call| call.action == "get_node_status"));
        if action == "cd_list" {
            assert_eq!(expected["count"], 1);
            assert!(expected["next_cursor"].is_string());
        } else {
            assert_eq!(expected["eds"][0]["email"], got["deployment"]["email"]);
        }
        for flag in [json!(true), Value::Null, json!("true")] {
            params["node_status"] = flag;
            assert_eq!(
                deployer.handle("query", action, params.clone()).await,
                expected
            );
        }

        let nodes = expected
            .pointer_mut(path)
            .and_then(Value::as_array_mut)
            .expect("nodes");
        assert!(!nodes.is_empty());
        for node in nodes {
            let status = node
                .as_object_mut()
                .expect("a node")
                .remove("status")
                .expect("status");
            assert_eq!(status["lifecycle_state"], "RUNNING");
        }
        fake.clear_calls();
        for flag in [json!(false), json!("false")] {
            params["node_status"] = flag;
            assert_eq!(
                deployer.handle("query", action, params.clone()).await,
                expected
            );
            assert!(fake.calls().is_empty(), "{action}");
        }
        for bad in [json!("no"), json!(0), json!({})] {
            params["node_status"] = bad;
            let refusal = deployer.handle("query", action, params.clone()).await;
            assert_eq!(code(&refusal), "INVALID_REQUEST", "{refusal}");
            assert!(fake.calls().is_empty(), "{action}");
        }
    }
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn an_order_of_the_wrong_kind_or_unknown_is_refused() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, _rx) = open(&fake, &store).await;
    assert_eq!(
        code(&deployer.handle("query", "cd_deploy", order("k")).await),
        "INVALID_REQUEST"
    );
    assert_eq!(
        code(&deployer.handle("command", "cd_list", json!({})).await),
        "INVALID_REQUEST"
    );
    // The publish is gone: the catalog is the package stores.
    for gone in ["cd_publish", "cd_unpublish", "cd_delete_source"] {
        let answer = deployer.handle("command", gone, json!({})).await;
        assert_eq!(code(&answer), "INVALID_REQUEST", "{answer}");
        assert!(
            answer["message"]
                .as_str()
                .is_some_and(|message| message.contains("has no action")),
            "{answer}"
        );
    }
    assert_eq!(
        code(
            &deployer
                .handle("query", "cd_get", json!({"deployment_id": "dp2nothere"}))
                .await
        ),
        "NOT_FOUND"
    );
    let _ = std::fs::remove_dir_all(store.root());
}

// --- the catalog from the package stores --------------------------------------------------------

/// A capability's order into a grouping.
fn capability_order(key: &str, id: &str, grouping: Value) -> Value {
    json!({
        "tenant_id": TENANT,
        "request_key": key,
        "source": {"id": id},
        "grouping": grouping,
        "blanks": billing_blanks(),
        "_caller": cloud(TENANT),
    })
}

#[tokio::test]
async fn a_new_installation_offers_what_the_deb_ships_from_its_first_answer() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    // Nothing shipped: nothing offered, and an order finds no package.
    let (deployer, _rx) = open_empty(&fake, &store);
    let catalog = deployer.handle("query", "cd_catalog", json!({})).await;
    assert_eq!(catalog["sources"], json!([]), "{catalog}");
    let answer = deployer
        .handle("command", "cd_deploy", order("cloud-ed-early"))
        .await;
    assert_eq!(code(&answer), "SOURCE_NOT_FOUND", "{answer}");
    // The .deb's package, read at the next call: nothing published, nothing started again.
    ship(&store, plain_ed_value());
    let catalog = deployer
        .handle("query", "cd_catalog", json!({"kind": "executive"}))
        .await;
    assert_eq!(
        catalog["sources"][0]["versions"][0]["hash"],
        json!(plain_ed().hash),
        "{catalog}"
    );
    let answer = deployer
        .handle("command", "cd_deploy", order("cloud-ed-early"))
        .await;
    assert_eq!(answer["accepted"], json!(true), "{answer}");
    // The order pinned its version's copy, the package's canonical bytes.
    assert_eq!(
        store.source_copies(),
        [(
            "plain-ed".to_string(),
            "7".to_string(),
            plain_ed().canonical
        )]
    );
    // SY.deploy started again offers the same.
    drop(deployer);
    let (deployer, _rx) = open_empty(&fake, &store);
    assert_eq!(deployer.catalog().len(), 1);
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_version_the_stores_hold_with_another_content_is_left_out() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-ch").await;
    // An update ships plain-ed 7 changed: a change is a new version, so it is left out. A package
    // that does not pass its check is left out as well.
    let mut changed = plain_ed_value();
    changed["title"] = json!("Another title");
    ship(&store, changed.clone());
    let mut kindless = plain_ed_value();
    kindless["version"] = json!("8");
    kindless.as_object_mut().expect("o").remove("kind");
    ship(&store, kindless);
    let catalog = deployer
        .handle("query", "cd_catalog", json!({"kind": "executive"}))
        .await;
    assert_eq!(catalog["sources"], json!([]), "{catalog}");
    assert_eq!(
        code(
            &deployer
                .handle(
                    "command",
                    "cd_deploy",
                    birth("cloud-ed-ch2", "ana@lab.test")
                )
                .await
        ),
        "SOURCE_NOT_FOUND"
    );
    // The ED runs on its copy, the first content's.
    let record = record_of(&deployer, &ed);
    assert_eq!(
        deployer.copy_of(&record.source).expect("its copy").hash,
        plain_ed().hash
    );
    // Once no record names the copy, the version is offered as the stores hold it.
    deployer
        .handle(
            "command",
            "cd_remove",
            json!({"grouping_id": ed["grouping"]["id"]}),
        )
        .await;
    drain(&deployer, &mut rx).await;
    let forgotten = forget(&deployer, &record.deployment_id, operator()).await;
    assert_eq!(forgotten["forgotten"], json!(true), "{forgotten}");
    assert!(store.source_copies().is_empty());
    let catalog = deployer
        .handle("query", "cd_catalog", json!({"kind": "executive"}))
        .await;
    assert_eq!(
        catalog["sources"][0]["versions"][0]["hash"],
        json!(parse_package_value(&changed).expect("parses").hash),
        "{catalog}"
    );
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_withdrawn_version_is_not_offered_and_its_deployments_keep_it() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-w").await;
    // A newer version, then the ED's own withdrawn.
    let mut newer = plain_ed_value();
    newer["version"] = json!("8");
    ship(&store, newer);
    assert!(matches!(
        deployer.packages.withdraw("plain-ed", "7", "operator", 1),
        Ok(WithdrawOutcome::Withdrawn(_))
    ));
    let catalog = deployer
        .handle("query", "cd_catalog", json!({"kind": "executive"}))
        .await;
    // Version 7 is still offered: the newest offered is the catalog's.
    assert_eq!(catalog["sources"][0]["newest"], json!("8"), "{catalog}");
    assert_eq!(
        catalog["sources"][0]["versions"].as_array().map(Vec::len),
        Some(1),
        "{catalog}"
    );
    assert_eq!(
        code(
            &deployer
                .handle("command", "cd_deploy", order("cloud-ed-w2"))
                .await
        ),
        "SOURCE_NOT_FOUND"
    );
    // The ED that runs it is removed with it, after a restart too: still withdrawn.
    drop(deployer);
    let (deployer, mut rx) = open_empty(&fake, &store);
    assert_eq!(
        code(
            &deployer
                .handle("command", "cd_deploy", order("cloud-ed-w2"))
                .await
        ),
        "SOURCE_NOT_FOUND"
    );
    let removing = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"grouping_id": ed["grouping"]["id"]}),
        )
        .await;
    assert_eq!(removing["accepted"], json!(true), "{removing}");
    drain(&deployer, &mut rx).await;
    assert_eq!(record_of(&deployer, &ed).state, DeploymentState::Removed);
    // Offered again, it is listed again.
    assert_eq!(
        deployer.packages.offer("plain-ed", "7"),
        Ok(OfferOutcome::Offered)
    );
    let catalog = deployer
        .handle("query", "cd_catalog", json!({"kind": "executive"}))
        .await;
    assert_eq!(
        catalog["sources"][0]["versions"].as_array().map(Vec::len),
        Some(2),
        "{catalog}"
    );
    // A withdrawals' file that does not read offers nothing: it fails closed.
    std::fs::write(deployer.packages.withdrawals_path(), b"{").expect("written");
    let catalog = deployer.handle("query", "cd_catalog", json!({})).await;
    assert_eq!(catalog["sources"], json!([]), "{catalog}");
    let _ = std::fs::remove_dir_all(store.root());
}

// --- a version deleted, a deployment forgotten ----------------------------------------------------

/// `cd_forget`, as the operator or Archi sends it.
async fn forget(deployer: &Deployer, deployment_id: &str, caller: Value) -> Value {
    deployer
        .handle(
            "command",
            "cd_forget",
            json!({"deployment_id": deployment_id, "_caller": caller}),
        )
        .await
}

#[tokio::test]
async fn a_deleted_version_leaves_the_catalog_and_its_deployment_runs_on_its_copy() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    release(&store, billing_value());
    let ed = born(&deployer, &mut rx, "cloud-ed-del").await;
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    let capability = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("cap-del", "billing", json!({"kind": "ed", "id": short_id})),
        )
        .await;
    assert_eq!(capability["accepted"], json!(true), "{capability}");
    drain(&deployer, &mut rx).await;
    // Deleted while a deployment runs it: the catalog offers it no more, and no order takes it.
    deployer
        .packages
        .delete_own("billing", "1")
        .expect("deleted");
    let catalog = deployer
        .handle("query", "cd_catalog", json!({"kind": "capability"}))
        .await;
    assert_eq!(catalog["sources"], json!([]), "{catalog}");
    let order = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order(
                "cap-del-2",
                "billing",
                json!({"kind": "ed", "id": short_id}),
            ),
        )
        .await;
    assert_eq!(code(&order), "SOURCE_NOT_FOUND", "{order}");
    // The deployment runs on its copy: it is removed with it, after a restart too.
    drop(deployer);
    let (deployer, mut rx) = open_empty(&fake, &store);
    let id = capability["deployment_id"].as_str().expect("id");
    deployer
        .handle("command", "cd_remove", json!({"deployment_id": id}))
        .await;
    drain(&deployer, &mut rx).await;
    assert_eq!(
        deployer.record(id).expect("record").state,
        DeploymentState::Removed
    );
    // Each copy goes with the last record that names it, once its grouping holds nothing.
    deployer
        .handle("command", "cd_remove", json!({"grouping_id": short_id}))
        .await;
    drain(&deployer, &mut rx).await;
    let copies = |store: &Store| -> Vec<String> {
        store
            .source_copies()
            .into_iter()
            .map(|(id, version, _)| format!("{id}/{version}"))
            .collect()
    };
    assert_eq!(copies(&store), ["billing/1", "plain-ed/7"]);
    assert_eq!(
        forget(&deployer, id, operator()).await["forgotten"],
        json!(true)
    );
    assert_eq!(copies(&store), ["plain-ed/7"]);
    let founding = ed["deployment_id"].as_str().expect("id");
    assert_eq!(
        forget(&deployer, founding, operator()).await["forgotten"],
        json!(true)
    );
    assert!(copies(&store).is_empty());
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_copy_no_record_names_goes_at_the_start() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    store
        .keep_source_copy("old-ed", "1", b"{\"schema\": 1}")
        .expect("kept");
    let (deployer, _rx) = open(&fake, &store).await;
    assert!(store.source_copies().is_empty());
    assert!(deployer.inner.lock().expect("inner").sources.is_empty());
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn an_order_whose_version_changed_while_it_was_checked_takes_nothing() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    release(&store, billing_value());
    let ed = born(&deployer, &mut rx, "cloud-ed-race").await;
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    let records = lock_records(&deployer);
    let gate = Arc::new(tokio::sync::Notify::new());
    fake.state.lock().expect("fake").held = Some(("vault_list".to_string(), Arc::clone(&gate)));
    let order = capability_order("cap-race", "billing", json!({"kind": "ed", "id": short_id}));
    let (answer, ()) = tokio::join!(deployer.handle("command", "cd_deploy", order), async {
        // The order waits at its keys' check, not yet recorded: meanwhile another content of
        // billing 1 is pinned, as by an order of the version changed in the stores.
        while fake.state.lock().expect("fake").held_calls == 0 {
            tokio::task::yield_now().await;
        }
        assert_eq!(lock_records(&deployer), records);
        let mut changed = billing_value();
        changed["title"] = json!("Billing, changed");
        let parsed = parse_package_value(&changed).expect("parses");
        deployer
            .inner
            .lock()
            .expect("inner")
            .sources
            .insert(("billing".to_string(), "1".to_string()), parsed);
        fake.state.lock().expect("fake").held = None;
        gate.notify_waiters();
    });
    assert_eq!(code(&answer), "SOURCE_NOT_FOUND", "{answer}");
    assert!(
        answer["message"]
            .as_str()
            .is_some_and(|message| message.contains("changed while the order was checked")),
        "{answer}"
    );
    // Nothing of the order is left: no record, on disk or in memory, and no journal.
    assert_eq!(lock_records(&deployer), records);
    assert_eq!(store.load_deployments().0.len(), records);
    let journals = std::fs::read_dir(store.root().join("journal"))
        .expect("journal")
        .count();
    assert_eq!(journals, records);
    drain(&deployer, &mut rx).await;
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_removed_deployment_is_forgotten_once_its_grouping_holds_nothing() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (ed, mailbox_record) = born_with_mailbox(&deployer, &mut rx, "cloud-ed-f").await;
    let founding = record_of(&deployer, &ed);
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    // Not removed: not forgotten.
    let active = forget(&deployer, &founding.deployment_id, operator()).await;
    assert_eq!(code(&active), "DEPLOYMENT_NOT_FORGETTABLE", "{active}");
    // The mailbox removed while its ED lives: its record names its IO's retired ILK, which the ED
    // takes back when the mailbox is added again (FINDINGS A-373).
    deployer
        .handle(
            "command",
            "cd_remove",
            json!({"deployment_id": mailbox_record.deployment_id}),
        )
        .await;
    drain(&deployer, &mut rx).await;
    assert_eq!(
        deployer
            .record(&mailbox_record.deployment_id)
            .expect("record")
            .state,
        DeploymentState::Removed
    );
    let alive = forget(&deployer, &mailbox_record.deployment_id, operator()).await;
    assert_eq!(code(&alive), "DEPLOYMENT_NOT_FORGETTABLE", "{alive}");
    assert!(
        alive["message"]
            .as_str()
            .is_some_and(|message| message.contains(&founding.deployment_id)),
        "{alive}"
    );
    // A tenant's claim forgets nothing; an id that is none, or no id, neither.
    let claimed = forget(&deployer, &mailbox_record.deployment_id, cloud(TENANT)).await;
    assert_eq!(code(&claimed), "INVALID_REQUEST", "{claimed}");
    assert_eq!(
        code(&forget(&deployer, "dp5zzzzzzz", operator()).await),
        "NOT_FOUND"
    );
    assert_eq!(
        code(&forget(&deployer, "x", operator()).await),
        "INVALID_REQUEST"
    );
    // The whole ED removed: each record goes, with its journal.
    deployer
        .handle("command", "cd_remove", json!({"grouping_id": short_id}))
        .await;
    drain(&deployer, &mut rx).await;
    for id in [&mailbox_record.deployment_id, &founding.deployment_id] {
        let forgotten = forget(&deployer, id, operator()).await;
        assert_eq!(
            forgotten,
            json!({"status": "ok", "deployment_id": id, "forgotten": true})
        );
        assert!(deployer.record(id).is_none());
        assert!(store.read_journal(id).is_empty());
        assert_eq!(code(&forget(&deployer, id, operator()).await), "NOT_FOUND");
        let got = deployer
            .handle("query", "cd_get", json!({"deployment_id": id}))
            .await;
        assert_eq!(code(&got), "NOT_FOUND", "{got}");
    }
    // Its request key is held no more: an order under it is a new deployment.
    let again = deployer
        .handle("command", "cd_deploy", birth("cloud-ed-f", "ana@lab.test"))
        .await;
    assert_eq!(again["accepted"], json!(true), "{again}");
    // SY.deploy started again does not read them back.
    let (reopened, _rx) = open_empty(&fake, &store);
    assert!(reopened.record(&founding.deployment_id).is_none());
    assert!(reopened.record(&mailbox_record.deployment_id).is_none());
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn the_catalog_offers_each_tenant_its_own_by_kind_and_each_ed_its_capabilities() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-c").await;
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    release(&store, billing_value());
    // A custom capability of the other tenant, and one narrowed to another ED.
    let mut custom = billing_value();
    custom["id"] = json!("billing-custom");
    custom["origin"] = json!("custom");
    custom["offered_to"] = json!({"tenants": [OTHER_TENANT]});
    release(&store, custom);
    let mut narrowed = billing_value();
    narrowed["id"] = json!("billing-narrow");
    narrowed["offered_to"] = json!({"tenants": "all", "eds": ["ed5aaaaaaa"]});
    release(&store, narrowed);
    let listed = |answer: &Value| -> Vec<String> {
        answer["sources"]
            .as_array()
            .expect("sources")
            .iter()
            .filter_map(|source| source["id"].as_str().map(str::to_string))
            .collect()
    };
    let catalog = |fields: Value| {
        let deployer = Arc::clone(&deployer);
        async move { deployer.handle("query", "cd_catalog", fields).await }
    };
    assert_eq!(
        listed(&catalog(json!({"_caller": cloud(TENANT)})).await),
        ["billing", "billing-narrow", "email-imap", "plain-ed"]
    );
    assert_eq!(
        listed(&catalog(json!({"_caller": cloud(OTHER_TENANT)})).await),
        [
            "billing",
            "billing-custom",
            "billing-narrow",
            "email-imap",
            "plain-ed"
        ]
    );
    assert_eq!(
        listed(&catalog(json!({"tenant_id": OTHER_TENANT, "_caller": cloud(TENANT)})).await),
        Vec::<String>::new()
    );
    assert_eq!(
        listed(&catalog(json!({"_caller": operator()})).await).len(),
        5
    );
    assert_eq!(
        listed(&catalog(json!({"kind": "executive", "_caller": cloud(TENANT)})).await),
        ["plain-ed"]
    );
    assert_eq!(
        listed(
            &catalog(
                json!({"kind": "capability", "grouping_id": short_id, "_caller": cloud(TENANT)})
            )
            .await
        ),
        ["billing"]
    );
    assert_eq!(
        listed(
            &catalog(
                json!({"kind": "connection", "grouping_id": short_id, "_caller": cloud(TENANT)})
            )
            .await
        ),
        ["email-imap"]
    );
    assert_eq!(
        code(&catalog(json!({"kind": "service", "_caller": cloud(TENANT)})).await),
        "INVALID_REQUEST"
    );
    assert_eq!(
        code(&catalog(json!({"grouping_id": "ed5aaaaaaa", "_caller": cloud(TENANT)})).await),
        "NOT_FOUND"
    );
    let billing =
        &catalog(json!({"kind": "capability", "_caller": cloud(TENANT)})).await["sources"][0];
    assert_eq!(billing["origin"], json!("catalog"));
    assert_eq!(billing["deploys_into"], json!("ed"));
    assert_eq!(
        billing["offered_to"],
        json!({"tenants": "all", "eds": "all"})
    );
    let kinds: Vec<&str> = billing["versions"][0]["parts"]
        .as_array()
        .expect("parts")
        .iter()
        .filter_map(|part| part["kind"].as_str())
        .collect();
    assert_eq!(kinds, ["AI", "IO", "WF"]);
    // What the catalog does not offer the tenant, or the ED, it cannot deploy.
    let refused = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order(
                "k1",
                "billing-custom",
                json!({"kind": "ed", "id": short_id}),
            ),
        )
        .await;
    assert_eq!(code(&refused), "SOURCE_NOT_FOUND", "{refused}");
    let refused = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order(
                "k2",
                "billing-narrow",
                json!({"kind": "ed", "id": short_id}),
            ),
        )
        .await;
    assert_eq!(code(&refused), "SOURCE_NOT_FOUND", "{refused}");
    let _ = std::fs::remove_dir_all(store.root());
}

// --- stage 3: capabilities ----------------------------------------------------------------------

#[tokio::test]
async fn a_capability_goes_into_its_ed_its_door_last_and_leaves_first() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    release(&store, billing_value());
    let ed = born(&deployer, &mut rx, "cloud-ed-cap").await;
    let person = ed["grouping"]["id"].as_str().expect("ED").to_string();
    let short_id = ed["grouping"]["short_id"]
        .as_str()
        .expect("short id")
        .to_string();
    let founding = deployer
        .record(ed["deployment_id"].as_str().expect("id"))
        .expect("record");
    let conscious = founding.nodes[0].node_name.clone();
    // A capability of one ED names its ED.
    let nameless = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("cap-0", "billing", json!({"kind": "ed"})),
        )
        .await;
    assert_eq!(code(&nameless), "INVALID_REQUEST", "{nameless}");
    let into_tenant = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("cap-0", "billing", json!({"kind": "tenant"})),
        )
        .await;
    assert_eq!(code(&into_tenant), "INVALID_REQUEST", "{into_tenant}");
    let nowhere = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order(
                "cap-0",
                "billing",
                json!({"kind": "ed", "id": "ed5aaaaaaa"}),
            ),
        )
        .await;
    assert_eq!(code(&nowhere), "NOT_FOUND", "{nowhere}");

    fake.clear_calls();
    let answer = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("cap-1", "billing", json!({"kind": "ed", "id": person})),
        )
        .await;
    assert_eq!(answer["accepted"], json!(true), "{answer}");
    assert_eq!(answer["grouping"]["short_id"], json!(short_id));
    assert_eq!(answer["grouping"]["conscious"], json!(conscious));
    let id = answer["deployment_id"].as_str().expect("id").to_string();
    let record = deployer.record(&id).expect("record");
    assert!(!record.founding);
    let names: Vec<&str> = record.nodes.iter().map(|n| n.node_name.as_str()).collect();
    assert_eq!(
        names,
        [
            format!("AI.billing.{short_id}@worker1"),
            format!("IO.crm.{short_id}@worker1"),
            format!("WF.billing.{short_id}@worker1"),
        ]
    );
    assert!(record.nodes[2].ilk_id.is_empty());
    assert_eq!(record.nodes[2].runtime, format!("wf.billing.{short_id}"));
    // The same capability twice into one ED is refused.
    let twice = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("cap-2", "billing", json!({"kind": "ed", "id": short_id})),
        )
        .await;
    assert_eq!(code(&twice), "BUSY", "{twice}");

    drain(&deployer, &mut rx).await;
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    assert_writes(
        &fake,
        &[
            "run_node AI.billing.",
            "set_ilk_works_for",
            "set_ilk_definition",
            "run_node IO.crm.",
            "set_ilk_works_for",
            "wf_rules_compile_apply billing.",
            "set_ilk_works_for",
            "set_capability_document",
            "vault_assign acme-crm",
        ],
    );
    let door_ilk = record.nodes[2].ilk_id.clone();
    assert!(crate::ids::is_ilk_id(&door_ilk), "{record:#?}");
    // Its door's ILK holds the capability's document: billing 1, no particular responsibility.
    assert_eq!(
        door_document(&fake, &door_ilk),
        Some(json!({"schema": 1, "capability": "billing", "version": "1", "responsibilities": []}))
    );
    {
        let state = fake.state.lock().expect("fake");
        for (node, role) in record
            .nodes
            .iter()
            .zip(["agent", "connector", "capability"])
        {
            let ilk = &state.ilks[&node.ilk_id];
            assert_eq!(ilk.works_for.as_deref(), Some(person.as_str()), "{role}");
            assert_eq!(ilk.work_role.as_deref(), Some(role));
        }
        let definition = &state.workflows[&("worker1".to_string(), format!("billing.{short_id}"))];
        assert_eq!(definition["start_from"], json!([conscious]));
        assert_eq!(
            definition["states"][0]["entry_actions"][0]["target"],
            json!(format!("AI.billing.{short_id}@worker1"))
        );
        assert_eq!(
            state.nodes[&format!("IO.crm.{short_id}@worker1")].config["auth"]["key"],
            json!("acme-crm")
        );
    }
    let compile = fake
        .calls()
        .into_iter()
        .find(|call| call.action == "wf_rules_compile_apply")
        .expect("the compile");
    assert_eq!(compile.target, "worker1");
    assert_eq!(compile.params["tenant_id"], json!(TENANT));
    assert_eq!(compile.params["auto_spawn"], json!(true));
    // cd_get's progress is the whole try: the read again after the compile continues it.
    let got = deployer
        .handle("query", "cd_get", json!({"deployment_id": id}))
        .await;
    let steps: Vec<&str> = got["deployment"]["progress"]
        .as_array()
        .expect("progress")
        .iter()
        .filter_map(|step| step["step"].as_str())
        .collect();
    assert_eq!(steps.first(), Some(&"write_assets:billing"), "{steps:?}");
    assert!(steps.contains(&"read_node:door") && steps.last() == Some(&"record_active"));
    // No node of a capability carries a person (its connector is no channel): none is read for one.
    assert!(
        !steps.iter().any(|step| step.starts_with("check_person")),
        "{steps:?}"
    );
    // The tree shows the ED's parts: its conscious, its mailbox's IO and the capability's three.
    let tree = deployer
        .handle("query", "cd_tree", json!({"tenant_id": TENANT}))
        .await;
    assert_eq!(tree["eds"][0]["parts"].as_array().map(Vec::len), Some(5));
    assert_eq!(
        tree["eds"][0]["deployments"].as_array().map(Vec::len),
        Some(2)
    );
    // Again into the same ED, once active: the ED runs it already.
    let again = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("cap-3", "billing", json!({"kind": "ed", "id": short_id})),
        )
        .await;
    assert_eq!(code(&again), "INVALID_REQUEST", "{again}");

    // The capability alone: its door first, then its connector, then its agent; the ED stays.
    fake.clear_calls();
    let removing = deployer
        .handle("command", "cd_remove", json!({"deployment_id": id}))
        .await;
    assert_eq!(removing["accepted"], json!(true), "{removing}");
    drain(&deployer, &mut rx).await;
    assert_eq!(
        deployer.record(&id).expect("record").state,
        DeploymentState::Removed
    );
    assert_eq!(
        fake.writes(),
        [
            format!("wf_rules_delete billing.{short_id}"),
            format!("kill_node IO.crm.{short_id}@worker1"),
            format!("kill_node AI.billing.{short_id}@worker1"),
        ]
    );
    let delete = fake
        .calls()
        .into_iter()
        .find(|call| call.action == "wf_rules_delete")
        .expect("the delete");
    assert_eq!(
        delete.params,
        json!({"workflow_name": format!("billing.{short_id}"), "force": true, "retire": true})
    );
    assert!(!fake
        .state
        .lock()
        .expect("fake")
        .ilks
        .contains_key(&door_ilk));
    assert_eq!(
        deployer
            .record(&founding.deployment_id)
            .expect("founding")
            .state,
        DeploymentState::Active
    );
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn an_ed_s_removal_removes_its_capabilities_and_connections_first() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    release(&store, billing_value());
    let (ed, mailbox_record) = born_with_mailbox(&deployer, &mut rx, "cloud-ed-r").await;
    let person = ed["grouping"]["id"].as_str().expect("ED").to_string();
    let short_id = ed["grouping"]["short_id"]
        .as_str()
        .expect("short")
        .to_string();
    let capability = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("cap-r", "billing", json!({"kind": "ed", "id": person})),
        )
        .await;
    drain(&deployer, &mut rx).await;
    // The executive alone, while its ED has a capability, is not removable.
    let alone = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"deployment_id": ed["deployment_id"]}),
        )
        .await;
    assert_eq!(code(&alone), "DEPLOYMENT_NOT_REMOVABLE", "{alone}");
    fake.clear_calls();
    let removing = deployer
        .handle("command", "cd_remove", json!({"grouping_id": short_id}))
        .await;
    assert_eq!(
        removing["deployment_ids"],
        json!([
            capability["deployment_id"],
            mailbox_record.deployment_id,
            ed["deployment_id"]
        ]),
        "{removing}"
    );
    drain(&deployer, &mut rx).await;
    assert_eq!(
        fake.writes(),
        [
            format!("wf_rules_delete billing.{short_id}"),
            format!("kill_node IO.crm.{short_id}@worker1"),
            format!("kill_node AI.billing.{short_id}@worker1"),
            format!("kill_node IO.imap.{short_id}.laura_acme.test@worker1"),
            format!("kill_node IO.imap.{short_id}.laura_lab.test@worker1"),
            format!("kill_node AI.{short_id}@worker1"),
            format!("delete_ilk {person}"),
            format!("ed_mailbox_delete {LAURA}"),
        ]
    );
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn the_tenant_s_grouping_is_made_by_the_first_deployment_that_needs_it() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    release(&store, every_ed_value());
    // An infrastructure: an agent and a connector, general for every ED of the tenant.
    let mut infrastructure = billing_value();
    infrastructure["id"] = json!("crm-sync");
    infrastructure["kind"] = json!("infrastructure");
    infrastructure["offered_to"] = json!({"tenants": "all"});
    infrastructure["nodes"].as_array_mut().expect("nodes").pop();
    infrastructure["nodes"][0]["middle"] = json!("sync");
    infrastructure["nodes"][1]["middle"] = json!("sync");
    assert_eq!(
        parse_package_value(&infrastructure)
            .expect("infrastructure")
            .package
            .deploys_into(),
        "tenant"
    );
    release(&store, infrastructure);
    // A capability of every ED goes into the tenant's grouping, never an ED's.
    let into_ed = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order(
                "all-0",
                "billing-all",
                json!({"kind": "ed", "id": "ed5aaaaaaa"}),
            ),
        )
        .await;
    assert_eq!(code(&into_ed), "INVALID_REQUEST", "{into_ed}");
    let named = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order(
                "all-0",
                "billing-all",
                json!({"kind": "tenant", "id": TENANT}),
            ),
        )
        .await;
    assert_eq!(code(&named), "NOT_FOUND", "{named}");

    let first = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("all-1", "billing-all", json!({"kind": "tenant"})),
        )
        .await;
    assert_eq!(first["accepted"], json!(true), "{first}");
    assert_eq!(first["grouping"]["kind"], json!("tenant"));
    assert_eq!(first["grouping"]["id"], json!(TENANT));
    let short_id = first["grouping"]["short_id"]
        .as_str()
        .expect("short id")
        .to_string();
    assert!(crate::ids::is_short_id(&short_id, "tenant"), "{short_id}");
    drain(&deployer, &mut rx).await;
    let record = deployer
        .record(first["deployment_id"].as_str().expect("id"))
        .expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    assert_eq!(
        record.nodes[2].node_name,
        format!("WF.billing.{short_id}@worker1")
    );
    {
        let state = fake.state.lock().expect("fake");
        // Only the door carries a relation: a capability's, to nobody.
        let door = &state.ilks[&record.nodes[2].ilk_id];
        assert_eq!(
            (door.works_for.clone(), door.work_role.as_deref()),
            (None, Some("capability"))
        );
        for node in &record.nodes[..2] {
            let ilk = &state.ilks[&node.ilk_id];
            assert_eq!((ilk.works_for.clone(), ilk.work_role.clone()), (None, None));
        }
        let definition = &state.workflows[&("worker1".to_string(), format!("billing.{short_id}"))];
        assert_eq!(definition["start_from"], json!([{"consciouses": "tenant"}]));
    }
    let relations = fake
        .calls()
        .into_iter()
        .filter(|call| call.action == "set_ilk_works_for")
        .map(|call| call.params)
        .collect::<Vec<_>>();
    assert_eq!(
        relations,
        [json!({"ilk_id": record.nodes[2].ilk_id, "works_for": null, "work_role": "capability"})]
    );
    // Its door holds its document as any capability's door does.
    assert_eq!(
        door_document(&fake, &record.nodes[2].ilk_id),
        Some(json!({
            "schema": 1,
            "capability": "billing-all",
            "version": "1",
            "responsibilities": [],
        }))
    );
    // The capability's connector holds its CRM key (FINDINGS A-395): an infrastructure that names
    // it too is refused, its vault_key blank named.
    let shared = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order(
                "infra-0",
                "crm-sync",
                json!({"kind": "tenant", "id": short_id}),
            ),
        )
        .await;
    assert_eq!(code(&shared), "CREDENTIAL_IN_USE", "{shared}");
    assert_eq!(shared["blank"], json!("blanks.crm_key"));
    assert_eq!(shared["held_by"], first["deployment_id"]);
    // The infrastructure goes into the same grouping, named or not, with a key of its own.
    add_secret(&fake, "acme-crm-sync", "api_key");
    let mut infra = capability_order(
        "infra-1",
        "crm-sync",
        json!({"kind": "tenant", "id": short_id}),
    );
    infra["blanks"]["crm_key"] = json!("acme-crm-sync");
    let second = deployer.handle("command", "cd_deploy", infra).await;
    assert_eq!(second["grouping"]["short_id"], json!(short_id), "{second}");
    drain(&deployer, &mut rx).await;
    // The tree shows the tenant's grouping's deployments as its infra.
    let tree = deployer
        .handle("query", "cd_tree", json!({"tenant_id": TENANT}))
        .await;
    assert_eq!(tree["infra"].as_array().map(Vec::len), Some(2), "{tree}");
    // Removed by the tenant's id: the newest first.
    fake.clear_calls();
    let removing = deployer
        .handle("command", "cd_remove", json!({"grouping_id": TENANT}))
        .await;
    assert_eq!(
        removing["deployment_ids"],
        json!([second["deployment_id"], first["deployment_id"]]),
        "{removing}"
    );
    drain(&deployer, &mut rx).await;
    let writes = fake.writes();
    assert_eq!(writes.len(), 5, "{writes:#?}");
    assert!(writes[0].starts_with("kill_node IO.sync."), "{writes:#?}");
    assert_eq!(writes[2], format!("wf_rules_delete billing.{short_id}"));
    // With none of its deployments left, the next makes a new one.
    let third = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("infra-2", "crm-sync", json!({"kind": "tenant"})),
        )
        .await;
    assert_eq!(third["accepted"], json!(true), "{third}");
    assert_ne!(third["grouping"]["short_id"], json!(short_id));
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_door_whose_retire_left_its_ilk_active_is_marked_by_sy_deploy() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    release(&store, billing_value());
    let ed = born(&deployer, &mut rx, "cloud-ed-m").await;
    let short_id = ed["grouping"]["short_id"]
        .as_str()
        .expect("short")
        .to_string();
    let capability = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("cap-m", "billing", json!({"kind": "ed", "id": short_id})),
        )
        .await;
    drain(&deployer, &mut rx).await;
    let id = capability["deployment_id"]
        .as_str()
        .expect("id")
        .to_string();
    let record = deployer.record(&id).expect("record");
    fake.state.lock().expect("fake").retire_marks = false;
    fake.clear_calls();
    deployer
        .handle("command", "cd_remove", json!({"deployment_id": id}))
        .await;
    drain(&deployer, &mut rx).await;
    assert_eq!(
        deployer.record(&id).expect("record").state,
        DeploymentState::Removed
    );
    assert_eq!(
        fake.writes(),
        [
            format!("wf_rules_delete billing.{short_id}"),
            format!("delete_ilk {}", record.nodes[2].ilk_id),
            format!("kill_node IO.crm.{short_id}@worker1"),
            format!("delete_ilk {}", record.nodes[1].ilk_id),
            format!("kill_node AI.billing.{short_id}@worker1"),
            format!("delete_ilk {}", record.nodes[0].ilk_id),
        ]
    );
    let _ = std::fs::remove_dir_all(store.root());
}

// --- FINDINGS A-373: a removed deployment's nodes taken back ---------------------------------------

/// A deployment's last try's steps, as cd_get's progress shows them.
async fn progress_steps(deployer: &Deployer, id: &str) -> Vec<String> {
    let got = deployer
        .handle("query", "cd_get", json!({"deployment_id": id}))
        .await;
    got["deployment"]["progress"]
        .as_array()
        .expect("progress")
        .iter()
        .filter_map(|step| step["step"].as_str().map(str::to_string))
        .collect()
}

/// The ED's mailbox on another mail server: the same package, the ED's email, other hosts.
fn moved_mailbox() -> Value {
    let mut blanks = mailbox_blanks(LAURA_MAIL);
    blanks["imap_host"] = json!("imap.lab.test");
    blanks["smtp_host"] = json!("smtp.lab.test");
    json!({"source": {"id": "email-imap", "version": "2"}, "blanks": blanks})
}

/// The ED born, its mailbox added, and the mailbox removed: the ED's answer and the removed
/// record.
async fn mailbox_removed(
    deployer: &Deployer,
    rx: &mut mpsc::UnboundedReceiver<Job>,
    key: &str,
) -> (Value, DeploymentRecord) {
    let (ed, mailbox_record) = born_with_mailbox(deployer, rx, key).await;
    let removing = deployer
        .handle(
            "command",
            "cd_remove",
            json!({"deployment_id": mailbox_record.deployment_id}),
        )
        .await;
    assert_eq!(removing["accepted"], json!(true), "{removing}");
    drain(deployer, rx).await;
    let removed = deployer
        .record(&mailbox_record.deployment_id)
        .expect("the removed record");
    assert_eq!(removed.state, DeploymentState::Removed);
    (ed, removed)
}

/// A node's status, as SY.deploy asks for it (`get_node_status` on the node's hive) and the
/// orchestrator answers it.
async fn status_of(fake: &Fake, node_name: &str) -> AdminOutcome {
    let hive = node_name
        .rsplit_once('@')
        .map(|(_, hive)| hive)
        .expect("a node's hive");
    fake.call(&AdminCall {
        action: "get_node_status".to_string(),
        target: hive.to_string(),
        params: json!({"node_name": node_name}),
        timeout: Duration::from_secs(1),
    })
    .await
}

/// The status of a node a retire removed while its router's link state still lists it (the
/// router rewrites it at its hello, every 10 s): `ok`, `UNKNOWN`, with neither config nor state,
/// as the orchestrator answers it (FINDINGS A-373; gate0269 read this answer as a node there).
async fn assert_reads_retired_and_still_listed(fake: &Fake, node_name: &str) {
    let AdminOutcome::Ok(answer) = status_of(fake, node_name).await else {
        panic!("{node_name}'s status is answered ok while its router lists it")
    };
    let status = &answer["node_status"];
    assert_eq!(status["lifecycle_state"], json!("UNKNOWN"), "{answer}");
    assert_eq!(
        (&status["config"]["exists"], &status["state"]["exists"]),
        (&json!(false), &json!(false)),
        "{answer}"
    );
}

/// A node's stop or its retire, as `kill_node` asks for it on its hive.
fn kill_call(node_name: &str, retire: bool) -> AdminCall {
    let hive = node_name
        .rsplit_once('@')
        .map(|(_, hive)| hive)
        .expect("a node's hive");
    let mut params = json!({"node_name": node_name});
    if retire {
        params["retire_instance"] = json!(true);
    }
    AdminCall {
        action: "kill_node".to_string(),
        target: hive.to_string(),
        params,
        timeout: Duration::from_secs(1),
    }
}

/// Moves an ILK between the fake identity's active and marked ones.
fn set_marked(fake: &Fake, ilk_id: &str, marked: bool) {
    let mut state = fake.state.lock().expect("fake");
    if marked {
        let ilk = state.ilks.remove(ilk_id).expect("an active ILK");
        state.marked.insert(ilk_id.to_string(), ilk);
    } else {
        let ilk = state.marked.remove(ilk_id).expect("a marked ILK");
        state.ilks.insert(ilk_id.to_string(), ilk);
    }
}

#[tokio::test]
async fn a_mailbox_removed_and_added_again_takes_back_its_retired_ilk_and_is_checked_again() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (ed, removed) = mailbox_removed(&deployer, &mut rx, "cloud-ed-rv").await;
    let person = ed["grouping"]["id"].as_str().expect("ED").to_string();
    let short_id = ed["grouping"]["short_id"]
        .as_str()
        .expect("short")
        .to_string();
    let old = removed.nodes[0].clone();
    // Its IO retired: its ILK marked, out of the SHM, keeping its name and its relation.
    {
        let state = fake.state.lock().expect("fake");
        assert!(!state.ilks.contains_key(&old.ilk_id));
        let marked = &state.marked[&old.ilk_id];
        assert_eq!(marked.handler_node.as_deref(), Some(old.node_name.as_str()));
        assert_eq!(marked.works_for.as_deref(), Some(person.as_str()));
    }
    // Its mail server changed: the same package again, into the same ED, with the ED's email.
    fake.clear_calls();
    let answer = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("mail-moved", &moved_mailbox(), &short_id),
        )
        .await;
    assert_eq!(answer["accepted"], json!(true), "{answer}");
    let id = answer["deployment_id"].as_str().expect("id").to_string();
    assert_ne!(id, removed.deployment_id, "a new deployment");
    let record = deployer.record(&id).expect("record");
    let node = &record.nodes[0];
    assert_eq!(
        (node.node_name.as_str(), node.ilk_id.as_str()),
        (old.node_name.as_str(), old.ilk_id.as_str())
    );
    assert_eq!(
        node.revived_from.as_deref(),
        Some(removed.deployment_id.as_str())
    );
    drain(&deployer, &mut rx).await;
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    // The ILK restored first, then the IO launched on it with its new server, then its relation,
    // as from nothing (the try's plan was made before the ILK was seen again: the same values);
    // the key's assignment the vault kept needs no step.
    let restore = format!("restore_ilk {}", old.ilk_id);
    let relation = format!("set_ilk_works_for {}", old.ilk_id);
    assert_writes(
        &fake,
        &[restore.as_str(), "run_node IO.imap.", relation.as_str()],
    );
    let calls = fake.calls();
    let run = calls
        .iter()
        .find(|call| call.action == "run_node")
        .expect("the launch");
    assert_eq!(run.params["ilk_id"], json!(old.ilk_id));
    assert_eq!(
        run.params["config"]["email"]["imap_host"],
        json!("imap.lab.test")
    );
    assert_eq!(run.params["config"]["io"]["person_ilk"], json!(person));
    let restored = calls
        .iter()
        .find(|call| call.action == "restore_ilk")
        .expect("the restore");
    assert_eq!(
        (restored.target.as_str(), restored.params.clone()),
        (
            "motherbee",
            json!({"ilk_id": old.ilk_id, "tenant_id": TENANT})
        )
    );
    // Its relation, then its connection checked (once its pass is recorded a later try checks it
    // no more), and its person read before the record.
    assert_eq!(
        progress_steps(&deployer, &id).await,
        [
            "restore_ilk:mailbox",
            "run_node:mailbox",
            "set_ilk_works_for:mailbox",
            "check_connection:mailbox",
            "check_person:mailbox",
            "record_active"
        ]
    );
    assert!(record.connection_check.is_some());
    {
        let state = fake.state.lock().expect("fake");
        let ilk = &state.ilks[&old.ilk_id];
        assert_eq!(
            (ilk.works_for.as_deref(), ilk.work_role.as_deref()),
            (Some(person.as_str()), Some("channel"))
        );
        assert_eq!(state.nodes[&old.node_name].ilk_id, old.ilk_id);
    }
    // The removed record stays as it was, its history; the ED holds its email connection again,
    // so the same address once more, under a key of its own, is taken (an ED's own mailboxes
    // too, FINDINGS A-516).
    assert_eq!(
        deployer
            .record(&removed.deployment_id)
            .expect("removed")
            .state,
        DeploymentState::Removed
    );
    add_secret(&fake, ANA_KEY, "imap");
    let second = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order(
                "mail-second",
                &mailbox_keyed(LAURA_MAIL, ANA_KEY),
                &short_id,
            ),
        )
        .await;
    assert_eq!(code(&second), "ADDRESS_TAKEN", "{second}");
    // Removed again, its key free, the ED takes an email connection of another address of its
    // customer's on it, never its system mailbox (its own IO reads that one).
    deployer
        .handle("command", "cd_remove", json!({"deployment_id": id}))
        .await;
    drain(&deployer, &mut rx).await;
    let system = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("mail-system", &mailbox(LAURA), &short_id),
        )
        .await;
    assert_eq!(code(&system), "ADDRESS_TAKEN", "{system}");
    let elsewhere = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("mail-ana", &mailbox("ana@acme.test"), &short_id),
        )
        .await;
    assert_eq!(elsewhere["accepted"], json!(true), "{elsewhere}");
    drain(&deployer, &mut rx).await;
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn the_observation_reads_each_node_as_its_hive_holds_it_and_a_retired_one_absent() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (_, mailbox_record) = born_with_mailbox(&deployer, &mut rx, "cloud-ed-ob").await;
    let mailbox = mailbox_record.nodes[0].node_name.clone();
    let desired = deployer.desired_for(&mailbox_record).expect("desired");
    let presence = |seen: &crate::steps::Observed| seen.nodes["mailbox"].presence.clone();
    let plan = |seen: &crate::steps::Observed| -> Vec<String> {
        crate::steps::build_steps(&desired, seen)
            .into_iter()
            .map(|step| step.label)
            .collect()
    };
    // Running: there, and nothing to launch.
    let seen = deployer.observe(&desired).await.expect("observed");
    assert_eq!(
        presence(&seen),
        NodePresence::Present("RUNNING".to_string())
    );
    assert_eq!(plan(&seen), ["record_active"]);
    // Stopped by hand (a kill_node with no retire keeps its files): there, STOPPED, and started.
    let stopped = fake.call(&kill_call(&mailbox, false)).await;
    assert!(matches!(stopped, AdminOutcome::Ok(_)), "{stopped:?}");
    let AdminOutcome::Ok(answer) = status_of(&fake, &mailbox).await else {
        panic!("a stopped node's status is answered ok")
    };
    assert_eq!(answer["node_status"]["lifecycle_state"], json!("STOPPED"));
    assert_eq!(answer["node_status"]["config"]["exists"], json!(true));
    let seen = deployer.observe(&desired).await.expect("observed");
    assert_eq!(
        presence(&seen),
        NodePresence::Present("STOPPED".to_string())
    );
    assert_eq!(plan(&seen)[0], "start_node:mailbox");
    // Retired: absent while its router's link state still lists it (the orchestrator's `ok`,
    // `UNKNOWN`, with neither config nor state) and after the router's hello (NODE_NOT_FOUND);
    // launched either way.
    let retired = fake.call(&kill_call(&mailbox, true)).await;
    assert!(matches!(retired, AdminOutcome::Ok(_)), "{retired:?}");
    assert_reads_retired_and_still_listed(&fake, &mailbox).await;
    let seen = deployer.observe(&desired).await.expect("observed");
    assert_eq!(presence(&seen), NodePresence::Absent);
    assert!(seen.nodes["mailbox"].status_ilk.is_none());
    assert_eq!(plan(&seen)[0], "run_node:mailbox");
    // cd_get shows it as the runs read it.
    let got = deployer
        .handle(
            "query",
            "cd_get",
            json!({"deployment_id": mailbox_record.deployment_id}),
        )
        .await;
    assert_eq!(
        got["deployment"]["nodes"][0]["status"],
        json!({"lifecycle_state": "NOT_FOUND"}),
        "{got}"
    );
    fake.router_hello();
    let gone = status_of(&fake, &mailbox).await;
    assert!(
        matches!(&gone, AdminOutcome::Refused { code, .. } if code == "NODE_NOT_FOUND"),
        "{gone:?}"
    );
    let seen = deployer.observe(&desired).await.expect("observed");
    assert_eq!(presence(&seen), NodePresence::Absent);
    assert_eq!(plan(&seen)[0], "run_node:mailbox");
    // A name its hive never held: NODE_NOT_FOUND, absent, and launched.
    let mut never = mailbox_record.clone();
    never.nodes[0].node_name = "IO.imap.zz9zz9zz9z@worker1".to_string();
    let elsewhere =
        crate::desired::desired_state(&crate::fixtures::email_imap(), &never).expect("desired");
    let seen = deployer.observe(&elsewhere).await.expect("observed");
    assert_eq!(presence(&seen), NodePresence::Absent);
    assert_eq!(
        crate::steps::build_steps(&elsewhere, &seen)[0].label,
        "run_node:mailbox"
    );
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_connection_added_again_revives_on_its_ilk_while_its_router_lists_its_io_and_after() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (ed, removed) = mailbox_removed(&deployer, &mut rx, "cloud-ed-rh").await;
    let short_id = ed["grouping"]["short_id"]
        .as_str()
        .expect("short")
        .to_string();
    let old = removed.nodes[0].clone();
    let restore = format!("restore_ilk {}", old.ilk_id);
    let relation = format!("set_ilk_works_for {}", old.ilk_id);
    let mut previous = removed.deployment_id.clone();
    // Added again at once, as gate0269 did, while the IO's router still lists it; then removed,
    // and added again after the router's hello, when its status reads NODE_NOT_FOUND.
    for (key, hello) in [("mail-listed", false), ("mail-hello", true)] {
        if hello {
            fake.router_hello();
            let gone = status_of(&fake, &old.node_name).await;
            assert!(
                matches!(&gone, AdminOutcome::Refused { code, .. } if code == "NODE_NOT_FOUND"),
                "{gone:?}"
            );
        } else {
            assert_reads_retired_and_still_listed(&fake, &old.node_name).await;
        }
        fake.clear_calls();
        let answer = deployer
            .handle(
                "command",
                "cd_deploy",
                connection_order(key, &moved_mailbox(), &short_id),
            )
            .await;
        assert_eq!(answer["accepted"], json!(true), "{answer}");
        let id = answer["deployment_id"].as_str().expect("id").to_string();
        drain(&deployer, &mut rx).await;
        let record = deployer.record(&id).expect("record");
        assert_eq!(record.state, DeploymentState::Active, "{key}: {record:#?}");
        assert_eq!(record.nodes[0].ilk_id, old.ilk_id);
        assert_eq!(
            record.nodes[0].revived_from.as_deref(),
            Some(previous.as_str())
        );
        // Its ILK restored, the IO launched on it, then the rest.
        assert_writes(
            &fake,
            &[restore.as_str(), "run_node IO.imap.", relation.as_str()],
        );
        let run = fake
            .calls()
            .into_iter()
            .find(|call| call.action == "run_node")
            .expect("the launch");
        assert_eq!(run.params["ilk_id"], json!(old.ilk_id));
        assert_eq!(
            progress_steps(&deployer, &id).await,
            [
                "restore_ilk:mailbox",
                "run_node:mailbox",
                "set_ilk_works_for:mailbox",
                "check_connection:mailbox",
                "check_person:mailbox",
                "record_active"
            ],
            "{key}"
        );
        assert_eq!(
            fake.state.lock().expect("fake").nodes[&old.node_name].ilk_id,
            old.ilk_id
        );
        deployer
            .handle("command", "cd_remove", json!({"deployment_id": id}))
            .await;
        drain(&deployer, &mut rx).await;
        previous = id;
    }
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_stopped_io_is_started_when_its_connection_resumes_never_launched_again() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-st").await;
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    fake.state.lock().expect("fake").refused.insert(
        "set_ilk_works_for".to_string(),
        "INVALID_RELATION".to_string(),
    );
    let order = connection_order("mail-st", &mailbox(LAURA_MAIL), short_id);
    let answer = deployer.handle("command", "cd_deploy", order.clone()).await;
    drain(&deployer, &mut rx).await;
    let connection = record_of(&deployer, &answer);
    assert_eq!(connection.state, DeploymentState::Failed, "{connection:#?}");
    assert_eq!(
        connection.failure.as_ref().expect("its failure").step,
        "set_ilk_works_for:mailbox"
    );
    // Its relation comes before its connection's check (FINDINGS A-537), so the failed run
    // checked nothing.
    assert!(connection.connection_check.is_none());
    // The mailbox stopped by hand meanwhile: a stop keeps its files, so it reads STOPPED.
    let mailbox = connection.nodes[0].node_name.clone();
    fake.call(&kill_call(&mailbox, false)).await;
    fake.state.lock().expect("fake").refused.clear();
    fake.clear_calls();
    let resumed = deployer.handle("command", "cd_deploy", order).await;
    assert_eq!(resumed["accepted"], json!(true), "{resumed}");
    drain(&deployer, &mut rx).await;
    let connection = record_of(&deployer, &answer);
    assert_eq!(connection.state, DeploymentState::Active, "{connection:#?}");
    // Started, not launched again; then what the failure left: its relation, and its
    // connection's check, which the failed run never reached.
    let start = format!("start_node {mailbox}");
    assert_writes(&fake, &[start.as_str(), "set_ilk_works_for"]);
    assert_eq!(
        progress_steps(&deployer, &connection.deployment_id).await,
        [
            "start_node:mailbox",
            "set_ilk_works_for:mailbox",
            "check_connection:mailbox",
            "check_person:mailbox",
            "record_active"
        ]
    );
    assert_eq!(check_read(&connection), json!({"state": "connected"}));
    assert_eq!(
        fake.state.lock().expect("fake").nodes[&mailbox].lifecycle,
        "RUNNING"
    );
    let _ = std::fs::remove_dir_all(store.root());
}

// --- a connection's version: checked again, its address kept (docs/io/io-email-imap-v1.md §4) ----

#[tokio::test]
async fn a_connection_s_upgrade_checks_it_again_and_never_changes_its_address() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-pin").await;
    // A mail server whose certificate no public authority signed: recorded, active.
    let fingerprint = "9f0c3c1b6a4e0b8f2c7d5e1a3b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b1c";
    let mut unpinned = mailbox(LAURA_MAIL);
    unpinned["blanks"]
        .as_object_mut()
        .expect("o")
        .remove("tls_fingerprint");
    let connection = connection_saying(
        &fake,
        &deployer,
        &mut rx,
        &ed,
        &unpinned,
        vec![json!({
            "state": "untrusted_certificate",
            "detail": "IMAP: the certificate is signed by no public authority",
            "fingerprint": fingerprint,
            "subject": "CN=mail.lab.test",
            "issuer": "CN=Lab Authority"
        })],
    )
    .await;
    assert_eq!(connection.state, DeploymentState::Active, "{connection:#?}");
    assert_eq!(
        check_read(&connection)["state"],
        json!("untrusted_certificate")
    );
    let id = connection.deployment_id.clone();

    // The user accepts the certificate: an upgrade with its pin. The IO takes its new config live,
    // and the run checks its connection again (FINDINGS A-429).
    fake.state.lock().expect("fake").connection_script.insert(
        "io.email.imap".to_string(),
        vec![json!({"state": "connected"})],
    );
    fake.clear_calls();
    let pinned = upgrade("up-pin", &id, "2", json!({"tls_fingerprint": fingerprint}));
    let taken = deployer.handle("command", "cd_upgrade", pinned).await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    assert!(deployer
        .record(&id)
        .expect("record")
        .connection_check
        .is_none());
    drain(&deployer, &mut rx).await;
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    assert_eq!(record.current, Some(2));
    assert_eq!(check_read(&record), json!({"state": "connected"}));
    assert_writes(&fake, &["node_control_config_set IO.imap."]);
    assert_eq!(
        progress_steps(&deployer, &id).await,
        [
            "node_control_config_set:mailbox",
            "check_connection:mailbox",
            "record_active",
        ]
    );
    {
        let state = fake.state.lock().expect("fake");
        let node = &state.nodes[&record.nodes[0].node_name];
        assert_eq!(node.config["email"]["tls_fingerprint"], json!(fingerprint));
    }

    // A version that changes its address: BLANK_INVALID, nothing moved. Letter case is no change.
    fake.clear_calls();
    let moved = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("up-moved", &id, "2", json!({"address": "laura@other.test"})),
        )
        .await;
    assert_eq!(code(&moved), "BLANK_INVALID", "{moved}");
    assert!(
        moved["message"]
            .as_str()
            .is_some_and(|message| message.contains("'address'")),
        "{moved}"
    );
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());
    let cased = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("up-cased", &id, "2", json!({"address": "Laura@Acme.test"})),
        )
        .await;
    assert_ne!(code(&cased), "BLANK_INVALID", "{cased}");
    let _ = std::fs::remove_dir_all(store.root());
}

/// "Try again" is an order (FINDINGS A-538): a connection's upgrade to the version it runs, with
/// nothing changed. Its IO is given its config again, once, which is a new instance of its channel
/// and one login, and its connection is checked again: how a login its mail server refused is
/// tried again once what stopped it is fixed outside. It ends as any run does, with a version, of
/// the same content; its key asked again is done, and a new key tries once more.
#[tokio::test]
async fn a_connection_s_upgrade_that_changes_nothing_tries_it_again() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-again").await;
    let refused = json!({
        "state": "auth_failed",
        "detail": "IMAP: [AUTHENTICATIONFAILED] Authentication failed.",
    });
    let connection = connection_saying(
        &fake,
        &deployer,
        &mut rx,
        &ed,
        &mailbox(LAURA_MAIL),
        vec![refused.clone()],
    )
    .await;
    assert_eq!(connection.state, DeploymentState::Active, "{connection:#?}");
    assert_eq!(check_read(&connection), refused);
    assert_eq!(connection.current, Some(1));
    let id = connection.deployment_id.clone();
    let node_name = connection.nodes[0].node_name.clone();
    let (given, held_version) = {
        let state = fake.state.lock().expect("fake");
        let node = &state.nodes[&node_name];
        (node.config.clone(), node.config_version)
    };

    // What stopped it is fixed outside (the account unlocked, its password the same): the order.
    fake.state.lock().expect("fake").connection_script.insert(
        "io.email.imap".to_string(),
        vec![json!({"state": "connected"})],
    );
    fake.clear_calls();
    let again = upgrade("again-1", &id, "2", json!({}));
    let taken = deployer
        .handle("command", "cd_upgrade", again.clone())
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    assert!(deployer
        .record(&id)
        .expect("record")
        .connection_check
        .is_none());
    drain(&deployer, &mut rx).await;
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    assert_eq!(check_read(&record), json!({"state": "connected"}));
    // Its config given again, the same one, and nothing else written.
    assert_writes(&fake, &["node_control_config_set IO.imap."]);
    assert_eq!(
        progress_steps(&deployer, &id).await,
        [
            "node_control_config_set:mailbox",
            "check_connection:mailbox",
            "record_active",
        ]
    );
    {
        let state = fake.state.lock().expect("fake");
        let node = &state.nodes[&node_name];
        assert_eq!(node.config, given);
        assert!(node.config_version > held_version);
    }
    // A version, as any run's end makes one, of the same content.
    assert_eq!(record.current, Some(2));
    let (first, second) = (&record.versions[0], &record.versions[1]);
    assert_eq!(
        (&first.package, &first.blanks, &first.hash),
        (&second.package, &second.blanks, &second.hash)
    );
    assert_eq!(second.how, "upgrade");
    assert!(record.history.iter().any(|entry| entry
        .detail
        .as_deref()
        .is_some_and(|detail| detail.ends_with("its connection is tried again"))));

    // Its key asked again is done, and gives nothing; a new key tries once more.
    fake.clear_calls();
    let replayed = deployer.handle("command", "cd_upgrade", again).await;
    assert_eq!(replayed["accepted"], json!(false), "{replayed}");
    assert_eq!(replayed["current"], json!(2), "{replayed}");
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());
    let once_more = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("again-2", &id, "2", json!({})),
        )
        .await;
    assert_eq!(once_more["accepted"], json!(true), "{once_more}");
    drain(&deployer, &mut rx).await;
    assert_writes(&fake, &["node_control_config_set IO.imap."]);
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    assert_eq!(record.current, Some(3));
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_capability_removed_and_added_again_takes_back_its_agent_s_connector_s_and_door_s_ilks() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    release(&store, billing_value());
    let ed = born(&deployer, &mut rx, "cloud-ed-rc").await;
    let person = ed["grouping"]["id"].as_str().expect("ED").to_string();
    let short_id = ed["grouping"]["short_id"]
        .as_str()
        .expect("short")
        .to_string();
    let grouping = json!({"kind": "ed", "id": short_id});
    let first = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("cap-a", "billing", grouping.clone()),
        )
        .await;
    drain(&deployer, &mut rx).await;
    let first_id = first["deployment_id"].as_str().expect("id").to_string();
    let first = deployer.record(&first_id).expect("record");
    assert_eq!(first.state, DeploymentState::Active);
    let olds: Vec<String> = first.nodes.iter().map(|node| node.ilk_id.clone()).collect();
    assert!(
        olds.iter().all(|ilk| crate::ids::is_ilk_id(ilk)),
        "{olds:?}"
    );
    deployer
        .handle("command", "cd_remove", json!({"deployment_id": first_id}))
        .await;
    drain(&deployer, &mut rx).await;
    assert!(olds
        .iter()
        .all(|ilk| fake.state.lock().expect("fake").marked.contains_key(ilk)));
    // Added again at once: each node's status still reads as the orchestrator answers it while
    // its router lists it (FINDINGS A-373), and each takes back its retired ILK; its door's was
    // learned from its status.
    for node in &first.nodes {
        assert_reads_retired_and_still_listed(&fake, &node.node_name).await;
    }
    fake.clear_calls();
    let again = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("cap-b", "billing", grouping.clone()),
        )
        .await;
    assert_eq!(again["accepted"], json!(true), "{again}");
    let id = again["deployment_id"].as_str().expect("id").to_string();
    let record = deployer.record(&id).expect("record");
    let ilks: Vec<String> = record
        .nodes
        .iter()
        .map(|node| node.ilk_id.clone())
        .collect();
    assert_eq!(ilks, olds);
    assert!(record
        .nodes
        .iter()
        .all(|node| node.revived_from.as_deref() == Some(first_id.as_str())));
    drain(&deployer, &mut rx).await;
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    // Each restored before its launch, then its relation and the agent's definition as from
    // nothing (the try's plan was made before the ILKs were seen again: the same values); the
    // door's before its compile, and its relation, which the read after the compile sees kept, is
    // not sent; the connector's key the vault kept and the assets on disk need no step.
    let restores: Vec<String> = olds
        .iter()
        .map(|ilk| format!("restore_ilk {ilk}"))
        .collect();
    let relations: Vec<String> = olds
        .iter()
        .map(|ilk| format!("set_ilk_works_for {ilk}"))
        .collect();
    let definition = format!("set_ilk_definition {}", olds[0]);
    let compile = format!("wf_rules_compile_apply billing.{short_id}");
    assert_writes(
        &fake,
        &[
            restores[0].as_str(),
            "run_node AI.billing.",
            relations[0].as_str(),
            definition.as_str(),
            restores[1].as_str(),
            "run_node IO.crm.",
            relations[1].as_str(),
            restores[2].as_str(),
            compile.as_str(),
        ],
    );
    // The WF engine took the door's ILK back: SY.wf-rules launched its node with none, and
    // identity registered it on the active ILK that holds its name.
    {
        let state = fake.state.lock().expect("fake");
        assert_eq!(
            state.nodes[&format!("WF.billing.{short_id}@worker1")].ilk_id,
            olds[2]
        );
        for (ilk, role) in olds.iter().zip(["agent", "connector", "capability"]) {
            let ilk = &state.ilks[ilk];
            assert_eq!(
                (ilk.works_for.as_deref(), ilk.work_role.as_deref()),
                (Some(person.as_str()), Some(role))
            );
        }
    }
    let steps = progress_steps(&deployer, &id).await;
    assert!(
        !steps.iter().any(|step| step.starts_with("check_person")),
        "{steps:?}"
    );
    // Its door's ILK purged meanwhile, and added again after the routers' hello (each node's
    // status NODE_NOT_FOUND): the door compiled anew, its new ILK learned from its status; the
    // agent and the connector take theirs back.
    deployer
        .handle("command", "cd_remove", json!({"deployment_id": id}))
        .await;
    drain(&deployer, &mut rx).await;
    fake.purge(&olds[2]);
    fake.router_hello();
    fake.clear_calls();
    let third = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("cap-c", "billing", grouping),
        )
        .await;
    drain(&deployer, &mut rx).await;
    let third_id = third["deployment_id"].as_str().expect("id").to_string();
    let record = deployer.record(&third_id).expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    assert_eq!(record.nodes[0].ilk_id, olds[0]);
    assert_eq!(record.nodes[1].ilk_id, olds[1]);
    let door = &record.nodes[2];
    assert!(
        crate::ids::is_ilk_id(&door.ilk_id) && door.ilk_id != olds[2],
        "{door:?}"
    );
    assert!(door.revived_from.is_none());
    let journal = store.read_journal(&third_id);
    assert!(
        journal.iter().any(|entry| entry["event"] == "minted"
            && entry["role"] == "door"
            && entry["purged"] == json!(olds[2])
            && entry["ilk_id"] == json!("")),
        "{journal:#?}"
    );
    assert!(
        journal
            .iter()
            .any(|entry| entry["event"] == "learned" && entry["ilk_id"] == json!(door.ilk_id)),
        "{journal:#?}"
    );
    // Its new ILK carries the relation a door's always does.
    let state = fake.state.lock().expect("fake");
    let ilk = &state.ilks[&door.ilk_id];
    assert_eq!(
        (ilk.works_for.as_deref(), ilk.work_role.as_deref()),
        (Some(person.as_str()), Some("capability"))
    );
    drop(state);
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_name_a_deployment_not_removed_or_an_active_ilk_holds_is_still_refused() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    release(&store, billing_value());
    // Another capability whose nodes have billing's names.
    let mut copy = billing_value();
    copy["id"] = json!("billing-copy");
    release(&store, copy);
    let ed = born(&deployer, &mut rx, "cloud-ed-rn").await;
    let short_id = ed["grouping"]["short_id"]
        .as_str()
        .expect("short")
        .to_string();
    let grouping = json!({"kind": "ed", "id": short_id});
    let billing = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("cap-n", "billing", grouping.clone()),
        )
        .await;
    drain(&deployer, &mut rx).await;
    let billing_id = billing["deployment_id"].as_str().expect("id").to_string();
    let agent = deployer.record(&billing_id).expect("record").nodes[0]
        .ilk_id
        .clone();
    // While billing runs, its names are its own (its CRM key too: the copy names another,
    // FINDINGS A-395).
    add_secret(&fake, "acme-crm-copy", "api_key");
    let mut copy = capability_order("copy-1", "billing-copy", grouping.clone());
    copy["blanks"]["crm_key"] = json!("acme-crm-copy");
    let taken = deployer.handle("command", "cd_deploy", copy).await;
    assert_eq!(code(&taken), "INVALID_REQUEST", "{taken}");
    assert!(
        taken["message"]
            .as_str()
            .is_some_and(|message| message.contains("is taken") && message.contains("not removed")),
        "{taken}"
    );
    // Removed, its names are free to take back, but not while identity holds one of their ILKs
    // active (restored by hand): its node might run on it.
    deployer
        .handle("command", "cd_remove", json!({"deployment_id": billing_id}))
        .await;
    drain(&deployer, &mut rx).await;
    set_marked(&fake, &agent, false);
    let active = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("copy-2", "billing-copy", grouping.clone()),
        )
        .await;
    assert_eq!(code(&active), "INVALID_REQUEST", "{active}");
    assert_eq!(lock_records(&deployer), 2);
    // Marked again, another package of the same names takes billing's ILKs back.
    set_marked(&fake, &agent, true);
    let copy = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("copy-3", "billing-copy", grouping),
        )
        .await;
    assert_eq!(copy["accepted"], json!(true), "{copy}");
    drain(&deployer, &mut rx).await;
    let record = deployer
        .record(copy["deployment_id"].as_str().expect("id"))
        .expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    assert_eq!(record.nodes[0].ilk_id, agent);
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_purged_ilk_is_not_taken_back_the_node_takes_a_new_one() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (ed, removed) = mailbox_removed(&deployer, &mut rx, "cloud-ed-rp").await;
    let person = ed["grouping"]["id"].as_str().expect("ED").to_string();
    let short_id = ed["grouping"]["short_id"]
        .as_str()
        .expect("short")
        .to_string();
    let old = removed.nodes[0].clone();
    // The operator purged the retired ILK: identity holds it no more, nor the node's name.
    fake.purge(&old.ilk_id);
    fake.clear_calls();
    let answer = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("mail-purged", &mailbox(LAURA_MAIL), &short_id),
        )
        .await;
    assert_eq!(answer["accepted"], json!(true), "{answer}");
    let id = answer["deployment_id"].as_str().expect("id").to_string();
    // The order cannot tell a purge: the record names the ILK to take back, until its step.
    assert_eq!(
        deployer.record(&id).expect("record").nodes[0].ilk_id,
        old.ilk_id
    );
    drain(&deployer, &mut rx).await;
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    let node = &record.nodes[0];
    assert!(
        crate::ids::is_ilk_id(&node.ilk_id) && node.ilk_id != old.ilk_id,
        "{node:?}"
    );
    assert!(node.revived_from.is_none());
    assert!(record
        .history
        .iter()
        .any(|entry| entry.what == "ilk_minted"));
    // The restore found nothing: the plan made again on the new ILK, as a deployment from
    // nothing goes: its launch, its key, its relation, its check, its person.
    let restore = format!("restore_ilk {}", old.ilk_id);
    let launch = format!("run_node {}", old.node_name);
    let relation = format!("set_ilk_works_for {}", node.ilk_id);
    assert_writes(
        &fake,
        &[
            restore.as_str(),
            launch.as_str(),
            "vault_assign acme-laura-imap",
            relation.as_str(),
        ],
    );
    let run = fake
        .calls()
        .into_iter()
        .find(|call| call.action == "run_node")
        .expect("the launch");
    assert_eq!(run.params["ilk_id"], json!(node.ilk_id));
    let journal = store.read_journal(&id);
    assert!(
        journal.iter().any(|entry| entry["event"] == "minted"
            && entry["purged"] == json!(old.ilk_id)
            && entry["ilk_id"] == json!(node.ilk_id)
            && entry["revived_from"] == json!(removed.deployment_id)),
        "{journal:#?}"
    );
    assert_eq!(
        progress_steps(&deployer, &id).await,
        [
            "restore_ilk:mailbox",
            "run_node:mailbox",
            "vault_assign:mailbox",
            "set_ilk_works_for:mailbox",
            "check_connection:mailbox",
            "check_person:mailbox",
            "record_active"
        ]
    );
    let state = fake.state.lock().expect("fake");
    assert_eq!(
        state.ilks[&node.ilk_id].works_for.as_deref(),
        Some(person.as_str())
    );
    drop(state);
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn a_restart_in_the_middle_of_a_revive_converges_on_the_same_ilk() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (ed, removed) = mailbox_removed(&deployer, &mut rx, "cloud-ed-rr").await;
    let short_id = ed["grouping"]["short_id"]
        .as_str()
        .expect("short")
        .to_string();
    let old = removed.nodes[0].clone();
    let answer = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("mail-restart", &moved_mailbox(), &short_id),
        )
        .await;
    let id = answer["deployment_id"].as_str().expect("id").to_string();
    assert_eq!(rx.try_recv().ok(), Some(Job::Deploy(id.clone())));
    // The first SY.deploy restored the ILK, then stopped.
    let desired = deployer
        .desired_for(&deployer.record(&id).expect("record"))
        .expect("desired");
    let steps = crate::steps::build_steps(&desired, &crate::steps::Observed::default());
    assert_eq!(steps[0].label, "restore_ilk:mailbox");
    fake.call(steps[0].call.as_ref().expect("the restore"))
        .await;
    drop(deployer);
    drop(rx);
    fake.clear_calls();
    let (deployer, mut rx) = open(&fake, &store).await;
    assert_eq!(rx.try_recv().ok(), Some(Job::Deploy(id.clone())));
    deployer.run_job(Job::Deploy(id.clone())).await;
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    // The ILK active already is not restored again: the IO is launched on it, once; its relation,
    // which the restored ILK kept and the try saw, is not sent.
    assert_writes(&fake, &["run_node IO.imap."]);
    assert_eq!(record.nodes[0].ilk_id, old.ilk_id);
    {
        let state = fake.state.lock().expect("fake");
        assert_eq!(state.nodes[&old.node_name].ilk_id, old.ilk_id);
        assert!(!state.marked.contains_key(&old.ilk_id));
    }
    // A restore with no answer is tried again after reading the state: one ILK, one launch.
    let fake = Arc::new(Fake::installation());
    let store2 = temp_store();
    let (deployer, mut rx) = open(&fake, &store2).await;
    let (ed, removed) = mailbox_removed(&deployer, &mut rx, "cloud-ed-rr2").await;
    let short_id = ed["grouping"]["short_id"].as_str().expect("short");
    fake.state
        .lock()
        .expect("fake")
        .unanswered
        .insert("restore_ilk".to_string(), 1);
    fake.clear_calls();
    let answer = deployer
        .handle(
            "command",
            "cd_deploy",
            connection_order("mail-unanswered", &moved_mailbox(), short_id),
        )
        .await;
    drain(&deployer, &mut rx).await;
    let record = deployer
        .record(answer["deployment_id"].as_str().expect("id"))
        .expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    let restore = format!("restore_ilk {}", removed.nodes[0].ilk_id);
    let relation = format!("set_ilk_works_for {}", removed.nodes[0].ilk_id);
    assert_writes(
        &fake,
        &[
            restore.as_str(),
            restore.as_str(),
            "run_node IO.imap.",
            relation.as_str(),
        ],
    );
    // The ED's conscious and its mailbox's IO, and the customer's mailbox's IO.
    assert_eq!(fake.state.lock().expect("fake").nodes.len(), 3);
    let _ = std::fs::remove_dir_all(store.root());
    let _ = std::fs::remove_dir_all(store2.root());
}

#[tokio::test]
async fn an_infrastructure_removed_from_a_living_tenant_grouping_takes_back_its_ilks() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    release(&store, every_ed_value());
    let mut infrastructure = billing_value();
    infrastructure["id"] = json!("crm-sync");
    infrastructure["kind"] = json!("infrastructure");
    infrastructure["offered_to"] = json!({"tenants": "all"});
    infrastructure["nodes"].as_array_mut().expect("nodes").pop();
    infrastructure["nodes"][0]["middle"] = json!("sync");
    infrastructure["nodes"][1]["middle"] = json!("sync");
    release(&store, infrastructure);
    let all = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("all-r", "billing-all", json!({"kind": "tenant"})),
        )
        .await;
    drain(&deployer, &mut rx).await;
    let short_id = all["grouping"]["short_id"]
        .as_str()
        .expect("short")
        .to_string();
    // The infrastructure's connector with a key of its own: the capability's holds its own
    // (FINDINGS A-395); added again after its removal, it takes its key back.
    add_secret(&fake, "acme-crm-sync", "api_key");
    let sync_order = |request_key: &str| {
        let mut order = capability_order(request_key, "crm-sync", json!({"kind": "tenant"}));
        order["blanks"]["crm_key"] = json!("acme-crm-sync");
        order
    };
    let sync = deployer
        .handle("command", "cd_deploy", sync_order("sync-1"))
        .await;
    drain(&deployer, &mut rx).await;
    let sync_id = sync["deployment_id"].as_str().expect("id").to_string();
    let olds: Vec<String> = deployer
        .record(&sync_id)
        .expect("record")
        .nodes
        .iter()
        .map(|node| node.ilk_id.clone())
        .collect();
    // The infrastructure alone removed: the tenant's grouping lives on with the capability.
    deployer
        .handle("command", "cd_remove", json!({"deployment_id": sync_id}))
        .await;
    drain(&deployer, &mut rx).await;
    fake.clear_calls();
    let again = deployer
        .handle("command", "cd_deploy", sync_order("sync-2"))
        .await;
    assert_eq!(again["grouping"]["short_id"], json!(short_id), "{again}");
    drain(&deployer, &mut rx).await;
    let record = deployer
        .record(again["deployment_id"].as_str().expect("id"))
        .expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    let ilks: Vec<String> = record
        .nodes
        .iter()
        .map(|node| node.ilk_id.clone())
        .collect();
    assert_eq!(ilks, olds);
    // Restored and launched, the agent's definition as from nothing, and no relation: an
    // infrastructure's nodes carry none.
    let restores: Vec<String> = olds
        .iter()
        .map(|ilk| format!("restore_ilk {ilk}"))
        .collect();
    let definition = format!("set_ilk_definition {}", olds[0]);
    assert_writes(
        &fake,
        &[
            restores[0].as_str(),
            "run_node AI.sync.",
            definition.as_str(),
            restores[1].as_str(),
            "run_node IO.sync.",
        ],
    );
    let _ = std::fs::remove_dir_all(store.root());
}

// --- FINDINGS A-382: the records go active once each IO that carries the ED says it does ----------

#[tokio::test]
async fn a_mailbox_goes_active_once_it_says_identity_confirms_the_ed() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    // The customer's mailbox's next check of its person comes three status reads after its
    // relation (set once the ED, whose own mailbox runs io.email.imap too, is born).
    let ed = born(&deployer, &mut rx, "cloud-ed-pc").await;
    fake.state
        .lock()
        .expect("fake")
        .person_lag
        .insert("io.email.imap".to_string(), 3);
    let mailbox_record = with_mailbox(&deployer, &mut rx, &ed, "cloud-ed-pc-mail").await;
    let mailbox = &mailbox_record.nodes[0];
    let calls = fake.calls();
    let related_at = calls
        .iter()
        .position(|call| {
            call.action == "set_ilk_works_for" && call.params["ilk_id"] == json!(mailbox.ilk_id)
        })
        .expect("the mailbox's relation");
    let reads = calls[related_at..]
        .iter()
        .filter(|call| {
            call.action == "get_node_status" && call.params["node_name"] == json!(mailbox.node_name)
        })
        .count();
    // The connection's check reads through them: its IO says `connected` only once identity
    // confirms the person it writes its channel on (FINDINGS A-537).
    assert_eq!(
        reads, 5,
        "the connection's check: three that said not yet and one connected; the person's: one confirmed"
    );
    assert_eq!(
        fake.state.lock().expect("fake").person_lag["io.email.imap"],
        0
    );
    let _ = std::fs::remove_dir_all(store.root());
}

#[tokio::test]
async fn an_io_whose_person_is_never_confirmed_fails_with_person_not_confirmed_after_its_tries() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-pn").await;
    let short_id = ed["grouping"]["short_id"]
        .as_str()
        .expect("short")
        .to_string();
    fake.state
        .lock()
        .expect("fake")
        .person_lag
        .insert("io.email.imap".to_string(), usize::MAX);
    let order = connection_order("mail-pn", &mailbox(LAURA_MAIL), &short_id);
    let answer = deployer.handle("command", "cd_deploy", order.clone()).await;
    drain(&deployer, &mut rx).await;
    let id = answer["deployment_id"].as_str().expect("id").to_string();
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Failed, "{record:#?}");
    let failure = record.failure.expect("its failure");
    assert_eq!(
        (failure.step.as_str(), failure.error_code.as_str()),
        ("check_person:mailbox", "PERSON_NOT_CONFIRMED")
    );
    assert!(
        failure
            .error_detail
            .contains("not checked against identity"),
        "{}",
        failure.error_detail
    );
    // Retryable: tried on every try, each journaled as a retry.
    let retries = store
        .read_journal(&id)
        .iter()
        .filter(|entry| entry["step"] == "check_person:mailbox" && entry["phase"] == "retry")
        .count();
    assert_eq!(retries, 4);
    // The IO runs, working for the ED; the same order resumes it once its status says so.
    fake.state.lock().expect("fake").person_lag.clear();
    fake.clear_calls();
    let resumed = deployer.handle("command", "cd_deploy", order).await;
    assert_eq!(resumed["accepted"], json!(true), "{resumed}");
    drain(&deployer, &mut rx).await;
    assert_eq!(
        deployer.record(&id).expect("record").state,
        DeploymentState::Active
    );
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());
    let _ = std::fs::remove_dir_all(store.root());
}

// --- a deployment's versions (docs/deployment-versions-v1.md) -----------------------------------

/// A birth's first run, ended well, makes its version 1 (D1, D2): its package and its values,
/// which `cd_get` shows whole and `cd_list` by its number and hash, never the order's content
/// hash; each node is recorded with the config it was given (D8).
#[tokio::test]
async fn a_birth_that_ends_well_makes_its_version_1_which_cd_get_and_cd_list_show() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = deployer
        .handle("command", "cd_deploy", order("cloud-ed-v1"))
        .await;
    assert_eq!(ed["accepted"], json!(true), "{ed}");
    // Under way: no version yet.
    let record = record_of(&deployer, &ed);
    assert!(record.versions.is_empty() && record.current.is_none());
    assert!(ed.get("current").is_none(), "{ed}");
    drain(&deployer, &mut rx).await;

    let record = record_of(&deployer, &ed);
    assert_eq!(record.state, DeploymentState::Active);
    assert_eq!(record.current, Some(1));
    let version = record.current_version().expect("version 1");
    assert_eq!(
        version.hash,
        crate::store::version_hash(&plain_ed().hash, &ed_blanks(LAURA))
    );
    assert_eq!(
        (
            version.how.as_str(),
            version.by.as_str(),
            version.request_key.as_str()
        ),
        ("deploy", "cloud", "cloud-ed-v1")
    );
    assert_eq!(version.package, record.source);
    let conscious = &record.nodes[0];
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    assert_eq!(
        conscious.config,
        Some(json!({
            "behavior": {"kind": "ai_chat", "model": "claude-sonnet-5-5"},
            "speaks_as": ed["grouping"]["id"],
            "system_mailbox": format!("IO.imap.{short_id}.laura_lab.test@worker1"),
        }))
    );
    let journal = store.read_journal(&record.deployment_id);
    let active = journal
        .iter()
        .find(|entry| entry["event"] == "state" && entry["state"] == "active")
        .expect("journaled");
    assert_eq!(active["version"]["n"], json!(1));
    assert_eq!(active["version"]["hash"], json!(version.hash));

    let id = record.deployment_id.clone();
    let got = deployer
        .handle(
            "query",
            "cd_get",
            json!({"deployment_id": id, "_caller": cloud(TENANT)}),
        )
        .await;
    let view = &got["deployment"];
    assert_eq!(view["current"], json!(1), "{got}");
    assert_eq!(view["versions"][0]["n"], json!(1));
    assert_eq!(view["versions"][0]["hash"], json!(version.hash));
    assert_eq!(view["versions"][0]["blanks"], ed_blanks(LAURA));
    assert_eq!(view["rollback_to"], json!([]));
    assert!(view.get("target").is_none(), "{got}");
    assert!(!got.to_string().contains("request_hash"), "{got}");

    let listed = deployer
        .handle("query", "cd_list", json!({"_caller": cloud(TENANT)}))
        .await;
    let line = &listed["deployments"][0];
    assert_eq!(line["current"], json!(1), "{listed}");
    assert_eq!(line["versions"][0]["n"], json!(1));
    assert_eq!(line["versions"][0]["hash"], json!(version.hash));
    assert!(line["versions"][0].get("blanks").is_none(), "{listed}");
    let _ = std::fs::remove_dir_all(store.root());
}

/// A version of plain-ed made for a test: the shipped one under another version number.
fn plain_ed_as(version: &str) -> json_router::solution_package::ParsedPackage {
    let mut value = plain_ed_value();
    value["version"] = json!(version);
    parse_package_value(&value).expect("parses")
}

/// SY.deploy keeps a copy while a record not forgotten holds it among its last three versions
/// (D7): at its start, the copy of a version that fell out of them goes, and the rest stay.
#[tokio::test]
async fn at_the_start_a_copy_out_of_every_record_s_last_three_versions_goes() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let mut record = crate::desired::tests::founding_record();
    let packages: Vec<_> = ["6", "7", "8", "9"].into_iter().map(plain_ed_as).collect();
    for (n, parsed) in packages.iter().enumerate() {
        store
            .keep_source_copy("plain-ed", &parsed.package.version, &parsed.canonical)
            .expect("kept");
        let source = crate::store::SourceRef {
            id: "plain-ed".to_string(),
            version: parsed.package.version.clone(),
            hash: parsed.hash.clone(),
        };
        if n == 0 {
            record.source = source;
            record.version_made(1);
        } else {
            record.target = Some(crate::store::RunTarget {
                package: source,
                blanks: record.blanks.clone(),
                how: "upgrade".to_string(),
                back_to: None,
                update_id: None,
                by: "operator".to_string(),
                at_ms: n as u64,
                request_key: format!("up-{n}"),
                request_hash: "h".to_string(),
                assets: Default::default(),
                vault: Vec::new(),
            });
            record.version_made(n as u64 + 1);
        }
    }
    store.save_deployment(&record).expect("saved");
    let (deployer, _rx) = open_empty(&fake, &store);
    let kept: Vec<String> = store
        .source_copies()
        .into_iter()
        .map(|(_, version, _)| version)
        .collect();
    assert_eq!(kept, ["7", "8", "9"]);
    let inner = deployer.inner.lock().expect("inner");
    assert_eq!(inner.sources.len(), 3);
    drop(inner);
    let _ = std::fs::remove_dir_all(store.root());
}

// --- one deployment's upgrade, in place (docs/deployment-versions-v1.md §3.2, D4) ---------------

/// cd_upgrade's order, as Cloud sends it for its tenant: a deployment to a version of its package,
/// with the blanks that change.
fn upgrade(key: &str, id: &str, version: &str, blanks: Value) -> Value {
    json!({
        "deployment_id": id,
        "version": version,
        "blanks": blanks,
        "request_key": key,
        "_caller": cloud(TENANT),
    })
}

/// billing's version 2: its agent on another model and given its ERP's node name in place of its
/// CRM's (a key ai.generic reads at its start); its CRM's connector dropped for an ERP's, whose key
/// a blank of its own names; its door's description changed.
fn billing_2_value() -> Value {
    let mut value = billing_value();
    value["version"] = json!("2");
    value["blanks"] = json!([{
        "name": "erp_key",
        "type": "vault_key",
        "resource_type": "api_key",
        "description": "The ERP's key, by its name in the tenant's vault."
    }]);
    value["nodes"][0]["config"] = json!({
        "behavior": {"kind": "ai_chat", "model": "claude-opus-5-5"},
        "erp": {"$ref": "nodes.erp.node_name"}
    });
    value["nodes"][1] = json!({
        "role": "erp",
        "kind": "IO",
        "middle": "erp",
        "runtime": "io.erp",
        "work_role": "connector",
        "config": {
            "auth": {"type": "vault_ref", "resource_type": "api_key", "key": {"$blank": "erp_key"}},
            "dst_node": {"$ref": "nodes.billing.node_name"}
        }
    });
    value["nodes"][2]["definition"]["description"] =
        json!("Invoices, read in the ERP: the state of an invoice, by its number.");
    value["vault"] =
        json!([{"key": {"$blank": "erp_key"}, "resource_type": "api_key", "to": "erp"}]);
    value
}

/// The plain ED born, and billing's version 1 deployed into it, active: the birth's answer and the
/// capability's deployment id.
async fn billing_1_in_an_ed(
    deployer: &Deployer,
    rx: &mut mpsc::UnboundedReceiver<Job>,
    store: &Store,
    key: &str,
) -> (Value, String) {
    release(store, billing_value());
    let ed = born(deployer, rx, key).await;
    let person = ed["grouping"]["id"].as_str().expect("ED").to_string();
    let answer = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order(
                &format!("{key}-cap"),
                "billing",
                json!({"kind": "ed", "id": person}),
            ),
        )
        .await;
    assert_eq!(answer["accepted"], json!(true), "{answer}");
    drain(deployer, rx).await;
    let id = answer["deployment_id"].as_str().expect("id").to_string();
    let record = deployer.record(&id).expect("record");
    assert_eq!(
        (record.state, record.current),
        (DeploymentState::Active, Some(1))
    );
    (ed, id)
}

/// A capability's upgrade, in place (§3.2, D4, D8): its agent given its new config by a CONFIG_SET
/// and restarted, since a key it reads at its start changed; the ERP's connector the version adds
/// launched, related and given its key; its door compiled again; the CRM's connector it drops
/// retired on its ILK, marked, never purged. The same deployment, nodes and ILKs, on version 2.
#[tokio::test]
async fn an_upgrade_runs_in_place_and_makes_the_next_version() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (ed, id) = billing_1_in_an_ed(&deployer, &mut rx, &store, "cloud-ed-up").await;
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    let before = deployer.record(&id).expect("record");
    release(&store, billing_2_value());
    add_secret(&fake, "acme-erp", "api_key");

    fake.clear_calls();
    let taken = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("up-2", &id, "2", json!({"erp_key": "acme-erp"})),
        )
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    assert_eq!(taken["state"], json!("upgrading"), "{taken}");
    assert_eq!(taken["current"], json!(1), "{taken}");
    assert_eq!(taken["target"]["package"]["version"], json!("2"), "{taken}");
    // While it runs, another order on it waits; nothing moved before its run.
    let busy = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("up-3", &id, "1", json!({})),
        )
        .await;
    assert_eq!(code(&busy), "BUSY", "{busy}");
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());
    let record = deployer.record(&id).expect("record");
    let erp = record.node("erp").expect("the ERP's node").clone();
    assert_eq!(erp.node_name, format!("IO.erp.{short_id}@worker1"));
    assert!(crate::ids::is_ilk_id(&erp.ilk_id) && erp.config.is_none());
    drain(&deployer, &mut rx).await;

    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    assert_writes(
        &fake,
        &[
            "node_control_config_set AI.billing.",
            "restart_node AI.billing.",
            "run_node IO.erp.",
            "set_ilk_works_for",
            "wf_rules_compile_apply billing.",
            "set_capability_document",
            "vault_assign acme-erp",
            "kill_node IO.crm.",
        ],
    );
    // Version 2: billing 2 with its blanks, the record's source and blanks now.
    assert_eq!(record.current, Some(2));
    assert_eq!(record.versions.len(), 2);
    let second = record.current_version().expect("version 2");
    assert_eq!(
        (
            second.how.as_str(),
            second.by.as_str(),
            second.request_key.as_str()
        ),
        ("upgrade", "cloud", "up-2")
    );
    assert_eq!(second.package.version, "2");
    assert_eq!(second.blanks, json!({"erp_key": "acme-erp"}));
    assert_eq!(
        second.hash,
        crate::store::version_hash(&second.package.hash, &second.blanks)
    );
    assert_eq!(record.source, second.package);
    assert_eq!(record.blanks, json!({"erp_key": "acme-erp"}));
    assert!(record.target.is_none() && record.failure.is_none());
    // The same nodes and ILKs; the CRM's retired, the ERP's added.
    for role in ["billing", "door"] {
        let (now, then) = (
            record.node(role).expect(role),
            before.node(role).expect(role),
        );
        assert_eq!(
            (&now.node_name, &now.ilk_id, now.retired),
            (&then.node_name, &then.ilk_id, false)
        );
    }
    let crm = record.node("crm").expect("crm");
    assert!(crm.retired, "{record:#?}");
    assert_eq!(crm.ilk_id, before.node("crm").expect("crm").ilk_id);
    assert_eq!(record.node("erp").expect("erp").ilk_id, erp.ilk_id);
    assert_eq!(
        record
            .vault
            .iter()
            .map(|entry| (entry.key.as_str(), entry.assigned_to.as_str()))
            .collect::<Vec<_>>(),
        [("acme-erp", erp.node_name.as_str())]
    );
    {
        let state = fake.state.lock().expect("fake");
        let agent = &state.nodes[&format!("AI.billing.{short_id}@worker1")];
        assert_eq!(agent.config["behavior"]["model"], json!("claude-opus-5-5"));
        assert_eq!(agent.config["erp"], json!(erp.node_name));
        assert_eq!(
            agent.started_with, agent.config,
            "restarted on its new config"
        );
        assert!(!state.nodes.contains_key(&crm.node_name));
        assert!(state.marked.contains_key(&crm.ilk_id) && !state.ilks.contains_key(&crm.ilk_id));
        assert_eq!(
            state.ilks[&erp.ilk_id].work_role.as_deref(),
            Some("connector")
        );
        assert_eq!(state.secrets["acme-erp"].3, vec![erp.ilk_id.clone()]);
        let door = &state.workflows[&("worker1".to_string(), format!("billing.{short_id}"))];
        assert_eq!(
            door["description"],
            json!("Invoices, read in the ERP: the state of an invoice, by its number.")
        );
    }
    let set = fake
        .calls()
        .into_iter()
        .find(|call| call.action == "node_control_config_set")
        .expect("the config set");
    assert_eq!(set.params["subsystem"], json!("ai_node"));
    assert_eq!(set.params["apply_mode"], json!("replace"));
    assert_eq!(set.params["requested_by"], json!("SY.deploy"));
    assert!(set.params["config_version"]
        .as_u64()
        .is_some_and(|version| version > 0));
    // Each node is recorded with what it runs now.
    assert_eq!(
        record.node("billing").and_then(|node| node.config.clone()),
        Some(
            json!({"behavior": {"kind": "ai_chat", "model": "claude-opus-5-5"}, "erp": erp.node_name})
        )
    );
    let journal = store.read_journal(&id);
    assert!(journal
        .iter()
        .any(|entry| entry["event"] == "run" && entry["operation"] == "upgrade"));
    assert!(journal
        .iter()
        .any(|entry| entry["event"] == "accepted" && entry["operation"] == "upgrade"));
    let got = deployer
        .handle("query", "cd_get", json!({"deployment_id": id}))
        .await;
    let view = &got["deployment"];
    assert_eq!(view["current"], json!(2), "{got}");
    assert_eq!(view["rollback_to"], json!([1]), "{got}");
    assert_eq!(view["versions"][1]["how"], json!("upgrade"));
    // A read shows each node with its status, but the retired one, marked so.
    let nodes = view["nodes"].as_array().expect("nodes");
    let shown = |role: &str| {
        nodes
            .iter()
            .find(|node| node["role"] == json!(role))
            .cloned()
            .expect(role)
    };
    assert_eq!(shown("crm")["retired"], json!(true), "{got}");
    assert!(shown("crm").get("status").is_none(), "{got}");
    assert!(shown("erp").get("status").is_some(), "{got}");
    let _ = std::fs::remove_dir_all(store.root());
}

/// A capability's particular responsibilities (docs/digital-executive-v1-layer-3.md §14, step 4):
/// billing 1 brings none, and its door's ILK holds `[]`. An upgrade to billing 2, which brings two,
/// writes the door's document again, the limits its blank is given filled and trimmed, and nothing
/// else, since no node changed. An upgrade of another blank leaves the document as it is; one of
/// the limits' blank writes it again. A limits value that is no text is refused at the order,
/// its responsibility named, before anything moves.
#[tokio::test]
async fn a_capability_s_door_holds_its_responsibilities_and_an_upgrade_writes_them_when_they_change(
) {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (_, id) = billing_1_in_an_ed(&deployer, &mut rx, &store, "cloud-ed-duty").await;
    let door = deployer
        .record(&id)
        .and_then(|record| record.node("door").map(|node| node.ilk_id.clone()))
        .expect("the door's ILK");
    let none = json!({
        "schema": 1,
        "capability": "billing",
        "version": "1",
        "responsibilities": [],
    });
    assert_eq!(door_document(&fake, &door), Some(none));
    release(&store, billing_responsible_value());

    fake.clear_calls();
    for (key, value) in [("duty-0", json!(10)), ("duty-00", json!({"percent": 10}))] {
        let refused = deployer
            .handle(
                "command",
                "cd_upgrade",
                upgrade(key, &id, "2", json!({"discount_limits": value})),
            )
            .await;
        assert_eq!(code(&refused), "BLANK_INVALID", "{refused}");
        assert!(
            refused["message"]
                .as_str()
                .is_some_and(|message| message.contains("the responsibility 'discounts'")),
            "{refused}"
        );
    }
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());

    let taken = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade(
                "duty-1",
                &id,
                "2",
                json!({"discount_limits": " Up to 10%. "}),
            ),
        )
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    drain(&deployer, &mut rx).await;
    let record = deployer.record(&id).expect("record");
    assert_eq!(
        (record.state, record.current),
        (DeploymentState::Active, Some(2)),
        "{record:#?}"
    );
    assert_writes(&fake, &["set_capability_document"]);
    let document = |limits: &str| {
        json!({
            "schema": 1,
            "capability": "billing",
            "version": "2",
            "responsibilities": [
                {
                    "id": "invoices",
                    "text": "The state of the ED's invoices, by their number.",
                    "limits": "Never another company's invoice.",
                },
                {"id": "discounts", "text": "A discount on an overdue invoice.", "limits": limits},
            ],
        })
    };
    let call = fake
        .calls()
        .into_iter()
        .find(|call| call.action == "set_capability_document")
        .expect("the document");
    assert_eq!(call.target, "motherbee");
    assert_eq!(
        call.params,
        json!({"ilk_id": door, "document": document("Up to 10%.")})
    );
    assert_eq!(door_document(&fake, &door), Some(document("Up to 10%.")));

    // Another blank changed: the document stands.
    add_secret(&fake, "acme-crm-2", "api_key");
    fake.clear_calls();
    let taken = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("duty-2", &id, "2", json!({"crm_key": "acme-crm-2"})),
        )
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    drain(&deployer, &mut rx).await;
    assert_writes(
        &fake,
        &["node_control_config_set IO.crm.", "vault_assign acme-crm-2"],
    );

    // The limits' blank changed: the document written again.
    fake.clear_calls();
    let taken = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("duty-3", &id, "2", json!({"discount_limits": "Up to 5%."})),
        )
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    drain(&deployer, &mut rx).await;
    assert_writes(&fake, &["set_capability_document"]);
    assert_eq!(door_document(&fake, &door), Some(document("Up to 5%.")));
    let record = deployer.record(&id).expect("record");
    assert_eq!(
        (record.state, record.current),
        (DeploymentState::Active, Some(4)),
        "{record:#?}"
    );
    let _ = std::fs::remove_dir_all(store.root());
}

/// A blank changed (§4): an upgrade to the version the deployment runs, on its own copy though
/// that version is withdrawn, makes version 2 with the same package hash; its connector takes its
/// new key live (the IO skeleton applies a whole config), and nothing restarts. The same order
/// again is done; its key on another order, the birth's key, and one that changes nothing are
/// refused, and an upgrade's key is no new order's.
#[tokio::test]
async fn an_upgrade_of_its_blanks_alone_runs_on_its_own_copy_and_keeps_its_package() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (ed, id) = billing_1_in_an_ed(&deployer, &mut rx, &store, "cloud-ed-blank").await;
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    assert!(matches!(
        deployer.packages.withdraw("billing", "1", "operator", 1),
        Ok(WithdrawOutcome::Withdrawn(_))
    ));
    add_secret(&fake, "acme-crm-2", "api_key");

    fake.clear_calls();
    let order = upgrade("up-key", &id, "1", json!({"crm_key": "acme-crm-2"}));
    let taken = deployer
        .handle("command", "cd_upgrade", order.clone())
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    drain(&deployer, &mut rx).await;
    assert_writes(
        &fake,
        &["node_control_config_set IO.crm.", "vault_assign acme-crm-2"],
    );
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.current, Some(2), "{record:#?}");
    let (first, second) = (&record.versions[0], &record.versions[1]);
    assert_eq!(first.package, second.package);
    assert_ne!(first.hash, second.hash);
    assert_eq!(second.blanks, json!({"crm_key": "acme-crm-2"}));
    let set = fake
        .calls()
        .into_iter()
        .find(|call| call.action == "node_control_config_set")
        .expect("the config set");
    assert!(set.params.get("subsystem").is_none(), "{:?}", set.params);
    assert_eq!(set.params["config"]["auth"]["key"], json!("acme-crm-2"));
    {
        let state = fake.state.lock().expect("fake");
        let crm = &state.nodes[&format!("IO.crm.{short_id}@worker1")];
        assert_eq!(crm.config["auth"]["key"], json!("acme-crm-2"));
        assert_eq!(state.secrets["acme-crm-2"].3, vec![crm.ilk_id.clone()]);
    }

    fake.clear_calls();
    let again = deployer.handle("command", "cd_upgrade", order).await;
    assert_eq!(again["accepted"], json!(false), "{again}");
    assert_eq!(again["current"], json!(2), "{again}");
    let other = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("up-key", &id, "1", json!({"crm_key": "acme-crm"})),
        )
        .await;
    assert_eq!(code(&other), "REQUEST_KEY_REUSED", "{other}");
    let birth_key = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade(
                "cloud-ed-blank-cap",
                &id,
                "1",
                json!({"crm_key": "acme-crm"}),
            ),
        )
        .await;
    assert_eq!(code(&birth_key), "REQUEST_KEY_REUSED", "{birth_key}");
    let nothing = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("up-none", &id, "1", json!({"crm_key": "acme-crm-2"})),
        )
        .await;
    assert_eq!(code(&nothing), "INVALID_REQUEST", "{nothing}");
    let person = ed["grouping"]["id"].as_str().expect("ED");
    let deploy_key = deployer
        .handle(
            "command",
            "cd_deploy",
            capability_order("up-key", "billing", json!({"kind": "ed", "id": person})),
        )
        .await;
    assert_eq!(code(&deploy_key), "REQUEST_KEY_REUSED", "{deploy_key}");
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());
    let _ = std::fs::remove_dir_all(store.root());
}

/// A failed upgrade (§3.2, §3.7, D3): a config its runtime refuses fails the run at its
/// CONFIG_SET, named, with no new version; the deployment runs version 1 still and keeps its
/// target. Once the runtime takes the config, the same order again resumes and converges.
#[tokio::test]
async fn a_failed_upgrade_keeps_its_version_and_the_same_order_again_converges() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (_, id) = billing_1_in_an_ed(&deployer, &mut rx, &store, "cloud-ed-fail").await;
    let mut verbose = billing_value();
    verbose["version"] = json!("2");
    verbose["nodes"][0]["config"]["behavior"]["verbosity"] = json!("high");
    release(&store, verbose);
    fake.state.lock().expect("fake").unknown_config_field = Some("verbosity".to_string());

    let order = upgrade("up-v", &id, "2", json!({}));
    let taken = deployer
        .handle("command", "cd_upgrade", order.clone())
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    drain(&deployer, &mut rx).await;
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Failed, "{record:#?}");
    let failure = record.failure.as_ref().expect("its failure");
    assert_eq!(
        (
            failure.operation.as_str(),
            failure.step.as_str(),
            failure.error_code.as_str()
        ),
        (
            "upgrade",
            "node_control_config_set:billing",
            "invalid_config"
        )
    );
    assert_eq!(
        (
            record.current,
            record.versions.len(),
            record.source.version.as_str()
        ),
        (Some(1), 1, "1")
    );
    assert_eq!(
        record
            .target
            .as_ref()
            .map(|target| target.package.version.as_str()),
        Some("2")
    );
    let sets = fake
        .calls()
        .iter()
        .filter(|call| call.action == "node_control_config_set")
        .count();
    assert_eq!(sets, 1, "a refused config is not tried again");
    let got = deployer
        .handle("query", "cd_get", json!({"deployment_id": id}))
        .await;
    assert_eq!(got["deployment"]["state"], json!("failed"), "{got}");
    assert_eq!(got["deployment"]["current"], json!(1), "{got}");
    assert_eq!(
        got["deployment"]["target"]["package"]["version"],
        json!("2"),
        "{got}"
    );
    // Its key on another order is refused.
    let other = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("up-v", &id, "1", json!({"crm_key": "acme-crm"})),
        )
        .await;
    assert_eq!(code(&other), "REQUEST_KEY_REUSED", "{other}");

    // The runtime takes the field now: the same order again resumes, and converges.
    fake.state.lock().expect("fake").unknown_config_field = None;
    fake.clear_calls();
    let resumed = deployer.handle("command", "cd_upgrade", order).await;
    assert_eq!(resumed["accepted"], json!(true), "{resumed}");
    assert_eq!(resumed["state"], json!("upgrading"), "{resumed}");
    drain(&deployer, &mut rx).await;
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    assert_eq!((record.current, record.versions.len()), (Some(2), 2));
    assert!(record.failure.is_none() && record.target.is_none());
    // Its behavior alone changed: live, no restart; its door's document names version 2.
    assert_writes(
        &fake,
        &[
            "node_control_config_set AI.billing.",
            "set_capability_document",
        ],
    );
    let history: Vec<&str> = record
        .history
        .iter()
        .map(|entry| entry.what.as_str())
        .collect();
    assert!(
        history.ends_with(&["upgrade_accepted", "failed", "resumed", "upgraded"]),
        "{history:?}"
    );
    let _ = std::fs::remove_dir_all(store.root());
}

/// The way out of a failed upgrade (FINDINGS A-434, A-435): a deployment of one version has none
/// to go back to, and its refusal names the way out, an upgrade to the version it runs with no
/// blank changed. That makes version 2 with version 1's content, and leaves none to go back to:
/// going back to version 1 would change nothing.
#[tokio::test]
async fn the_way_out_of_a_failed_upgrade_is_an_upgrade_to_the_version_it_runs() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (_, id) = billing_1_in_an_ed(&deployer, &mut rx, &store, "cloud-ed-out").await;
    let mut verbose = billing_value();
    verbose["version"] = json!("2");
    verbose["nodes"][0]["config"]["behavior"]["verbosity"] = json!("high");
    release(&store, verbose);
    fake.state.lock().expect("fake").unknown_config_field = Some("verbosity".to_string());
    let taken = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("out-up", &id, "2", json!({})),
        )
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    drain(&deployer, &mut rx).await;
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Failed, "{record:#?}");

    // No version to go back to, and the refusal names the way out.
    let back = deployer
        .handle("command", "cd_rollback", rollback("out-back", &id, None))
        .await;
    assert_eq!(code(&back), "INVALID_REQUEST", "{back}");
    let message = back["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("one version only")
            && message.contains("cd_upgrade to the version it runs"),
        "{back}"
    );

    // The way out: version 2, with version 1's content.
    fake.clear_calls();
    let out = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("out-1", &id, "1", json!({})),
        )
        .await;
    assert_eq!(out["accepted"], json!(true), "{out}");
    drain(&deployer, &mut rx).await;
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    assert_eq!((record.current, record.versions.len()), (Some(2), 2));
    assert_eq!(record.versions[1].hash, record.versions[0].hash);
    assert!(record.failure.is_none() && record.target.is_none());

    // None to go back to: version 1 holds the content version 2 runs.
    let got = deployer
        .handle("query", "cd_get", json!({"deployment_id": id}))
        .await;
    assert_eq!(got["deployment"]["rollback_to"], json!([]), "{got}");
    let twin = deployer
        .handle("command", "cd_rollback", rollback("out-twin", &id, Some(1)))
        .await;
    assert_eq!(code(&twin), "INVALID_REQUEST", "{twin}");
    let message = twin["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("no content but the one it runs") && !message.contains("cd_upgrade"),
        "{twin}"
    );
    let record = deployer.record(&id).expect("record");
    assert_eq!((record.current, record.versions.len()), (Some(2), 2));
    let _ = std::fs::remove_dir_all(store.root());
}

/// An executive's upgrade (§3.2, D4): its conscious takes its new behavior live, its definition
/// keeps the personality it was born with, and its person and its document are never written; a
/// blank that goes into its person is refused, since identity holds it, and so is one its
/// personality reads, since its birth set it (FINDINGS A-431).
#[tokio::test]
async fn an_executive_s_upgrade_never_writes_its_person_and_refuses_its_blanks() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-x").await;
    let id = ed["deployment_id"].as_str().expect("id").to_string();
    let person = ed["grouping"]["id"].clone();
    let conscious = deployer.record(&id).expect("born").nodes[0].ilk_id.clone();
    let born_with = conscious_personality(&fake, &conscious);
    assert!(born_with.is_some(), "its birth defines its personality");
    let mut eight = plain_ed_value();
    eight["version"] = json!("8");
    eight["nodes"][0]["config"]["behavior"]["model"] = json!("claude-opus-5-5");
    ship(&store, eight);

    fake.clear_calls();
    let taken = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("up-ed", &id, "8", json!({})),
        )
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    drain(&deployer, &mut rx).await;
    assert_writes(&fake, &["node_control_config_set AI."]);
    assert_eq!(conscious_personality(&fake, &conscious), born_with);
    let record = deployer.record(&id).expect("record");
    assert_eq!(
        record.assets["conscious"].personality.as_ref(),
        born_with.as_ref()
    );
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    assert_eq!(
        (record.current, record.source.version.as_str()),
        (Some(2), "8")
    );
    assert_eq!(record.email.as_deref(), Some(LAURA));
    let set = fake
        .calls()
        .into_iter()
        .find(|call| call.action == "node_control_config_set")
        .expect("the config set");
    assert_eq!(set.params["config"]["speaks_as"], person);
    {
        let state = fake.state.lock().expect("fake");
        let conscious = &state.nodes[&record.nodes[0].node_name];
        assert_eq!(
            conscious.config["behavior"]["model"],
            json!("claude-opus-5-5")
        );
        assert_eq!(
            conscious.started_with["behavior"]["model"],
            json!("claude-sonnet-5-5"),
            "its behavior is taken live"
        );
    }

    for (blank, value) in [
        ("display_name", json!("Laura G.")),
        ("company_name", json!("Acme SA")),
        ("mailbox_name", json!("laura.g")),
    ] {
        let refused = deployer
            .handle(
                "command",
                "cd_upgrade",
                upgrade(&format!("up-{blank}"), &id, "8", json!({blank: value})),
            )
            .await;
        assert_eq!(code(&refused), "BLANK_INVALID", "{refused}");
        assert!(
            refused["message"]
                .as_str()
                .is_some_and(|message| message.contains(blank)),
            "{refused}"
        );
    }
    let mut moved = ed_blanks(LAURA)["personality"].clone();
    moved["timezone"] = json!("Europe/Madrid");
    let refused = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("up-zone", &id, "8", json!({"personality": moved})),
        )
        .await;
    assert_eq!(code(&refused), "BLANK_INVALID", "{refused}");
    assert!(
        refused["message"]
            .as_str()
            .is_some_and(|message| message.contains("personality.timezone")),
        "{refused}"
    );
    for (field, value) in [
        ("description", json!("Calm and exact.")),
        ("biographical", json!({"since": 2020})),
        ("narrative", json!({"voice": "calm"})),
    ] {
        let mut personality = ed_blanks(LAURA)["personality"].clone();
        personality[field] = value;
        let refused = deployer
            .handle(
                "command",
                "cd_upgrade",
                upgrade(
                    &format!("up-{field}"),
                    &id,
                    "8",
                    json!({"personality": personality}),
                ),
            )
            .await;
        assert_eq!(code(&refused), "BLANK_INVALID", "{refused}");
        assert!(
            refused["message"]
                .as_str()
                .is_some_and(|message| message.contains(&format!("personality.{field}"))
                    && message.contains("personality, which its birth set")),
            "{refused}"
        );
    }
    assert_eq!(conscious_personality(&fake, &conscious), born_with);
    let _ = std::fs::remove_dir_all(store.root());
}

/// An executive's version that builds another personality from the same blanks (FINDINGS A-431):
/// version 9's template gives its conscious a description of its own, so the upgrade is refused
/// before anything moves, and the ED keeps its version and the personality it was born with.
#[tokio::test]
async fn an_executive_s_version_that_builds_another_personality_is_refused() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let ed = born(&deployer, &mut rx, "cloud-ed-y").await;
    let id = ed["deployment_id"].as_str().expect("id").to_string();
    let conscious = deployer.record(&id).expect("born").nodes[0].ilk_id.clone();
    let born_with = conscious_personality(&fake, &conscious);
    let mut nine = plain_ed_value();
    nine["version"] = json!("9");
    nine["nodes"][0]["definition"]["personality"]["description"] = json!("Answers in few words.");
    ship(&store, nine);

    fake.clear_calls();
    let refused = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("up-nine", &id, "9", json!({})),
        )
        .await;
    assert_eq!(code(&refused), "INVALID_REQUEST", "{refused}");
    assert!(
        refused["message"]
            .as_str()
            .is_some_and(|message| message
                .contains("version 9 builds the personality of the ED's 'conscious'")),
        "{refused}"
    );
    assert_writes(&fake, &[]);
    let record = deployer.record(&id).expect("record");
    assert_eq!(
        (record.state, record.source.version.as_str(), record.current),
        (DeploymentState::Active, "7", Some(1))
    );
    assert_eq!(conscious_personality(&fake, &conscious), born_with);
    let _ = std::fs::remove_dir_all(store.root());
}

/// cd_upgrade's refusals, before anything (D4): an unknown deployment, another tenant's, one whose
/// birth failed, a version not offered, a blank the version adds that is not sent, and a version
/// that would change a role's node (its name, its runtime) or run a new role on a name another
/// role runs; nothing moves.
#[tokio::test]
async fn an_upgrade_is_refused_before_anything_when_its_checks_fail() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (_, id) = billing_1_in_an_ed(&deployer, &mut rx, &store, "cloud-ed-no").await;
    // A birth that failed: it resumes with its own order.
    fake.state.lock().expect("fake").refused.insert(
        "create_virtual_person".to_string(),
        "PERSON_INVALID".to_string(),
    );
    let failed = deployer
        .handle("command", "cd_deploy", birth("cloud-ed-f", "ana@lab.test"))
        .await;
    drain(&deployer, &mut rx).await;
    let failed = record_of(&deployer, &failed);
    assert_eq!(failed.state, DeploymentState::Failed);
    fake.state.lock().expect("fake").refused.clear();

    fake.clear_calls();
    let ask = |key: &str, id: &str, version: &str, caller: Value| {
        let mut order = upgrade(key, id, version, json!({}));
        order["_caller"] = caller;
        order
    };
    // Version 2 adds a blank, not sent. It is asked for before 3, 4 and 5 are released: Archi's
    // store keeps three versions of a package, and they leave 1 and 2 to SY.deploy's copies.
    release(&store, billing_2_value());
    let answer = deployer
        .handle(
            "command",
            "cd_upgrade",
            ask("no-5", &id, "2", cloud(TENANT)),
        )
        .await;
    assert_eq!(code(&answer), "BLANK_INVALID", "{answer}");
    let mut renamed = billing_value();
    renamed["version"] = json!("3");
    renamed["nodes"][1]["middle"] = json!("crm2");
    release(&store, renamed);
    let mut other_runtime = billing_value();
    other_runtime["version"] = json!("4");
    other_runtime["nodes"][1]["runtime"] = json!("io.erp");
    release(&store, other_runtime);
    let mut new_role = billing_value();
    new_role["version"] = json!("5");
    new_role["nodes"][1]["role"] = json!("ledger");
    new_role["nodes"][0]["config"]["crm"] = json!({"$ref": "nodes.ledger.node_name"});
    new_role["vault"][0]["to"] = json!("ledger");
    release(&store, new_role);

    for (order, expected) in [
        (ask("no-1", "dp2aaaaaaa", "1", cloud(TENANT)), "NOT_FOUND"),
        (ask("no-2", &id, "1", cloud(OTHER_TENANT)), "NOT_FOUND"),
        (
            ask("no-3", &failed.deployment_id, "4", cloud(TENANT)),
            "INVALID_REQUEST",
        ),
        (ask("no-4", &id, "9", cloud(TENANT)), "SOURCE_NOT_FOUND"),
        (ask("no-6", &id, "3", cloud(TENANT)), "INVALID_REQUEST"),
        (ask("no-7", &id, "4", cloud(TENANT)), "INVALID_REQUEST"),
        (ask("no-8", &id, "5", cloud(TENANT)), "INVALID_REQUEST"),
        (ask("no-9", "dp-1", "1", cloud(TENANT)), "INVALID_REQUEST"),
    ] {
        let answer = deployer
            .handle("command", "cd_upgrade", order.clone())
            .await;
        assert_eq!(code(&answer), expected, "{order}: {answer}");
    }
    let rename = deployer
        .handle("command", "cd_upgrade", ask("no-10", &id, "5", operator()))
        .await;
    assert!(
        rename["message"]
            .as_str()
            .is_some_and(|message| message.contains("the role 'crm' runs or ran")),
        "{rename}"
    );
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());
    let record = deployer.record(&id).expect("record");
    assert_eq!(
        (record.state, record.current),
        (DeploymentState::Active, Some(1))
    );
    assert!(record.target.is_none());
    let _ = std::fs::remove_dir_all(store.root());
}

// --- one deployment's going back (docs/deployment-versions-v1.md §3.4, D5) ---

fn rollback(key: &str, id: &str, to: Option<u32>) -> Value {
    let mut order = json!({
        "deployment_id": id,
        "request_key": key,
        "_caller": cloud(TENANT),
    });
    if let Some(to) = to {
        order["to"] = json!(to);
    }
    order
}

/// A going back (§3.4, D5): billing 1, upgraded to 2, goes back to 1 by default, as version 3 with
/// 1's content, in place: its agent given 1's config again and restarted, its CRM's connector back
/// on its retired ILK, restored, its ERP's retired, its door compiled again. Version 1 withdrawn is
/// gone back to on SY.deploy's copy, and the answer warns of it.
#[tokio::test]
async fn a_rollback_goes_back_in_place_to_an_earlier_version_as_a_new_one() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (ed, id) = billing_1_in_an_ed(&deployer, &mut rx, &store, "cloud-ed-back").await;
    let short_id = ed["grouping"]["short_id"].as_str().expect("short id");
    let first = deployer.record(&id).expect("record");
    release(&store, billing_2_value());
    add_secret(&fake, "acme-erp", "api_key");
    let taken = deployer
        .handle(
            "command",
            "cd_upgrade",
            upgrade("up-2", &id, "2", json!({"erp_key": "acme-erp"})),
        )
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    drain(&deployer, &mut rx).await;
    let second = deployer.record(&id).expect("record");
    assert_eq!(second.current, Some(2), "{second:#?}");
    let erp = second.node("erp").expect("erp").clone();
    assert!(matches!(
        deployer.packages.withdraw("billing", "1", "operator", 1),
        Ok(WithdrawOutcome::Withdrawn(_))
    ));

    fake.clear_calls();
    let order = rollback("back-1", &id, None);
    let taken = deployer
        .handle("command", "cd_rollback", order.clone())
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    assert_eq!(taken["state"], json!("upgrading"), "{taken}");
    assert_eq!(taken["target"]["back_to"], json!(1), "{taken}");
    assert!(
        taken["warning"]
            .as_str()
            .is_some_and(|warning| warning.starts_with("billing version 1 is withdrawn")),
        "{taken}"
    );
    drain(&deployer, &mut rx).await;

    let record = deployer.record(&id).expect("record");
    assert_eq!(record.state, DeploymentState::Active, "{record:#?}");
    assert_writes(
        &fake,
        &[
            "node_control_config_set AI.billing.",
            "restart_node AI.billing.",
            "restore_ilk",
            "run_node IO.crm.",
            "set_ilk_works_for",
            "wf_rules_compile_apply billing.",
            "set_capability_document",
            "kill_node IO.erp.",
        ],
    );
    // Version 3: 1's package and blanks, a new number with 1's hash.
    assert_eq!((record.current, record.versions.len()), (Some(3), 3));
    let third = record.current_version().expect("version 3");
    let one = &record.versions[0];
    assert_eq!(
        (
            third.how.as_str(),
            third.back_to,
            third.request_key.as_str()
        ),
        ("rollback", Some(1), "back-1")
    );
    assert_eq!(
        (&third.hash, &third.package, &third.blanks),
        (&one.hash, &one.package, &one.blanks)
    );
    assert_eq!(
        (&record.source, &record.blanks),
        (&first.source, &first.blanks)
    );
    // The same nodes on the same ILKs: the CRM's back, the ERP's retired.
    for role in ["billing", "crm", "door"] {
        let (now, then) = (
            record.node(role).expect(role),
            first.node(role).expect(role),
        );
        assert_eq!(
            (&now.node_name, &now.ilk_id, now.retired),
            (&then.node_name, &then.ilk_id, false)
        );
    }
    assert_eq!(
        record
            .node("crm")
            .and_then(|node| node.revived_from.as_deref()),
        Some(id.as_str())
    );
    let retired = record.node("erp").expect("erp");
    assert!(
        retired.retired && retired.ilk_id == erp.ilk_id,
        "{record:#?}"
    );
    {
        let state = fake.state.lock().expect("fake");
        let agent = &state.nodes[&format!("AI.billing.{short_id}@worker1")];
        let crm = record.node("crm").expect("crm");
        assert_eq!(agent.config["crm"], json!(crm.node_name));
        assert!(agent.config.get("erp").is_none(), "{:?}", agent.config);
        assert_eq!(agent.started_with, agent.config, "restarted on 1's config");
        assert!(state.ilks.contains_key(&crm.ilk_id) && !state.marked.contains_key(&crm.ilk_id));
        assert!(state.nodes.contains_key(&crm.node_name));
        assert!(!state.nodes.contains_key(&erp.node_name));
        assert!(state.marked.contains_key(&erp.ilk_id));
        let door = &state.workflows[&("worker1".to_string(), format!("billing.{short_id}"))];
        assert_eq!(
            door["description"],
            billing_value()["nodes"][2]["definition"]["description"]
        );
    }
    // Its door's document names version 1 again.
    let door = record.node("door").expect("door");
    assert_eq!(
        door_document(&fake, &door.ilk_id).map(|document| document["version"].clone()),
        Some(json!("1"))
    );
    let history: Vec<&str> = record
        .history
        .iter()
        .map(|entry| entry.what.as_str())
        .collect();
    assert!(
        history.ends_with(&["rollback_accepted", "node_retired", "rolled_back"]),
        "{history:?}"
    );
    // cd_get: version 3 current, and 2 alone to go back to: 1 holds the content 3 runs (A-435).
    let got = deployer
        .handle(
            "query",
            "cd_get",
            json!({"deployment_id": id, "_caller": cloud(TENANT)}),
        )
        .await;
    let view = &got["deployment"];
    assert_eq!(view["current"], json!(3), "{got}");
    assert_eq!(view["rollback_to"], json!([2]), "{got}");

    // The same order again: done. Back to 1 again is refused: 3 runs 1's content.
    let again = deployer.handle("command", "cd_rollback", order).await;
    assert_eq!(again["accepted"], json!(false), "{again}");
    let nothing = deployer
        .handle("command", "cd_rollback", rollback("back-1b", &id, Some(1)))
        .await;
    assert_eq!(code(&nothing), "INVALID_REQUEST", "{nothing}");
    let _ = std::fs::remove_dir_all(store.root());
}

/// cd_rollback's refusals, before anything (D5): a deployment with one version, the version it
/// runs, a version that is not among its last three or not there, another tenant's deployment, a
/// run under way, and a key the version names that is no longer there (§4: going back after a key
/// was deleted); nothing moves.
#[tokio::test]
async fn a_rollback_is_refused_before_anything_when_its_checks_fail() {
    let fake = Arc::new(Fake::installation());
    let store = temp_store();
    let (deployer, mut rx) = open(&fake, &store).await;
    let (_, id) = billing_1_in_an_ed(&deployer, &mut rx, &store, "cloud-ed-noback").await;
    fake.clear_calls();
    let alone = deployer
        .handle("command", "cd_rollback", rollback("nb-1", &id, None))
        .await;
    assert_eq!(code(&alone), "INVALID_REQUEST", "{alone}");

    // Versions 1 and 2, its CRM's key alone changed.
    add_secret(&fake, "acme-crm-2", "api_key");
    let key_2 = |key: &str| upgrade(key, &id, "1", json!({"crm_key": "acme-crm-2"}));
    let key_1 = |key: &str| upgrade(key, &id, "1", json!({"crm_key": "acme-crm"}));
    let taken = deployer
        .handle("command", "cd_upgrade", key_2("nb-up-1"))
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    drain(&deployer, &mut rx).await;
    fake.clear_calls();
    let mut stringly = rollback("nb-2", &id, None);
    stringly["to"] = json!("1");
    let mut other = rollback("nb-3", &id, Some(1));
    other["_caller"] = cloud(OTHER_TENANT);
    for (order, expected) in [
        (rollback("nb-4", &id, Some(2)), "INVALID_REQUEST"),
        (rollback("nb-5", &id, Some(7)), "INVALID_REQUEST"),
        (stringly, "INVALID_REQUEST"),
        (other, "NOT_FOUND"),
    ] {
        let answer = deployer
            .handle("command", "cd_rollback", order.clone())
            .await;
        assert_eq!(code(&answer), expected, "{order}: {answer}");
    }
    // Version 1's key deleted since: going back to it is refused.
    let kept = fake
        .state
        .lock()
        .expect("fake")
        .secrets
        .remove("acme-crm")
        .expect("acme-crm");
    let gone = deployer
        .handle("command", "cd_rollback", rollback("nb-6", &id, None))
        .await;
    assert_eq!(code(&gone), "CREDENTIAL_MISSING", "{gone}");
    fake.state
        .lock()
        .expect("fake")
        .secrets
        .insert("acme-crm".to_string(), kept);
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());
    let record = deployer.record(&id).expect("record");
    assert_eq!(
        (record.state, record.current),
        (DeploymentState::Active, Some(2))
    );
    assert!(record.target.is_none());

    // While a run is under way, it waits.
    let taken = deployer
        .handle("command", "cd_upgrade", key_1("nb-up-2"))
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    let busy = deployer
        .handle("command", "cd_rollback", rollback("nb-7", &id, None))
        .await;
    assert_eq!(code(&busy), "BUSY", "{busy}");
    drain(&deployer, &mut rx).await;
    // Versions 1, 2, 3 and 4: 1 is no longer among its last three, and 2 holds the content 4 runs
    // (A-435): 3 alone.
    let taken = deployer
        .handle("command", "cd_upgrade", key_2("nb-up-3"))
        .await;
    assert_eq!(taken["accepted"], json!(true), "{taken}");
    drain(&deployer, &mut rx).await;
    let record = deployer.record(&id).expect("record");
    assert_eq!(record.current, Some(4), "{record:#?}");
    let old = deployer
        .handle("command", "cd_rollback", rollback("nb-8", &id, Some(1)))
        .await;
    assert_eq!(code(&old), "INVALID_REQUEST", "{old}");
    assert!(
        old["message"]
            .as_str()
            .is_some_and(|message| message.ends_with(": 3")),
        "{old}"
    );
    let _ = std::fs::remove_dir_all(store.root());
}
