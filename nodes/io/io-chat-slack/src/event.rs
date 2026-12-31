//! What a message of Slack's is to the node (docs/io/io-slack-v1.md §9, part 3): a person's message
//! in a DM of the node's account, or one the node leaves alone. The same reading serves an event
//! that came by the channel's door and a message read again from a DM's history.

use io_skeleton::serde_json::Value;

use crate::ts::Ts;

/// Slackbot's user, in every workspace: it writes an account Slack's own notices, in a DM.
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
    /// The files that came with it, as Slack describes them (§11).
    pub files: Vec<Attached>,
}

/// A file that came with a message, as Slack describes it (§11). Its bytes are read later
/// (`files`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attached {
    /// Its name, as its writer sees it.
    pub name: String,
    /// Slack's id for it: what Slack is asked by when the message says too little of it.
    pub id: Option<String>,
    /// Its media type, as Slack says it.
    pub mime: Option<String>,
    /// Its size in bytes, as Slack says it.
    pub size: Option<u64>,
    /// Where its bytes are read from with the member's token, when the message names it.
    pub url: Option<String>,
    /// How Slack holds it: `hosted`, `snippet`, `external`, `post` and others.
    pub mode: Option<String>,
    /// Slack's word on reading it (`file_access`): `visible`, or `check_file_info` on a file of
    /// another workspace.
    pub access: Option<String>,
    /// It is kept outside Slack: a link.
    pub external: bool,
}

/// What a message is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    Piece(Piece),
    /// Left alone, and why.
    Not(&'static str),
}

/// An event of the Events API: a person's message in a DM, or why it is not one. `own_user` is
/// the node's own account.
pub fn event(event: &Value, own_user: &str) -> Read {
    if event["type"].as_str() != Some("message") {
        return Read::Not("no message");
    }
    if event["channel_type"].as_str() != Some("im") {
        return Read::Not("not in a DM");
    }
    match text(event, "channel") {
        Some(channel) => message(event, &channel, own_user),
        None => Read::Not("it names no conversation"),
    }
}

/// A message of the DM `channel`, as an event or a history gives it: a person's, or why it is not.
/// A bot is told later, by its user (a person who writes through an app carries a `bot_id` too).
pub fn message(message: &Value, channel: &str, own_user: &str) -> Read {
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
    if user == own_user {
        return Read::Not("its own");
    }
    if user == SLACKBOT {
        return Read::Not("Slackbot's");
    }
    let Some(ts) = message["ts"].as_str().and_then(Ts::read) else {
        return Read::Not("it has no ts");
    };
    let files: Vec<Attached> = message["files"]
        .as_array()
        .map(|files| files.iter().map(attached).collect())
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

/// A file, as a message or `files.info` describes it. Its name is the one its writer sees.
pub fn attached(file: &Value) -> Attached {
    Attached {
        name: text(file, "name")
            .or_else(|| text(file, "title"))
            .unwrap_or_else(|| "a file".to_string()),
        id: text(file, "id"),
        mime: text(file, "mimetype"),
        size: file["size"].as_u64(),
        url: text(file, "url_private_download").or_else(|| text(file, "url_private")),
        mode: text(file, "mode"),
        access: text(file, "file_access"),
        external: file["is_external"].as_bool() == Some(true),
    }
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
    fn a_message_with_files_describes_each_as_slack_does() {
        let with_file = dm(json!({
            "subtype": "file_share", "text": "",
            "files": [
                {"id": "F1", "name": "presupuesto.pdf", "title": "Presupuesto",
                 "mimetype": "application/pdf", "size": 2048, "mode": "hosted",
                 "file_access": "visible", "is_external": false,
                 "url_private": "https://files.slack.com/files-pri/T1-F1/presupuesto.pdf",
                 "url_private_download":
                     "https://files.slack.com/files-pri/T1-F1/download/presupuesto.pdf"},
                {"id": "F2", "title": "Foto", "mode": "external", "is_external": true,
                 "url_private": "https://drive.example.com/foto"},
                {"id": "F3", "file_access": "check_file_info"},
                {},
            ],
        }));
        let Read::Piece(piece) = event(&with_file, BOT) else {
            panic!("a piece");
        };
        assert_eq!(piece.text, "");
        assert_eq!(
            piece.files[0],
            Attached {
                name: "presupuesto.pdf".to_string(),
                id: Some("F1".to_string()),
                mime: Some("application/pdf".to_string()),
                size: Some(2048),
                url: Some(
                    "https://files.slack.com/files-pri/T1-F1/download/presupuesto.pdf".to_string()
                ),
                mode: Some("hosted".to_string()),
                access: Some("visible".to_string()),
                external: false,
            }
        );
        // The name is the title when Slack gives no name, and a plain word when it gives neither.
        assert_eq!(piece.files[1].name, "Foto");
        assert!(piece.files[1].external);
        assert_eq!(
            piece.files[1].url.as_deref(),
            Some("https://drive.example.com/foto")
        );
        assert_eq!(piece.files[2].name, "a file");
        assert_eq!(piece.files[2].access.as_deref(), Some("check_file_info"));
        assert_eq!(
            piece.files[3],
            Attached {
                name: "a file".to_string(),
                ..Attached::default()
            }
        );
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
            (json!({"user": BOT}), "its own"),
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
        assert_eq!(message(&own, "D9", BOT), Read::Not("its own"));
    }
}
