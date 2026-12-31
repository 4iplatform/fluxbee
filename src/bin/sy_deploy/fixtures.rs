//! The packages SY.deploy's tests deploy: the plain ED and the email connection as the .deb ships
//! them (plain-ed 7, born with its system mailbox and the IO that reads it; email-imap 2,
//! io.email.imap's mailbox, a customer's own),
//! and a capability with a WF at its door, an agent and a connector (of one ED, and of every ED of
//! its tenant; and its version 2, which brings particular responsibilities).

use serde_json::{json, Value};

use json_router::solution_package::{parse_package_value, ParsedPackage};

/// The plain ED, as the .deb ships it (docs/digital-executive-v1.md §61).
pub const PLAIN_ED: &str = include_str!("../../../packaging/solutions/plain-ed/7.json");
/// The email connection, as the .deb ships it (docs/io/io-email-imap-v1.md §3).
pub const EMAIL_IMAP: &str = include_str!("../../../packaging/solutions/email-imap/2.json");

pub fn plain_ed_value() -> Value {
    serde_json::from_str(PLAIN_ED).expect("plain-ed is JSON")
}

pub fn plain_ed() -> ParsedPackage {
    parse_package_value(&plain_ed_value()).expect("plain-ed parses")
}

pub fn email_imap_value() -> Value {
    serde_json::from_str(EMAIL_IMAP).expect("email-imap is JSON")
}

pub fn email_imap() -> ParsedPackage {
    parse_package_value(&email_imap_value()).expect("email-imap parses")
}

/// The Slack connection, as the .deb ships it (docs/io/io-slack-v1.md): a channel whose order
/// carries no address, its IO learning its workspace and its account once logged in.
pub const CHAT_SLACK: &str = include_str!("../../../packaging/solutions/chat-slack/2.json");

pub fn chat_slack_value() -> Value {
    serde_json::from_str(CHAT_SLACK).expect("chat-slack is JSON")
}

/// plain-ed's blanks: its names, its system mailbox's name (the part of `email` before the `@`;
/// the fake's mail server is `lab.test`'s, so `laura@lab.test` is born `laura@lab.test`), and its
/// personality.
pub fn ed_blanks(email: &str) -> Value {
    let name = email.split('@').next().unwrap_or_default();
    json!({
        "display_name": "Laura Gómez",
        "company_name": "Acme",
        "mailbox_name": name,
        "personality": {
            "timezone": "America/Argentina/Buenos_Aires",
            "country_code": "AR",
            "primary_language": "es"
        }
    })
}

/// The mail server of the EDs' system mailboxes, as SY.admin's `ed_mailbox_status` names it: the
/// lab's, its certificate pinned.
pub fn mail_server() -> Value {
    json!({
        "imap_host": "mail.lab.test",
        "imap_port": 993,
        "imap_security": "tls",
        "smtp_host": "mail.lab.test",
        "smtp_port": 465,
        "tls_fingerprint": "2e83aa0ce66dc5107f1c26fdb0bfda4413b238ea42a252d8c797c2f60efe4af0"
    })
}

/// The domain of the EDs' system mailboxes on the fake's mail server.
pub const MAIL_DOMAIN: &str = "lab.test";

/// email-imap's blanks: the mailbox on the lab's server, its certificate pinned, its password in
/// the tenant's key `acme-laura-imap`.
pub fn mailbox_blanks(address: &str) -> Value {
    json!({
        "address": address,
        "imap_host": "mail.lab.test",
        "imap_port": 993,
        "imap_security": "tls",
        "smtp_host": "mail.lab.test",
        "smtp_port": 465,
        "tls_fingerprint": "2e83aa0ce66dc5107f1c26fdb0bfda4413b238ea42a252d8c797c2f60efe4af0",
        "credential_key": "acme-laura-imap"
    })
}

