//! The packages SY.deploy's tests deploy: the plain ED as the .deb ships it (version 3, born with
//! its email and no connector), its versions before it, which founded an ED with no email
//! (version 1 with its own WhatsApp channel, version 2 with none: SY.deploy reads the copies it
//! kept of them), plain-ed 1's copy as SY.deploy kept it before stage 3, two connections
//! (email-imap, whatsapp), and a capability with a WF at its door, an agent and a connector (of
//! one ED, and of every ED of its tenant).

use serde_json::{json, Value};

use json_router::solution_package::{parse_package_value, ParsedPackage, Reading};

/// The plain ED, as the .deb ships it (docs/digital-executive-v1.md §61).
pub const PLAIN_ED_3: &str = include_str!("../../../packaging/solutions/plain-ed/3.json");
/// The plain ED's versions 1 and 2, and two connections (stage 4 §6), which the .deb no longer
/// ships.
pub const PLAIN_ED: &str = include_str!("../../fixtures/packages/plain-ed-1.json");
pub const PLAIN_ED_2: &str = include_str!("../../fixtures/packages/plain-ed-2.json");
pub const EMAIL_IMAP: &str = include_str!("../../fixtures/packages/email-imap-1.json");
pub const WHATSAPP: &str = include_str!("../../fixtures/packages/whatsapp-1.json");

pub fn plain_ed_3_value() -> Value {
    serde_json::from_str(PLAIN_ED_3).expect("plain-ed 3 is JSON")
}

pub fn plain_ed_3() -> ParsedPackage {
    parse_package_value(&plain_ed_3_value(), Reading::Publish).expect("plain-ed 3 parses")
}

pub fn plain_ed_value() -> Value {
    serde_json::from_str(PLAIN_ED).expect("plain-ed 1 is JSON")
}

/// plain-ed 1, as SY.deploy reads the copy it kept: its person has no email, so it is no
/// publish any more.
pub fn plain_ed() -> ParsedPackage {
    parse_package_value(&plain_ed_value(), Reading::KeptCopy).expect("plain-ed 1's copy reads")
}

pub fn plain_ed_2_value() -> Value {
    serde_json::from_str(PLAIN_ED_2).expect("plain-ed 2 is JSON")
}

pub fn email_imap_value() -> Value {
    serde_json::from_str(EMAIL_IMAP).expect("email-imap is JSON")
}

pub fn email_imap() -> ParsedPackage {
    parse_package_value(&email_imap_value(), Reading::Publish).expect("email-imap parses")
}

pub fn whatsapp_value() -> Value {
    serde_json::from_str(WHATSAPP).expect("whatsapp is JSON")
}

/// A second email connection, of another package and IO name part (`IO.mail.`): an ED holds one
/// email connection, and one added after its removal carries the ED's email.
pub fn email_other_value() -> Value {
    let mut value = email_imap_value();
    value["id"] = json!("email-other");
    value["nodes"][0]["middle"] = json!("mail");
    value
}

/// plain-ed 3's blanks: its names, the ED's email, and its personality.
pub fn ed_blanks(email: &str) -> Value {
    json!({
        "display_name": "Laura Gómez",
        "company_name": "Acme",
        "email": email,
        "personality": {
            "timezone": "America/Argentina/Buenos_Aires",
            "country_code": "AR",
            "primary_language": "es"
        }
    })
}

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

/// whatsapp's blanks: plain-ed 1's number.
pub fn whatsapp_blanks(phone_number_id: &str) -> Value {
    json!({
        "whatsapp": {
            "phone_number_id": phone_number_id,
            "waba_id": "998877",
            "credential_key": "acme-laura-wapp"
        }
    })
}

/// The plain ED's copy as SY.deploy kept it before stage 3, on 8.x's disk: kind `ed`, no offer.
pub fn plain_ed_kept_before_stage_3() -> Value {
    let mut value = plain_ed_value();
    value["kind"] = json!("ed");
    let fields = value.as_object_mut().expect("an object");
    fields.remove("origin");
    fields.remove("offered_to");
    value
}

pub fn plain_blanks() -> Value {
    json!({
        "display_name": "Laura Gómez",
        "company_name": "Acme",
        "personality": {
            "timezone": "America/Argentina/Buenos_Aires",
            "country_code": "AR",
            "primary_language": "es",
            "additional_languages": ["en"],
            "description": "Warm and direct.",
            "biographical": {"born": "Rosario"},
            "narrative": {"voice": "calm"}
        },
        "whatsapp": {
            "phone_number_id": "1234567890",
            "waba_id": "998877",
            "credential_key": "acme-laura-wapp"
        }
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
      "runtime": "io.api",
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
    parse_package_value(&billing_value(), Reading::Publish).expect("billing parses")
}

pub fn billing_blanks() -> Value {
    json!({"crm_key": "acme-crm"})
}

/// The billing capability for every ED of its tenant: its door starts from the consciouses.
pub fn every_ed_value() -> Value {
    let mut value = billing_value();
    value["id"] = json!("billing-all");
    value["nodes"][2]["definition"]["start_from"] = json!([{"consciouses": "tenant"}]);
    value
}

pub fn every_ed() -> ParsedPackage {
    parse_package_value(&every_ed_value(), Reading::Publish).expect("billing-all parses")
}
