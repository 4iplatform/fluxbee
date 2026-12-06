//! What can go wrong with a server, as the node tells it apart (docs/io/io-email-imap-v1.md §5,
//! §10, §12): each kind heals its own way.

use std::fmt;

use io_skeleton::Connection;

use crate::tls::Untrusted;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// The server refused the login: a new credential heals it, and nothing tries the login again
    /// before (A-441).
    Login(String),
    /// The server's certificate is not trusted (§12).
    Untrusted(Untrusted),
    /// For the moment: no connection, a TLS that does not complete, no answer in time, a 4xx.
    Moment(String),
    /// For good: a 5xx other than the login's.
    Lasting(String),
}

impl Trouble {
    /// The connection's state it is, for the status.
    pub(crate) fn connection(&self) -> Connection {
        match self {
            Self::Login(reason) => Connection::AuthFailed(reason.clone()),
            Self::Untrusted(untrusted) => untrusted.connection(),
            Self::Moment(reason) | Self::Lasting(reason) => Connection::Unreachable(reason.clone()),
        }
    }
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Login(reason) | Self::Moment(reason) | Self::Lasting(reason) => {
                f.write_str(reason)
            }
            Self::Untrusted(untrusted) => f.write_str(&untrusted.detail),
        }
    }
}
