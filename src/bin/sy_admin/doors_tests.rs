//! A channel's shared door in SY.admin (docs/edge-ingress-spec-v6.md §18.4, §18.12) against a
//! scripted mesh: the orchestrator's inventory, a node's contract, SY.vault and the edge.

use super::*;
use crate::tests::{dst_of, mesh_test_admin, reply_to};
use std::collections::BTreeMap;

use fluxbee_sdk::protocol::{Message, MSG_UNREACHABLE};
use fluxbee_sdk::{
    RouterDispatcherTestHarness, MSG_VAULT_DELETE, MSG_VAULT_DELETE_RESPONSE, MSG_VAULT_PUT,
    MSG_VAULT_PUT_RESPONSE,
};

const EDGE: &str = "SY.edge@ingress1";
const NODE: &str = "IO.wapp.ed33nqduod@worker1";
/// Another node of the channel, first by name.
const OTHER_NODE: &str = "IO.wapp.aaa@worker1";
const KEY_ENTRY: &str = "edge_door_key:wapp:ingress1";
const TOKEN_ENTRY: &str = "edge_door_token:wapp:ingress1";

/// What a node of a provider that greets by GET with a token declares (Meta's shape).
fn contract_with_a_token() -> Value {
    json!({
        "node_family": "IO",
        "channel": "wapp",
        "reach": {
            "kind": "called_in",
            "family": "wapp",
            "door": {
                "greeting": {
                    "method": "GET",
                    "in": "query",
                    "when": { "hub.mode": "subscribe" },
                    "give_back": "hub.challenge",
                    "token": "hub.verify_token",
                },
                "headers": ["x-hub-signature-256"],
            },
        },
    })
}

/// What a node of a provider that greets by POST with no token declares (Slack's shape).
fn contract_without_a_token() -> Value {
    json!({
        "node_family": "IO",
        "channel": "wapp",
        "reach": {
            "kind": "called_in",
            "family": "wapp",
            "door": {
                "greeting": {
                    "method": "POST",
                    "in": "body",
                    "when": { "type": "url_verification" },
                    "give_back": "challenge",
                },
                "headers": ["x-slack-signature", "x-slack-request-timestamp"],
            },
        },
    })
}

fn running(name: &str) -> Value {
    json!({ "name": name, "node_name": name, "hive": "worker1", "kind": "IO", "status": "active" })
}

/// The mesh a door's ask talks to.
struct Mesh {
    /// The inventory's nodes.
    nodes: Vec<Value>,
    /// Each node's answer to the read of its contract; a node with none is unreachable.
    contracts: BTreeMap<String, Value>,
    /// SY.vault's entries: `{value, metadata}` by key.
    vault: BTreeMap<String, Value>,
    /// The edge's answer to an open, a close or its list; with none, it does it.
    edge_refuses: Option<&'static str>,
    /// The rows the edge was asked to open.
    rows: Vec<Value>,
    /// The doors the edge has open, each by its channel: the row it was opened with.
    open: BTreeMap<String, Value>,
    /// The closes the edge was asked.
    closes: Vec<Value>,
    /// Every request, by its message and its target.
    asked: Vec<(String, Value)>,
}

impl Mesh {
    fn with(contract: Value) -> Self {
        Self {
            nodes: vec![running(NODE)],
            contracts: BTreeMap::from([(NODE.to_string(), contract)]),
            vault: BTreeMap::new(),
            edge_refuses: None,
            rows: Vec::new(),
            open: BTreeMap::new(),
            closes: Vec::new(),
            asked: Vec::new(),
        }
    }

    fn asked_of(&self, msg: &str) -> usize {
        self.asked.iter().filter(|(asked, _)| asked == msg).count()
    }

    /// Every request's message, in the order they came.
    fn asked_in_order(&self) -> Vec<&str> {
        self.asked.iter().map(|(asked, _)| asked.as_str()).collect()
    }

    /// What the edge lists (`EDGE_LIST_URLS`): a row that is no door, then its open doors.
    fn listed(&self) -> Vec<Value> {
        let mut rows = vec![json!({
            "ich": "ich:11111111-1111-4111-8111-111111111111",
            "url": "/e/ich:11111111-1111-4111-8111-111111111111",
            "owner_l2_name": "IO.api.ed33nqduod@worker1",
            "inbound_family": "user",
            "auth_mode": "bearer",
            "shared_door": null,
        })];
        for row in self.open.values() {
            let key = row["ich"].as_str().unwrap_or_default();
            rows.push(json!({
                "ich": key,
                "url": format!("/e/{key}"),
                "owner_l2_name": "",
                "inbound_family": row["inbound_family"],
                "auth_mode": "public",
                "shared_door": {
                    "channel": row["shared_door"]["channel"],
                    "headers": row["shared_door"]["headers"],
                },
            }));
        }
        rows
    }

