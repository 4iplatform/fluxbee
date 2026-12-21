//! The EDs' mailboxes on Fluxbee's mail server (docs/ed-system-mailbox-v1.md).
//!
//! One server takes the mail of `@ed.fluxbee.ai` for every installation. This crate is the small service
//! on that server that each installation's SY.admin calls to make, delete and list the mailboxes of its
//! EDs. Its guard (§2): it listens on the internal network alone, it answers an installation only by
//! that installation's key, and each mailbox is the installation's that made it.
//!
//! - [`Config`]: the service's file: where it listens, the domain, Dovecot's users file and the mail's
//!   directory, the command that hashes a password and the one run after each change, and the
//!   installations it serves, each by the SHA-256 of its key (the key itself never reaches this server).
//! - [`Mailboxes`]: the mailboxes, as Dovecot's users file holds them, and this service's record of
//!   each one's installation and of the addresses held after a deletion.
//!
//! A password is never logged, written or kept: Dovecot's file holds its hash alone.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// The names a mailbox may not take: the ones a mail domain keeps for itself.
pub const RESERVED_NAMES: &[&str] = &[
    "abuse",
    "admin",
    "administrator",
    "hostmaster",
    "mailer-daemon",
    "no-reply",
    "noreply",
    "postmaster",
    "root",
    "security",
    "webmaster",
];

/// The service's configuration file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// An address of the internal network and a port, such as `10.10.10.70:8790`. Never an
    /// unspecified address (`0.0.0.0`, `::`): the service is not open outside (§2.1).
    pub listen: String,
    /// The domain whose mailboxes it makes, such as `ed.fluxbee.ai`.
    pub domain: String,
    /// Dovecot's users file: one line per mailbox, `address:hash:uid:gid::home::`.
    pub users_file: PathBuf,
    /// The mail's root: a mailbox's mail is in `<mail_root>/<domain>/<name>`.
    pub mail_root: PathBuf,
    /// The owner of the mail's directories.
    pub mail_uid: u32,
    pub mail_gid: u32,
    /// The command that hashes a password: it reads it twice from its input, a line each, and
    /// writes the hash as its last line (Dovecot's `doveadm pw -s SHA512-CRYPT`).
    pub hash_command: Vec<String>,
    /// The command run after each change of the users file, so the mail server takes it (on the
    /// lab's server, `fb-mailbox rebuild`, which writes Postfix's map from it). Empty: none.
    #[serde(default)]
    pub after_change: Vec<String>,
    /// This service's record of the mailboxes it made.
    pub state_file: PathBuf,
    /// The installations it serves.
    #[serde(default)]
    pub installations: Vec<Installation>,
}

/// An installation the service serves: its name, and the SHA-256 of its key, 64 lowercase hex.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Installation {
    pub name: String,
    pub key_sha256: String,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text =
            fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let config: Config =
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        config.check()?;
        Ok(config)
    }

    /// What a configuration must be for the service to start.
    pub fn check(&self) -> Result<()> {
        let addr: std::net::SocketAddr = self
            .listen
            .parse()
            .map_err(|_| anyhow!("listen must be an address and a port: '{}'", self.listen))?;
        if addr.ip().is_unspecified() {
            bail!(
                "listen must name an address of the internal network, not {} (the service is never open outside)",
                addr.ip()
            );
        }
        if !valid_domain(&self.domain) {
            bail!("domain is not a domain name: '{}'", self.domain);
        }
        if self.hash_command.is_empty() {
            bail!("hash_command is empty");
        }
        let mut names = std::collections::BTreeSet::new();
        for installation in &self.installations {
            if !valid_installation_name(&installation.name) {
                bail!(
                    "an installation's name is not valid: '{}'",
                    installation.name
                );
            }
            if !valid_sha256_hex(&installation.key_sha256) {
                bail!(
                    "installation '{}': key_sha256 must be 64 lowercase hex",
                    installation.name
                );
            }
            if !names.insert(installation.name.as_str()) {
                bail!("installation '{}' is listed twice", installation.name);
            }
        }
        Ok(())
    }

    /// The configuration of Fluxbee's mail server as the lab's setup makes it: Dovecot's users file
    /// `/etc/dovecot/users`, the mail in `/var/mail/vhosts` owned by uid and gid 5000, passwords hashed by
    /// `doveadm`, and `fb-mailbox rebuild` to write Postfix's map after a change. No installation yet.
    pub fn for_mail_server(listen: &str, domain: &str) -> Self {
        Config {
            listen: listen.to_string(),
            domain: domain.to_ascii_lowercase(),
            users_file: PathBuf::from("/etc/dovecot/users"),
            mail_root: PathBuf::from("/var/mail/vhosts"),
            mail_uid: 5000,
            mail_gid: 5000,
            hash_command: ["/usr/bin/doveadm", "pw", "-s", "SHA512-CRYPT"]
                .map(str::to_string)
                .to_vec(),
            after_change: ["/usr/local/sbin/fb-mailbox", "rebuild"]
                .map(str::to_string)
                .to_vec(),
            state_file: PathBuf::from("/var/lib/fb-ed-mailbox/state.json"),
            installations: Vec::new(),
        }
    }

    /// Writes the file again with its installations, readable by its owner alone.
    pub fn save(&self, path: &Path) -> Result<()> {
        self.check()?;
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        write_replacing(path, text.as_bytes(), Some(0o600))
    }

    /// Whom a key belongs to: the installation whose key's SHA-256 it matches, compared in constant
    /// time.
    pub fn installation_for(&self, key: &str) -> Option<&str> {
        let presented = Sha256::digest(key.as_bytes());
        self.installations
            .iter()
            .find(|installation| {
                hex::decode(&installation.key_sha256)
                    .map(|known| bool::from(known.as_slice().ct_eq(presented.as_slice())))
                    .unwrap_or(false)
            })
            .map(|installation| installation.name.as_str())
    }
}

