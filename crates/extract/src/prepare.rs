//! Prepares the whole `data` folder: built alongside and moved into place only when complete.

use std::{
    error::Error,
    fmt,
    fs::{self, File},
    io::{self, ErrorKind},
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    thread::sleep,
    time::Duration,
};

use serde_json::Value;

use crate::{Game, Result, Step, archive, extract_all, files::FileError};

/// Bumped when the app needs data that earlier preparation didn't produce.
pub const DATA_VERSION: u64 = 5;

/// The map can't be prepared without these files.
const NEEDED: [&str; 4] = [
    "eldenring.exe",
    "regulation.bin",
    "Data0.bdt",
    "oo2core_6_win64.dll",
];

/// Which required files are missing from the game folder.
pub fn missing(game: &Path) -> Vec<&'static str> {
    let absent = |name: &&str| !game.join(name).is_file();
    NEEDED.into_iter().filter(absent).collect()
}

/// Is the data outdated: the game updated, the DLC appeared, or the app needs more. Without
/// the game only the last one can be seen. If the DLC is removed, a map that has it stays.
pub fn is_outdated(data: &Path, game: Option<&Path>) -> bool {
    let manifest = fs::read(data.join("manifest.json")).unwrap_or_default();
    let manifest: Value = serde_json::from_slice(&manifest).unwrap_or_default();
    let now = game.and_then(|game| archive::file_version(&game.join("eldenring.exe")));
    manifest["data_version"].as_u64() != Some(DATA_VERSION)
        || manifest["dlc"] == false && game.is_some_and(archive::has_dlc)
        || !data.join("flag_blocks.json").is_file()
        || now.is_some_and(|now| manifest["game_version"].as_str() != Some(&now))
}

/// Why the map couldn't be prepared. The app tells the user in their language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Another window is already preparing it.
    Busy,
    NoSpace,
    /// No permission, or another program holds the file.
    NoAccess,
    /// The game files aren't what we know, or are damaged.
    Game,
    /// The imported archive isn't a map, or is damaged.
    Archive,
    /// The imported map was made for another version of the app.
    Version,
}

#[derive(Debug)]
pub struct Failure {
    pub reason: Reason,
    /// For the error message, in English.
    pub detail: String,
}

impl From<Box<dyn Error + Send + Sync>> for Failure {
    fn from(error: Box<dyn Error + Send + Sync>) -> Self {
        // A program holds the file: someone else is writing it or locked part of it.
        const TAKEN: [i32; 2] = [32, 33];
        let disk = error.downcast_ref::<FileError>().map(|e| &e.error);
        let reason = match disk.or_else(|| error.downcast_ref::<io::Error>()) {
            _ if error.is::<Busy>() => Reason::Busy,
            Some(e) if matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded) => {
                Reason::NoSpace
            }
            Some(e)
                if e.kind() == ErrorKind::PermissionDenied
                    || e.raw_os_error().is_some_and(|code| TAKEN.contains(&code)) =>
            {
                Reason::NoAccess
            }
            _ => Reason::Game,
        };
        Self {
            reason,
            detail: error.to_string(),
        }
    }
}

#[derive(Debug)]
struct Busy;

impl fmt::Display for Busy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("another window is preparing the map")
    }
}

impl Error for Busy {}

/// Prepares `data` again. The old folder is untouched until the very end.
pub fn prepare(
    game: &Path,
    data: &Path,
    step: &(dyn Fn(Step) + Sync),
) -> std::result::Result<(), Failure> {
    let game = Game::open(game)?;
    Ok(build(data, |draft| {
        extract_all(&game, draft, step).map(drop)
    })?)
}

pub(crate) fn build(data: &Path, work: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let [draft, previous, lock] = ["preparing", "previous", "lock"].map(|end| beside(data, end));
    // On first run the program's folder in AppData doesn't exist yet.
    if let Some(folder) = data.parent() {
        fs::create_dir_all(folder)?;
    }
    // The program may have been opened twice. The system
    // releases the lock itself, even if the window was closed.
    let guard = File::create(&lock)?;
    if guard.try_lock().is_err() {
        return Err(Busy.into());
    }
    restore(data)?;
    clear(&draft)?;
    fs::create_dir_all(&draft)?;
    // An unfamiliar game file can crash the parser: the user needs a reason, not a vanished window.
    let done = catch_unwind(AssertUnwindSafe(|| work(&draft)));
    let done = done.unwrap_or_else(|_| Err("the game files could not be parsed".into()));
    let done = done.and_then(|()| swap(data, &draft, &previous));
    if done.is_err() {
        clear(&draft).ok();
    }
    mem::drop(guard);
    fs::remove_file(lock).ok();
    done
}

