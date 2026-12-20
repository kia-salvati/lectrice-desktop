//! The port the installer downloads through, so its tests can use a fake.

use std::fmt;

const RANGE_NOT_SATISFIABLE: u16 = 416;

/// Reads a model archive from where it is published.
pub trait ModelSource: Send + Sync {
    /// Starts reading `url` at byte `offset` (a `Range` request when it is above 0).
    fn open(&self, url: &str, offset: u64) -> Result<Opened, SourceError>;
}

pub struct Opened {
    /// The server answered the range (206): the bytes continue at the offset. Otherwise they start at 0.
    pub resumed: bool,
    pub stream: Box<dyn ModelStream>,
}

pub trait ModelStream: Send {
    /// The next bytes, or `None` at the end.
    fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, SourceError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    /// No connection, a timeout or a cut: worth trying again later.
    Network { detail: String },
    /// The server answered with an error status.
    Status { code: u16 },
}

impl SourceError {
    /// 416: the server's file has nothing after the bytes already here, so those can't be the start of the archive.
    pub fn is_past_the_end(&self) -> bool {
        matches!(self, Self::Status { code: RANGE_NOT_SATISFIABLE })
    }

    /// 5xx answers may pass; 4xx won't.
    pub fn is_transient_status(&self) -> bool {
        matches!(self, Self::Status { code } if (500..600).contains(code))
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network { detail } => write!(f, "network error: {detail}"),
            Self::Status { code } => write!(f, "HTTP status {code}"),
        }
    }
}
