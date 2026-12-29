//! What a message of Slack's is to the node (docs/io/io-slack-v1.md §9, part 3): a person's message
//! in a DM with the app, or one the node leaves alone. The same reading serves an event that came
//! by the socket and a message read again from a DM's history.

use io_skeleton::serde_json::Value;

use crate::ts::Ts;

/// Slackbot's user, in every workspace: it writes the app a DM when it is taken out of a channel.
pub const SLACKBOT: &str = "USLACKBOT";

/// A person's message in a DM, before the node knows who the person is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// The DM, as Slack names it.
    pub channel: String,
    /// Who wrote, as Slack names them in their workspace.
    pub user: String,
    pub ts: Ts,
    /// Its text, with Slack's codes.
    pub text: String,
    /// The names of the files that came with it. Files are read in a later stage.
    pub files: Vec<String>,
}

/// What a message is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    Piece(Piece),
    /// Left alone, and why.
    Not(&'static str),
}

/// An event of the Events API: a person's message in a DM with the app, or why it is not one.
pub fn event(event: &Value, bot_user: &str) -> Read {
    if event["type"].as_str() != Some("message") {
        return Read::Not("no message");
    }
    if event["channel_type"].as_str() != Some("im") {
        return Read::Not("not in a DM");
    }
    match text(event, "channel") {
        Some(channel) => message(event, &channel, bot_user),
        None => Read::Not("it names no conversation"),
    }
}

/// A message of the DM `channel`, as an event or a history gives it: a person's, or why it is not.
/// A bot is told later, by its user (a person who writes through an app carries a `bot_id` too).
pub fn message(message: &Value, channel: &str, bot_user: &str) -> Read {
    match message["subtype"].as_str() {
        // A person's: plain, with a file, a thread's reply also sent to the conversation, `/me`.
        None | Some("file_share" | "thread_broadcast" | "me_message") => {}
        Some("message_changed") => return Read::Not("an edit"),
        Some("message_deleted") => return Read::Not("a deletion"),
        Some("bot_message") => return Read::Not("a bot's"),
        Some(_) => return Read::Not("no message of a person's"),
    }
    if message["hidden"].as_bool() == Some(true) {
        return Read::Not("hidden");
    }
    let Some(user) = text(message, "user") else {
        return Read::Not("it names no writer");
    };
    if user == bot_user {
        return Read::Not("the app's own");
    }
    if user == SLACKBOT {
        return Read::Not("Slackbot's");
    }
    let Some(ts) = message["ts"].as_str().and_then(Ts::read) else {
        return Read::Not("it has no ts");
    };
    let files: Vec<String> = message["files"]
        .as_array()
        .map(|files| files.iter().map(file_name).collect())
        .unwrap_or_default();
    let written = message["text"].as_str().unwrap_or_default();
    if written.trim().is_empty() && files.is_empty() {
        return Read::Not("empty");
    }
    Read::Piece(Piece {
        channel: channel.to_string(),
        user,
        ts,
        text: written.to_string(),
        files,
    })
}

/// A file's name, as its writer sees it.
fn file_name(file: &Value) -> String {
    text(file, "name")
        .or_else(|| text(file, "title"))
        .unwrap_or_else(|| "a file".to_string())
}

fn text(value: &Value, name: &str) -> Option<String> {
    value[name]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use io_skeleton::serde_json::json;

    const BOT: &str = "U0BOT";

    fn dm(extra: Value) -> Value {
        let mut event = json!({
            "type": "message", "channel_type": "im", "channel": "D1", "user": "U1",
            "ts": "1700000000.000100", "text": "hola",
        });
        if let (Some(event), Some(extra)) = (event.as_object_mut(), extra.as_object()) {
            for (name, value) in extra {
                event.insert(name.clone(), value.clone());
            }
        }
        event
    }

    #[test]
    fn a_persons_message_in_a_dm_is_taken() {
        let Read::Piece(piece) = event(&dm(json!({})), BOT) else {
            panic!("a piece");
        };
        assert_eq!(piece.channel, "D1");
        assert_eq!(piece.user, "U1");
        assert_eq!(piece.ts.as_str(), "1700000000.000100");
        assert_eq!(piece.text, "hola");
        assert!(piece.files.is_empty());
        // Written inside a thread of the DM, also sent to the DM or not, or through an app: the
        // same conversation, a person.
        for extra in [
            json!({"thread_ts": "1699999999.000100"}),
            json!({"thread_ts": "1699999999.000100", "subtype": "thread_broadcast"}),
            json!({"subtype": "me_message"}),
            json!({"bot_id": "B1", "app_id": "A1"}),
        ] {
            assert!(matches!(event(&dm(extra), BOT), Read::Piece(_)));
        }
    }

    #[test]
    fn a_message_with_a_file_names_it() {
        let with_file = dm(json!({
            "subtype": "file_share", "text": "",
            "files": [{"name": "presupuesto.pdf"}, {"title": "Foto"}, {}],
        }));
        let Read::Piece(piece) = event(&with_file, BOT) else {
            panic!("a piece");
        };
        assert_eq!(piece.text, "");
        assert_eq!(piece.files, vec!["presupuesto.pdf", "Foto", "a file"]);
    }

    #[test]
    fn what_is_no_persons_message_in_a_dm_is_left_alone() {
        for (extra, why) in [
            (json!({"type": "app_mention"}), "no message"),
            (json!({"channel_type": "channel"}), "not in a DM"),
            (json!({"channel": ""}), "it names no conversation"),
            (json!({"subtype": "message_changed"}), "an edit"),
            (json!({"subtype": "message_deleted"}), "a deletion"),
            (json!({"subtype": "bot_message"}), "a bot's"),
            (
                json!({"subtype": "channel_join"}),
                "no message of a person's",
            ),
            (json!({"hidden": true}), "hidden"),
            (json!({"user": null}), "it names no writer"),
            (json!({"user": BOT}), "the app's own"),
            (json!({"user": SLACKBOT}), "Slackbot's"),
            (json!({"ts": "now"}), "it has no ts"),
            (json!({"text": "  "}), "empty"),
        ] {
            assert_eq!(event(&dm(extra.clone()), BOT), Read::Not(why), "{extra}");
        }
    }

    #[test]
    fn a_message_of_a_dms_history_is_read_the_same() {
        let kept = json!({"type": "message", "user": "U1", "ts": "1700000000.000100",
                          "text": "hola", "blocks": []});
        let Read::Piece(piece) = message(&kept, "D9", BOT) else {
            panic!("a piece");
        };
        assert_eq!(piece.channel, "D9");
        let own = json!({"type": "message", "user": BOT, "ts": "1700000000.000200", "text": "sí"});
        assert_eq!(message(&own, "D9", BOT), Read::Not("the app's own"));
    }
}
