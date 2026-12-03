//! Which family a frame belongs to: a method's text is read here once, by asking each family
//! whether the method is its own, and becomes that family's closed call; nothing past this file
//! compares a method's text. A method no family claims is `-32601`; params that do not parse as the
//! method's are `-32602`.
//!
//! The families are fixed here; each says which methods are its own in its module (`parse`), so
//! a helper adds a method without touching this file. `tests/route.rs` holds that no two
//! families claim one method and every claimed method has its access row.

use localixd_contracts::acp::Error;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{access, auth, files, git, host, index, protocol, sessions, usage};

/// A family's reading of a frame: its own (parsed, or the error it is answered with), or not
/// its own, the params handed back for the next family.
#[derive(Debug)]
pub enum Parsed<T> {
    /// The method is this family's.
    Mine(Result<T, Error>),
    /// It is not; the params, untouched.
    Other(Value),
}

/// What every family's calls and notes can say of themselves.
pub trait Family: Sized {
    /// Reads a frame of one of its methods.
    fn parse(method: &str, params: Value) -> Parsed<Self>;
    /// The method it was read from: the key of its access row (`contracts::protocol`).
    fn method(&self) -> &'static str;
}

/// A family that claims no method yet: it never parses one, so it is never made.
impl Family for crate::machine::Unfilled {
    fn parse(_method: &str, params: Value) -> Parsed<Self> {
        Parsed::Other(params)
    }

    fn method(&self) -> &'static str {
        ""
    }
}

/// A frame's params as `T`, or `-32602` saying why not.
///
/// # Errors
/// `-32602` (Invalid params) with serde's reason as its data.
pub fn params<T: DeserializeOwned>(params: Value) -> Result<T, Error> {
    serde_json::from_value(params).map_err(|error| Error::invalid_params().data(error.to_string()))
}

macro_rules! families {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $family:ident($ty:ty)),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, PartialEq)]
        pub enum $name {
            $($(#[$vdoc])* $family($ty)),*
        }

        impl $name {
            /// The frame read by the family that claims its method.
            ///
            /// # Errors
            /// `-32601` when no family claims it; the family's `-32602` when its params do not
            /// parse.
            pub fn parse(method: &str, params: Value) -> Result<Self, Error> {
                let rest = params;
                $(
                    let rest = match <$ty as Family>::parse(method, rest) {
                        Parsed::Mine(parsed) => return parsed.map(Self::$family),
                        Parsed::Other(rest) => rest,
                    };
                )*
                drop(rest);
                Err(Error::method_not_found().data(method.to_owned()))
            }

            /// The method it was read from.
            #[must_use]
            pub fn method(&self) -> &'static str {
                match self {
                    $(Self::$family(inner) => inner.method()),*
                }
            }
        }
    };
}

families!(
    /// A client's request, by the family that serves it.
    Call {
        /// `initialize` and what the daemon says of itself.
        Protocol(protocol::Call),
        /// Sessions: new, prompt, cancel, resume, close, options, the history.
        Sessions(sessions::Call),
        /// The session index: the list and its changes, `_ai.localix/sessions/*`.
        Index(index::Call),
        /// Access and devices: `_ai.localix/access/*`, `_ai.localix/devices/*`.
        Access(access::Call),
        /// A folder's files: `_ai.localix/files/*`.
        Files(files::Call),
        /// A folder's repository: `_ai.localix/git/*`.
        Git(git::Call),
        /// The machine and its harnesses: `_ai.localix/machine/info`, `harnesses/list`.
        Host(host::Call),
        /// Each harness's usage: `_ai.localix/usage/*`.
        Usage(usage::Call),
        /// A harness signed in, passed through: `auth/*`, `providers/*`.
        Auth(auth::Call),
    }
);

/// A client's notification, by the family that takes it.
#[derive(Debug, PartialEq)]
pub enum Note {
    /// The sessions'.
    Sessions(sessions::Note),
}

impl Note {
    /// The notification read by the family that takes it (or why its params do not parse);
    /// none when no family takes it, and it is ignored as JSON-RPC has it.
    #[must_use]
    pub fn parse(method: &str, params: Value) -> Option<Result<Self, Error>> {
        match sessions::Note::parse(method, params) {
            Parsed::Mine(parsed) => Some(parsed.map(Self::Sessions)),
            Parsed::Other(_) => None,
        }
    }
}

families!(
    /// A harness's request (a permission, a form, a file), by the family that serves it.
    HarnessCall {
        /// The sessions'.
        Sessions(sessions::HarnessCall),
    }
);

/// A harness's notification (`session/update`), by the family that takes it.
#[derive(Debug, PartialEq)]
pub enum HarnessNote {
    /// The sessions'.
    Sessions(sessions::HarnessNote),
    /// Its sign-in's (`auth/status_update`).
    Auth(auth::HarnessNote),
}

impl HarnessNote {
    /// The notification read by the family that takes it (or why its params do not parse);
    /// none when no family takes it, and it is ignored as JSON-RPC has it.
    #[must_use]
    pub fn parse(method: &str, params: Value) -> Option<Result<Self, Error>> {
        let params = match sessions::HarnessNote::parse(method, params) {
            Parsed::Mine(parsed) => return Some(parsed.map(Self::Sessions)),
            Parsed::Other(params) => params,
        };
        match auth::HarnessNote::parse(method, params) {
            Parsed::Mine(parsed) => Some(parsed.map(Self::Auth)),
            Parsed::Other(_) => None,
        }
    }
}
