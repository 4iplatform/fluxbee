#![forbid(unsafe_code)]

//! The mail family (docs/io/io-node-scheme-v1.md §3, §4; docs/digital-executive-v1-stage-4.md
//! §3.2): what every mail node shares, whatever carries the mail. A node brings the transport
//! (io.imap: IMAP to read, SMTP to send) and its config; this crate knows the mail itself.
//!
//! - [`parse`]: a received mail (RFC 5322, MIME) in one shape, [`parse::ParsedMail`].
//! - [`thread`]: its thread, from `References`, `In-Reply-To` or its own `Message-ID`, and the
//!   thread id computed from the mailbox and that root, so nothing is kept.
//! - [`place`]: the ED's place in it, addressed or only a copy.
//! - [`quote`]: the quoted history and the signature cut from its text.
//! - [`html`]: an HTML body turned into text.
//! - [`machine`]: the marks of a mail no person wrote, and a delivery report.
//! - [`loop_bound`]: the bound on answers to one address in one thread, in memory.
//! - [`attachments`]: the attachments taken to blobs within text/v1's bounds, and the rest named.
//! - [`context`]: the mail's `meta.context.io`, its notice and its reply target.
//! - [`content`]: the text the agent reads.
//! - [`reply`]: a reply built: recipients, threading, subject, the quote, text and HTML.

pub mod attachments;
pub mod content;
pub mod context;
pub mod html;
pub mod loop_bound;
pub mod machine;
pub mod parse;
pub mod place;
pub mod quote;
pub mod reply;
pub mod thread;

pub use context::{MailReplyTarget, Notice, NoticeKind, MAIL_CHANNEL, MAIL_REPLY_KIND};
pub use parse::{parse_mail, MailAddress, MailAttachment, ParsedMail};
