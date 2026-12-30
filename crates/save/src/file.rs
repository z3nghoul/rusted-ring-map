use std::{
    fs,
    path::{Path, PathBuf},
    thread::sleep,
    time::{Duration, SystemTime},
};

use crate::{Error, Result, Save};

const ATTEMPTS: usize = 3;
const PAUSE: Duration = Duration::from_millis(200);
/// A save is 28 MB. People can pick anything instead, even a 20 GB game archive.
const LARGEST: u64 = 100 << 20;

pub struct SaveFile {
    pub path: PathBuf,
    pub modified: SystemTime,
}

/// Game saves under `%APPDATA%\EldenRing`, newest first.
pub fn find(folder: &Path) -> Vec<SaveFile> {
    let folders = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut found: Vec<SaveFile> = folders
        .flat_map(|user| ["ER0000.sl2", "ER0000.co2"].map(|name| user.path().join(name)))
        .filter_map(|path| {
            let modified = fs::metadata(&path).ok()?.modified().ok()?;
            Some(SaveFile { path, modified })
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.modified));
    found
}

/// Reads the whole file. Retries if the game wrote to it or locked it meanwhile.
pub fn read(path: &Path) -> Result<Save> {
    if fs::metadata(path)?.len() > LARGEST {
        return Err(Error::NotASave);
    }
    let mut error = Error::Busy;
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            sleep(PAUSE);
        }
        match read_unchanged(path) {
            Ok(Some(data)) => return Save::parse(data),
            Ok(None) => error = Error::Busy,
            Err(e) => error = e.into(),
        }
    }
    Err(error)
}

/// `None`: the file changed while being read.
fn read_unchanged(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    let state = || fs::metadata(path).and_then(|m| Ok((m.len(), m.modified()?)));
    let before = state()?;
    let data = fs::read(path)?;
    Ok((state()? == before && data.len() as u64 == before.0).then_some(data))
}
