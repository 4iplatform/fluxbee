//! An SY service of the motherbee as it starts: the hive file tells where it runs, and it runs on
//! the motherbee alone; its name is `SY.<x>@<hive>`; it connects to the router as every SY node
//! does, its UUID kept in `UUID_DIR` (docs/reference/architecture.md §3.2); and its identity is
//! the system ILK SY.identity seeds from its name. As the SY binaries of the root crate
//! (SY.admin, SY.deploy, SY.architect: `src/bin/sy_*.rs`), with no orchestrator, no tenant, and
//! neither its name nor its config from the environment.

use std::path::Path;

use fluxbee_sdk::protocol::PRIMARY_HIVE_ID;
use fluxbee_sdk::{NodeConfig, NodeUuidMode};
use serde::Deserialize;

/// The hive file's directory.
pub const CONFIG_DIR: &str = "/etc/fluxbee";

/// The routers' sockets.
pub const ROUTER_SOCKET_DIR: &str = "/var/run/fluxbee/routers";

/// Where every SY node keeps its UUID.
pub const UUID_DIR: &str = "/var/lib/fluxbee/state/nodes";

/// What an SY service reads of the hive file, `<CONFIG_DIR>/hive.yaml`.
#[derive(Debug, Clone, Deserialize)]
pub struct HiveFile {
    pub hive_id: String,
    #[serde(default)]
    pub role: Option<String>,
}

/// The hive file in `config_dir`.
pub fn load_hive(config_dir: &Path) -> Result<HiveFile, String> {
    let path = config_dir.join("hive.yaml");
    let raw = std::fs::read_to_string(&path)
        .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    serde_yaml::from_str(&raw).map_err(|err| format!("invalid {}: {err}", path.display()))
}

/// Whether `hive` is the motherbee, checked as SY.admin and SY.deploy check it: `Ok(true)` on the
/// motherbee, `Ok(false)` on another role, where a service of the motherbee does not run, and an
/// error for a hive file that contradicts itself (the motherbee's id with another role, or the
/// motherbee's role with another id).
pub fn is_the_motherbee(hive: &HiveFile) -> Result<bool, String> {
    let motherbee_role = hive
        .role
        .as_deref()
        .is_some_and(|role| role.trim().eq_ignore_ascii_case("motherbee"));
    if hive.hive_id == PRIMARY_HIVE_ID && !motherbee_role {
        return Err(format!(
            "invalid hive.yaml: hive_id='{PRIMARY_HIVE_ID}' is reserved for role=motherbee"
        ));
    }
    if !motherbee_role {
        return Ok(false);
    }
    if hive.hive_id != PRIMARY_HIVE_ID {
        return Err(format!(
            "invalid hive.yaml: role=motherbee requires hive_id='{PRIMARY_HIVE_ID}' (got '{}')",
            hive.hive_id
        ));
    }
    Ok(true)
}

/// An SY service of the motherbee.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyNode {
    /// `SY.<x>`, the name it connects under: the router adds the hive.
    pub base_name: &'static str,
    /// `SY.<x>@<hive>`.
    pub name: String,
    pub hive_id: String,
}

impl SyNode {
    /// `base_name` on the hive the hive file names, when it is the motherbee. On another role the
    /// service does not run, and it says so: `None`, and the binary exits, as SY.admin does; its
    /// unit is gated to the motherbee besides. A hive file that cannot be read, or contradicts
    /// itself, is an error.
    pub fn on_the_motherbee(base_name: &'static str) -> Result<Option<Self>, String> {
        let hive = load_hive(Path::new(CONFIG_DIR))?;
        if !is_the_motherbee(&hive)? {
            tracing::warn!(
                hive = %hive.hive_id,
                role = ?hive.role,
                "{base_name} runs only on the motherbee; role != motherbee"
            );
            return Ok(None);
        }
        Ok(Some(Self::on_hive(base_name, &hive.hive_id)))
    }

