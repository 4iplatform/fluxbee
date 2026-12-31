//! The ED writes first to a person (docs/io/io-slack-v1.md §10, part 2). The node opens the DM
//! with them, by their address in the channel; and someone it has no address of is found by
//! their email, as a member of the node's workspace whose email Slack answers for. Nothing here
//! writes to the person: the ED's first message goes as any answer does (`dm`).

use io_skeleton::Writer;

use crate::people::{People, Person};
use crate::web::{Trouble, Web};

/// The identifier type the node finds its people by, beside their address in Slack: what the
/// contract declares, and what a member found is proven by.
pub const FINDS_BY: &str = "email";

/// The user of a person's address in the channel, their workspace and their user (§2, item 12).
/// Only one of the node's own workspace: its account opens a DM in no other. No address is said in
/// what it refuses.
pub fn user_of<'a>(address: &'a str, own_team: &str) -> Result<&'a str, String> {
    let parts = address.trim().split_once('/');
    let Some((team, user)) = parts.filter(|(team, user)| is_id(team) && is_id(user)) else {
        return Err("the address is no workspace and user of Slack's".to_string());
    };
    if team != own_team {
        return Err(
            "the person is of another Slack workspace than this connection's: its account opens \
             a DM in its own alone"
                .to_string(),
        );
    }
    Ok(user)
}

/// Opens the DM with `user`, of the node's workspace: the DM, as Slack names it. The one there is,
/// or a new one; nothing is written in it.
pub async fn open(web: &Web, token: &str, user: &str) -> Result<String, String> {
    web.open_dm(token, user)
        .await
        .map_err(|trouble| not_opened(&trouble))
}

/// The member of the workspace who has one of `known`, a person's emails in the order identity
/// would write to them: the first Slack answers for, said as the node says who writes. None when
/// Slack answers for nobody by any of them; an error when Slack could not be asked, which is not
/// "nobody".
pub async fn find(
    web: &Web,
    token: &str,
    people: &People,
    own_team: &str,
    known: &[String],
) -> Result<Option<Writer>, String> {
    for asked in known {
        let email = asked.trim();
        if !is_email(email) {
            continue;
        }
        let told = people
            .by_email(web, token, own_team, email)
            .await
            .map_err(|trouble| not_looked(&trouble))?;
        if let Some(writer) = told.and_then(|person| found(&person, email)) {
            return Ok(Some(writer));
        }
    }
    Ok(None)
}

/// Whom Slack gave for the email `asked`, as a writer: a person, no bot's user and no deactivated
/// account, whose email Slack answers for (confirmed, a full member, of the node's workspace:
/// `people`), and answers with the one asked. The email proves who they are, so one Slack does
/// not answer for finds nobody.
fn found(person: &Person, asked: &str) -> Option<Writer> {
    if person.program || person.gone {
        return None;
    }
    let answered = person.email.as_deref()?;
    if answered.trim().to_lowercase() != asked.trim().to_lowercase() {
        return None;
    }
    let mut writer = Writer::person(&person.address);
    if let Some(name) = &person.name {
        writer = writer.named(name);
    }
    Some(writer.proven(FINDS_BY, asked))
}

/// Whether `text` has the shape of one of Slack's ids: letters and digits alone. A list of users,
/// for which Slack would open a conversation of several, is none.
fn is_id(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|sign| sign.is_ascii_alphanumeric())
}

/// Whether `text` may be asked of Slack as an email.
fn is_email(text: &str) -> bool {
    text.contains('@') && !text.chars().any(char::is_whitespace)
}

/// Why Slack gave no DM, in words. No address is said.
fn not_opened(trouble: &Trouble) -> String {
    let what = match trouble.error() {
        Some("user_not_found") => "Slack knows no such user in this connection's workspace",
        Some("user_disabled") => "the person's account in Slack is deactivated",
        Some("user_not_visible") => "Slack does not let this connection's account see the person",
        Some("invalid_user_combination" | "restricted_action" | "access_denied") => {
            "Slack does not let this connection's account open a DM with the person"
        }
        _ => "Slack gave no DM with the person",
    };
    format!("{what} ({})", trouble.why())
}

