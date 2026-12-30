//! `diff A.sl2 B.sl2`: which flags changed between two saves and which markers those are.

use std::{collections::HashMap, fs, path::Path, process::ExitCode};

use serde_json::Value;
use tracker_save::{BlockTable, Result, read};

// shortcut: the source path of this build, fine while
// the tool only runs from its own project folder
const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data");

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [command, old, new] = &args[..] else {
        eprintln!("tracker-save diff <old save> <new save>");
        return ExitCode::FAILURE;
    };
    if command != "diff" {
        eprintln!("Unknown command, only diff exists");
        return ExitCode::FAILURE;
    }
    // Don't print paths: they contain the SteamID.
    match diff(Path::new(old), Path::new(new)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn diff(old: &Path, new: &Path) -> Result<()> {
    let table = BlockTable::load(&Path::new(DATA).join("flag_blocks.json"))?;
    let names = marker_names().unwrap_or_else(|| {
        eprintln!("can't read data/markers.json, showing flag numbers only");
        HashMap::new()
    });
    let (old, new) = (read(old)?, read(new)?);
    for character in &new.characters {
        println!("Slot {}, level {}", character.slot + 1, character.level);
        let read = old
            .flags(character.slot)
            .and_then(|before| Ok((before, new.flags(character.slot)?)));
        let (before, after) = match read {
            Ok(flags) => flags,
            Err(e) => {
                println!("  can't compare: {e}");
                continue;
            }
        };
        let (known, other): (Vec<_>, Vec<_>) = before
            .changes(&after, &table)
            .into_iter()
            .partition(|(flag, _)| names.contains_key(flag));
        println!("  With markers: {}", known.len());
        for (flag, set) in known {
            println!("  {} {flag}  {}", sign(set), names[&flag].join("; "));
        }
        println!("  Without markers: {}", other.len());
        for (flag, set) in other {
            println!("  {} {flag}", sign(set));
        }
        println!("  Collected without a flag:");
        for id in before.gathered().symmetric_difference(after.gathered()) {
            println!("  {} {id}", sign(after.gathered().contains(id)));
        }
    }
    Ok(())
}

fn sign(set: bool) -> char {
    if set { '+' } else { '-' }
}

/// Flag -> markers that use it.
fn marker_names() -> Option<HashMap<u32, Vec<String>>> {
    let json = fs::read_to_string(Path::new(DATA).join("markers.json")).ok()?;
    let data: Value = serde_json::from_str(&json).ok()?;
    let translations = |lang: &str| -> Option<Vec<Option<String>>> {
        let path = Path::new(DATA).join(format!("names-{lang}.json"));
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    };
    let ru = translations("ru");
    let en = translations("en");
    let mut names: HashMap<u32, Vec<String>> = HashMap::new();
    for marker in data["markers"].as_array()? {
        let Some(flag) = marker["flag"].as_u64().and_then(|f| f.try_into().ok()) else {
            continue;
        };
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        let label = marker["name"]["#"]
            .as_str()
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(|id| {
                [&ru, &en]
                    .into_iter()
                    .find_map(|column| column.as_ref()?.get(id)?.clone())
            })
            .unwrap_or_else(|| text(&marker["name"]["ru"]));
        let name = format!("{label} ({})", text(&marker["id"]));
        names.entry(flag).or_default().push(name);
    }
    Some(names)
}