    /// `base_name` on `hive_id`.
    pub fn on_hive(base_name: &'static str, hive_id: &str) -> Self {
        Self {
            base_name,
            name: format!("{base_name}@{hive_id}"),
            hive_id: hive_id.to_string(),
        }
    }

    /// Its system ILK, the one SY.identity seeds from its name for every SY node of its role's
    /// list (Model D'): it never provisions one for itself.
    pub fn ilk(&self) -> String {
        fluxbee_sdk::deterministic_system_ilk_id(&self.name)
    }

    /// Its connection to the router, as every SY node's: under its name, its UUID kept in
    /// `UUID_DIR`.
    pub fn router_config(&self, version: &str) -> NodeConfig {
        NodeConfig {
            name: self.base_name.to_string(),
            router_socket: ROUTER_SOCKET_DIR.into(),
            uuid_persistence_dir: UUID_DIR.into(),
            uuid_mode: NodeUuidMode::Persistent,
            config_dir: CONFIG_DIR.into(),
            version: version.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hive(hive_id: &str, role: Option<&str>) -> HiveFile {
        HiveFile {
            hive_id: hive_id.to_string(),
            role: role.map(ToString::to_string),
        }
    }

    /// As SY.admin and SY.deploy: the motherbee runs it, another role does not, and a hive file
    /// that contradicts itself is an error.
    #[test]
    fn only_the_motherbee_runs_it() {
        assert_eq!(
            is_the_motherbee(&hive("motherbee", Some("motherbee"))),
            Ok(true)
        );
        assert_eq!(
            is_the_motherbee(&hive("motherbee", Some(" MotherBee "))),
            Ok(true)
        );
        for role in [Some("worker"), Some("ingress"), Some("egress"), None] {
            assert_eq!(
                is_the_motherbee(&hive("worker1", role)),
                Ok(false),
                "{role:?}"
            );
            let err = is_the_motherbee(&hive("motherbee", role)).expect_err("reserved id");
            assert!(err.contains("reserved for role=motherbee"), "{err}");
        }
        let err = is_the_motherbee(&hive("worker1", Some("motherbee"))).expect_err("wrong id");
        assert!(err.contains("requires hive_id='motherbee'"), "{err}");
    }

    #[test]
    fn the_hive_file_gives_the_id_and_the_role() {
        let dir = std::env::temp_dir().join(format!(
            "sy-common-hive-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("hive.yaml"),
            "hive_id: motherbee\nrole: motherbee\nblob:\n  path: /var/lib/fluxbee/blob\n",
        )
        .unwrap();
        let read = load_hive(&dir).expect("the hive file");
        assert_eq!(read.hive_id, "motherbee");
        assert_eq!(read.role.as_deref(), Some("motherbee"));
        std::fs::write(dir.join("hive.yaml"), "role: motherbee\n").unwrap();
        assert!(load_hive(&dir).is_err(), "no hive_id");
        let _ = std::fs::remove_dir_all(dir);
        assert!(load_hive(Path::new("/nonexistent/fluxbee")).is_err());
    }

    /// Its name, its identity and its connection: `SY.<x>@<hive>`, the system ILK of that name,
    /// and the router under its base name with its UUID among the SY nodes'.
    #[test]
    fn the_node_is_named_and_connected_as_an_sy_node() {
        let node = SyNode::on_hive("SY.cloud", "motherbee");
        assert_eq!(node.name, "SY.cloud@motherbee");
        assert_eq!(
            node.ilk(),
            fluxbee_sdk::deterministic_system_ilk_id("SY.cloud@motherbee")
        );
        let config = node.router_config("0.1.0");
        assert_eq!(config.name, "SY.cloud");
        assert_eq!(config.uuid_persistence_dir, Path::new(UUID_DIR));
        assert_eq!(config.uuid_mode, NodeUuidMode::Persistent);
        assert_eq!(config.router_socket, Path::new(ROUTER_SOCKET_DIR));
        assert_eq!(config.config_dir, Path::new(CONFIG_DIR));
    }
}