/// Why Slack did not say who has an email, in words. No address is said.
fn not_looked(trouble: &Trouble) -> String {
    format!(
        "Slack did not say who has the person's email ({})",
        trouble.why()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const TEAM: &str = "T0123";

    fn member() -> Person {
        Person {
            address: "T0123/U1".to_string(),
            name: Some("Ana López".to_string()),
            email: Some("ana@lab.test".to_string()),
            program: false,
            gone: false,
        }
    }

    fn answered(method: &'static str, error: &str) -> Trouble {
        Trouble::Answered {
            method,
            error: error.to_string(),
        }
    }

    #[test]
    fn an_address_gives_its_user_only_in_the_nodes_own_workspace() {
        assert_eq!(user_of("T0123/U1", TEAM), Ok("U1"));
        assert_eq!(user_of("  T0123/U1 ", TEAM), Ok("U1"));
        let other = user_of("T9999/U1", TEAM).expect_err("another workspace");
        assert!(other.contains("another Slack workspace"), "{other}");
        assert!(
            !other.contains("T9999") && !other.contains("U1"),
            "no address is said: {other}"
        );
        // A list of users would open a conversation of several: it is no address.
        for odd in [
            "",
            "U1",
            "T0123/",
            "/U1",
            "T0123/U1,U2",
            "T0123/U1/U2",
            "T0123/U 1",
            "T0123 /U1",
        ] {
            let why = user_of(odd, TEAM).expect_err(odd);
            assert!(why.contains("no workspace and user"), "{odd}: {why}");
        }
    }

    #[test]
    fn a_member_is_found_by_the_email_slack_answers_for_them_with() {
        let found_ana = found(&member(), "Ana@Lab.Test").expect("found");
        assert_eq!(found_ana.address, "T0123/U1");
        assert_eq!(found_ana.name.as_deref(), Some("Ana López"));
        assert!(!found_ana.agent);
        let proven = found_ana.proven.expect("proven");
        assert_eq!(proven.kind, "email");
        assert_eq!(
            proven.identifier, "Ana@Lab.Test",
            "the one asked, as identity holds it"
        );
        let nameless = Person {
            name: None,
            ..member()
        };
        assert_eq!(found(&nameless, "ana@lab.test").expect("found").name, None);
    }

    #[test]
    fn whom_slack_does_not_answer_for_is_nobody() {
        // A bot's user, a deactivated account, an email Slack does not answer for (not confirmed,
        // a guest's, another workspace's: `people`), and an email that is not the one asked.
        let bot = Person {
            program: true,
            ..member()
        };
        let gone = Person {
            gone: true,
            ..member()
        };
        let unanswered = Person {
            email: None,
            ..member()
        };
        let ana = member();
        for (who, asked) in [
            (&bot, "ana@lab.test"),
            (&gone, "ana@lab.test"),
            (&unanswered, "ana@lab.test"),
            (&ana, "otra@lab.test"),
        ] {
            assert_eq!(found(who, asked), None, "{who:?} by {asked}");
        }
    }

    #[test]
    fn only_what_may_be_an_email_is_asked_of_slack() {
        assert!(is_email("ana@lab.test"));
        for odd in ["", "ana", "ana @lab.test", "+5491100000000"] {
            assert!(!is_email(odd), "{odd}");
        }
    }

    #[test]
    fn slacks_refusals_are_said_in_words_with_no_address() {
        let unknown = not_opened(&answered("conversations.open", "user_not_found"));
        assert!(unknown.contains("knows no such user"), "{unknown}");
        assert!(
            unknown.contains("conversations.open: user_not_found"),
            "{unknown}"
        );
        let gone = not_opened(&answered("conversations.open", "user_disabled"));
        assert!(gone.contains("deactivated"), "{gone}");
        let hidden = not_opened(&answered("conversations.open", "user_not_visible"));
        assert!(hidden.contains("account see the person"), "{hidden}");
        let barred = not_opened(&answered("conversations.open", "restricted_action"));
        assert!(
            barred.contains("account open a DM with the person"),
            "{barred}"
        );
        let other = not_opened(&answered("conversations.open", "internal_error"));
        assert!(other.contains("gave no DM"), "{other}");
        // A wait or an unreachable Slack is "could not look", never "nobody".
        let wait = not_looked(&Trouble::Wait(Duration::from_secs(30)));
        assert!(
            wait.contains("did not say who has") && wait.contains("wait 30 s"),
            "{wait}"
        );
        let lacks = not_opened(&Trouble::Refused(
            "Slack refused the member's token (missing_scope)".to_string(),
        ));
        assert!(lacks.contains("missing_scope"), "{lacks}");
    }
}
