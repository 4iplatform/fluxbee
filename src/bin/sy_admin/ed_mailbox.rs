//! The EDs' system mailboxes, SY.admin's side (docs/ed-system-mailbox-v1.md §2, §3): every ED is
//! born with a mailbox on Fluxbee's mail server, which the service on that server
//! (`fb-ed-mailbox`) makes and deletes at SY.admin's word. For now SY.admin does each of these on
//! the inside; a node that keeps the server comes later (§1.2).
//!
//! - **Its configuration**: hive.yaml's `ed_mailbox` section, read at each call (a change of it is
//!   an update's, docs/hive-config-update-v1.md): the service's URL, the domain of the mailboxes,
//!   and the server's IMAP and SMTP data the ED's mailbox IO connects with.
//! - **Its key to the service**: its own, in the root tenant's vault ([`ED_MAILBOX_SERVICE_KEY`]),
//!   owned by SY.admin, minted the first time one is needed (a status, a make); the operator
//!   registers its SHA-256 on the mail server (`fb-ed-mailbox installation add`). The admin API
//!   neither reads it nor writes it ([`refuse_service_key_access`]).
//! - **The actions**: `ed_mailbox_status`, Archi's and SY.deploy's read: the configuration, the
//!   key's SHA-256 and whether the service answers; `ed_mailbox_make` and `ed_mailbox_delete`,
//!   SY.deploy's alone, the first step of an ED's birth and the last of its removal: the make puts
//!   the mailbox's password in the ED's key, the delete takes the key away with the mailbox.
//!
//! No log line and no answer holds a key or a password.

use std::time::Duration;

use rand::{rngs::OsRng, RngCore};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use fluxbee_sdk::vault::{vault_key_is_valid, ED_MAILBOX_KEY_PREFIX, ED_MAILBOX_SERVICE_KEY};
use fluxbee_sdk::{
    RouterDispatcher, DEFAULT_ROOT_TENANT_ID, MSG_VAULT_DELETE, MSG_VAULT_DELETE_RESPONSE,
    MSG_VAULT_GET, MSG_VAULT_GET_RESPONSE, MSG_VAULT_PUT, MSG_VAULT_PUT_RESPONSE,
};
use json_router::solution_package::is_mailbox_name;

use super::{
    load_hive, no_answer_detail, payload_error_code, payload_error_detail, payload_is_ok,
    send_system_request_with_meta, unexpected_parameter, AdminContext,
};

pub(crate) const STATUS: &str = "ed_mailbox_status";
pub(crate) const MAKE: &str = "ed_mailbox_make";
pub(crate) const DELETE: &str = "ed_mailbox_delete";

/// The resource type of SY.admin's key to the service.
const SERVICE_KEY_RESOURCE_TYPE: &str = "ed_mailbox_service";
/// The resource type of an ED's mailbox password: io.email.imap's credential's.
const PASSWORD_RESOURCE_TYPE: &str = "imap";

/// A call to SY.vault.
const VAULT_TIMEOUT: Duration = Duration::from_secs(5);
/// A status's look at the service: short, since SY.deploy reads the status at an executive's order.
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
/// A make's or a delete's call to the service, well inside SY.deploy's wait for the step (70 s).
const SERVICE_TIMEOUT: Duration = Duration::from_secs(20);

/// hive.yaml's `ed_mailbox` section.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MailboxConfig {
    /// The service on the mail server, `http://<address>:8790`.
    pub(crate) service_url: String,
    /// The domain of the mailboxes, such as `ed.fluxbee.ai`.
    pub(crate) domain: String,
    pub(crate) imap_host: String,
    #[serde(default)]
    pub(crate) imap_port: Option<u16>,
    #[serde(default)]
    pub(crate) imap_security: Option<String>,
    pub(crate) smtp_host: String,
    #[serde(default)]
    pub(crate) smtp_port: Option<u16>,
    #[serde(default)]
    pub(crate) smtp_security: Option<String>,
    /// The SHA-256 of the server's certificate, for a self-signed one.
    #[serde(default)]
    pub(crate) tls_fingerprint: Option<String>,
}

/// The configuration as hive.yaml gives it: none, one that cannot work (with why), or one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Config {
    Absent,
    Off(String),
    On(MailboxConfig),
}

/// The configuration from hive.yaml's `ed_mailbox` section.
pub(crate) fn config_from(section: Option<&serde_yaml::Value>) -> Config {
    let Some(section) = section else {
        return Config::Absent;
    };
    let config: MailboxConfig = match serde_yaml::from_value(section.clone()) {
        Ok(config) => config,
        Err(err) => return Config::Off(format!("hive.yaml's ed_mailbox does not read: {err}")),
    };
    let url = config.service_url.trim().trim_end_matches('/').to_string();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Config::Off("ed_mailbox.service_url is an http:// or https:// URL".to_string());
    }
    let domain = config.domain.trim().to_string();
    let domain_valid = domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && domain
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'));
    if !domain_valid {
        return Config::Off(
            "ed_mailbox.domain is a domain in lowercase, such as ed.fluxbee.ai".to_string(),
        );
    }
    if config.imap_host.trim().is_empty() || config.smtp_host.trim().is_empty() {
        return Config::Off("ed_mailbox names its imap_host and its smtp_host".to_string());
    }
    Config::On(MailboxConfig {
        service_url: url,
        domain,
        ..config
    })
}

