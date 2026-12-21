//! `fb-ed-mailbox`: the EDs' mailboxes on Fluxbee's mail server (docs/ed-system-mailbox-v1.md).
//!
//! ```text
//! fb-ed-mailbox init LISTEN DOMAIN [--config PATH]
//! fb-ed-mailbox serve [--config PATH]
//! fb-ed-mailbox installation list [--config PATH]
//! fb-ed-mailbox installation add NAME KEY_SHA256 [--config PATH]
//! fb-ed-mailbox installation remove NAME [--config PATH]
//! ```
//!
//! The HTTP API, for an installation's SY.admin alone (`Authorization: Bearer <its key>`):
//!
//! - `GET /v1/mailboxes`: the installation's mailboxes, active and held.
//! - `POST /v1/mailboxes` `{"name": "pepita", "password": "…"}`: makes `pepita@<domain>`.
//! - `DELETE /v1/mailboxes/{address}`: deletes it with its mail; its address stays held.
//!
//! The installations are read at the start: after `installation add` or `remove`, restart the
//! service.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{bail, Context, Result};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Json, Router};
use fb_ed_mailbox::{
    valid_installation_name, valid_sha256_hex, Config, Installation, Mailboxes, Refusal,
};
use serde::Deserialize;
use serde_json::json;

const DEFAULT_CONFIG: &str = "/etc/fb-ed-mailbox/config.json";

type Shared = Arc<Mutex<Mailboxes>>;

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let config_path = take_config_flag(&mut args)?;
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["init", listen, domain] => {
            if config_path.exists() {
                bail!("{} exists: init writes a configuration once", config_path.display());
            }
            let config = Config::for_mail_server(listen, domain);
            config.save(&config_path)?;
            println!(
                "written: {} (no installation yet: fb-ed-mailbox installation add NAME KEY_SHA256; then systemctl enable --now fb-ed-mailbox)",
                config_path.display()
            );
            Ok(())
        }
        ["serve"] => serve(config_path),
        ["installation", "list"] => {
            let config = Config::load(&config_path)?;
            for installation in &config.installations {
                println!("{} {}", installation.name, installation.key_sha256);
            }
            Ok(())
        }
        ["installation", "add", name, key_sha256] => {
            if !valid_installation_name(name) {
                bail!("an installation's name is 1 to 64 of a-z, 0-9 and '-'");
            }
            if !valid_sha256_hex(key_sha256) {
                bail!("the key's SHA-256 is 64 lowercase hex");
            }
            let mut config = Config::load(&config_path)?;
            if config.installations.iter().any(|i| i.name == *name) {
                bail!("installation '{name}' is already listed");
            }
            config.installations.push(Installation {
                name: name.to_string(),
                key_sha256: key_sha256.to_string(),
            });
            config.save(&config_path)?;
            println!("added: {name} (restart the service to take it)");
            Ok(())
        }
        ["installation", "remove", name] => {
            let mut config = Config::load(&config_path)?;
            let before = config.installations.len();
            config.installations.retain(|i| i.name != *name);
            if config.installations.len() == before {
                bail!("installation '{name}' is not listed");
            }
            config.save(&config_path)?;
            println!("removed: {name} (restart the service to drop it)");
            Ok(())
        }
        _ => bail!(
            "usage: fb-ed-mailbox init LISTEN DOMAIN | serve | installation list | installation add NAME KEY_SHA256 | installation remove NAME [--config PATH]"
        ),
    }
}

fn take_config_flag(args: &mut Vec<String>) -> Result<PathBuf> {
    match args.iter().position(|arg| arg == "--config") {
        Some(index) => {
            if index + 1 >= args.len() {
                bail!("--config takes a path");
            }
            let path = PathBuf::from(args.remove(index + 1));
            args.remove(index);
            Ok(path)
        }
        None => Ok(PathBuf::from(DEFAULT_CONFIG)),
    }
}