    fn answer(&mut self, sent: &Message) -> Message {
        let msg = sent.meta.msg.clone().unwrap_or_default();
        self.asked.push((msg.clone(), dst_of(sent)));
        let key = sent.payload["key"].as_str().unwrap_or_default().to_string();
        let not_found = || json!({ "status": "error", "error_code": "KEY_NOT_FOUND", "message": "no such key" });
        match msg.as_str() {
            "INVENTORY_REQUEST" => reply_to(
                sent,
                "INVENTORY_RESPONSE",
                json!({ "status": "ok", "scope": "global", "nodes": self.nodes }),
            ),
            "CONFIG_GET" => {
                let node = sent.payload["node_name"].as_str().unwrap_or_default();
                match self.contracts.get(node) {
                    Some(contract) => reply_to(
                        sent,
                        "CONFIG_RESPONSE",
                        json!({
                            "ok": true,
                            "node_name": node,
                            "runtime_version": "0.1.240",
                            "contract": contract,
                        }),
                    ),
                    None => reply_to(
                        sent,
                        MSG_UNREACHABLE,
                        json!({ "reason": "no route", "original_dst": node }),
                    ),
                }
            }
            MSG_VAULT_GET => match self.vault.get(&key) {
                Some(entry) => reply_to(
                    sent,
                    MSG_VAULT_GET_RESPONSE,
                    json!({
                        "status": "ok",
                        "key": key,
                        "value": entry["value"],
                        "metadata": entry["metadata"],
                    }),
                ),
                None => reply_to(sent, MSG_VAULT_GET_RESPONSE, not_found()),
            },
            MSG_VAULT_GET_METADATA => match self.vault.get(&key) {
                Some(entry) => reply_to(
                    sent,
                    MSG_VAULT_GET_METADATA_RESPONSE,
                    json!({ "status": "ok", "key": key, "metadata": entry["metadata"] }),
                ),
                None => reply_to(sent, MSG_VAULT_GET_METADATA_RESPONSE, not_found()),
            },
            MSG_VAULT_PUT => {
                self.vault.insert(
                    key.clone(),
                    json!({ "value": sent.payload["value"], "metadata": sent.payload["metadata"] }),
                );
                reply_to(
                    sent,
                    MSG_VAULT_PUT_RESPONSE,
                    json!({ "status": "ok", "key": key, "version": 1, "changed": true }),
                )
            }
            MSG_VAULT_DELETE => match self.vault.remove(&key) {
                Some(_) => reply_to(
                    sent,
                    MSG_VAULT_DELETE_RESPONSE,
                    json!({ "status": "ok", "key": key }),
                ),
                None => reply_to(sent, MSG_VAULT_DELETE_RESPONSE, not_found()),
            },
            MSG_EDGE_OPEN_URL => {
                self.rows.push(sent.payload.clone());
                match self.edge_refuses {
                    Some(why) => reply_to(
                        sent,
                        MSG_EDGE_OPEN_URL_RESPONSE,
                        json!({ "status": "error", "error": why }),
                    ),
                    None => {
                        let channel = sent.payload["shared_door"]["channel"]
                            .as_str()
                            .unwrap_or_default();
                        self.open.insert(channel.to_string(), sent.payload.clone());
                        reply_to(sent, MSG_EDGE_OPEN_URL_RESPONSE, json!({ "status": "ok" }))
                    }
                }
            }
            MSG_EDGE_CLOSE_URL => {
                self.closes.push(sent.payload.clone());
                match self.edge_refuses {
                    Some(why) => reply_to(
                        sent,
                        MSG_EDGE_CLOSE_URL_RESPONSE,
                        json!({ "status": "error", "error": why }),
                    ),
                    None => {
                        self.open
                            .remove(sent.payload["channel"].as_str().unwrap_or_default());
                        reply_to(
                            sent,
                            MSG_EDGE_CLOSE_URL_RESPONSE,
                            json!({ "status": "ok", "channel": sent.payload["channel"], "closed": true }),
                        )
                    }
                }
            }
            MSG_EDGE_LIST_URLS => match self.edge_refuses {
                Some(why) => reply_to(
                    sent,
                    MSG_EDGE_LIST_URLS_RESPONSE,
                    json!({ "status": "error", "error": why }),
                ),
                None => {
                    let channels = self.listed();
                    let version = channels.len();
                    reply_to(
                        sent,
                        MSG_EDGE_LIST_URLS_RESPONSE,
                        json!({ "status": "ok", "channels": channels, "version": version }),
                    )
                }
            },
            other => panic!("a door's ask sent {other}"),
        }
    }
}

/// Runs `action` while `mesh` answers what it sends.
async fn against<T>(
    harness: &mut RouterDispatcherTestHarness,
    mesh: &mut Mesh,
    action: impl std::future::Future<Output = T>,
) -> T {
    tokio::pin!(action);
    loop {
        tokio::select! {
            done = &mut action => return done,
            sent = harness.next_outgoing_within(Duration::from_secs(30)) => {
                let sent = sent.expect("a request of the door's ask");
                let answer = mesh.answer(&sent);
                harness.inject(answer).await.unwrap();
            }
        }
    }
}

fn ask() -> Value {
    json!({ "channel": "wapp", "edge_node": EDGE })
}

/// The installation's public edge, as the tests' registry tells it.
fn public_edge() -> Result<String, String> {
    Ok(EDGE.to_string())
}

/// What a node of the channel asks: its channel, and no more.
fn node_ask() -> Value {
    json!({ "channel": "wapp" })
}

