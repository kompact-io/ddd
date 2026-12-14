//! Patterns (`docs/pattern-*.md`): what clients build on the protocol. Each
//! is a module behind a feature of its name, on the features of the
//! patterns it depends on.
//!
//! - [`capability`]: seeds, read and write caps, sealing.
//! - [`pointer`] (on `capability`): a ref payload naming a sealed target;
//!   setting and following it.
//! - [`feed`] (on `pointer`): a chain of entries; appending and reading.
//! - [`identity`] (on `capability`): identities, their derived authors,
//!   and certificates.
//! - [`read_sharing`] (on `pointer`): read caps and one-shot sealed shares.
//! - [`chat`] (on `identity`, `pointer` and `read-sharing`): messages under
//!   a shared seed, invitations and local membership.
//!
//! Operations that take more than one request are sans-IO state machines
//! ([`Operation`]): send [`Operation::request`], pass the response to
//! [`Operation::read`], and repeat until it is [`Step::Done`]. An error
//! ends the operation; the caller's state (such as a feed's `Follow`) is
//! only replaced by what a finished operation returns.

#[cfg(feature = "capability")]
pub mod capability;
#[cfg(feature = "chat")]
pub mod chat;
#[cfg(feature = "feed")]
pub mod feed;
#[cfg(feature = "identity")]
pub mod identity;
#[cfg(feature = "pointer")]
pub mod pointer;
#[cfg(feature = "read-sharing")]
pub mod read_sharing;

#[cfg(feature = "pointer")]
pub use op::{Error, Operation, Step};

#[cfg(feature = "pointer")]
mod op {
    use core::fmt;

    use ddd_core::Digest;

    use crate::proto::{self, Request, Response};

    /// What a step of an [`Operation`] leads to.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Step<S, T> {
        /// Send this operation's next request.
        Next(S),
        /// Finished.
        Done(T),
    }

    /// A sans-IO operation of one or more requests.
    pub trait Operation: Sized {
        /// What it finishes with.
        type Output;
        /// The request to send now.
        fn request(&self) -> Request;
        /// Read its response.
        fn read(self, resp: &Response) -> Result<Step<Self, Self::Output>, Error>;
    }

    /// Why a pattern operation failed.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Error {
        /// A request failed, or a response was refused.
        Proto(proto::Error),
        /// A pointer or entry doesn't open under the cap: sealed under
        /// another seed or author, or not what the pattern expects.
        Open,
        /// A lower `seq` than the last seen, while that ref is live.
        Rollback {
            /// The last `seq` seen.
            seen: u64,
            /// The `seq` served.
            got: u64,
        },
        /// The target a live pointer names isn't stored.
        Missing(Digest),
        /// Won't fit in one blob under the server's limit.
        TooLarge,
    }

    impl Error {
        /// Bad data: something failed a check (a signature, digest, seal,
        /// expiry too far ahead, or bytes that aren't what the pattern
        /// writes), so it was forged or altered. Otherwise a request failed
        /// or was refused, or something is missing or expired.
        pub fn is_bad(&self) -> bool {
            use proto::Error as P;
            match self {
                Error::Proto(P::Status { .. } | P::Refused(_)) => false,
                Error::Proto(P::Ref(ddd_core::VerifyError::Expired)) => false,
                Error::Proto(_) | Error::Open | Error::Rollback { .. } => true,
                Error::Missing(_) | Error::TooLarge => false,
            }
        }
    }

    impl From<proto::Error> for Error {
        fn from(e: proto::Error) -> Error {
            Error::Proto(e)
        }
    }

    impl fmt::Display for Error {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Error::Proto(e) => e.fmt(f),
                Error::Open => f.write_str("doesn't open under this cap"),
                Error::Rollback { seen, got } => {
                    write!(f, "rollback: seq {got} served after {seen}")
                }
                Error::Missing(d) => write!(f, "target {d} isn't stored"),
                Error::TooLarge => f.write_str("too large for one blob"),
            }
        }
    }

    impl core::error::Error for Error {}
}
