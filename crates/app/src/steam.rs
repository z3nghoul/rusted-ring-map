//! Where the game is installed: Steam libraries from the registry. There is no Elden Ring for the
//! Mac, so there the map is only imported.

use std::path::{Path, PathBuf};

#[cfg(windows)]
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

#[cfg(windows)]
const GAME: &str = "steamapps/common/ELDEN RING/Game";

#[cfg(not(windows))]
pub fn find_game() -> Option<PathBuf> {
    None
}

#[cfg(windows)]
pub fn find_game() -> Option<PathBuf> {
    let keys = [
        (CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
        (
            LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Valve\Steam",
            "InstallPath",
        ),
    ];
    let steam = keys.iter().filter_map(|(root, key, name)| {
        let folder = root.open(key).ok()?.get_string(name).ok()?;
        Some(PathBuf::from(folder))
    });
    let mut games = steam.flat_map(libraries).map(|folder| folder.join(GAME));
    games.find(|game| is_game(game))
}

pub fn is_game(folder: &Path) -> bool {
    tracker_extract::missing(folder).is_empty()
}

/// The Steam folder and all libraries from its list.
#[cfg(windows)]
fn libraries(steam: PathBuf) -> Vec<PathBuf> {
    let list = std::fs::read_to_string(steam.join("steamapps/libraryfolders.vdf"));
    let mut all = vec![steam];
    all.extend(paths(&list.unwrap_or_default()));
    all
}

/// Lines like `"path"  "D:\\steam"`.
#[cfg(windows)]
fn paths(list: &str) -> impl Iterator<Item = PathBuf> {
    list.lines().filter_map(|line| {
        let value = line.trim().strip_prefix("\"path\"")?.trim();
        let value = value.strip_prefix('"')?.strip_suffix('"')?;
        Some(value.replace(r"\\", r"\").into())
    })
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn libraries_are_read_from_the_list() {
        let list = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t\t\"label\"\t\t\"\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Игры\"\n\t}\n}";
        let found: Vec<_> = paths(list).collect();
        let expected = [r"C:\Program Files (x86)\Steam", r"D:\Игры"].map(PathBuf::from);
        assert_eq!(found, expected);
        assert_eq!(paths("").count(), 0);
    }
}
