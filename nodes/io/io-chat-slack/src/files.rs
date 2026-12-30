//! The files of a person's message (docs/io/io-slack-v1.md §11, part 1): which of them the node
//! reads from Slack, within which bounds, and the line that stands for one it does not read. A
//! file a person uploaded reaches the ED as the message's attachment, as a mail's does; what is
//! no file uploaded to the workspace is named in a line, and the message's text arrives all the
//! same.

use std::time::Duration;

use io_skeleton::File;

use crate::event::{self, Attached};
use crate::web::{Unread, Web};

/// What the files of one message hold together at most, and so one file too. It is the
/// skeleton's bound for a file (the blobs'); this node keeps it for a whole message as well while
/// the skeleton takes a message's files all at once, in memory (FINDINGS A-565).
pub const FILES_MAX_BYTES: u64 = 100 * 1024 * 1024;
/// A file's name, in a line and as the ED sees it, at most.
const NAME_MAX: usize = 120;
/// Where Slack keeps its files' bytes: the only host the app's token goes to for one.
const FILES_HOST: &str = "files.slack.com";
/// Slack's word on a file it gives as it is (`file_access`).
const VISIBLE: &str = "visible";

/// What a file of a message is to the node, by what Slack says of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Slack holds its bytes: a file a person uploaded, a snippet among them.
    Held,
    /// No file uploaded to this workspace: a link to a file kept elsewhere, a canvas or a post,
    /// a file of another workspace.
    NotHeld,
    /// Slack holds it and gives it no more: past what its plan shows.
    Hidden,
}

/// What `file` is, by how Slack holds it.
pub fn kind(file: &Attached) -> Kind {
    if file.external
        || file
            .access
            .as_deref()
            .is_some_and(|access| access != VISIBLE)
    {
        return Kind::NotHeld;
    }
    match file.mode.as_deref() {
        None | Some("hosted" | "snippet") => Kind::Held,
        Some("hidden_by_limit") => Kind::Hidden,
        Some(_) => Kind::NotHeld,
    }
}

/// Whether `url` is an address of Slack's files: the app's token goes to no other.
pub fn slacks(url: &str) -> bool {
    reqwest::Url::parse(url)
        .is_ok_and(|url| url.scheme() == "https" && url.host_str() == Some(FILES_HOST))
}

/// A file's name as a line and the ED show it: one line, of a length.
pub fn name_of(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|sign| if sign.is_control() { ' ' } else { sign })
        .take(NAME_MAX)
        .collect();
    match name.trim() {
        "" => "a file".to_string(),
        name => name.to_string(),
    }
}

/// The line for what is no file uploaded to the workspace.
pub fn not_held_line(name: &str) -> String {
    format!(
        "[The file '{name}' came with this message and was not read: it is not a file uploaded \
         to this Slack workspace.]"
    )
}

/// The line for a file larger than a message holds: the skeleton's words for it.
pub fn too_large_line(name: &str) -> String {
    format!(
        "[The file '{name}' was left out: it is larger than {} MB.]",
        FILES_MAX_BYTES / (1024 * 1024)
    )
}

/// The line for a file that does not fit beside the message's other files.
pub fn together_line(name: &str) -> String {
    format!(
        "[The file '{name}' was left out: this message's files are larger than {} MB together.]",
        FILES_MAX_BYTES / (1024 * 1024)
    )
}

/// The line for a file Slack did not give.
pub fn unreadable_line(name: &str) -> String {
    format!("[The file '{name}' came with this message and could not be read from Slack.]")
}

/// What a file's size, as Slack says it, makes of it before it is read: the line that leaves it
/// out, or None when it may be read. `held` is what the message's files read so far hold.
pub fn too_much(name: &str, size: Option<u64>, held: u64) -> Option<String> {
    let size = size?;
    if size > FILES_MAX_BYTES {
        return Some(too_large_line(name));
    }
    (size > FILES_MAX_BYTES.saturating_sub(held)).then(|| together_line(name))
}

/// A message's files, read: those the ED gets, and a line for each it does not.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Brought {
    pub files: Vec<File>,
    pub lines: Vec<String>,
    /// What the files read hold together.
    pub bytes: u64,
}

/// A message's files could not be read for the moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotNow {
    /// The wait Slack asked for, when it asked for one.
    pub wait: Option<Duration>,
    pub why: String,
}