/// A mailbox's state in this service's record.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MailboxState {
    /// It exists and takes mail.
    Active,
    /// It was deleted; its address stays its installation's, which alone can give it again.
    Held,
}

/// What the service keeps of a mailbox it made.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Record {
    pub installation: String,
    pub state: MailboxState,
    pub made_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    mailboxes: BTreeMap<String, Record>,
}

/// Why a request was refused. The code is what the service answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The name is not a mailbox name.
    InvalidName,
    /// A name the domain keeps for itself.
    Reserved,
    /// The password is not one the service takes.
    InvalidPassword,
    /// The address is another's: a mailbox that exists, or one another installation holds.
    Taken,
    /// No mailbox of that address exists.
    NotFound,
    /// The mailbox is another installation's.
    NotYours,
    /// The server failed; nothing changed.
    Server(String),
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::InvalidName => "INVALID_NAME",
            Refusal::Reserved => "RESERVED",
            Refusal::InvalidPassword => "INVALID_PASSWORD",
            Refusal::Taken => "TAKEN",
            Refusal::NotFound => "NOT_FOUND",
            Refusal::NotYours => "NOT_YOURS",
            Refusal::Server(_) => "SERVER_ERROR",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Refusal::InvalidName => "a mailbox's name is 1 to 64 of a-z, 0-9, '.', '_' and '-', starting with a letter or a digit, with no '..' and no '.' at its end".to_string(),
            Refusal::Reserved => "that name is kept by the domain".to_string(),
            Refusal::InvalidPassword => "a password is 16 to 128 printable characters, with no space and no ':'".to_string(),
            Refusal::Taken => "that address is taken".to_string(),
            Refusal::NotFound => "no mailbox of that address exists".to_string(),
            Refusal::NotYours => "that mailbox is another installation's".to_string(),
            Refusal::Server(detail) => format!("the server failed, nothing changed: {detail}"),
        }
    }
}

/// A mailbox as an installation's listing shows it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Listed {
    pub address: String,
    #[serde(flatten)]
    pub record: Record,
}

/// The mailboxes of the domain, as Dovecot's users file holds them, and this service's record.
pub struct Mailboxes {
    config: Config,
    state: State,
}