/// Finishes a swap that was interrupted halfway. Call before reading `data`.
pub fn restore(data: &Path) -> io::Result<()> {
    let previous = beside(data, "previous");
    if !previous.is_dir() {
        return Ok(());
    }
    if data.is_dir() {
        return clear(&previous);
    }
    rename(&previous, data)
}

/// Removes leftovers of a preparation interrupted by closing the window: they take as much space as
/// the map. Does nothing if another window is preparing right now. Call at startup.
pub fn clean(data: &Path) -> io::Result<()> {
    let [draft, lock] = ["preparing", "lock"].map(|end| beside(data, end));
    if !draft.is_dir() && !lock.is_file() {
        return Ok(());
    }
    let guard = File::create(&lock)?;
    if guard.try_lock().is_err() {
        return Ok(());
    }
    clear(&draft)?;
    mem::drop(guard);
    fs::remove_file(lock)
}

fn swap(data: &Path, draft: &Path, previous: &Path) -> Result<()> {
    if data.is_dir() {
        rename(data, previous)?;
    }
    if let Err(e) = rename(draft, data) {
        restore(data)?;
        return Err(e.into());
    }
    // The new data is already in place; the next start removes what's left of the old.
    clear(previous).ok();
    Ok(())
}

fn clear(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Antivirus and Explorer hold freshly written files, so the rename doesn't work at once.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..20 {
        if fs::rename(from, to).is_ok() {
            return Ok(());
        }
        sleep(Duration::from_millis(250));
    }
    fs::rename(from, to)
}

