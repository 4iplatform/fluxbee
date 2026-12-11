//! Message-IDs: the ED's own, with a mark only its mailbox knows (§9), and a thread's ids.

use sha2::{Digest, Sha256};

/// How many ids an answer's `References` keeps: past it, the first and the last 19 (§9).
pub(crate) const REFERENCES_MAX: usize = 20;

/// A new Message-ID of the ED's, without its `<>`: `uuid.mark@domain`, with the domain of the ED's
/// address (§9). A conversation's root made by an open is one too (§11).
pub fn make_id(ed: &str) -> String {
    let uuid = uuid::Uuid::new_v4().to_string();
    let domain = crate::address::domain(ed).unwrap_or_else(|| "invalid".to_string());
    format!("{uuid}.{}@{domain}", mark(&uuid, ed))
}

/// Whether `id`, with or without its `<>`, is one the ED's mailbox made (`make_id`): what tells
/// that a thread carries one of the ED's own mails (§7).
pub fn is_own(id: &str, ed: &str) -> bool {
    let Some((left, _domain)) = bare(id).rsplit_once('@') else {
        return false;
    };
    let Some((uuid, given)) = left.rsplit_once('.') else {
        return false;
    };
    given.len() == 8 && uuid::Uuid::parse_str(uuid).is_ok() && mark(uuid, ed) == given
}

/// The mark: 8 hex of the SHA-256 of the uuid followed by the ED's address in lowercase, so an
/// address written with capitals gives the same mark (§9).
fn mark(uuid: &str, ed: &str) -> String {
    let digest = Sha256::digest(format!("{uuid}{}", ed.trim().to_lowercase()).as_bytes());
    digest[..4]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// An id without its `<>` and spaces.
pub(crate) fn bare(id: &str) -> &str {
    id.trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim()
}

/// The ids a mail names, the nearest first: the mail it answers, then its thread's from the last to
/// the first. Of a long thread, those an answer's `References` would keep.
pub(crate) fn nearest_first(in_reply_to: &[String], references: &[String]) -> Vec<String> {
    let answered = thread_ids(in_reply_to.iter().map(String::as_str));
    let thread = thread_ids(references.iter().map(String::as_str));
    answered
        .into_iter()
        .chain(thread.into_iter().rev())
        .collect()
}

/// `ids` each once, in their order, without the empty ones; past 20, the first and the last 19.
pub(crate) fn thread_ids<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for id in ids.into_iter().map(bare) {
        if !id.is_empty() && !kept.iter().any(|seen| seen == id) {
            kept.push(id.to_string());
        }
    }
    if kept.len() > REFERENCES_MAX {
        let last = kept.split_off(kept.len() - (REFERENCES_MAX - 1));
        kept.truncate(1);
        kept.extend(last);
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eds_ids_carry_its_mark_and_only_its_mailbox_knows_it() {
        let id = make_id("Laura@Lab.Test");
        assert!(id.ends_with("@lab.test"), "{id}");
        assert!(is_own(&id, "laura@lab.test"));
        assert!(is_own(&format!("<{id}>"), "LAURA@lab.test"));
        // Another ED of the same domain does not take it for its own.
        assert!(!is_own(&id, "pedro@lab.test"));
        // Nor is a mail client's id the ED's.
        assert!(!is_own("CAF=x1y2z3@mail.gmail.com", "laura@lab.test"));
        assert!(!is_own("1234.5678@lab.test", "laura@lab.test"));
    }

    #[test]
    fn a_mark_is_the_sha256_of_the_uuid_and_the_address_in_lowercase() {
        // Python's hashlib.sha256(b"<uuid>laura@lab.test").hexdigest()[:8] gives the same.
        let uuid = "6f1c2b8e-3d4a-4e5f-9a0b-1c2d3e4f5a6b";
        assert_eq!(mark(uuid, "Laura@Lab.Test"), "2337ffbd");
    }

    #[test]
    fn a_threads_ids_past_20_keep_the_first_and_the_last_19() {
        let ids: Vec<String> = (1..=25).map(|n| format!("<id{n}@x.example>")).collect();
        let kept = thread_ids(ids.iter().map(String::as_str));
        assert_eq!(kept.len(), 20);
        assert_eq!(kept[0], "id1@x.example");
        assert_eq!(kept[1], "id7@x.example");
        assert_eq!(kept[19], "id25@x.example");
        // Each once, and none empty.
        let kept = thread_ids(["<a@x>", "a@x", " ", "<b@x>"]);
        assert_eq!(kept, vec!["a@x", "b@x"]);
    }
}