/// The operator names the channel and may name the edge; with none named, the door is the
/// installation's public edge's.
#[test]
fn the_operator_s_ask_names_a_channel_and_may_name_the_edge() {
    let read = |params: Value| Ask::from_params(EXTERNALIZE, &params, None, &public_edge);
    let asked = Ask {
        channel: "wapp".to_string(),
        edge_node: EDGE.to_string(),
        edge_hive: "ingress1".to_string(),
        node: None,
    };
    for named in [
        ask(),
        node_ask(),
        json!({ "channel": " wapp ", "edge_node": null }),
    ] {
        assert_eq!(read(named.clone()), Ok(asked.clone()), "{named}");
    }
    // Another edge than the public one, when the operator names it.
    assert_eq!(
        read(json!({ "channel": "wapp", "edge_node": "SY.edge@ingress2" })),
        Ok(Ask {
            edge_node: "SY.edge@ingress2".to_string(),
            edge_hive: "ingress2".to_string(),
            ..asked.clone()
        })
    );
    for refused in [
        json!("wapp"),
        json!({ "edge_node": EDGE }),
        json!({ "channel": "Wapp", "edge_node": EDGE }),
        json!({ "channel": "wapp.x", "edge_node": EDGE }),
        json!({ "channel": "wapp", "edge_node": "" }),
        json!({ "channel": "wapp", "edge_node": 5 }),
        json!({ "channel": "wapp", "edge_node": "SY.edge" }),
        json!({ "channel": "wapp", "edge_node": "IO.wapp.x@ingress1" }),
        json!({ "channel": "wapp", "edge_node": "SY.edge@Ingress1" }),
        json!({ "channel": "wapp", "edge_node": "SY.edge@in/gress" }),
        // What the old fan-out took: the door's data come from the contract.
        json!({ "channel": "wapp", "edge_node": EDGE, "ich": "wapp-webhook" }),
        json!({ "channel": "wapp", "edge_node": EDGE, "inbound_family": "user" }),
        json!({ "channel": "wapp", "edge_node": EDGE, "verify_token": "t" }),
    ] {
        let refusal = read(refused.clone()).expect_err("refused");
        assert_eq!(
            (refusal.http_status, refusal.code),
            (400, "INVALID_REQUEST"),
            "{refused}"
        );
    }
    // With no edge named, the public edge must be told, and be an edge.
    let no_edge = || Err::<String, String>("no connected ingress hive".to_string());
    let not_an_edge = || Ok::<String, String>("SY.edge@Ingress1".to_string());
    for public in [
        &no_edge as &dyn Fn() -> Result<String, String>,
        &not_an_edge,
    ] {
        let refusal =
            Ask::from_params(EXTERNALIZE, &node_ask(), None, public).expect_err("no public edge");
        assert_eq!(
            (refusal.http_status, refusal.code),
            (502, "EDGE_NOT_CONFIGURED")
        );
        // An edge the operator names is not asked of the installation.
        assert!(Ask::from_params(EXTERNALIZE, &ask(), None, public).is_ok());
    }
    assert!(names_a_channel(&ask()));
    assert!(names_a_channel(&node_ask()));
    assert!(!names_a_channel(
        &json!({ "ich": "ich:x", "edge_node": EDGE })
    ));
}

/// Over the mesh a node of the channel asks for its own channel's door, names the channel alone,
/// and closes none. No other caller asks for one.
#[test]
fn a_node_asks_for_its_own_channel_s_door_alone() {
    let read = |action: &str, params: Value, caller: &str| {
        Ask::from_params(action, &params, Some(caller), &public_edge)
    };
    assert_eq!(
        read(EXTERNALIZE, node_ask(), NODE),
        Ok(Ask {
            channel: "wapp".to_string(),
            edge_node: EDGE.to_string(),
            edge_hive: "ingress1".to_string(),
            node: Some(NODE.to_string()),
        })
    );
    // Another channel's node, a node that is no IO, Archi, SY.deploy: none asks for this door,
    // whatever else its ask names.
    for caller in [
        "IO.slack.ed33nqduod@worker1",
        "IO.wappx.ed33nqduod@worker1",
        "IO.wapp@worker1",
        "AI.wapp.ed33nqduod@worker1",
        "SY.architect@motherbee",
        "SY.deploy@motherbee",
    ] {
        for params in [node_ask(), ask()] {
            let refusal = read(EXTERNALIZE, params.clone(), caller).expect_err("another's door");
            assert_eq!(
                (refusal.http_status, refusal.code),
                (403, "UNAUTHORIZED"),
                "{caller} {params}"
            );
        }
    }
    // A caller that is no IO node is refused before its channel is read.
    let refusal = read(
        EXTERNALIZE,
        json!({ "channel": "Wapp" }),
        "SY.architect@motherbee",
    )
    .expect_err("no IO node");
    assert_eq!((refusal.http_status, refusal.code), (403, "UNAUTHORIZED"));
    // A node closes no door, its own channel's neither.
    for params in [node_ask(), ask()] {
        let refusal = read(UNEXTERNALIZE, params, NODE).expect_err("a node closes none");
        assert_eq!((refusal.http_status, refusal.code), (403, "UNAUTHORIZED"));
    }
    // Its ask names its channel and no more: the edge is not a node's to pick.
    for refused in [
        ask(),
        json!({ "channel": "wapp", "edge_node": null }),
        json!({ "channel": "wapp", "ich": "wapp-webhook" }),
        json!({ "channel": "Wapp" }),
        json!({ "channel": 5 }),
    ] {
        let refusal = read(EXTERNALIZE, refused.clone(), NODE).expect_err("refused");
        assert_eq!(
            (refusal.http_status, refusal.code),
            (400, "INVALID_REQUEST"),
            "{refused}"
        );
    }
}