impl Mailboxes {
    pub fn open(config: Config) -> Result<Self> {
        let state = match fs::read_to_string(&config.state_file) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("parsing {}", config.state_file.display()))?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => State::default(),
            Err(err) => {
                return Err(err).with_context(|| format!("reading {}", config.state_file.display()))
            }
        };
        Ok(Self { config, state })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// The installation's mailboxes, active and held, by address.
    pub fn list(&self, installation: &str) -> Vec<Listed> {
        self.state
            .mailboxes
            .iter()
            .filter(|(_, record)| record.installation == installation)
            .map(|(address, record)| Listed {
                address: address.clone(),
                record: record.clone(),
            })
            .collect()
    }

    /// Makes the mailbox `<name>@<domain>` for `installation`, with `password`. An address that
    /// exists, or that another installation holds, is `Taken`; one this installation holds is made
    /// again. Answers the address.
    pub fn make(
        &mut self,
        installation: &str,
        name: &str,
        password: &str,
    ) -> Result<String, Refusal> {
        let name = name.trim().to_ascii_lowercase();
        if !valid_name(&name) {
            return Err(Refusal::InvalidName);
        }
        if RESERVED_NAMES.contains(&name.as_str()) {
            return Err(Refusal::Reserved);
        }
        if !valid_password(password) {
            return Err(Refusal::InvalidPassword);
        }
        let address = format!("{name}@{}", self.config.domain);
        match self.state.mailboxes.get(&address) {
            Some(record)
                if record.state == MailboxState::Held && record.installation == installation => {}
            Some(_) => return Err(Refusal::Taken),
            None => {}
        }
        let before = self.read_users().map_err(server)?;
        if before
            .iter()
            .any(|line| line_address(line) == Some(address.as_str()))
        {
            // A mailbox this service did not make (one made by hand), or one left behind.
            return Err(Refusal::Taken);
        }
        let hash = self.hash(password).map_err(server)?;
        self.ensure_domain_dir().map_err(server)?;
        let home = self.config.mail_root.join(&self.config.domain).join(&name);
        let line = format!(
            "{address}:{hash}:{}:{}::{}::",
            self.config.mail_uid,
            self.config.mail_gid,
            home.display()
        );
        let mut after = before.clone();
        after.push(line);
        self.commit_users(&before, &after)?;
        let previous = self.state.mailboxes.insert(
            address.clone(),
            Record {
                installation: installation.to_string(),
                state: MailboxState::Active,
                made_at_ms: now_ms(),
                deleted_at_ms: None,
            },
        );
        if let Err(err) = self.save_state() {
            match previous {
                Some(record) => self.state.mailboxes.insert(address.clone(), record),
                None => self.state.mailboxes.remove(&address),
            };
            let _ = self.commit_users(&after, &before);
            return Err(server(err));
        }
        Ok(address)
    }

    /// Deletes the installation's mailbox `address` with its mail; the address stays held by the
    /// installation.
    pub fn delete(&mut self, installation: &str, address: &str) -> Result<(), Refusal> {
        let address = address.trim().to_ascii_lowercase();
        let record = match self.state.mailboxes.get(&address) {
            Some(record) if record.state == MailboxState::Active => record.clone(),
            _ => return Err(Refusal::NotFound),
        };
        if record.installation != installation {
            return Err(Refusal::NotYours);
        }
        let Some(name) = address.strip_suffix(&format!("@{}", self.config.domain)) else {
            return Err(Refusal::NotFound);
        };
        let before = self.read_users().map_err(server)?;
        let after: Vec<String> = before
            .iter()
            .filter(|line| line_address(line) != Some(address.as_str()))
            .cloned()
            .collect();
        self.commit_users(&before, &after)?;
        let held = Record {
            state: MailboxState::Held,
            deleted_at_ms: Some(now_ms()),
            ..record.clone()
        };
        self.state.mailboxes.insert(address.clone(), held);
        if let Err(err) = self.save_state() {
            self.state.mailboxes.insert(address.clone(), record);
            let _ = self.commit_users(&after, &before);
            return Err(server(err));
        }
        // Its mail goes last: once the mailbox is gone and its record says so.
        let home = self.config.mail_root.join(&self.config.domain).join(name);
        match fs::remove_dir_all(&home) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => tracing::warn!(
                address = %address,
                error = %err,
                "the mailbox is deleted but its mail's directory could not be removed"
            ),
        }
        Ok(())
    }

    fn read_users(&self) -> Result<Vec<String>> {
        match fs::read_to_string(&self.config.users_file) {
            Ok(text) => Ok(text
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(str::to_string)
                .collect()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(err) => {
                Err(err).with_context(|| format!("reading {}", self.config.users_file.display()))
            }
        }
    }

    /// Writes `after` as the users file and runs the after-change command; if either fails, the
    /// file goes back to `before`.
    fn commit_users(&self, before: &[String], after: &[String]) -> Result<(), Refusal> {
        let write = |lines: &[String]| -> Result<()> {
            let mut text = lines.join("\n");
            if !text.is_empty() {
                text.push('\n');
            }
            write_replacing(&self.config.users_file, text.as_bytes(), None)
        };
        write(after).map_err(server)?;
        if let Err(err) = self.after_change() {
            let _ = write(before);
            let _ = self.after_change();
            return Err(server(err));
        }
        Ok(())
    }

    fn after_change(&self) -> Result<()> {
        let Some((program, args)) = self.config.after_change.split_first() else {
            return Ok(());
        };
        let output = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .with_context(|| format!("running {program}"))?;
        if !output.status.success() {
            bail!("{program} ended with {}", output.status);
        }
        Ok(())
    }

    fn hash(&self, password: &str) -> Result<String> {
        let (program, args) = self
            .config
            .hash_command
            .split_first()
            .ok_or_else(|| anyhow!("hash_command is empty"))?;
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("running {program}"))?;
        {
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| anyhow!("no input to {program}"))?;
            stdin.write_all(format!("{password}\n{password}\n").as_bytes())?;
        }
        let output = child.wait_with_output()?;
        if !output.status.success() {
            bail!("{program} ended with {}", output.status);
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let hash = text
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default();
        if !hash.starts_with('{') || hash.contains(':') || hash.contains(char::is_whitespace) {
            bail!("{program} gave no hash");
        }
        Ok(hash.to_string())
    }

    fn ensure_domain_dir(&self) -> Result<()> {
        let dir = self.config.mail_root.join(&self.config.domain);
        if dir.is_dir() {
            return Ok(());
        }
        fs::create_dir_all(&dir).with_context(|| format!("making {}", dir.display()))?;
        std::os::unix::fs::chown(&dir, Some(self.config.mail_uid), Some(self.config.mail_gid))
            .with_context(|| format!("giving {} to the mail's owner", dir.display()))?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        Ok(())
    }

    fn save_state(&self) -> Result<()> {
        let mut text = serde_json::to_string_pretty(&self.state)?;
        text.push('\n');
        write_replacing(&self.config.state_file, text.as_bytes(), Some(0o600))
    }
}