/// The billing capability, as JSON.
const BILLING: &str = r#"{
  "schema": 1,
  "id": "billing",
  "version": "1",
  "kind": "capability",
  "origin": "catalog",
  "offered_to": {
    "tenants": "all",
    "eds": "all"
  },
  "title": "Billing",
  "description": "Invoices: the state of an invoice, by its number.",
  "blanks": [
    {
      "name": "crm_key",
      "type": "vault_key",
      "resource_type": "api_key",
      "description": "The CRM's key, by its name in the tenant's vault."
    }
  ],
  "nodes": [
    {
      "role": "billing",
      "kind": "AI",
      "middle": "billing",
      "runtime": "ai.generic",
      "work_role": "agent",
      "provider": "anthropic",
      "config": {
        "behavior": {
          "kind": "ai_chat",
          "model": "claude-sonnet-5-5"
        },
        "crm": {
          "$ref": "nodes.crm.node_name"
        }
      },
      "definition": {
        "role": {
          "asset_type": "role",
          "name": "Billing",
          "description": "You read the state of invoices in the CRM and answer with it."
        }
      }
    },
    {
      "role": "crm",
      "kind": "IO",
      "middle": "crm",
      "runtime": "io.crm",
      "work_role": "connector",
      "config": {
        "auth": {
          "type": "vault_ref",
          "resource_type": "api_key",
          "key": {
            "$blank": "crm_key"
          }
        },
        "dst_node": {
          "$ref": "nodes.billing.node_name"
        }
      }
    },
    {
      "role": "door",
      "kind": "WF",
      "middle": "billing",
      "work_role": "capability",
      "definition": {
        "wf_schema_version": "1",
        "workflow_type": "capability.billing",
        "description": "Invoices: the state of an invoice, by its number.",
        "start_from": [
          {
            "$ref": "grouping.conscious"
          }
        ],
        "request_actions": [
          {
            "name": "invoice_state",
            "description": "The state of an invoice, by its number."
          }
        ],
        "input_schema": {
          "type": "object",
          "required": [
            "number"
          ],
          "properties": {
            "number": {
              "type": "string",
              "minLength": 1
            }
          }
        },
        "initial_state": "reading",
        "terminal_states": [
          "answered"
        ],
        "states": [
          {
            "name": "reading",
            "entry_actions": [
              {
                "type": "send_message",
                "target": {
                  "$ref": "nodes.billing.node_name"
                },
                "meta": {
                  "msg": "INVOICE_STATE"
                },
                "payload": {
                  "type": "text",
                  "content": "Read this invoice's state in the CRM."
                },
                "vars": {
                  "number": {
                    "$ref": "input.number"
                  }
                }
              }
            ],
            "transitions": [
              {
                "event_match": {
                  "src": {
                    "$ref": "nodes.billing.node_name"
                  }
                },
                "guard": "true",
                "target_state": "answered",
                "actions": [
                  {
                    "type": "reply",
                    "status": "done",
                    "result": {
                      "state": {
                        "$ref": "event.context.evaluation.params.state",
                        "default": ""
                      }
                    }
                  }
                ]
              }
            ]
          },
          {
            "name": "answered"
          }
        ]
      }
    }
  ],
  "vault": [
    {
      "key": {
        "$blank": "crm_key"
      },
      "resource_type": "api_key",
      "to": "crm"
    }
  ]
}"#;

/// A capability of one ED: its agent reads invoices in a CRM through its connector, and a WF at
/// its door, started by the ED's conscious, asks the agent and replies.
pub fn billing_value() -> Value {
    serde_json::from_str(BILLING).expect("the billing fixture is JSON")
}

pub fn billing() -> ParsedPackage {
    parse_package_value(&billing_value()).expect("billing parses")
}

pub fn billing_blanks() -> Value {
    json!({"crm_key": "acme-crm"})
}

/// billing's version 2, the same nodes with two particular responsibilities
/// (docs/digital-executive-v1-layer-3.md §14, step 4): one whose limits are a text, one whose
/// limits a blank of type value gives at deploy.
pub fn billing_responsible_value() -> Value {
    let mut value = billing_value();
    value["version"] = json!("2");
    value["blanks"].as_array_mut().expect("blanks").push(json!({
        "name": "discount_limits",
        "type": "value",
        "description": "How far a discount goes before the ED's boss approves it."
    }));
    value["responsibilities"] = json!([
        {
            "id": "invoices",
            "text": "The state of the ED's invoices, by their number.",
            "limits": "Never another company's invoice."
        },
        {
            "id": "discounts",
            "text": "A discount on an overdue invoice.",
            "limits": {"$blank": "discount_limits"}
        }
    ]);
    value
}

pub fn billing_responsible() -> ParsedPackage {
    parse_package_value(&billing_responsible_value()).expect("billing 2 parses")
}

/// The billing capability for every ED of its tenant: its door starts from the consciouses.
pub fn every_ed_value() -> Value {
    let mut value = billing_value();
    value["id"] = json!("billing-all");
    value["nodes"][2]["definition"]["start_from"] = json!([{"consciouses": "tenant"}]);
    value
}

pub fn every_ed() -> ParsedPackage {
    parse_package_value(&every_ed_value()).expect("billing-all parses")
}