/// A channel's running nodes are the ones named `IO.<channel>.*` the routers see active.
#[test]
fn the_running_nodes_of_a_channel_are_its_active_ones() {
    let inventory = json!({ "nodes": [
        running("IO.wapp.b@worker1"),
        running("IO.wapp.a@motherbee"),
        running("IO.wapp.a@motherbee"),
        running("IO.wappx.a@worker1"),
        running("IO.wapp@worker1"),
        running("IO.slack.a@worker1"),
        running("AI.wapp.a@worker1"),
        { "node_name": "IO.wapp.stale@worker1", "status": "stale" },
        { "node_name": "IO.wapp.nohive", "status": "active" },
        { "status": "active" },
    ]});
    assert_eq!(
        running_nodes_of(&inventory, "wapp"),
        vec!["IO.wapp.a@motherbee", "IO.wapp.b@worker1"]
    );
    assert!(running_nodes_of(&json!({}), "wapp").is_empty());
}

/// The admin API neither reads nor writes a door's two entries; their metadata and their delete
/// stay.
#[test]
fn the_admin_api_keeps_off_a_door_s_vault_entries() {
    for key in [KEY_ENTRY, TOKEN_ENTRY, " EDGE_DOOR_TOKEN:wapp:ingress1"] {
        for action in [
            "vault_put",
            "vault_get",
            "vault_assign",
            "vault_rotate",
            "vault_rollback",
        ] {
            let (status, body) = refuse_door_secret_access(action, &json!({ "key": key }))
                .unwrap_or_else(|| panic!("{action} {key}"));
            let body: Value = serde_json::from_str(&body).expect("JSON");
            assert_eq!(status, 403);
            assert_eq!(body["error_code"], json!("RESERVED_KEY"));
        }
        for action in ["vault_get_metadata", "vault_list", "vault_delete"] {
            assert!(
                refuse_door_secret_access(action, &json!({ "key": key })).is_none(),
                "{action} {key}"
            );
        }
    }
    for key in ["edge_tls", "edge_channel_secret:ich:x", "slack:auth:bot"] {
        assert!(refuse_door_secret_access("vault_get", &json!({ "key": key })).is_none());
    }
    assert!(refuse_door_secret_access("vault_get", &json!({})).is_none());
}

/// The door is built from the contract of a running node: its key and its token minted and kept
/// in the vault, the key SY.admin's and the token the edge's, the row opened on the edge, and the
/// token in the answer this once. Asked again, the same row and the same address, and no token.
#[tokio::test]
async fn a_door_is_built_from_a_running_node_and_asked_again_keeps_its_address() {
    let (ctx, mut harness) = mesh_test_admin("door-open");
    let mut mesh = Mesh::with(contract_with_a_token());
    let params = ask();

    let first = against(&mut harness, &mut mesh, open(&ctx, &ctx.rpc, &params, None)).await;
    assert_eq!(first.http_status, 200, "{}", first.envelope);
    assert_eq!(first.envelope["action"], json!("externalize"));
    let payload = &first.envelope["payload"];
    let url = payload["url"].as_str().expect("the url").to_string();
    let key = url.strip_prefix("/e/").expect("a path of the edge");
    assert!(key.starts_with("door-") && key.len() == "door-".len() + 64);
    let token = payload["token"].as_str().expect("the token").to_string();
    assert_eq!(token.len(), 64);
    assert_eq!(
        payload,
        &json!({
            "channel": "wapp",
            "edge_node": EDGE,
            "url": url,
            "public_url": null,
            "family": "wapp",
            "pattern": "IO.wapp.*@*",
            "headers": ["x-hub-signature-256"],
            "greeting": { "method": "GET", "in": "query" },
            "built_from": { "node": NODE, "runtime_version": "0.1.240" },
            "token": token,
            "token_kept": false,
        })
    );
    // The inventory was asked of the motherbee's orchestrator, the contract of the node, the edge
    // of itself.
    assert_eq!(
        mesh.asked[0],
        (
            "INVENTORY_REQUEST".to_string(),
            json!(format!("SY.orchestrator@{}", ctx.hive_id))
        )
    );
    assert_eq!(mesh.asked[1], ("CONFIG_GET".to_string(), json!(NODE)));
    assert_eq!(mesh.asked.last().expect("the open").1, json!(EDGE));
    // The key is SY.admin's entry and the token the edge's, both in the root tenant.
    assert_eq!(
        mesh.vault[KEY_ENTRY],
        json!({
            "value": { "secret": key },
            "metadata": {
                "tenant_id": DEFAULT_ROOT_TENANT_ID,
                "resource_type": "edge_door_key",
                "ilk": ctx.self_ilk_id,
                "description": "the key of the wapp channel's shared door on SY.edge@ingress1",
            },
        })
    );
    assert_eq!(
        mesh.vault[TOKEN_ENTRY],
        json!({
            "value": { "secret": token },
            "metadata": {
                "tenant_id": DEFAULT_ROOT_TENANT_ID,
                "resource_type": "bearer_token",
                "ilk": fluxbee_sdk::deterministic_system_ilk_id(EDGE),
                "description":
                    "the greeting token of the wapp channel's shared door on SY.edge@ingress1",
            },
        })
    );
    // The row holds the token's vault key, never the token.
    assert_eq!(
        mesh.rows,
        vec![json!({
            "ich": key,
            "owner_l2_name": "",
            "inbound_family": "wapp",
            "auth_mode": "public",
            "shared_door": {
                "channel": "wapp",
                "greeting": {
                    "method": "GET",
                    "in": "query",
                    "when": { "hub.mode": "subscribe" },
                    "give_back": "hub.challenge",
                    "token": "hub.verify_token",
                },
                "headers": ["x-hub-signature-256"],
                "token_ref": TOKEN_ENTRY,
            },
        })]
    );

    let again = against(&mut harness, &mut mesh, open(&ctx, &ctx.rpc, &params, None)).await;
    assert_eq!(again.http_status, 200, "{}", again.envelope);
    let payload = &again.envelope["payload"];
    assert_eq!(payload["url"], json!(url));
    assert_eq!(payload["token"], Value::Null);
    assert_eq!(payload["token_kept"], json!(true));
    assert_eq!(mesh.rows.len(), 2);
    assert_eq!(mesh.rows[0], mesh.rows[1]);
    assert_eq!(mesh.asked_of(MSG_VAULT_PUT), 2, "nothing written again");
    assert_eq!(mesh.vault[TOKEN_ENTRY]["value"]["secret"], json!(token));
}