fn server(err: anyhow::Error) -> Refusal {
    Refusal::Server(format!("{err:#}"))
}

/// The address a users file's line is of: what comes before its first ':'.
fn line_address(line: &str) -> Option<&str> {
    line.split_once(':').map(|(address, _)| address.trim())
}

/// Replaces `path`'s contents by writing a file beside it and renaming it over: a reader sees the
/// old file or the new one, never half of one. The new file keeps the old one's mode and owner, or
/// takes `new_mode` when there was none (or always, when given and the file is new).
fn write_replacing(path: &Path, contents: &[u8], new_mode: Option<u32>) -> Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| anyhow!("{} names no file", path.display()))?
        .to_string_lossy()
        .into_owned();
    let tmp = path.with_file_name(format!(".{name}.new-{}", std::process::id()));
    let existing = fs::metadata(path).ok();
    {
        let mut file =
            fs::File::create(&tmp).with_context(|| format!("writing {}", tmp.display()))?;
        file.write_all(contents)?;
        file.sync_all()?;
    }
    let result = place_over(&tmp, path, existing.as_ref(), new_mode);
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Gives `tmp` the mode and owner it takes, then renames it over `path`.
fn place_over(
    tmp: &Path,
    path: &Path,
    existing: Option<&fs::Metadata>,
    new_mode: Option<u32>,
) -> Result<()> {
    match existing {
        Some(meta) => {
            fs::set_permissions(tmp, fs::Permissions::from_mode(meta.mode() & 0o7777))?;
            std::os::unix::fs::chown(tmp, Some(meta.uid()), Some(meta.gid()))?;
        }
        None => {
            if let Some(mode) = new_mode {
                fs::set_permissions(tmp, fs::Permissions::from_mode(mode))?;
            }
        }
    }
    fs::rename(tmp, path).with_context(|| format!("replacing {}", path.display()))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or_default()
}

/// A mailbox's name: 1 to 64 of a-z, 0-9, '.', '_' and '-', starting with a letter or a digit, with
/// no ".." and no '.' at its end.
pub fn valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes[0].is_ascii_alphanumeric()
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
        && !name.contains("..")
        && !name.ends_with('.')
}

/// A password the service takes: 16 to 128 printable ASCII characters, with no space and no ':'
/// (the users file's separator).
pub fn valid_password(password: &str) -> bool {
    (16..=128).contains(&password.len())
        && password.bytes().all(|b| b.is_ascii_graphic() && b != b':')
}

fn valid_domain(domain: &str) -> bool {
    !domain.is_empty()
        && domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
}

