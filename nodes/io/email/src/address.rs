//! A mail's people, and the ED's own address in its forms.

use serde::{Deserialize, Serialize};

/// The most bytes an address may have: identity's limit, and the IO skeleton's.
pub const ADDRESS_MAX_BYTES: usize = 255;

/// A person in a mail: an address in lowercase, as identity keeps it, and the name the mail gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Addr {
    pub address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Addr {
    /// `address` trimmed and in lowercase, with `name` when it has text.
    pub fn new(address: &str, name: Option<&str>) -> Self {
        Self {
            address: address.trim().to_lowercase(),
            name: name
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string),
        }
    }

    /// As a mail shows it to a person: `Name <address>`, or the address alone.
    pub fn display(&self) -> String {
        match &self.name {
            Some(name) => format!("{name} <{}>", self.address),
            None => self.address.clone(),
        }
    }
}

/// Whether `address` is the ED's own: its mailbox, its `local+tag@domain` forms too, which Google
/// and cPanel deliver to the same mailbox (§8).
pub fn is_ed(address: &str, ed: &str) -> bool {
    match (mailbox(address), mailbox(ed)) {
        (Some(address), Some(ed)) => address == ed,
        _ => false,
    }
}

/// Whether `address` names one mailbox, as a header carries it: a local part and a domain around one
/// `@`, no space or control character, at most `ADDRESS_MAX_BYTES`.
pub(crate) fn is_address(address: &str) -> bool {
    let address = address.trim();
    address.len() <= ADDRESS_MAX_BYTES
        && address.matches('@').count() == 1
        && !address.chars().any(|c| c.is_whitespace() || c.is_control())
        && mailbox(address).is_some()
}

/// The mailbox an address names: its local part without a `+tag`, and its domain, in lowercase.
fn mailbox(address: &str) -> Option<(String, String)> {
    let address = address.trim().to_lowercase();
    let (local, domain) = address.rsplit_once('@')?;
    let local = local.split('+').next().unwrap_or(local);
    if local.is_empty() || domain.is_empty() {
        return None;
    }
    Some((local.to_string(), domain.to_string()))
}

/// An address's local part, in lowercase.
pub(crate) fn local_part(address: &str) -> String {
    let address = address.trim().to_lowercase();
    match address.rsplit_once('@') {
        Some((local, _)) => local.to_string(),
        None => address,
    }
}

/// An address's domain, in lowercase.
pub(crate) fn domain(address: &str) -> Option<String> {
    let (_, domain) = address.trim().rsplit_once('@')?;
    let domain = domain.trim().to_lowercase();
    (!domain.is_empty()).then_some(domain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eds_address_counts_with_its_tags_and_capitals() {
        let ed = "Laura@Lab.Test";
        assert!(is_ed("laura@lab.test", ed));
        assert!(is_ed("LAURA+ventas@lab.test", ed));
        assert!(!is_ed("laura@other.test", ed));
        assert!(!is_ed("lauram@lab.test", ed));
        assert!(!is_ed("not an address", ed));
    }

    #[test]
    fn a_mail_address_is_one_mailbox() {
        assert!(is_address(" Sur+Ventas@Lab.Test "));
        for wrong in [
            "sur",
            "sur@",
            "@lab.test",
            "sur@lab@test",
            "laura sur@lab.test",
            "sur@lab.test\r\nBcc: x@y.test",
        ] {
            assert!(!is_address(wrong), "{wrong}");
        }
        assert!(!is_address(&format!("{}@lab.test", "a".repeat(250))));
    }

    #[test]
    fn a_person_shows_with_the_name_the_mail_gives() {
        let named = Addr::new(" Juan@Client.Example ", Some(" Juan Pérez "));
        assert_eq!(named.address, "juan@client.example");
        assert_eq!(named.display(), "Juan Pérez <juan@client.example>");
        assert_eq!(
            Addr::new("ana@x.example", Some("  ")).display(),
            "ana@x.example"
        );
    }
}
