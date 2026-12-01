//! Where a node runs: its name, ILK and tenant, which the orchestrator sets in its environment, and the
//! system's paths (docs/io/io-skeleton-v1.md §4, rows 1 and 2).

use std::path::PathBuf;

use anyhow::{anyhow, Result};
use fluxbee_sdk::managed_control_plane::DEFAULT_MANAGED_NODES_ROOT;
use fluxbee_sdk::managed_node::FLUXBEE_NODE_NAME_ENV;

/// The router's socket directory on every hive.
pub const DEFAULT_ROUTER_SOCKET: &str = "/var/run/fluxbee/routers";
/// Where a node keeps its UUID.
pub const DEFAULT_UUID_DIR: &str = "/var/lib/fluxbee/state/nodes";
/// The hive's config directory.
pub const DEFAULT_CONFIG_DIR: &str = "/etc/fluxbee";
/// The runtime version the orchestrator names.
pub const RUNTIME_VERSION_ENV: &str = "FLUXBEE_NODE_RUNTIME_VERSION";

/// Where a node runs.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Its full name, `IO.<label>@<hive>`.
    pub node_name: String,
    /// Its own ILK, which identity and SY.vault know it by.
    pub ilk: Option<String>,
    /// Its tenant.
    pub tenant: Option<String>,
    pub router_socket: PathBuf,
    pub uuid_dir: PathBuf,
    pub config_dir: PathBuf,
    /// Where the orchestrator keeps each node's directory and `config.json`.
    pub nodes_root: PathBuf,
    pub version: String,
}

impl Settings {
    /// From the environment the orchestrator sets (`FLUXBEE_NODE_NAME`, `FLUXBEE_NODE_ILK_ID`,
    /// `FLUXBEE_NODE_TENANT_ID`, `FLUXBEE_NODE_RUNTIME_VERSION`), on the system's paths.
    pub fn from_env() -> Result<Self> {
        let node_name = std::env::var(FLUXBEE_NODE_NAME_ENV)
            .ok()
            .map(|name| name.trim().to_string())
            .filter(|name| name.contains('@') && !name.starts_with('@') && !name.ends_with('@'))
            .ok_or_else(|| {
                anyhow!("{FLUXBEE_NODE_NAME_ENV} must name the node as <name>@<hive>: the orchestrator sets it")
            })?;
        let version = std::env::var(RUNTIME_VERSION_ENV)
            .ok()
            .filter(|version| !version.trim().is_empty())
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
        Ok(Self {
            node_name,
            ilk: fluxbee_sdk::read_self_ilk_from_env(),
            tenant: fluxbee_sdk::read_self_tenant_from_env(),
            router_socket: PathBuf::from(DEFAULT_ROUTER_SOCKET),
            uuid_dir: PathBuf::from(DEFAULT_UUID_DIR),
            config_dir: PathBuf::from(DEFAULT_CONFIG_DIR),
            nodes_root: PathBuf::from(DEFAULT_MANAGED_NODES_ROOT),
            version,
        })
    }
}
