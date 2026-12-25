use std::fmt;

use uuid::Uuid;

#[derive(Debug)]
pub enum AgletError {
    /// Referenced entity not found.
    NotFound { entity: &'static str, id: Uuid },

    /// Category name already exists (case-insensitive).
    DuplicateName { name: String },

    /// Attempted to modify or delete a reserved category (When, Entry, Done).
    ReservedName { name: String },

    /// Prefix matches multiple items.
    AmbiguousId {
        prefix: String,
        matches: Vec<String>,
    },

    /// Operation not valid in current state (e.g., assigning to deleted item).
    InvalidOperation { message: String },

    /// Another connection held the write lock past a bounded wait. Only
    /// returned by callers that chose a short wait, such as previews.
    Busy,

    /// The LLM gave no answer: unreachable, timed out, connection lost, API key
    /// refused (401) or rate limited (429). The next item would likely fail the
    /// same way, unlike after a bad reply. `reason` is written for the user.
    LlmUnavailable { reason: String },

    /// SQLite or other storage failure.
    StorageError {
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

impl fmt::Display for AgletError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { entity, id } => write!(f, "{entity} not found: {id}"),
            Self::DuplicateName { name } => write!(f, "category name already exists: {name}"),
            Self::ReservedName { name } => {
                write!(f, "cannot modify reserved category: {name}")
            }
            Self::AmbiguousId { prefix, matches } => {
                let matches = matches.join(", ");
                write!(f, "ambiguous id prefix '{prefix}', matches: {matches}")
            }
            Self::InvalidOperation { message } => write!(f, "invalid operation: {message}"),
            Self::Busy => write!(f, "the database is busy with another write; try again"),
            Self::LlmUnavailable { reason } => write!(f, "{reason}"),
            Self::StorageError { source } => write!(f, "storage error: {source}"),
        }
    }
}

impl std::error::Error for AgletError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::StorageError { source } => Some(source.as_ref()),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for AgletError {
    fn from(err: rusqlite::Error) -> Self {
        AgletError::StorageError {
            source: Box::new(err),
        }
    }
}

/// JSON encode/decode failures surface as storage errors.
impl From<serde_json::Error> for AgletError {
    fn from(err: serde_json::Error) -> Self {
        AgletError::StorageError {
            source: Box::new(err),
        }
    }
}

pub type Result<T> = std::result::Result<T, AgletError>;
