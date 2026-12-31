//! A channel's shared door in SY.admin (docs/edge-ingress-spec-v6.md §18.4) against a scripted
//! mesh: the orchestrator's inventory, a node's contract, SY.vault and the edge.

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
    /// The edge's answer to an open; with none, it opens.
    edge_refuses: Option<&'static str>,
    /// The rows the edge was asked to open.
    rows: Vec<Value>,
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
            closes: Vec::new(),
            asked: Vec::new(),
        }
    }

    fn asked_of(&self, msg: &str) -> usize {
        self.asked.iter().filter(|(asked, _)| asked == msg).count()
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
                    None => reply_to(sent, MSG_EDGE_OPEN_URL_RESPONSE, json!({ "status": "ok" })),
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
                    None => reply_to(
                        sent,
                        MSG_EDGE_CLOSE_URL_RESPONSE,
                        json!({ "status": "ok", "channel": sent.payload["channel"], "closed": true }),
                    ),
                }
            }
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

/// The operator alone asks, and names the channel and the edge, no more.
#[test]
fn an_ask_names_a_channel_and_an_edge_and_no_more() {
    let read = |params: Value, caller: Option<&str>| Ask::from_params(EXTERNALIZE, &params, caller);
    assert_eq!(
        read(ask(), None),
        Ok(Ask {
            channel: "wapp".to_string(),
            edge_node: EDGE.to_string(),
            edge_hive: "ingress1".to_string(),
        })
    );
    let ask_of_a_node = read(ask(), Some(NODE)).expect_err("a node asks");
    assert_eq!(
        (ask_of_a_node.http_status, ask_of_a_node.code),
        (403, "UNAUTHORIZED")
    );
    for refused in [
        json!("wapp"),
        json!({ "edge_node": EDGE }),
        json!({ "channel": "wapp" }),
        json!({ "channel": "Wapp", "edge_node": EDGE }),
        json!({ "channel": "wapp.x", "edge_node": EDGE }),
        json!({ "channel": "wapp", "edge_node": "SY.edge" }),
        json!({ "channel": "wapp", "edge_node": "IO.wapp.x@ingress1" }),
        json!({ "channel": "wapp", "edge_node": "SY.edge@Ingress1" }),
        json!({ "channel": "wapp", "edge_node": "SY.edge@in/gress" }),
        // What the old fan-out took: the door's data come from the contract.
        json!({ "channel": "wapp", "edge_node": EDGE, "ich": "wapp-webhook" }),
        json!({ "channel": "wapp", "edge_node": EDGE, "inbound_family": "user" }),
        json!({ "channel": "wapp", "edge_node": EDGE, "verify_token": "t" }),
    ] {
        let refusal = read(refused.clone(), None).expect_err("refused");
        assert_eq!(
            (refusal.http_status, refusal.code),
            (400, "INVALID_REQUEST"),
            "{refused}"
        );
    }
    assert!(names_a_channel(&ask()));
    assert!(!names_a_channel(
        &json!({ "ich": "ich:x", "edge_node": EDGE })
    ));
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
    // A node asks for nothing: refused before anything is sent.
    let mut mesh = Mesh::with(contract_with_a_token());
    let refused = against(
        &mut harness,
        &mut mesh,
        open(&ctx, &ctx.rpc, &ask(), Some(NODE)),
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
    let refused = close(&ctx, &ctx.rpc, &ask(), Some(NODE)).await;
    assert_eq!(refused.http_status, 403);
}

/// The address the operator gives the provider is the public base and the door's path.
#[test]
fn the_answer_gives_the_whole_address_when_the_hive_has_a_public_name() {
    let asked = Ask::from_params(EXTERNALIZE, &ask(), None).expect("ask");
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