impl MailboxConfig {
    /// The server's data the ED's mailbox IO connects with, as SY.deploy keeps them in the
    /// deployment's record: the hosts, and each port, security and fingerprint hive.yaml names.
    pub(crate) fn server(&self) -> Value {
        let mut server = Map::new();
        server.insert("imap_host".to_string(), json!(self.imap_host.trim()));
        server.insert("smtp_host".to_string(), json!(self.smtp_host.trim()));
        if let Some(port) = self.imap_port {
            server.insert("imap_port".to_string(), json!(port));
        }
        if let Some(port) = self.smtp_port {
            server.insert("smtp_port".to_string(), json!(port));
        }
        for (field, value) in [
            ("imap_security", &self.imap_security),
            ("smtp_security", &self.smtp_security),
            ("tls_fingerprint", &self.tls_fingerprint),
        ] {
            if let Some(value) = value
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                server.insert(field.to_string(), json!(value));
            }
        }
        Value::Object(server)
    }
}

fn read_config(ctx: &AdminContext) -> Config {
    match load_hive(&ctx.config_dir) {
        Ok(hive) => config_from(hive.ed_mailbox.as_ref()),
        Err(err) => Config::Off(format!("hive.yaml cannot be read: {err}")),
    }
}

/// Why an action was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) http_status: u16,
    pub(crate) code: &'static str,
    pub(crate) detail: String,
    /// It changed nothing and may pass when asked again (`payload.retryable`).
    pub(crate) retryable: bool,
}

impl Refusal {
    fn new(http_status: u16, code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            http_status,
            code,
            detail: detail.into(),
            retryable: false,
        }
    }

    fn retryable(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            http_status: 503,
            code,
            detail: detail.into(),
            retryable: true,
        }
    }

    fn invalid(detail: impl Into<String>) -> Self {
        Self::new(400, "INVALID_REQUEST", detail)
    }
}

/// An installation whose hive.yaml names no mail server, or one that cannot work.
fn not_configured(config: &Config) -> Refusal {
    let why = match config {
        Config::Off(reason) => reason.clone(),
        _ => "hive.yaml has no ed_mailbox section".to_string(),
    };
    Refusal::new(
        409,
        "MAILBOX_NOT_CONFIGURED",
        format!("this installation names no mail server for the EDs' system mailboxes: {why}"),
    )
}

/// The service's word that it does not know this installation's key.
fn key_not_registered(sha256: &str) -> Refusal {
    Refusal::new(
        502,
        "MAILBOX_KEY_NOT_REGISTERED",
        format!(
            "the mail server's service does not know this installation's key: register its SHA-256 {sha256} there (fb-ed-mailbox installation add)"
        ),
    )
}

/// One of the three actions, as SY.admin answers it.
pub(crate) async fn handle(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    action: &str,
    params: &Value,
) -> (u16, String) {
    let result = match action {
        STATUS => match unexpected_parameter(params) {
            Some(field) => Err(Refusal::invalid(format!(
                "{action} takes no parameters (got {field})"
            ))),
            None => Ok(status(ctx, client).await),
        },
        MAKE => make(ctx, client, params).await,
        DELETE => delete(ctx, client, params).await,
        _ => Err(Refusal::invalid(format!("unknown action {action}"))),
    };
    match result {
        Ok(payload) => (
            200,
            json!({
                "status": "ok",
                "action": action,
                "payload": payload,
                "error_code": Value::Null,
                "error_detail": Value::Null,
            })
            .to_string(),
        ),
        Err(refusal) => {
            let payload = if refusal.retryable {
                json!({ "retryable": true })
            } else {
                Value::Null
            };
            (
                refusal.http_status,
                json!({
                    "status": "error",
                    "action": action,
                    "payload": payload,
                    "error_code": refusal.code,
                    "error_detail": refusal.detail,
                })
                .to_string(),
            )
        }
    }
}

