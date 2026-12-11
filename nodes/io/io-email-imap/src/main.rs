//! io.email.imap: an ED's mailbox over IMAP and SMTP, on the IO skeleton
//! (docs/io/io-email-imap-v1.md). The mail itself, read and written, is the library io-email's.
#![forbid(unsafe_code)]

mod arrival;
mod catch_up;
mod imap;
mod index;
mod mailbox;
mod reading;
mod settings;
mod smtp;
mod tls;
mod trouble;

fn main() {
    io_skeleton::run::<mailbox::Mailbox>()
}
