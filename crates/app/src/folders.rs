//! Where the program keeps its files: all in `%LOCALAPPDATA%\rusted-ring-map`,
//! on a Mac in `~/Library/Application Support/rusted-ring-map`.

use std::{
    fs,
    path::{Path, PathBuf},
};

pub const BASE: &str = "profiles.db";

/// Folder with the database, backups, translations and map. `RUSTED_RING_MAP_DATA` replaces it
/// entirely, for testing on a clean database.
pub fn own() -> PathBuf {
    match std::env::var_os("RUSTED_RING_MAP_DATA") {
        Some(folder) => folder.into(),
        None => {
            let (place, inside) = if cfg!(target_os = "macos") {
                ("HOME", "Library/Application Support/rusted-ring-map")
            } else {
                ("LOCALAPPDATA", "rusted-ring-map")
            };
            PathBuf::from(std::env::var_os(place).unwrap_or_default()).join(inside)
        }
    }
}

/// Folder with the prepared map: markers, tiles, icons.
pub fn data() -> PathBuf {
    own().join("data")
}

/// Has it been prepared?
pub fn has_map(data: &Path) -> bool {
    data.join("markers.json").is_file()
}

/// Lock held while running: two windows would overwrite each other's changes. The
/// system releases it itself, even after a crash. `Err`: the program is already open.
pub fn lock(folder: &Path) -> Result<Option<fs::File>, AlreadyOpen> {
    // If the lock can't be made (a read-only folder,
    // say), the database will report the real reason.
    let Ok(file) = fs::create_dir_all(folder).and_then(|()| fs::File::create(folder.join("lock")))
    else {
        return Ok(None);
    };
    match file.try_lock() {
        Err(fs::TryLockError::WouldBlock) => Err(AlreadyOpen),
        _ => Ok(Some(file)),
    }
}

#[derive(Debug)]
pub struct AlreadyOpen;

#[cfg(test)]
mod tests {
    use super::{fs, lock};

    #[test]
    fn second_window_is_noticed_until_the_first_one_closes() {
        let folder = std::env::temp_dir().join(format!("rrm-lock-{}", std::process::id()));
        let first = lock(&folder).unwrap();
        assert!(first.is_some());
        assert!(lock(&folder).is_err());
        drop(first);
        // The file stays, as after a crash, and does no harm.
        assert!(folder.join("lock").is_file());
        drop(lock(&folder).unwrap());
        fs::remove_dir_all(&folder).unwrap();
    }
}