/// A contract that names no token gets none: no entry, none in the row, and one an older contract
/// left is deleted. The first node that answers is the one the row is built from.
#[tokio::test]
async fn a_door_with_no_token_declared_keeps_none() {
    let (ctx, mut harness) = mesh_test_admin("door-no-token");
    let mut mesh = Mesh::with(contract_without_a_token());
    // A node of the channel that does not answer comes first by name.
    mesh.nodes.insert(0, running("IO.wapp.aaa@worker1"));
    mesh.vault.insert(
        TOKEN_ENTRY.to_string(),
        json!({ "value": { "secret": "old" }, "metadata": {} }),
    );

    let opened = against(&mut harness, &mut mesh, open(&ctx, &ctx.rpc, &ask(), None)).await;
    assert_eq!(opened.http_status, 200, "{}", opened.envelope);
    let payload = &opened.envelope["payload"];
    assert_eq!(payload["built_from"]["node"], json!(NODE));
    assert_eq!(payload["token"], Value::Null);
    assert_eq!(payload["token_kept"], json!(false));
    assert_eq!(
        payload["greeting"],
        json!({ "method": "POST", "in": "body" })
    );
    assert_eq!(mesh.asked_of("CONFIG_GET"), 2);
    assert!(!mesh.vault.contains_key(TOKEN_ENTRY));
    assert!(mesh.vault.contains_key(KEY_ENTRY));
    assert_eq!(mesh.rows[0]["shared_door"]["token_ref"], Value::Null);
    assert_eq!(
        mesh.rows[0]["shared_door"]["headers"],
        json!(["x-slack-signature", "x-slack-request-timestamp"])
    );
}

/// With no node of the channel running, or one that declares no door, nothing is minted and the
/// edge is not asked.
#[tokio::test]
async fn a_door_needs_a_running_node_that_declares_one() {
    let (ctx, mut harness) = mesh_test_admin("door-refused");
    let mut none_running = Mesh::with(contract_with_a_token());
    none_running.nodes = vec![
        running("IO.slack.ed33nqduod@worker1"),
        json!({ "node_name": NODE, "status": "stale" }),
    ];
    let mut no_door = Mesh::with(json!({
        "node_family": "IO",
        "channel": "wapp",
        "reach": { "kind": "connects", "family": "wapp" },
    }));
    let mut no_reach = Mesh::with(json!({
        "reach": { "kind": "called_in", "family": "wapp" },
    }));
    for (mesh, code) in [
        (&mut none_running, "NO_NODE_RUNNING"),
        (&mut no_door, "NO_DOOR_DECLARED"),
        (&mut no_reach, "NO_DOOR_DECLARED"),
    ] {
        let refused = against(&mut harness, mesh, open(&ctx, &ctx.rpc, &ask(), None)).await;
        assert_eq!(refused.http_status, 409, "{}", refused.envelope);
        assert_eq!(refused.envelope["error_code"], json!(code));
        assert_eq!(refused.envelope["payload"], Value::Null);
        assert!(mesh.vault.is_empty(), "{code}");
        assert!(mesh.rows.is_empty(), "{code}");
    }
    // Another channel's node asks for nothing here: refused before anything is sent.
    let mut mesh = Mesh::with(contract_with_a_token());
    let refused = against(
        &mut harness,
        &mut mesh,
        open(
            &ctx,
            &ctx.rpc,
            &node_ask(),
            Some("IO.slack.ed33nqduod@worker1"),
        ),
    )
    .await;
    assert_eq!(refused.http_status, 403);
    assert!(mesh.asked.is_empty());
}

/// An edge that does not open the door leaves no token nobody saw: it is deleted, so the next ask
/// mints one and shows it. The key stays, and the address with it.
#[tokio::test]
async fn a_token_minted_for_a_door_the_edge_refused_is_deleted() {
    let (ctx, mut harness) = mesh_test_admin("door-edge-refuses");
    let mut mesh = Mesh::with(contract_with_a_token());
    mesh.edge_refuses = Some("too many rows");

    let refused = against(&mut harness, &mut mesh, open(&ctx, &ctx.rpc, &ask(), None)).await;
    assert_eq!(refused.http_status, 502, "{}", refused.envelope);
    assert_eq!(refused.envelope["error_code"], json!("EDGE_REFUSED"));
    assert!(refused.envelope["error_detail"]
        .as_str()
        .is_some_and(|detail| detail.contains("too many rows")));
    assert!(!mesh.vault.contains_key(TOKEN_ENTRY));
    let key = mesh.vault[KEY_ENTRY]["value"]["secret"].clone();

    mesh.edge_refuses = None;
    let opened = against(&mut harness, &mut mesh, open(&ctx, &ctx.rpc, &ask(), None)).await;
    assert_eq!(opened.http_status, 200, "{}", opened.envelope);
    assert!(opened.envelope["payload"]["token"].is_string());
    assert_eq!(mesh.rows[0]["ich"], key);
    assert_eq!(mesh.rows[1]["ich"], key);
}