/// Reads the files of a message from Slack, one at a time, in their order. While `patient`, a
/// file Slack does not give for the moment stops the reading (`NotNow`): its message waits and is
/// read again. Once not, such a file gets the line of one that could not be read, as a file Slack
/// will never give does.
pub async fn bring(
    web: &Web,
    bot_token: &str,
    attached: &[Attached],
    patient: bool,
) -> Result<Brought, NotNow> {
    let mut brought = Brought::default();
    for file in attached {
        let name = name_of(&file.name);
        // Its message says too little of it: Slack is asked once.
        let asked;
        let file = if kind(file) == Kind::Held && file.url.is_none() {
            let Some(id) = file.id.as_deref() else {
                brought.lines.push(unreadable_line(&name));
                continue;
            };
            match web.file(bot_token, id).await {
                Ok(described) => {
                    asked = event::attached(&described);
                    &asked
                }
                Err(trouble) if trouble.passes() && patient => {
                    return Err(NotNow {
                        wait: None,
                        why: trouble.why(),
                    })
                }
                Err(trouble) => {
                    tracing::warn!(reason = %trouble.why(), "Slack did not say what a file is");
                    brought.lines.push(unreadable_line(&name));
                    continue;
                }
            }
        } else {
            file
        };
        match kind(file) {
            Kind::Held => {}
            Kind::NotHeld => {
                brought.lines.push(not_held_line(&name));
                continue;
            }
            Kind::Hidden => {
                brought.lines.push(unreadable_line(&name));
                continue;
            }
        }
        let Some(url) = file.url.as_deref().filter(|url| slacks(url)) else {
            tracing::warn!(
                named = file.url.is_some(),
                "a file Slack holds has no address of Slack's files: it is not read"
            );
            brought.lines.push(unreadable_line(&name));
            continue;
        };
        if let Some(line) = too_much(&name, file.size, brought.bytes) {
            brought.lines.push(line);
            continue;
        }
        let room = FILES_MAX_BYTES.saturating_sub(brought.bytes);
        match web.download(bot_token, url, room).await {
            // Slack's sign-in page, where the file is not given.
            Ok(read) if read.page && !is_page(file.mime.as_deref()) => {
                tracing::warn!("Slack answered a page in place of a file: it is not read");
                brought.lines.push(unreadable_line(&name));
            }
            Ok(read) => {
                brought.bytes += read.bytes.len() as u64;
                brought.files.push(File {
                    name,
                    mime: file.mime.clone(),
                    bytes: read.bytes,
                });
            }
            // Longer than Slack said it was.
            Err(Unread::TooLong) => brought.lines.push(if brought.bytes == 0 {
                too_large_line(&name)
            } else {
                together_line(&name)
            }),
            Err(Unread::Later { wait, why }) if patient => return Err(NotNow { wait, why }),
            Err(Unread::Later { why, .. } | Unread::Never(why)) => {
                tracing::warn!(reason = %why, "Slack did not give a file: it is not read");
                brought.lines.push(unreadable_line(&name));
            }
        }
    }
    Ok(brought)
}