/// An installation's name: 1 to 64 of a-z, 0-9 and '-'.
pub fn valid_installation_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// 64 lowercase hex: a SHA-256 as the configuration writes it.
pub fn valid_sha256_hex(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The SHA-256 of a key, as the configuration lists it.
pub fn key_sha256(key: &str) -> String {
    hex::encode(Sha256::digest(key.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lab {
        root: PathBuf,
    }

    impl Lab {
        fn new(tag: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "fb-ed-mailbox-{tag}-{}-{}",
                std::process::id(),
                now_ms()
            ));
            fs::create_dir_all(root.join("mail")).unwrap();
            fs::write(
                root.join("users"),
                "postmaster@ed.example.org:{SHA512-CRYPT}$6$x:5000:5000::/var/mail/vhosts/ed.example.org/postmaster::\n",
            )
            .unwrap();
            Self { root }
        }

        fn config(&self) -> Config {
            let meta = fs::metadata(&self.root).unwrap();
            Config {
                listen: "127.0.0.1:8790".to_string(),
                domain: "ed.example.org".to_string(),
                users_file: self.root.join("users"),
                mail_root: self.root.join("mail"),
                mail_uid: meta.uid(),
                mail_gid: meta.gid(),
                // Reads the password twice and answers a hash of the first line's length, as
                // `doveadm pw` answers a hash; never the password itself.
                hash_command: vec![
                    "sh".to_string(),
                    "-c".to_string(),
                    "read a; read b; [ \"$a\" = \"$b\" ] && echo \"{SHA512-CRYPT}\\$6\\$${#a}\""
                        .to_string(),
                ],
                after_change: vec![
                    "sh".to_string(),
                    "-c".to_string(),
                    format!("touch {}", self.root.join("rebuilt").display()),
                ],
                state_file: self.root.join("state.json"),
                installations: vec![
                    Installation {
                        name: "acme".to_string(),
                        key_sha256: key_sha256("acme-key-0123456789"),
                    },
                    Installation {
                        name: "beta".to_string(),
                        key_sha256: key_sha256("beta-key-0123456789"),
                    },
                ],
            }
        }

        fn users(&self) -> String {
            fs::read_to_string(self.root.join("users")).unwrap()
        }
    }

    impl Drop for Lab {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    const PASSWORD: &str = "Abcdefghij0123456789";

    #[test]
    fn a_key_finds_its_installation_and_nothing_else_does() {
        let lab = Lab::new("keys");
        let config = lab.config();
        assert_eq!(config.installation_for("acme-key-0123456789"), Some("acme"));
        assert_eq!(config.installation_for("beta-key-0123456789"), Some("beta"));
        assert_eq!(config.installation_for("acme-key-012345678"), None);
        assert_eq!(config.installation_for(""), None);
    }

    #[test]
    fn the_service_never_listens_on_every_address() {
        let lab = Lab::new("listen");
        let mut config = lab.config();
        assert!(config.check().is_ok());
        config.listen = "0.0.0.0:8790".to_string();
        assert!(config.check().is_err());
        config.listen = "[::]:8790".to_string();
        assert!(config.check().is_err());
        config.listen = "10.10.10.70:8790".to_string();
        assert!(config.check().is_ok());
        config.installations.push(config.installations[0].clone());
        assert!(config.check().is_err(), "an installation listed twice");
    }

    #[test]
    fn a_mailbox_is_made_listed_deleted_and_held_by_its_installation() {
        let lab = Lab::new("cycle");
        let mut boxes = Mailboxes::open(lab.config()).unwrap();
        let address = boxes.make("acme", "Pepita", PASSWORD).unwrap();
        assert_eq!(address, "pepita@ed.example.org");
        let users = lab.users();
        assert!(users.contains("pepita@ed.example.org:{SHA512-CRYPT}$6$20:"));
        assert!(!users.contains(PASSWORD), "the password is never written");
        assert!(users.starts_with("postmaster@"), "the other lines stay");
        assert!(
            lab.root.join("rebuilt").exists(),
            "the after-change command ran"
        );
        assert_eq!(boxes.list("acme").len(), 1);
        assert!(boxes.list("beta").is_empty());

        // Another installation, or the same, cannot take an active mailbox.
        assert_eq!(boxes.make("beta", "pepita", PASSWORD), Err(Refusal::Taken));
        assert_eq!(boxes.make("acme", "pepita", PASSWORD), Err(Refusal::Taken));
        // Nor delete another's.
        assert_eq!(
            boxes.delete("beta", "pepita@ed.example.org"),
            Err(Refusal::NotYours)
        );

        fs::create_dir_all(lab.root.join("mail/ed.example.org/pepita/cur")).unwrap();
        boxes.delete("acme", "pepita@ed.example.org").unwrap();
        assert!(!lab.users().contains("pepita@"));
        assert!(
            !lab.root.join("mail/ed.example.org/pepita").exists(),
            "its mail goes with it"
        );
        let listed = boxes.list("acme");
        assert_eq!(listed[0].record.state, MailboxState::Held);
        assert!(listed[0].record.deleted_at_ms.is_some());
        assert_eq!(
            boxes.delete("acme", "pepita@ed.example.org"),
            Err(Refusal::NotFound)
        );

        // Held: another installation cannot take it; its own makes it again.
        assert_eq!(boxes.make("beta", "pepita", PASSWORD), Err(Refusal::Taken));
        boxes.make("acme", "pepita", PASSWORD).unwrap();
        assert!(lab.users().contains("pepita@ed.example.org:"));

        // The record survives a restart.
        let again = Mailboxes::open(lab.config()).unwrap();
        assert_eq!(again.list("acme")[0].record.state, MailboxState::Active);
    }

    #[test]
    fn a_mailbox_made_by_hand_is_taken_and_reserved_names_are_refused() {
        let lab = Lab::new("taken");
        let mut boxes = Mailboxes::open(lab.config()).unwrap();
        fs::write(
            lab.root.join("users"),
            format!(
                "{}laura@ed.example.org:{{SHA512-CRYPT}}$6$y:5000:5000::/x::\n",
                lab.users()
            ),
        )
        .unwrap();
        assert_eq!(boxes.make("acme", "laura", PASSWORD), Err(Refusal::Taken));
        assert_eq!(
            boxes.make("acme", "postmaster", PASSWORD),
            Err(Refusal::Reserved)
        );
        assert_eq!(
            boxes.make("acme", "pe..pa", PASSWORD),
            Err(Refusal::InvalidName)
        );
        assert_eq!(
            boxes.make("acme", "-pepa", PASSWORD),
            Err(Refusal::InvalidName)
        );
        assert_eq!(
            boxes.make("acme", "pepa@x", PASSWORD),
            Err(Refusal::InvalidName)
        );
        assert_eq!(
            boxes.make("acme", "pepa", "short"),
            Err(Refusal::InvalidPassword)
        );
        assert_eq!(
            boxes.make("acme", "pepa", "has:colon-0123456789"),
            Err(Refusal::InvalidPassword)
        );
        assert_eq!(
            boxes.make("acme", "pepa", "has space 0123456789"),
            Err(Refusal::InvalidPassword)
        );
        assert!(boxes.list("acme").is_empty());
    }

    #[test]
    fn a_failed_change_leaves_the_users_file_as_it_was() {
        let lab = Lab::new("rollback");
        let mut config = lab.config();
        config.after_change = vec!["false".to_string()];
        let before = lab.users();
        let mut boxes = Mailboxes::open(config).unwrap();
        assert!(matches!(
            boxes.make("acme", "pepita", PASSWORD),
            Err(Refusal::Server(_))
        ));
        assert_eq!(lab.users(), before);
        assert!(boxes.list("acme").is_empty());
    }

    #[test]
    fn a_hash_command_that_answers_no_hash_makes_nothing() {
        let lab = Lab::new("nohash");
        let mut config = lab.config();
        config.hash_command = vec!["sh".to_string(), "-c".to_string(), "cat".to_string()];
        let before = lab.users();
        let mut boxes = Mailboxes::open(config).unwrap();
        assert!(matches!(
            boxes.make("acme", "pepita", PASSWORD),
            Err(Refusal::Server(_))
        ));
        assert_eq!(
            lab.users(),
            before,
            "the password echoed back is never written"
        );
    }

    #[test]
    fn the_mail_servers_configuration_is_one_that_starts() {
        let config = Config::for_mail_server("10.10.10.70:8790", "ED.Fluxbee.ai");
        assert!(config.check().is_ok());
        assert_eq!(config.domain, "ed.fluxbee.ai");
        assert!(config.installations.is_empty());
        assert!(Config::for_mail_server("0.0.0.0:8790", "ed.fluxbee.ai")
            .check()
            .is_err());
    }

    #[test]
    fn the_configuration_is_saved_readable_by_its_owner_alone() {
        let lab = Lab::new("save");
        let config = lab.config();
        let path = lab.root.join("config.json");
        config.save(&path).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        assert_eq!(
            Config::load(&path).unwrap().installations,
            config.installations
        );
    }
}
