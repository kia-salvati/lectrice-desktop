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
    pub answer: Answer,
    pub stream: Box<dyn ModelStream>,
}

/// What the server answered, for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub content_length: Option<u64>,
    /// The size of the whole file, when the server says it.
    pub file_bytes: Option<u64>,
    /// "HTTP/1.1", "HTTP/2.0"
    pub protocol: String,
}

pub trait ModelStream: Send {
    /// The next bytes, or `None` at the end.
    fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, SourceError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    /// Worth trying again on a new connection.
    Network { fault: NetworkFault, os_error: Option<i32>, detail: String },
    /// The server answered with an error status.
    Status { code: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkFault {
    /// No connection was made.
    Unreachable,
    /// The connection is open, but nothing comes any more.
    Stalled,
    /// The connection ended before the file did.
    Cut,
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
            Self::Network { detail, .. } => write!(f, "network error: {detail}"),
            Self::Status { code } => write!(f, "HTTP status {code}"),
        }
    }
}