/// Closing a door closes it on the edge by its channel and deletes its key and its token. An edge
/// that does not close it keeps both.
#[tokio::test]
async fn closing_a_door_deletes_its_key_and_its_token() {
    let (ctx, mut harness) = mesh_test_admin("door-close");
    let mut mesh = Mesh::with(contract_with_a_token());
    let opened = against(&mut harness, &mut mesh, open(&ctx, &ctx.rpc, &ask(), None)).await;
    assert_eq!(opened.http_status, 200, "{}", opened.envelope);

    mesh.edge_refuses = Some("busy");
    let refused = against(&mut harness, &mut mesh, close(&ctx, &ctx.rpc, &ask(), None)).await;
    assert_eq!(refused.http_status, 502, "{}", refused.envelope);
    assert_eq!(refused.envelope["action"], json!("unexternalize"));
    assert_eq!(mesh.vault.len(), 2);

    mesh.edge_refuses = None;
    let closed = against(&mut harness, &mut mesh, close(&ctx, &ctx.rpc, &ask(), None)).await;
    assert_eq!(closed.http_status, 200, "{}", closed.envelope);
    assert_eq!(
        closed.envelope["payload"],
        json!({
            "channel": "wapp",
            "edge_node": EDGE,
            "closed": true,
            "key_deleted": true,
            "token_deleted": true,
        })
    );
    assert_eq!(mesh.closes, vec![json!({ "channel": "wapp" }); 2]);
    assert!(mesh.vault.is_empty());

    // Closed again: the edge has none, and nothing is left to delete.
    let again = against(&mut harness, &mut mesh, close(&ctx, &ctx.rpc, &ask(), None)).await;
    assert_eq!(again.http_status, 200, "{}", again.envelope);
    assert_eq!(again.envelope["payload"]["key_deleted"], json!(false));
    assert_eq!(again.envelope["payload"]["token_deleted"], json!(false));
    // A node closes no door.
    for params in [ask(), node_ask()] {
        let refused = close(&ctx, &ctx.rpc, &params, Some(NODE)).await;
        assert_eq!(refused.http_status, 403);
    }
}

/// The address the operator gives the provider is the public base and the door's path.
#[test]
fn the_answer_gives_the_whole_address_when_the_hive_has_a_public_name() {
    let asked = Ask::from_params(EXTERNALIZE, &ask(), None, &public_edge).expect("ask");
    let (family, door) =
        shared_door::declared_in(&contract_with_a_token()).expect("a door declared");
    let declared = Declared {
        node: NODE.to_string(),
        runtime_version: None,
        family,
        door,
    };
    let answer = open_answer(
        &asked,
        "door-abc",
        &declared,
        &Token::Kept,
        Some("https://hive.example.com"),
    );
    assert_eq!(
        answer["public_url"],
        json!("https://hive.example.com/e/door-abc")
    );
    assert_eq!(answer["token"], Value::Null);
    assert_eq!(answer["token_kept"], json!(true));
    assert_eq!(answer["built_from"]["runtime_version"], Value::Null);
    let row = door_row(&asked, "door-abc", &declared, &Token::Kept);
    assert_eq!(row["shared_door"]["token_ref"], json!(TOKEN_ENTRY));
    let row = door_row(&asked, "door-abc", &declared, &Token::None);
    assert_eq!(row["shared_door"]["token_ref"], Value::Null);
}

/// A node's ask opens its own channel's door on the installation's public edge, from the contract
/// that node declares: one read, of it alone, and no inventory. It learns that the door is open,
/// and nothing of its address. The next asks, another node's and the operator's, build the same
/// row and keep the address.
#[tokio::test]
async fn a_node_s_ask_opens_its_channel_s_door_from_its_own_contract() {
    let (ctx, mut harness) = mesh_test_admin("door-node-ask");
    let mut mesh = Mesh::with(contract_without_a_token());
    // Another node of the channel is running and comes first by name: it is not asked.
    mesh.nodes.insert(0, running(OTHER_NODE));

    let opened = against(
        &mut harness,
        &mut mesh,
        open(&ctx, &ctx.rpc, &node_ask(), Some(NODE)),
    )
    .await;
    assert_eq!(opened.http_status, 200, "{}", opened.envelope);
    assert_eq!(opened.envelope["action"], json!("externalize"));
    assert_eq!(
        opened.envelope["payload"],
        json!({ "channel": "wapp", "open": true })
    );
    assert_eq!(mesh.asked[0], ("CONFIG_GET".to_string(), json!(NODE)));
    assert_eq!(mesh.asked_of("CONFIG_GET"), 1);
    assert_eq!(mesh.asked_of("INVENTORY_REQUEST"), 0);
    assert_eq!(mesh.asked.last().expect("the open").1, json!(EDGE));
    assert_eq!(mesh.rows.len(), 1);
    assert_eq!(mesh.rows[0]["shared_door"]["channel"], json!("wapp"));
    assert_eq!(mesh.rows[0]["shared_door"]["token_ref"], Value::Null);
    let key = mesh.rows[0]["ich"].as_str().expect("the key").to_string();
    assert_eq!(mesh.vault[KEY_ENTRY]["value"]["secret"], json!(key));
    assert!(!mesh.vault.contains_key(TOKEN_ENTRY));

    // The other node asks: its own contract is read, the row is the same.
    mesh.contracts
        .insert(OTHER_NODE.to_string(), contract_without_a_token());
    let again = against(
        &mut harness,
        &mut mesh,
        open(&ctx, &ctx.rpc, &node_ask(), Some(OTHER_NODE)),
    )
    .await;
    assert_eq!(again.http_status, 200, "{}", again.envelope);
    assert_eq!(
        again.envelope["payload"],
        json!({ "channel": "wapp", "open": true })
    );
    assert_eq!(mesh.rows.len(), 2);
    assert_eq!(mesh.rows[0], mesh.rows[1]);
    assert_eq!(mesh.asked_of(MSG_VAULT_PUT), 1, "the key is written once");

    // The operator's ask with no edge named is the public edge's, and gets the address.
    let by_operator = against(
        &mut harness,
        &mut mesh,
        open(&ctx, &ctx.rpc, &node_ask(), None),
    )
    .await;
    assert_eq!(by_operator.http_status, 200, "{}", by_operator.envelope);
    let payload = &by_operator.envelope["payload"];
    assert_eq!(payload["edge_node"], json!(EDGE));
    assert_eq!(payload["url"], json!(format!("/e/{key}")));
    assert_eq!(payload["built_from"]["node"], json!(OTHER_NODE));
    assert_eq!(mesh.rows[2], mesh.rows[0]);
}

