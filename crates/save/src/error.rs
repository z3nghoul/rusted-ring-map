use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

/// `Display` is for the log. The app shows the user a translated message instead.
#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// The file kept changing while being read.
    Busy,
    /// Not an Elden Ring PC save.
    NotASave,
    Truncated,
    /// Checksum mismatch.
    Damaged,
    /// The slot isn't laid out the way we know; holds the slot version number.
    UnknownVersion(u32),
    /// There's no character in this slot.
    NoCharacter,
    /// The block table can't be read.
    Table(serde_json::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "file error: {e}"),
            Self::Busy => write!(f, "the save keeps changing while being read"),
            Self::NotASave => write!(f, "not an Elden Ring PC save"),
            Self::Truncated => write!(f, "the save is truncated"),
            Self::Damaged => write!(f, "save checksum mismatch"),
            Self::UnknownVersion(v) => write!(f, "unknown save slot layout, version {v}"),
            Self::NoCharacter => write!(f, "no character in this slot"),
            Self::Table(e) => write!(f, "flag block table error: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
