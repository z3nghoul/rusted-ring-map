//! A ready map from a `.zip`, for a PC without the game.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use tracker_core::{MarkerData, MarkerSet};

use crate::{
    Failure, Reason, Result, bail, files,
    prepare::{build, is_outdated},
};

/// Puts the map from the archive in place of `data`, which is untouched until the very end.
pub fn import(archive: &Path, data: &Path) -> std::result::Result<(), Failure> {
    let mut outdated = false;
    let done = build(data, |draft| {
        unpack(archive, draft)?;
        lift(draft)?;
        check(draft)?;
        outdated = is_outdated(draft, None);
        if outdated {
            bail!("manifest.json: another data version");
        }
        Ok(())
    });
    done.map_err(|error| {
        let mut failure = Failure::from(error);
        if failure.reason == Reason::Game {
            failure.reason = if outdated {
                Reason::Version
            } else {
                Reason::Archive
            };
        }
        failure
    })
}

/// The unpacker that comes with the system: Windows and macOS have the same one.
fn tar() -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;

        /// Don't flash a console window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut tar = Command::new(PathBuf::from(windows).join(r"System32\tar.exe"));
        tar.creation_flags(CREATE_NO_WINDOW);
        tar
    }
    #[cfg(not(windows))]
    Command::new(PathBuf::from("/usr/bin/tar"))
}

/// The unpacker refuses `..` and absolute paths; reading from stdin and
/// working inside the folder keep non-Latin paths off its command line.
fn unpack(archive: &Path, folder: &Path) -> Result<()> {
    let output = tar()
        .args(["-x", "-f", "-"])
        .current_dir(folder)
        .stdin(files::open(archive)?)
        .output()?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        bail!("{}", error.lines().next().unwrap_or("tar.exe failed"));
    }
    Ok(())
}

/// Zipping the `data` folder in Explorer puts everything one folder deeper.
fn lift(draft: &Path) -> Result<()> {
    let inner = draft.join("data");
    if inner.join("markers.json").is_file() {
        for entry in fs::read_dir(&inner)? {
            let entry = entry?;
            fs::rename(entry.path(), draft.join(entry.file_name()))?;
        }
        fs::remove_dir(inner)?;
    }
    Ok(())
}

/// Only what preparation itself makes, and markers the app can open.
fn check(draft: &Path) -> Result<()> {
    for entry in fs::read_dir(draft)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let known = if entry.file_type()?.is_dir() {
            matches!(name.as_str(), "tiles" | "icons")
        } else {
            matches!(
                name.as_str(),
                "markers.json" | "manifest.json" | "flag_blocks.json"
            ) || name.starts_with("names-") && name.ends_with(".json")
        };
        if !known {
            bail!("{name}: not a part of the map");
        }
    }
    if !draft.join("tiles").is_dir() {
        bail!("tiles: missing");
    }
    let markers = MarkerData::read(draft, "en").map_err(|e| format!("markers.json: {e:?}"))?;
    MarkerSet::from_data(markers).map_err(|e| format!("markers.json: {e:?}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DATA_VERSION;

    /// Packs `files` from a folder of their own and imports the result.
    fn try_import(
        home: &Path,
        files: &[(&str, &str)],
        root: &str,
    ) -> std::result::Result<(), Reason> {
        let source = home.join("source");
        fs::remove_dir_all(&source).ok();
        for (name, text) in files {
            let path = source.join(root).join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let archive = home.join("карта.zip");
        let packed = tar()
            // Otherwise macOS adds its own service files.
            .env("COPYFILE_DISABLE", "1")
            .args(["-a", "-c", "-f", "../map.zip", "."])
            .current_dir(&source)
            .status()
            .unwrap();
        assert!(packed.success());
        fs::rename(home.join("map.zip"), &archive).unwrap();
        import(&archive, &home.join("data")).map_err(|failure| failure.reason)
    }

    #[test]
    fn only_a_whole_map_of_this_version_replaces_the_old_one() {
        let home = std::env::temp_dir().join(format!("rrm-импорт-{}", std::process::id()));
        fs::remove_dir_all(&home).ok();
        fs::create_dir_all(&home).unwrap();
        let manifest = |version| format!(r#"{{"data_version": {version}}}"#);
        let (now, old) = (manifest(DATA_VERSION), manifest(DATA_VERSION - 1));
        let markers = |id: &str| {
            format!(
                r#"{{"markers": [{{"id": "{id}", "category": "boss", "name": {{}},
                "layer": "surface", "pos": [0.0, 0.0, 0.0]}}]}}"#
            )
        };
        let (first, second) = (markers("first"), markers("second"));
        let map = |markers, manifest| {
            vec![
                ("markers.json", markers),
                ("manifest.json", manifest),
                ("flag_blocks.json", "{}"),
                ("tiles/0.webp", ""),
            ]
        };
        let in_place = || fs::read_to_string(home.join("data/markers.json")).unwrap();

        assert_eq!(try_import(&home, &map(&first, &now), "."), Ok(()));
        assert_eq!(in_place(), first);

        assert_eq!(
            try_import(&home, &map(&second, &old), "."),
            Err(Reason::Version)
        );
        assert_eq!(
            try_import(&home, &map("{", &now), "."),
            Err(Reason::Archive)
        );
        let mut extra = map(&second, &now);
        extra.push(("run.exe", ""));
        assert_eq!(try_import(&home, &extra, "."), Err(Reason::Archive));
        let junk = home.join("junk.zip");
        fs::write(&junk, "не архив").unwrap();
        let failure = import(&junk, &home.join("data")).unwrap_err();
        assert_eq!(failure.reason, Reason::Archive);
        assert_eq!(in_place(), first, "the old map stays");
        assert!(!home.join("data.preparing").exists());

        assert_eq!(try_import(&home, &map(&second, &now), "data"), Ok(()));
        assert_eq!(in_place(), second);
        fs::remove_dir_all(&home).unwrap();
    }
}
