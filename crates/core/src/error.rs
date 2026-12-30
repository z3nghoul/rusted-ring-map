use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

/// `Display` is for the log. The app shows the user a translated message instead.
#[derive(Debug)]
pub enum Error {
    Sqlite(rusqlite::Error),
    Json(serde_json::Error),
    Io(std::io::Error),
    /// The database was created by a newer version of the app.
    NewerSchema(usize),
    /// What wasn't found.
    NotFound(&'static str),
    /// What's wrong, and the detail.
    Invalid(&'static str, String),
}

impl Error {
    /// The database file itself is corrupt, so reopening won't help.
    pub fn is_damaged_base(&self) -> bool {
        use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
        let code = match self {
            Self::Sqlite(e) => e.sqlite_error_code(),
            _ => None,
        };
        matches!(code, Some(DatabaseCorrupt | NotADatabase))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(e) => write!(f, "database error: {e}"),
            Self::Json(e) => write!(f, "JSON error: {e}"),
            Self::Io(e) => write!(f, "file error: {e}"),
            Self::NewerSchema(v) => write!(f, "database schema {v} is newer than this app"),
            Self::NotFound(what) => write!(f, "not found: {what}"),
            Self::Invalid(why, detail) => write!(f, "invalid data: {why} {detail}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(e) => Some(e),
            Self::Json(e) => Some(e),
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sqlite(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