fn serve(config_path: PathBuf) -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        // journald keeps its lines as they come: no colour codes when no terminal reads them.
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .init();
    let config = Config::load(&config_path)?;
    let listen: SocketAddr = config.listen.parse().context("listen")?;
    let installations = config.installations.len();
    let domain = config.domain.clone();
    let mailboxes = Mailboxes::open(config)?;
    let shared: Shared = Arc::new(Mutex::new(mailboxes));
    let app = Router::new()
        .route("/v1/mailboxes", get(list).post(make))
        .route("/v1/mailboxes/:address", delete(remove))
        .with_state(shared);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind(listen)
            .await
            .with_context(|| format!("listening on {listen}"))?;
        tracing::info!(%listen, %domain, installations, "the EDs' mailboxes service is up");
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await
            .context("serving")
    })
}

/// The installation that asks, by its key; `None` for no key or an unknown one.
fn caller(shared: &Shared, headers: &HeaderMap) -> Option<String> {
    let key = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")?
        .trim();
    if key.is_empty() {
        return None;
    }
    let guard = shared.lock().ok()?;
    guard.config().installation_for(key).map(str::to_string)
}

fn unauthorized() -> Response {
    // Nothing more: a caller without a key learns nothing of the service.
    StatusCode::UNAUTHORIZED.into_response()
}

fn refused(refusal: &Refusal) -> Response {
    let status = match refusal {
        Refusal::InvalidName | Refusal::Reserved | Refusal::InvalidPassword => {
            StatusCode::BAD_REQUEST
        }
        Refusal::Taken => StatusCode::CONFLICT,
        Refusal::NotFound => StatusCode::NOT_FOUND,
        Refusal::NotYours => StatusCode::FORBIDDEN,
        Refusal::Server(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (
        status,
        Json(json!({"status": "error", "code": refusal.code(), "message": refusal.message()})),
    )
        .into_response()
}

async fn list(State(shared): State<Shared>, headers: HeaderMap) -> Response {
    let Some(installation) = caller(&shared, &headers) else {
        return unauthorized();
    };
    let listed = match shared.lock() {
        Ok(guard) => guard.list(&installation),
        Err(_) => return refused(&Refusal::Server("the service's state is unusable".into())),
    };
    Json(json!({"status": "ok", "installation": installation, "mailboxes": listed})).into_response()
}

#[derive(Deserialize)]
struct MakeBody {
    name: String,
    password: String,
}

async fn make(
    State(shared): State<Shared>,
    headers: HeaderMap,
    body: Result<Json<MakeBody>, JsonRejection>,
) -> Response {
    let Some(installation) = caller(&shared, &headers) else {
        return unauthorized();
    };
    let Ok(Json(body)) = body else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"status": "error", "code": "INVALID_REQUEST", "message": "the body is {\"name\": …, \"password\": …}"})),
        )
            .into_response();
    };
    let outcome = tokio::task::spawn_blocking(move || {
        let mut guard = shared
            .lock()
            .map_err(|_| Refusal::Server("the service's state is unusable".into()))?;
        guard
            .make(&installation, &body.name, &body.password)
            .map(|address| (installation, address))
    })
    .await
    .unwrap_or_else(|_| Err(Refusal::Server("the request's task failed".into())));
    match outcome {
        Ok((installation, address)) => {
            tracing::info!(%installation, %address, "mailbox made");
            Json(json!({"status": "ok", "address": address, "state": "active"})).into_response()
        }
        Err(refusal) => {
            tracing::info!(code = refusal.code(), "a mailbox was not made");
            refused(&refusal)
        }
    }
}

async fn remove(
    State(shared): State<Shared>,
    headers: HeaderMap,
    Path(address): Path<String>,
) -> Response {
    let Some(installation) = caller(&shared, &headers) else {
        return unauthorized();
    };
    let outcome = tokio::task::spawn_blocking(move || {
        let mut guard = shared
            .lock()
            .map_err(|_| Refusal::Server("the service's state is unusable".into()))?;
        guard
            .delete(&installation, &address)
            .map(|()| (installation, address))
    })
    .await
    .unwrap_or_else(|_| Err(Refusal::Server("the request's task failed".into())));
    match outcome {
        Ok((installation, address)) => {
            tracing::info!(%installation, %address, "mailbox deleted, its address held");
            Json(json!({"status": "ok", "address": address.to_ascii_lowercase(), "state": "held"}))
                .into_response()
        }
        Err(refusal) => {
            tracing::info!(code = refusal.code(), "a mailbox was not deleted");
            refused(&refusal)
        }
    }
}