/// The configuration (no secret), the SHA-256 of SY.admin's key to the service, and whether the
/// service answers and knows the key, with the installation's mailboxes.
async fn status(ctx: &AdminContext, client: &RouterDispatcher) -> Value {
    let config = match read_config(ctx) {
        Config::On(config) => config,
        Config::Absent => {
            return json!({
                "configured": false,
                "reason": "hive.yaml has no ed_mailbox section: no ED can be born here",
            })
        }
        Config::Off(reason) => return json!({ "configured": false, "reason": reason }),
    };
    let mut answer = json!({
        "configured": true,
        "domain": config.domain,
        "server": config.server(),
        "service_url": config.service_url,
    });
    let key = match service_key(ctx, client).await {
        Ok(key) => key,
        Err(refusal) => {
            answer["key"] = json!({ "error_code": refusal.code, "error_detail": refusal.detail });
            return answer;
        }
    };
    let sha256 = key_sha256(&key);
    answer["key_sha256"] = json!(sha256);
    answer["service"] = probe(&config, &key, &sha256).await;
    answer
}

/// What the service says of this installation, asked for its mailboxes.
async fn probe(config: &MailboxConfig, key: &str, sha256: &str) -> Value {
    let url = format!("{}/v1/mailboxes", config.service_url);
    let sent = match http_client(PROBE_TIMEOUT) {
        Ok(http) => http.get(&url).bearer_auth(key).send().await,
        Err(detail) => return json!({ "reachable": false, "detail": detail }),
    };
    let response = match sent {
        Ok(response) => response,
        Err(err) => return json!({ "reachable": false, "detail": err.to_string() }),
    };
    let status = response.status().as_u16();
    if status == 401 {
        return json!({
            "reachable": true,
            "authorized": false,
            "detail": key_not_registered(sha256).detail,
        });
    }
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if status != 200 {
        return json!({
            "reachable": true,
            "detail": format!("the service answered {status}: {}", service_detail(&body)),
        });
    }
    let mailboxes = body["mailboxes"].as_array().cloned().unwrap_or_default();
    let active = mailboxes
        .iter()
        .filter(|mailbox| mailbox["state"] == "active")
        .count();
    json!({
        "reachable": true,
        "authorized": true,
        "installation": body["installation"],
        "mailboxes_active": active,
        "mailboxes_held": mailboxes.len() - active,
    })
}

/// A mailbox made for an ED (SY.deploy's first step of its birth): a password minted, the mailbox
/// made on the server, and the password put in the ED's key, `{"password": …}` as io.email.imap
/// reads it, of the ED's tenant, assigned to the mailbox's IO alone, so no other node of the tenant
/// reads it. A put that fails deletes the mailbox again, and the step is asked again.
async fn make(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
) -> Result<Value, Refusal> {
    let request = MakeRequest::from_params(params)?;
    let config = match read_config(ctx) {
        Config::On(config) => config,
        other => return Err(not_configured(&other)),
    };
    let name = request.name_in(&config.domain)?;
    let key = service_key(ctx, client).await?;
    let password = mint_secret();
    let url = format!("{}/v1/mailboxes", config.service_url);
    let http = http_client(SERVICE_TIMEOUT)
        .map_err(|detail| Refusal::retryable("MAILBOX_SERVICE_UNAVAILABLE", detail))?;
    let response = http
        .post(&url)
        .bearer_auth(&key)
        .json(&json!({ "name": name, "password": password }))
        .send()
        .await
        .map_err(|err| {
            Refusal::retryable(
                "MAILBOX_SERVICE_UNAVAILABLE",
                format!("the mail server's service did not answer: {err}"),
            )
        })?;
    let status = response.status().as_u16();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if let Some(refusal) = make_refusal(status, &body, &request.address, &key_sha256(&key)) {
        tracing::info!(address = %request.address, code = refusal.code, "an ED's system mailbox was not made");
        return Err(refusal);
    }
    let metadata = json!({
        "tenant_id": request.tenant_id,
        "resource_type": PASSWORD_RESOURCE_TYPE,
        "assigned_ilks": [request.assigned_ilk],
        "description": format!("the password of the ED's system mailbox {}", request.address),
    });
    if let Err(detail) = vault_put(
        ctx,
        client,
        &request.credential_key,
        json!({ "password": password }),
        metadata,
    )
    .await
    {
        tracing::warn!(address = %request.address, key = %request.credential_key, detail = %detail, "an ED's mailbox password was not stored: its mailbox is deleted again");
        let undone = delete_on_service(&config, &key, &request.address).await;
        return Err(Refusal::retryable(
            "MAILBOX_PASSWORD_NOT_STORED",
            match undone {
                Ok(()) => format!(
                    "{detail}; the mailbox was deleted again, and the step may be asked again"
                ),
                Err(refusal) => format!(
                    "{detail}; the mailbox could not be deleted again ({}: {})",
                    refusal.code, refusal.detail
                ),
            },
        ));
    }
    tracing::info!(address = %request.address, key = %request.credential_key, tenant_id = %request.tenant_id, "an ED's system mailbox made");
    Ok(json!({
        "address": request.address,
        "credential_key": request.credential_key,
    }))
}