/// Whether a file is a web page by its own type: then a page is what it reads as.
fn is_page(mime: Option<&str>) -> bool {
    mime.is_some_and(|mime| mime.trim().to_ascii_lowercase().starts_with("text/html"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1024 * 1024;

    fn file(mode: Option<&str>) -> Attached {
        Attached {
            name: "presupuesto.pdf".to_string(),
            id: Some("F1".to_string()),
            url: Some("https://files.slack.com/files-pri/T1-F1/download/presupuesto.pdf".into()),
            mode: mode.map(str::to_string),
            ..Attached::default()
        }
    }

    #[test]
    fn a_file_slack_holds_is_read_and_what_is_no_uploaded_file_is_not() {
        for held in [None, Some("hosted"), Some("snippet")] {
            assert_eq!(kind(&file(held)), Kind::Held, "{held:?}");
        }
        // A link to a file kept elsewhere, a post or a canvas, whatever Slack names later.
        for not in ["external", "post", "space", "quip", "docs"] {
            assert_eq!(kind(&file(Some(not))), Kind::NotHeld, "{not}");
        }
        let link = Attached {
            external: true,
            ..file(Some("hosted"))
        };
        assert_eq!(kind(&link), Kind::NotHeld);
        // Another workspace's file: Slack says to ask for it, and its fields come empty.
        let theirs = Attached {
            access: Some("check_file_info".to_string()),
            ..file(None)
        };
        assert_eq!(kind(&theirs), Kind::NotHeld);
        let ours = Attached {
            access: Some("visible".to_string()),
            ..file(Some("hosted"))
        };
        assert_eq!(kind(&ours), Kind::Held);
        assert_eq!(kind(&file(Some("hidden_by_limit"))), Kind::Hidden);
    }

    #[test]
    fn the_token_goes_to_slacks_files_alone() {
        assert!(slacks(
            "https://files.slack.com/files-pri/T1-F1/download/a.pdf"
        ));
        for other in [
            "http://files.slack.com/files-pri/T1-F1/a.pdf",
            "https://files.slack.com.example.com/a.pdf",
            "https://example.com/files.slack.com/a.pdf",
            "https://slack.com/a.pdf",
            "https://drive.example.com/a.pdf",
            "files.slack.com/a.pdf",
            "",
        ] {
            assert!(!slacks(other), "{other}");
        }
    }

    #[test]
    fn a_files_name_is_one_line_of_a_length() {
        assert_eq!(name_of("budget.pdf"), "budget.pdf");
        assert_eq!(name_of("a\nb\tc"), "a b c");
        assert_eq!(name_of(" \n "), "a file");
        assert_eq!(name_of(&"x".repeat(500)).chars().count(), NAME_MAX);
    }

    #[test]
    fn each_file_not_read_has_its_line() {
        assert_eq!(
            not_held_line("plan.gdoc"),
            "[The file 'plan.gdoc' came with this message and was not read: it is not a file \
             uploaded to this Slack workspace.]"
        );
        // The skeleton's words for a file it leaves out.
        assert_eq!(
            too_large_line("video.mp4"),
            "[The file 'video.mp4' was left out: it is larger than 100 MB.]"
        );
        assert_eq!(
            together_line("video.mp4"),
            "[The file 'video.mp4' was left out: this message's files are larger than 100 MB \
             together.]"
        );
        assert_eq!(
            unreadable_line("a.pdf"),
            "[The file 'a.pdf' came with this message and could not be read from Slack.]"
        );
    }

    #[test]
    fn a_files_size_is_weighed_before_it_is_read() {
        // Unknown: it is read, and its reading is bound instead.
        assert_eq!(too_much("a.pdf", None, 0), None);
        assert_eq!(too_much("a.pdf", Some(100 * MB), 0), None);
        assert_eq!(
            too_much("a.pdf", Some(100 * MB + 1), 0),
            Some(too_large_line("a.pdf"))
        );
        // Beside others: what the message still holds.
        assert_eq!(too_much("a.pdf", Some(20 * MB), 80 * MB), None);
        assert_eq!(
            too_much("a.pdf", Some(20 * MB + 1), 80 * MB),
            Some(together_line("a.pdf"))
        );
        // One too large by itself is said so, whatever came before it.
        assert_eq!(
            too_much("a.pdf", Some(101 * MB), 80 * MB),
            Some(too_large_line("a.pdf"))
        );
    }

    #[tokio::test]
    async fn what_is_not_read_costs_no_call_to_slack() {
        let Ok(web) = Web::new() else {
            return;
        };
        // None of these asks Slack for anything: the token here is none of Slack's.
        let attached = vec![
            file(Some("external")),
            Attached {
                name: "theirs.pdf".to_string(),
                access: Some("check_file_info".to_string()),
                ..Attached::default()
            },
            Attached {
                name: "old.pdf".to_string(),
                ..file(Some("hidden_by_limit"))
            },
            // Slack holds it, and its message names neither an address nor an id to ask by.
            Attached {
                name: "bare.pdf".to_string(),
                ..Attached::default()
            },
            // An address that is not of Slack's files: the token does not go there.
            Attached {
                name: "elsewhere.pdf".to_string(),
                url: Some("https://files.example.com/elsewhere.pdf".to_string()),
                ..file(Some("hosted"))
            },
            Attached {
                name: "video.mp4".to_string(),
                size: Some(101 * MB),
                ..file(Some("hosted"))
            },
        ];
        let brought = bring(&web, "xoxb-1", &attached, true)
            .await
            .expect("nothing waits");
        assert!(brought.files.is_empty());
        assert_eq!(brought.bytes, 0);
        assert_eq!(
            brought.lines,
            vec![
                not_held_line("presupuesto.pdf"),
                not_held_line("theirs.pdf"),
                unreadable_line("old.pdf"),
                unreadable_line("bare.pdf"),
                unreadable_line("elsewhere.pdf"),
                too_large_line("video.mp4"),
            ]
        );
    }
}
