//! Files with the path in the error text: the system alone only says "access denied".

use std::{fmt, fs, io, path::Path};

use crate::Result;

/// A disk error and the file it happened on.
#[derive(Debug)]
pub struct FileError {
    file: String,
    pub error: io::Error,
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.error)
    }
}

impl std::error::Error for FileError {}

fn named<T>(path: &Path, result: io::Result<T>) -> Result<T> {
    let file = || path.display().to_string();
    result.map_err(|error| {
        FileError {
            file: file(),
            error,
        }
        .into()
    })
}

pub fn read(path: &Path) -> Result<Vec<u8>> {
    named(path, fs::read(path))
}

pub fn open(path: &Path) -> Result<fs::File> {
    named(path, fs::File::open(path))
}

pub fn write(path: &Path, data: impl AsRef<[u8]>) -> Result<()> {
    named(path, fs::write(path, data))
}

pub fn create_folder(path: &Path) -> Result<()> {
    named(path, fs::create_dir_all(path))
}