/// An ED's mailbox deleted with the ED (the last step of SY.deploy's removal), its mail with it,
/// and then its password's key from the ED's tenant's vault (FINDINGS A-540): the hive made the
/// key at the birth for the mailbox this ends, so nothing reads it again. Its address stays held
/// on the server for this installation. A mailbox the server holds no more is one an earlier try
/// deleted: its key goes all the same. A key the vault holds no more is done too. The answer says
/// what this call found of each.
async fn delete(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
) -> Result<Value, Refusal> {
    let request = DeleteRequest::from_params(params)?;
    let config = match read_config(ctx) {
        Config::On(config) => config,
        other => return Err(not_configured(&other)),
    };
    split_address(&request.address, &config.domain)?;
    let key = service_key(ctx, client).await?;
    let mailbox_found = match delete_on_service(&config, &key, &request.address).await {
        Ok(()) => true,
        Err(refusal) if refusal.code == "MAILBOX_NOT_FOUND" => false,
        Err(refusal) => return Err(refusal),
    };
    let key_found = vault_delete(ctx, client, &request.credential_key, &request.tenant_id)
        .await
        .map_err(|detail| {
            tracing::warn!(address = %request.address, key = %request.credential_key, detail = %detail, "an ED's system mailbox is deleted, its password's key is not: the step is asked again");
            Refusal::retryable(
                "MAILBOX_KEY_NOT_DELETED",
                format!("{detail}; the mailbox is deleted, and the step may be asked again"),
            )
        })?;
    tracing::info!(address = %request.address, key = %request.credential_key, tenant_id = %request.tenant_id, mailbox_found, key_found, "an ED's system mailbox deleted, its password's key with it");
    Ok(json!({
        "address": request.address,
        "deleted": true,
        "mailbox_found": mailbox_found,
        "credential_key": request.credential_key,
        "key_found": key_found,
    }))
}

async fn delete_on_service(
    config: &MailboxConfig,
    key: &str,
    address: &str,
) -> Result<(), Refusal> {
    let url = format!("{}/v1/mailboxes/{address}", config.service_url);
    let http = http_client(SERVICE_TIMEOUT)
        .map_err(|detail| Refusal::retryable("MAILBOX_SERVICE_UNAVAILABLE", detail))?;
    let response = http
        .delete(&url)
        .bearer_auth(key)
        .send()
        .await
        .map_err(|err| {
            Refusal::retryable(
                "MAILBOX_SERVICE_UNAVAILABLE",
                format!("the mail server's service did not answer: {err}"),
            )
        })?;
    let status = response.status().as_u16();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    match delete_refusal(status, &body, address, &key_sha256(key)) {
        Some(refusal) => Err(refusal),
        None => Ok(()),
    }
}

/// A delete's request, as SY.deploy sends it: the ED's tenant, its mailbox's address and its
/// password's key, which is an ED's mailbox key and no other (this action deletes no other key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeleteRequest {
    pub(crate) tenant_id: String,
    pub(crate) address: String,
    pub(crate) credential_key: String,
}

impl DeleteRequest {
    pub(crate) fn from_params(params: &Value) -> Result<Self, Refusal> {
        let fields = params
            .as_object()
            .ok_or_else(|| Refusal::invalid("the body is {tenant_id, address, credential_key}"))?;
        if let Some(extra) = fields
            .keys()
            .find(|field| !matches!(field.as_str(), "tenant_id" | "address" | "credential_key"))
        {
            return Err(Refusal::invalid(format!(
                "{DELETE} takes only tenant_id, address and credential_key, not {extra}"
            )));
        }
        Ok(Self {
            tenant_id: tenant_field(params)?,
            address: text_field(params, "address")?.to_ascii_lowercase(),
            credential_key: mailbox_key_field(params)?,
        })
    }
}

/// `credential_key`, an ED's mailbox key: `ed_mailbox:<the ED's short id>`.
fn mailbox_key_field(params: &Value) -> Result<String, Refusal> {
    let credential_key = text_field(params, "credential_key")?;
    if !credential_key.starts_with(ED_MAILBOX_KEY_PREFIX) || !vault_key_is_valid(&credential_key) {
        return Err(Refusal::invalid(format!(
            "credential_key is an ED's mailbox key, {ED_MAILBOX_KEY_PREFIX}<the ED's short id>"
        )));
    }
    Ok(credential_key)
}

/// A make's request, as SY.deploy sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MakeRequest {
    pub(crate) tenant_id: String,
    pub(crate) address: String,
    pub(crate) credential_key: String,
    pub(crate) assigned_ilk: String,
}

