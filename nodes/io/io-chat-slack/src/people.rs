//! Who a Slack user is (docs/io/io-slack-v1.md §2 item 8, §9): their address in the channel, the
//! name Slack shows, and their email when Slack answers for it. Asked of Slack (`users.info`) the
//! first time the node meets a user, or by their email (`users.lookupByEmail`) when the ED writes
//! first to someone the node never met (§10), and kept an hour in memory.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use io_skeleton::serde_json::Value;

use crate::web::{Trouble, Web};

/// How long what Slack said of a user is kept before it is asked again.
const KEPT: Duration = Duration::from_secs(60 * 60);
/// The users kept at most: past it, those asked longest ago go.
const KEPT_MAX: usize = 10_000;

/// A user of Slack's, as the node needs them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// Their address in the channel: their workspace and their user (§2, item 12).
    pub address: String,
    /// The name Slack shows for them. Never their job title (§2, item 8).
    pub name: Option<String>,
    /// Their email, only when Slack answers for it (§9, point 1): Slack marks it confirmed, they
    /// are a full member (no guest), and of the app's own workspace.
    pub email: Option<String>,
    /// A bot's user, not a person's.
    pub program: bool,
    /// A deactivated account.
    pub gone: bool,
}

/// Slack's user object, read. None for one that names no user.
pub fn person(user: &Value, own_team: &str) -> Option<Person> {
    let text = |value: &Value| {
        value
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    let flag = |name: &str| user[name].as_bool() == Some(true);
    let id = text(&user["id"])?;
    let team = text(&user["team_id"]).unwrap_or_else(|| own_team.to_string());
    let profile = &user["profile"];
    let name = text(&profile["real_name"])
        .or_else(|| text(&user["real_name"]))
        .or_else(|| text(&profile["display_name"]))
        .or_else(|| text(&user["name"]));
    let program = flag("is_bot");
    let gone = flag("deleted");
    let answered_for = flag("is_email_confirmed")
        && !flag("is_restricted")
        && !flag("is_ultra_restricted")
        && !flag("is_stranger")
        && !program
        && !gone
        && team == own_team;
    Some(Person {
        address: format!("{team}/{id}"),
        name,
        email: text(&profile["email"]).filter(|_| answered_for),
        program,
        gone,
    })
}

/// The users the node met, as Slack told of them.
#[derive(Default)]
pub struct People {
    known: Mutex<HashMap<String, (Person, Instant)>>,
}

impl People {
    /// Who `user` is: as kept, or asked of Slack.
    pub async fn of(
        &self,
        web: &Web,
        bot_token: &str,
        own_team: &str,
        user: &str,
    ) -> Result<Person, Trouble> {
        if let Some(person) = self.kept(user) {
            return Ok(person);
        }
        let told = web.user(bot_token, user).await?;
        let person = person(&told, own_team).ok_or_else(|| Trouble::Answered {
            method: "users.info",
            error: "user_not_found".to_string(),
        })?;
        self.keep(user, person.clone());
        Ok(person)
    }

    /// Who has `email` in the workspace, as Slack says (`users.lookupByEmail`): kept as any user
    /// the node met. None when Slack knows nobody by it.
    pub async fn by_email(
        &self,
        web: &Web,
        bot_token: &str,
        own_team: &str,
        email: &str,
    ) -> Result<Option<Person>, Trouble> {
        let Some(told) = web.user_by_email(bot_token, email).await? else {
            return Ok(None);
        };
        let Some(person) = person(&told, own_team) else {
            return Ok(None);
        };
        if let Some(user) = told["id"].as_str().map(str::trim) {
            self.keep(user, person.clone());
        }
        Ok(Some(person))
    }

    /// The name kept for `user`, when Slack was asked of them within the hour.
    pub fn name_of(&self, user: &str) -> Option<String> {
        self.kept(user).and_then(|person| person.name)
    }

    fn kept(&self, user: &str) -> Option<Person> {
        let known = self.lock();
        known
            .get(user)
            .filter(|(_, at)| at.elapsed() < KEPT)
            .map(|(person, _)| person.clone())
    }

    fn keep(&self, user: &str, person: Person) {
        let mut known = self.lock();
        if known.len() >= KEPT_MAX {
            known.retain(|_, (_, at)| at.elapsed() < KEPT);
        }
        if known.len() >= KEPT_MAX {
            known.clear();
        }
        known.insert(user.to_string(), (person, Instant::now()));
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, (Person, Instant)>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use io_skeleton::serde_json::json;

    const TEAM: &str = "T0123";

    fn member() -> Value {
        json!({
            "id": "U1", "team_id": TEAM, "name": "ana", "real_name": "Ana López",
            "is_email_confirmed": true, "is_restricted": false, "is_ultra_restricted": false,
            "is_bot": false, "deleted": false,
            "profile": {"real_name": "Ana López", "display_name": "anita", "title": "CFO",
                        "email": "ana@lab.test"},
        })
    }

    fn with(change: Value) -> Value {
        let mut user = member();
        if let (Some(user), Some(change)) = (user.as_object_mut(), change.as_object()) {
            for (name, value) in change {
                user.insert(name.clone(), value.clone());
            }
        }
        user
    }

    #[test]
    fn a_full_member_brings_their_address_their_name_and_their_confirmed_email() {
        let ana = person(&member(), TEAM).expect("a person");
        assert_eq!(ana.address, "T0123/U1");
        assert_eq!(ana.name.as_deref(), Some("Ana López"), "never the title");
        assert_eq!(ana.email.as_deref(), Some("ana@lab.test"));
        assert!(!ana.program && !ana.gone);
    }

    #[test]
    fn slack_answers_for_an_email_only_when_it_is_confirmed_of_a_full_member_of_its_workspace() {
        for change in [
            json!({"is_email_confirmed": false}),
            json!({"is_email_confirmed": null}),
            json!({"is_restricted": true}),
            json!({"is_ultra_restricted": true}),
            json!({"is_stranger": true}),
            json!({"team_id": "T9999"}),
            json!({"is_bot": true}),
            json!({"deleted": true}),
        ] {
            let who = person(&with(change.clone()), TEAM).expect("a person");
            assert_eq!(who.email, None, "{change}");
            assert_eq!(who.name.as_deref(), Some("Ana López"), "{change}");
        }
        // Someone of another workspace keeps their own workspace in their address.
        let other = person(&with(json!({"team_id": "T9999"})), TEAM).expect("a person");
        assert_eq!(other.address, "T9999/U1");
        assert!(
            person(&with(json!({"is_bot": true})), TEAM)
                .expect("a person")
                .program
        );
        assert!(
            person(&with(json!({"deleted": true})), TEAM)
                .expect("a person")
                .gone
        );
    }

    #[test]
    fn a_name_is_the_real_one_then_the_shown_one_then_the_handle() {
        let no_real = with(json!({"real_name": "", "profile": {"display_name": "anita"}}));
        assert_eq!(
            person(&no_real, TEAM).expect("a person").name.as_deref(),
            Some("anita")
        );
        let handle = with(json!({"real_name": null, "profile": {}}));
        assert_eq!(
            person(&handle, TEAM).expect("a person").name.as_deref(),
            Some("ana")
        );
        let none = json!({"id": "U2"});
        let nobody = person(&none, TEAM).expect("a person");
        assert_eq!(nobody.name, None);
        assert_eq!(
            nobody.address, "T0123/U2",
            "its team is the app's when none is named"
        );
        assert_eq!(nobody.email, None);
        assert!(person(&json!({"name": "ana"}), TEAM).is_none(), "no user");
    }

    #[test]
    fn what_slack_said_of_a_user_is_kept() {
        let people = People::default();
        assert_eq!(people.name_of("U1"), None);
        people.keep("U1", person(&member(), TEAM).expect("a person"));
        assert_eq!(people.name_of("U1").as_deref(), Some("Ana López"));
        assert_eq!(
            people.kept("U1").expect("kept").email.as_deref(),
            Some("ana@lab.test")
        );
        assert_eq!(people.kept("U2"), None);
    }
}