/// A node that asks and does not answer the read of its contract, or declares no door, gets no
/// door: nothing is minted and the edge is not asked.
#[tokio::test]
async fn a_node_s_ask_needs_its_own_contract_to_declare_a_door() {
    let (ctx, mut harness) = mesh_test_admin("door-node-refused");
    let mut silent = Mesh::with(contract_without_a_token());
    silent.contracts.clear();
    let mut no_door = Mesh::with(json!({
        "node_family": "IO",
        "channel": "wapp",
        "reach": { "kind": "connects", "family": "wapp" },
    }));
    for (mesh, status, code) in [
        (&mut silent, 504, "NO_NODE_ANSWERED"),
        (&mut no_door, 409, "NO_DOOR_DECLARED"),
    ] {
        let refused = against(
            &mut harness,
            mesh,
            open(&ctx, &ctx.rpc, &node_ask(), Some(NODE)),
        )
        .await;
        assert_eq!(refused.http_status, status, "{}", refused.envelope);
        assert_eq!(refused.envelope["error_code"], json!(code));
        assert_eq!(refused.envelope["payload"], Value::Null);
        assert_eq!(mesh.asked_in_order(), vec!["CONFIG_GET"], "{code}");
        assert!(mesh.vault.is_empty(), "{code}");
        assert!(mesh.rows.is_empty(), "{code}");
    }
}

/// A door that greets with a token: a node's ask mints none, since nobody would see it, and is
/// refused with nothing written until the operator has opened the door once. From then on the
/// node's ask opens it and the token stays.
#[tokio::test]
async fn a_node_s_ask_mints_no_greeting_token() {
    let (ctx, mut harness) = mesh_test_admin("door-node-token");
    let mut mesh = Mesh::with(contract_with_a_token());

    let waits = against(
        &mut harness,
        &mut mesh,
        open(&ctx, &ctx.rpc, &node_ask(), Some(NODE)),
    )
    .await;
    assert_eq!(waits.http_status, 409, "{}", waits.envelope);
    assert_eq!(waits.envelope["error_code"], json!("DOOR_TOKEN_NOT_SET"));
    assert!(waits.envelope["error_detail"]
        .as_str()
        .is_some_and(|detail| detail.contains("the operator opens the door once")));
    assert_eq!(
        mesh.asked_in_order(),
        vec!["CONFIG_GET", MSG_VAULT_GET_METADATA]
    );
    assert!(mesh.vault.is_empty());
    assert!(mesh.rows.is_empty());

    let by_operator = against(
        &mut harness,
        &mut mesh,
        open(&ctx, &ctx.rpc, &node_ask(), None),
    )
    .await;
    assert_eq!(by_operator.http_status, 200, "{}", by_operator.envelope);
    let token = by_operator.envelope["payload"]["token"]
        .as_str()
        .expect("the token, shown to the operator")
        .to_string();

    let opened = against(
        &mut harness,
        &mut mesh,
        open(&ctx, &ctx.rpc, &node_ask(), Some(NODE)),
    )
    .await;
    assert_eq!(opened.http_status, 200, "{}", opened.envelope);
    assert_eq!(
        opened.envelope["payload"],
        json!({ "channel": "wapp", "open": true })
    );
    assert_eq!(mesh.rows.len(), 2);
    assert_eq!(mesh.rows[0], mesh.rows[1]);
    assert_eq!(mesh.rows[1]["shared_door"]["token_ref"], json!(TOKEN_ENTRY));
    assert_eq!(mesh.asked_of(MSG_VAULT_PUT), 2, "nothing written again");
    assert_eq!(mesh.vault[TOKEN_ENTRY]["value"]["secret"], json!(token));
}