impl MakeRequest {
    pub(crate) fn from_params(params: &Value) -> Result<Self, Refusal> {
        let fields = params.as_object().ok_or_else(|| {
            Refusal::invalid("the body is {tenant_id, address, credential_key, assigned_ilk}")
        })?;
        if let Some(extra) = fields.keys().find(|field| {
            !matches!(
                field.as_str(),
                "tenant_id" | "address" | "credential_key" | "assigned_ilk"
            )
        }) {
            return Err(Refusal::invalid(format!(
                "{MAKE} takes only tenant_id, address, credential_key and assigned_ilk, not {extra}"
            )));
        }
        let tenant_id = tenant_field(params)?;
        let address = text_field(params, "address")?.to_ascii_lowercase();
        let credential_key = mailbox_key_field(params)?;
        let assigned_ilk = text_field(params, "assigned_ilk")?;
        if !assigned_ilk.starts_with("ilk:") {
            return Err(Refusal::invalid(
                "assigned_ilk is the mailbox IO's ILK, ilk:<uuid>",
            ));
        }
        Ok(Self {
            tenant_id,
            address,
            credential_key,
            assigned_ilk,
        })
    }

    /// The mailbox's name, the address's part before the `@`, at the configured domain.
    pub(crate) fn name_in(&self, domain: &str) -> Result<String, Refusal> {
        split_address(&self.address, domain)
    }
}

/// The name of `address` at `domain`: refused when the address is of another domain (the
/// installation's configuration changed after SY.deploy took the order) or its name is no
/// mailbox name.
pub(crate) fn split_address(address: &str, domain: &str) -> Result<String, Refusal> {
    let Some((name, at)) = address.rsplit_once('@') else {
        return Err(Refusal::invalid("address is <name>@<the mail domain>"));
    };
    if at != domain {
        return Err(Refusal::new(
            409,
            "MAILBOX_DOMAIN_CHANGED",
            format!("{address} is not of this installation's mail domain, {domain}"),
        ));
    }
    if !is_mailbox_name(name) {
        return Err(Refusal::new(
            400,
            "MAILBOX_NAME_INVALID",
            "a mailbox's name is 1 to 64 of a-z, 0-9, '.', '_' and '-', starting with a letter or a digit, with no '..' and no '.' at its end",
        ));
    }
    Ok(name.to_string())
}

/// The service's answer to a make, as a refusal; `None` when it made the mailbox.
pub(crate) fn make_refusal(
    status: u16,
    body: &Value,
    address: &str,
    sha256: &str,
) -> Option<Refusal> {
    if status == 200 {
        return None;
    }
    let code = body["code"].as_str().unwrap_or_default();
    Some(match (status, code) {
        (401, _) => key_not_registered(sha256),
        (409, _) | (400, "RESERVED") => Refusal::new(
            409,
            "MAILBOX_TAKEN",
            format!("the mail server holds {address} already: the ED takes another name"),
        ),
        (400, "INVALID_NAME") => Refusal::new(400, "MAILBOX_NAME_INVALID", service_detail(body)),
        (400, _) => Refusal::new(
            502,
            "MAILBOX_SERVICE_REFUSED",
            format!(
                "the mail server's service refused the request: {}",
                service_detail(body)
            ),
        ),
        _ => Refusal::retryable(
            "MAILBOX_SERVICE_UNAVAILABLE",
            format!(
                "the mail server's service answered {status}: {}",
                service_detail(body)
            ),
        ),
    })
}

/// The service's answer to a delete, as a refusal; `None` when it deleted the mailbox.
pub(crate) fn delete_refusal(
    status: u16,
    body: &Value,
    address: &str,
    sha256: &str,
) -> Option<Refusal> {
    if status == 200 {
        return None;
    }
    Some(match status {
        401 => key_not_registered(sha256),
        404 => Refusal::new(
            404,
            "MAILBOX_NOT_FOUND",
            format!("the mail server holds no mailbox {address}"),
        ),
        403 => Refusal::new(
            403,
            "MAILBOX_NOT_YOURS",
            format!("{address} is another installation's mailbox"),
        ),
        _ => Refusal::retryable(
            "MAILBOX_SERVICE_UNAVAILABLE",
            format!(
                "the mail server's service answered {status}: {}",
                service_detail(body)
            ),
        ),
    })
}

fn service_detail(body: &Value) -> String {
    match (body["code"].as_str(), body["message"].as_str()) {
        (Some(code), Some(message)) => format!("{code}: {message}"),
        (Some(code), None) => code.to_string(),
        (None, Some(message)) => message.to_string(),
        (None, None) => "no answer it explains".to_string(),
    }
}

fn text_field(params: &Value, field: &str) -> Result<String, Refusal> {
    params
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .ok_or_else(|| Refusal::invalid(format!("{field} is required, a string")))
}

fn tenant_field(params: &Value) -> Result<String, Refusal> {
    let tenant_id = text_field(params, "tenant_id")?;
    if !tenant_id.starts_with("tnt:") || tenant_id == DEFAULT_ROOT_TENANT_ID {
        return Err(Refusal::invalid("tenant_id is a user tenant, tnt:<uuid>"));
    }
    Ok(tenant_id)
}

