//! io-email: the mail itself, whatever carries it (docs/io/io-email-imap-v1.md §2).
//!
//! A mail read into what an ED reads of it ([`read`], [`Mail::text`]), the notice it is
//! ([`Mail::notice`], [`Loops`]), and an answer or a new mail built ([`answer`], [`new_mail`]).
//! Nothing of Fluxbee is here: a channel IO node of the email function (io.email.imap, and later
//! io.email.gmail) carries the mail and hands the skeleton what it reads here.

#![forbid(unsafe_code)]

mod address;
mod body;
mod compose;
mod ids;
mod notice;
mod read;
mod text;

pub use address::{is_ed, Addr, ADDRESS_MAX_BYTES};
pub use compose::{
    answer, new_mail, Answer, Built, Ed, Forwarded, NewMail, NewParams, ReplyParams,
};
pub use ids::{is_own, make_id};
pub use notice::{
    At, Bounce, Copied, LoopBound, Loops, Machine, Notice, Place, LOOP_ANSWERS, LOOP_MINUTES,
};
pub use read::{read, File, Mail, NotRead, Report, Returned, INLINE_IMAGE_SKIPPED_MAX_BYTES};
pub use text::LINE_ADDRESSES_MAX;