/// Two nodes of a channel that ask at once are served one after the other: the second's first
/// request comes after the first's door is open, and both build the same row.
#[tokio::test]
async fn asks_for_a_door_are_served_one_at_a_time() {
    let (ctx, mut harness) = mesh_test_admin("door-one-at-a-time");
    let mut mesh = Mesh::with(contract_without_a_token());
    mesh.contracts
        .insert(OTHER_NODE.to_string(), contract_without_a_token());
    let params = node_ask();

    let (first, second) = against(&mut harness, &mut mesh, async {
        tokio::join!(
            open(&ctx, &ctx.rpc, &params, Some(NODE)),
            open(&ctx, &ctx.rpc, &params, Some(OTHER_NODE)),
        )
    })
    .await;
    assert_eq!(first.http_status, 200, "{}", first.envelope);
    assert_eq!(second.http_status, 200, "{}", second.envelope);
    assert_eq!(
        mesh.asked_in_order(),
        vec![
            // The first, whole: its contract, no token to keep, the key minted, the open.
            "CONFIG_GET",
            MSG_VAULT_DELETE,
            MSG_VAULT_GET,
            MSG_VAULT_PUT,
            MSG_EDGE_OPEN_URL,
            // Then the second: the key is there.
            "CONFIG_GET",
            MSG_VAULT_DELETE,
            MSG_VAULT_GET,
            MSG_EDGE_OPEN_URL,
        ]
    );
    assert_eq!(mesh.asked[0].1, json!(NODE));
    assert_eq!(mesh.asked[5].1, json!(OTHER_NODE));
    assert_eq!(mesh.rows.len(), 2);
    assert_eq!(mesh.rows[0], mesh.rows[1]);
}

/// The read says whether the public edge has the channel's door open, and its address: asked of
/// the edge's list alone, of no vault entry and of no node.
#[tokio::test]
async fn the_read_says_whether_a_channel_s_door_is_open_and_its_address() {
    let (mut ctx, mut harness) = mesh_test_admin("door-read");
    ctx.public_base_url = Some("https://hive.example.com".to_string());
    let mut mesh = Mesh::with(contract_without_a_token());
    let params = node_ask();
    let not_open = json!({
        "channel": "wapp",
        "edge_node": EDGE,
        "open": false,
        "url": null,
        "public_url": null,
    });

    let before = against(&mut harness, &mut mesh, read(&ctx, &ctx.rpc, &params)).await;
    assert_eq!(before.http_status, 200, "{}", before.envelope);
    assert_eq!(before.envelope["action"], json!("get_channel_door"));
    assert_eq!(before.envelope["payload"], not_open);
    assert_eq!(
        mesh.asked,
        vec![(MSG_EDGE_LIST_URLS.to_string(), json!(EDGE))]
    );

    let opened = against(
        &mut harness,
        &mut mesh,
        open(&ctx, &ctx.rpc, &params, Some(NODE)),
    )
    .await;
    assert_eq!(opened.http_status, 200, "{}", opened.envelope);
    let key = mesh.rows[0]["ich"].as_str().expect("the key").to_string();
    let asked_before = mesh.asked.len();
    let open_now = against(&mut harness, &mut mesh, read(&ctx, &ctx.rpc, &params)).await;
    assert_eq!(open_now.http_status, 200, "{}", open_now.envelope);
    assert_eq!(
        open_now.envelope["payload"],
        json!({
            "channel": "wapp",
            "edge_node": EDGE,
            "open": true,
            "url": format!("/e/{key}"),
            "public_url": format!("https://hive.example.com/e/{key}"),
        })
    );
    assert_eq!(mesh.asked.len(), asked_before + 1, "the edge's list alone");
    // Another channel's door is not this one.
    let other = against(
        &mut harness,
        &mut mesh,
        read(&ctx, &ctx.rpc, &json!({ "channel": "slack" })),
    )
    .await;
    assert_eq!(other.envelope["payload"]["open"], json!(false));
    assert_eq!(other.envelope["payload"]["url"], Value::Null);

    // An edge that does not list says so, and the read says nothing of the door.
    mesh.edge_refuses = Some("busy");
    let refused = against(&mut harness, &mut mesh, read(&ctx, &ctx.rpc, &params)).await;
    assert_eq!(refused.http_status, 502, "{}", refused.envelope);
    assert_eq!(refused.envelope["error_code"], json!("EDGE_REFUSED"));
    assert_eq!(refused.envelope["payload"], Value::Null);
    mesh.edge_refuses = None;

    // Closed by the operator, it reads as not open.
    let closed = against(
        &mut harness,
        &mut mesh,
        close(&ctx, &ctx.rpc, &params, None),
    )
    .await;
    assert_eq!(closed.http_status, 200, "{}", closed.envelope);
    let after = against(&mut harness, &mut mesh, read(&ctx, &ctx.rpc, &params)).await;
    assert_eq!(after.envelope["payload"], not_open);

    // It takes a channel's name and no more, and asks nobody when it is refused.
    let asked_before = mesh.asked.len();
    for refused in [
        json!("wapp"),
        json!({}),
        json!({ "channel": "Wapp" }),
        json!({ "channel": "wapp", "edge_node": EDGE }),
    ] {
        let refusal = read(&ctx, &ctx.rpc, &refused).await;
        assert_eq!(refusal.http_status, 400, "{refused}");
        assert_eq!(refusal.envelope["error_code"], json!("INVALID_REQUEST"));
    }
    // With no public edge to tell, it says so.
    ctx.public_edge_node = Some("ingress1".to_string());
    let no_edge = read(&ctx, &ctx.rpc, &params).await;
    assert_eq!(no_edge.http_status, 502, "{}", no_edge.envelope);
    assert_eq!(no_edge.envelope["error_code"], json!("EDGE_NOT_CONFIGURED"));
    assert_eq!(mesh.asked.len(), asked_before);
}