/// 32 bytes from the OS, as 64 hex: a key to the service, or a mailbox's password (the service
/// takes 16 to 128 printable characters, no space and no ':').
fn mint_secret() -> String {
    let mut bytes = [0_u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// The SHA-256 of a key, as the mail server's service registers it.
pub(crate) fn key_sha256(key: &str) -> String {
    hex::encode(Sha256::digest(key.as_bytes()))
}

fn http_client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(timeout)
        .connect_timeout(timeout.min(Duration::from_secs(5)))
        .build()
        .map_err(|err| format!("no HTTP client: {err}"))
}

/// SY.admin's key to the service, from the root tenant's vault; minted and stored the first time
/// it is needed. A vault that does not answer refuses the action for now.
async fn service_key(ctx: &AdminContext, client: &RouterDispatcher) -> Result<String, Refusal> {
    let unavailable = |detail: String| Refusal::retryable("VAULT_UNAVAILABLE", detail);
    let answer = vault_call(
        ctx,
        client,
        "vault_get",
        MSG_VAULT_GET,
        MSG_VAULT_GET_RESPONSE,
        json!({ "key": ED_MAILBOX_SERVICE_KEY }),
    )
    .await
    .map_err(unavailable)?;
    if payload_is_ok(&answer) {
        return answer["value"]["secret"]
            .as_str()
            .filter(|key| !key.is_empty())
            .map(str::to_string)
            .ok_or_else(|| {
                Refusal::new(
                    500,
                    "MAILBOX_KEY_UNUSABLE",
                    format!("the vault's {ED_MAILBOX_SERVICE_KEY} holds no secret"),
                )
            });
    }
    if payload_error_code(&answer).as_deref() != Some("KEY_NOT_FOUND") {
        return Err(unavailable(format!(
            "SY.vault refused to read {ED_MAILBOX_SERVICE_KEY} ({}): {}",
            payload_error_code(&answer).unwrap_or_else(|| "ERROR".to_string()),
            payload_error_detail(&answer).unwrap_or_default()
        )));
    }
    let key = mint_secret();
    let metadata = json!({
        "tenant_id": DEFAULT_ROOT_TENANT_ID,
        "resource_type": SERVICE_KEY_RESOURCE_TYPE,
        "ilk": ctx.self_ilk_id,
        "description": "SY.admin's key to the service of the EDs' mail server",
    });
    vault_put(
        ctx,
        client,
        ED_MAILBOX_SERVICE_KEY,
        json!({ "secret": key }),
        metadata,
    )
    .await
    .map_err(unavailable)?;
    tracing::info!(key_sha256 = %key_sha256(&key), "SY.admin's key to the EDs' mail server minted: register its SHA-256 on the mail server");
    Ok(key)
}

pub(super) async fn vault_put(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    key: &str,
    value: Value,
    metadata: Value,
) -> Result<(), String> {
    let answer = vault_call(
        ctx,
        client,
        "vault_put",
        MSG_VAULT_PUT,
        MSG_VAULT_PUT_RESPONSE,
        json!({ "key": key, "value": value, "metadata": metadata }),
    )
    .await?;
    if payload_is_ok(&answer) {
        return Ok(());
    }
    Err(format!(
        "SY.vault refused the put of {key} ({}): {}",
        payload_error_code(&answer).unwrap_or_else(|| "ERROR".to_string()),
        payload_error_detail(&answer).unwrap_or_default()
    ))
}

/// Deletes the key `key` of `tenant_id`. Whether the vault held it: one it holds no more
/// (`KEY_NOT_FOUND`, a key of another tenant answers so too) is done.
pub(super) async fn vault_delete(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    key: &str,
    tenant_id: &str,
) -> Result<bool, String> {
    let answer = vault_call(
        ctx,
        client,
        "vault_delete",
        MSG_VAULT_DELETE,
        MSG_VAULT_DELETE_RESPONSE,
        json!({ "key": key, "tenant_id": tenant_id }),
    )
    .await?;
    if payload_is_ok(&answer) {
        return Ok(true);
    }
    let code = payload_error_code(&answer).unwrap_or_else(|| "ERROR".to_string());
    if code == "KEY_NOT_FOUND" {
        return Ok(false);
    }
    Err(format!(
        "SY.vault refused the delete of {key} ({code}): {}",
        payload_error_detail(&answer).unwrap_or_default()
    ))
}

pub(super) async fn vault_call(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    action: &str,
    msg: &str,
    response: &str,
    payload: Value,
) -> Result<Value, String> {
    let target = format!("SY.vault@{}", ctx.hive_id);
    send_system_request_with_meta(
        client,
        &target,
        msg,
        response,
        payload,
        16,
        Some(ctx.self_ilk_id.clone()),
        None,
        Some(target.clone()),
        Some(action.to_string()),
        None,
        VAULT_TIMEOUT,
    )
    .await
    .map_err(|err| {
        format!(
            "SY.vault did not answer: {}",
            no_answer_detail(&err, VAULT_TIMEOUT)
        )
    })
}

/// The admin API (the operator, the executor, Archi, Cloud) never reads, writes, assigns or
/// deletes SY.admin's key to the mail server's service: `403 RESERVED_KEY` before anything reaches
/// SY.vault. Its metadata stays readable.
pub(crate) fn refuse_service_key_access(action: &str, payload: &Value) -> Option<(u16, String)> {
    if !matches!(
        action,
        "vault_put"
            | "vault_rotate"
            | "vault_rollback"
            | "vault_delete"
            | "vault_assign"
            | "vault_get"
    ) {
        return None;
    }
    let key = payload.get("key").and_then(Value::as_str)?;
    if key.trim().to_ascii_lowercase() != ED_MAILBOX_SERVICE_KEY {
        return None;
    }
    Some((
        403,
        json!({
            "status": "error",
            "action": action,
            "payload": Value::Null,
            "error_code": "RESERVED_KEY",
            "error_detail": format!(
                "{key} holds SY.admin's key to the EDs' mail server: the admin API neither reads its value nor writes it (ed_mailbox_status shows its SHA-256)"
            ),
        })
        .to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yaml(text: &str) -> serde_yaml::Value {
        serde_yaml::from_str(text).expect("yaml")
    }

    const SECTION: &str = "service_url: http://10.10.10.70:8790/\ndomain: ed.fluxbee.ai\nimap_host: mail.ed.fluxbee.ai\nimap_port: 993\nimap_security: tls\nsmtp_host: mail.ed.fluxbee.ai\nsmtp_port: 465\n";

    /// A section reads into the service's URL without its last '/', the domain and the server's
    /// data, each port and security it names and nothing it does not; none is absent; one that
    /// cannot work is off with why.
    #[test]
    fn hive_yaml_s_section_gives_the_configuration() {
        let Config::On(config) = config_from(Some(&yaml(SECTION))) else {
            panic!("on");
        };
        assert_eq!(config.service_url, "http://10.10.10.70:8790");
        assert_eq!(config.domain, "ed.fluxbee.ai");
        assert_eq!(
            config.server(),
            json!({
                "imap_host": "mail.ed.fluxbee.ai",
                "imap_port": 993,
                "imap_security": "tls",
                "smtp_host": "mail.ed.fluxbee.ai",
                "smtp_port": 465,
            })
        );
        assert_eq!(config_from(None), Config::Absent);
        for (section, why) in [
            (SECTION.replace("http://", "ftp://"), "service_url"),
            (
                SECTION.replace("ed.fluxbee.ai\nimap", "Ed.Fluxbee.AI\nimap"),
                "domain",
            ),
            (
                SECTION.replace("smtp_host: mail.ed.fluxbee.ai", "smtp_host: ' '"),
                "smtp_host",
            ),
            (format!("{SECTION}password: x\n"), "password"),
        ] {
            match config_from(Some(&yaml(&section))) {
                Config::Off(reason) => assert!(reason.contains(why), "{why}: {reason}"),
                other => panic!("{why}: {other:?}"),
            }
        }
    }

    /// A make names its ED's tenant, an address, a key of the EDs' mailboxes and the IO's ILK, and
    /// nothing else; its address is of the configured domain, with a mailbox name.
    #[test]
    fn a_make_s_request_is_checked_before_anything_is_asked() {
        let params = json!({
            "tenant_id": "tnt:43d576a3-d712-4d91-9245-5d5463dd693e",
            "address": "Pepita@ed.fluxbee.ai",
            "credential_key": "ed_mailbox:ed4qm7k2xa",
            "assigned_ilk": "ilk:550e8400-e29b-41d4-a716-446655440008",
        });
        let request = MakeRequest::from_params(&params).expect("valid");
        assert_eq!(request.address, "pepita@ed.fluxbee.ai");
        assert_eq!(request.name_in("ed.fluxbee.ai").expect("name"), "pepita");
        assert_eq!(
            request
                .name_in("lab.test")
                .expect_err("another domain")
                .code,
            "MAILBOX_DOMAIN_CHANGED"
        );
        for (field, value) in [
            ("tenant_id", json!(DEFAULT_ROOT_TENANT_ID)),
            ("credential_key", json!("acme-laura-imap")),
            (
                "assigned_ilk",
                json!("IO.imap.ed4qm7k2xa.laura_lab.test@worker1"),
            ),
            ("extra", json!(1)),
        ] {
            let mut wrong = params.clone();
            wrong[field] = value;
            assert_eq!(
                MakeRequest::from_params(&wrong).expect_err(field).code,
                "INVALID_REQUEST",
                "{field}"
            );
        }
        assert_eq!(
            split_address("pe..pita@ed.fluxbee.ai", "ed.fluxbee.ai")
                .expect_err("not a name")
                .code,
            "MAILBOX_NAME_INVALID"
        );
    }

    /// A delete names its ED's tenant, its mailbox's address and its password's key, and nothing
    /// else; the key is an ED's mailbox key, so the action deletes no other (FINDINGS A-540).
    #[test]
    fn a_delete_s_request_names_the_mailbox_and_its_key() {
        let params = json!({
            "tenant_id": "tnt:43d576a3-d712-4d91-9245-5d5463dd693e",
            "address": "Pepita@ed.fluxbee.ai",
            "credential_key": "ed_mailbox:ed4qm7k2xa",
        });
        let request = DeleteRequest::from_params(&params).expect("valid");
        assert_eq!(
            request,
            DeleteRequest {
                tenant_id: "tnt:43d576a3-d712-4d91-9245-5d5463dd693e".to_string(),
                address: "pepita@ed.fluxbee.ai".to_string(),
                credential_key: "ed_mailbox:ed4qm7k2xa".to_string(),
            }
        );
        for (field, value) in [
            ("tenant_id", json!(DEFAULT_ROOT_TENANT_ID)),
            ("credential_key", json!("acme-laura-imap")),
            ("credential_key", json!(ED_MAILBOX_SERVICE_KEY)),
            ("credential_key", Value::Null),
            ("address", json!(" ")),
            (
                "assigned_ilk",
                json!("ilk:550e8400-e29b-41d4-a716-446655440008"),
            ),
        ] {
            let mut wrong = params.clone();
            wrong[field] = value;
            assert_eq!(
                DeleteRequest::from_params(&wrong).expect_err(field).code,
                "INVALID_REQUEST",
                "{field}"
            );
        }
        assert_eq!(
            DeleteRequest::from_params(&json!([]))
                .expect_err("no object")
                .code,
            "INVALID_REQUEST"
        );
    }

    /// The service's answers, as SY.admin's codes: a name held or kept is MAILBOX_TAKEN; an unknown
    /// key names its SHA-256; a server that fails or does not answer is retryable, and only that.
    #[test]
    fn the_service_s_answers_become_sy_admin_s_codes() {
        let sha = key_sha256("k");
        let taken = make_refusal(409, &json!({"code": "TAKEN"}), "pepita@ed.fluxbee.ai", &sha)
            .expect("refused");
        assert_eq!(
            (taken.code, taken.http_status, taken.retryable),
            ("MAILBOX_TAKEN", 409, false)
        );
        assert_eq!(
            make_refusal(400, &json!({"code": "RESERVED"}), "postmaster@x", &sha)
                .expect("refused")
                .code,
            "MAILBOX_TAKEN"
        );
        let unknown = make_refusal(401, &Value::Null, "a@x", &sha).expect("refused");
        assert_eq!(unknown.code, "MAILBOX_KEY_NOT_REGISTERED");
        assert!(unknown.detail.contains(&sha) && !unknown.retryable);
        let failed = make_refusal(
            500,
            &json!({"code": "SERVER_ERROR", "message": "m"}),
            "a@x",
            &sha,
        )
        .expect("refused");
        assert_eq!(
            (failed.code, failed.retryable),
            ("MAILBOX_SERVICE_UNAVAILABLE", true)
        );
        assert!(make_refusal(200, &json!({"status": "ok"}), "a@x", &sha).is_none());
        assert_eq!(
            delete_refusal(404, &Value::Null, "a@x", &sha)
                .expect("refused")
                .code,
            "MAILBOX_NOT_FOUND"
        );
        assert_eq!(
            delete_refusal(403, &Value::Null, "a@x", &sha)
                .expect("refused")
                .code,
            "MAILBOX_NOT_YOURS"
        );
        assert!(delete_refusal(200, &Value::Null, "a@x", &sha).is_none());
    }

    /// A minted secret is 64 hex, a password the service takes; a key's SHA-256 is its hex digest.
    #[test]
    fn a_minted_secret_is_one_the_service_takes() {
        let secret = mint_secret();
        assert_eq!(secret.len(), 64);
        assert!(secret.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(secret, mint_secret());
        assert_eq!(
            key_sha256("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// The admin API reaches no value of SY.admin's key to the service, by any case of its name;
    /// its metadata, and every other key, pass.
    #[test]
    fn the_admin_api_never_reads_the_service_key() {
        for action in [
            "vault_get",
            "vault_put",
            "vault_delete",
            "vault_assign",
            "vault_rotate",
        ] {
            assert!(
                refuse_service_key_access(action, &json!({"key": " ED_MAILBOX_SERVICE "}))
                    .is_some(),
                "{action}"
            );
        }
        assert!(refuse_service_key_access(
            "vault_get_metadata",
            &json!({"key": ED_MAILBOX_SERVICE_KEY})
        )
        .is_none());
        assert!(
            refuse_service_key_access("vault_get", &json!({"key": "ed_mailbox:ed4qm7k2xa"}))
                .is_none()
        );
    }
}