fn beside(data: &Path, end: &str) -> PathBuf {
    data.with_added_extension(end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bail;

    #[test]
    fn reasons_are_told_apart() {
        let reason = |error: Box<dyn Error + Send + Sync>| Failure::from(error).reason;
        let disk = |kind| reason(io::Error::from(kind).into());
        assert_eq!(disk(ErrorKind::StorageFull), Reason::NoSpace);
        assert_eq!(disk(ErrorKind::PermissionDenied), Reason::NoAccess);
        assert_eq!(disk(ErrorKind::NotFound), Reason::Game);
        assert_eq!(
            reason(io::Error::from_raw_os_error(32).into()),
            Reason::NoAccess
        );
        assert_eq!(reason("not an MSB".into()), Reason::Game);
        assert_eq!(reason(Busy.into()), Reason::Busy);
        // A folder instead of a file: the error has both a cause and a place.
        let place = Path::new(env!("CARGO_MANIFEST_DIR"));
        let failure = Failure::from(crate::files::write(place, "").unwrap_err());
        // Windows calls this a denied access, other systems say it's a folder.
        let expected = if cfg!(windows) {
            Reason::NoAccess
        } else {
            Reason::Game
        };
        assert_eq!(failure.reason, expected);
        assert!(failure.detail.contains(&place.display().to_string()));
    }

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("rrm-prepare-{name}-{}", std::process::id()));
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(&folder).unwrap();
        folder.join("data")
    }

    fn write(text: &'static str) -> impl Fn(&Path) -> Result<()> {
        move |draft| Ok(fs::write(draft.join("markers.json"), text)?)
    }

    fn names(data: &Path) -> Vec<String> {
        let entries = fs::read_dir(data.parent().unwrap()).unwrap();
        let name = |e: io::Result<fs::DirEntry>| e.unwrap().file_name().into_string().unwrap();
        entries.map(name).collect()
    }

    fn markers(data: &Path) -> String {
        fs::read_to_string(data.join("markers.json")).unwrap()
    }

    #[test]
    fn data_is_replaced_only_when_ready() {
        let data = folder("swap");
        build(&data, write("old")).unwrap();
        fs::write(data.join("прежняя картинка.png"), "").unwrap();

        let broken = build(&data, |draft| {
            write("half")(draft)?;
            bail!("disk full")
        });
        assert!(broken.unwrap_err().to_string().contains("disk full"));
        assert!(build(&data, |_| panic!("parsing")).is_err());
        assert_eq!(
            (markers(&data).as_str(), names(&data)),
            ("old", vec!["data".to_string()])
        );

        build(&data, write("new")).unwrap();
        assert_eq!(
            (markers(&data).as_str(), names(&data)),
            ("new", vec!["data".to_string()])
        );
        assert!(!data.join("прежняя картинка.png").exists());
        fs::remove_dir_all(data.parent().unwrap()).unwrap();
    }

    #[test]
    fn interrupted_work_is_picked_up() {
        let data = folder("crash");
        let [draft, previous] = ["preparing", "previous"].map(|end| beside(&data, end));
        // Closed during preparation: there's nothing at `data`, the leftover does no harm.
        fs::create_dir_all(&draft).unwrap();
        fs::write(draft.join("junk"), "").unwrap();
        build(&data, write("first")).unwrap();
        assert!(!data.join("junk").exists());
        // Closed between the two renames.
        fs::rename(&data, &previous).unwrap();
        restore(&data).unwrap();
        assert_eq!(markers(&data), "first");
        fs::remove_dir_all(data.parent().unwrap()).unwrap();
    }

    #[test]
    fn leftovers_of_interrupted_work_are_removed_at_start() {
        let data = folder("leftovers");
        build(&data, write("ready")).unwrap();
        let [draft, lock] = ["preparing", "lock"].map(|end| beside(&data, end));
        fs::create_dir_all(draft.join("tiles")).unwrap();
        fs::write(draft.join("tiles/0.webp"), "").unwrap();
        fs::write(&lock, "").unwrap();
        // Another window is still preparing the map.
        let busy = File::open(&lock).unwrap();
        busy.lock().unwrap();
        clean(&data).unwrap();
        assert!(draft.is_dir());
        drop(busy);
        clean(&data).unwrap();
        assert_eq!(
            (markers(&data).as_str(), names(&data)),
            ("ready", vec!["data".to_string()])
        );
        clean(&data).unwrap();
        fs::remove_dir_all(data.parent().unwrap()).unwrap();
    }

    #[test]
    fn incomplete_folder_is_replaced_and_second_window_is_refused() {
        let data = folder("incomplete");
        // Only the markers are gone, the rest is there.
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("flag_blocks.json"), "{}").unwrap();
        build(&data, write("again")).unwrap();
        assert_eq!(markers(&data), "again");
        let inner = data.clone();
        build(&data, move |draft| {
            let second = Failure::from(build(&inner, write("second")).unwrap_err());
            assert_eq!(second.reason, Reason::Busy);
            write("first")(draft)
        })
        .unwrap();
        assert_eq!(markers(&data), "first");
        fs::remove_dir_all(data.parent().unwrap()).unwrap();
    }

    #[test]
    fn old_data_is_outdated() {
        let data = folder("version");
        fs::create_dir_all(&data).unwrap();
        assert!(is_outdated(&data, None));
        let save = |version: u64| {
            let text = format!(r#"{{"data_version": {version}, "game_version": "1.0"}}"#);
            fs::write(data.join("manifest.json"), text).unwrap();
        };
        save(DATA_VERSION - 1);
        assert!(is_outdated(&data, None));
        save(DATA_VERSION);
        fs::write(data.join("flag_blocks.json"), "{}").unwrap();
        assert!(!is_outdated(&data, None));
        // DLC bought later; removing it doesn't spoil the map.
        let game = data.join("game");
        fs::create_dir_all(&game).unwrap();
        let with = |dlc: bool| {
            let text = format!(
                r#"{{"data_version": {DATA_VERSION}, "game_version": "1.0", "dlc": {dlc}}}"#
            );
            fs::write(data.join("manifest.json"), text).unwrap();
        };
        with(true);
        assert!(!is_outdated(&data, Some(&game)), "DLC removed");
        with(false);
        assert!(!is_outdated(&data, Some(&game)));
        fs::write(game.join("DLC.bhd"), "").unwrap();
        assert!(!is_outdated(&data, Some(&game)), "still downloading");
        fs::write(game.join("DLC.bdt"), "").unwrap();
        assert!(is_outdated(&data, Some(&game)));
        save(DATA_VERSION);
        // VS_FIXEDFILEINFO with version 2.7.2.0.
        let mut exe = vec![0xBD, 0x04, 0xEF, 0xFE, 0, 0, 1, 0];
        exe.extend([7, 0, 2, 0, 0, 0, 2, 0]);
        fs::write(data.join("eldenring.exe"), exe).unwrap();
        assert!(is_outdated(&data, Some(&data)));
        // A real program: the version comes from the resource
        // section, a signature outside it is ignored.
        let mut exe = vec![0; 0x400];
        exe[0x3c] = 0x80;
        exe[0x80..0x84].copy_from_slice(b"PE\0\0");
        (exe[0x86], exe[0x94]) = (1, 0x10);
        exe[0xa8..0xb0].copy_from_slice(b".rsrc\0\0\0");
        exe[0xb8..0xc0].copy_from_slice(&[0, 1, 0, 0, 0, 2, 0, 0]);
        let version = |minor: u8| {
            [
                0xBD, 0x04, 0xEF, 0xFE, 0, 0, 1, 0, minor, 0, 1, 0, 0, 0, 0, 0,
            ]
        };
        exe[0x240..0x250].copy_from_slice(&version(5));
        exe[0x340..0x350].copy_from_slice(&version(9));
        fs::write(data.join("eldenring.exe"), exe).unwrap();
        let found = archive::file_version(&data.join("eldenring.exe"));
        assert_eq!(found.as_deref(), Some("1.5.0.0"));
        fs::remove_dir_all(data.parent().unwrap()).unwrap();
    }
}
