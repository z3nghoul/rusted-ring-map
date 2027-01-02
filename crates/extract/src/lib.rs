//! Game files -> data/. The game is only read.

mod archive;
mod bosses;
mod bytes;
mod dcx;
mod files;
mod flags;
mod formats;
mod graces;
mod icons;
mod import;
mod items;
mod pictures;
mod prepare;
mod tiles;

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::Path,
};

use serde_json::json;
use tracker_core::{Categories, Layer, Marker, MarkerData, MarkerSet};

pub use crate::{
    archive::Game,
    graces::LANGUAGES,
    import::import,
    prepare::{DATA_VERSION, Failure, Reason, clean, is_outdated, missing, prepare, restore},
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

macro_rules! bail {
    ($($arg:tt)*) => { return Err(format!($($arg)*).into()) };
}
pub(crate) use bail;

/// What preparation is doing now, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Markers,
    Surface,
    Underground,
    Dlc,
    Icons,
}

impl Step {
    const ALL: [Self; 5] = [
        Self::Markers,
        Self::Surface,
        Self::Underground,
        Self::Dlc,
        Self::Icons,
    ];

    /// Steps for this game: without the DLC its map isn't prepared.
    pub fn all(game: &Path) -> Vec<Self> {
        let dlc = archive::has_dlc(game);
        let steps = Self::ALL.into_iter();
        steps.filter(|step| dlc || *step != Self::Dlc).collect()
    }
}

/// Markers and everything the report needs.
pub struct Extracted {
    data: MarkerData,
    /// What didn't become markers: extraction part and its rows with reasons.
    skipped: [(&'static str, Vec<(String, String)>); 3],
    /// Upgrade material count check.
    balance: Vec<String>,
    /// Pictures missing from the atlases.
    no_picture: Vec<String>,
}

/// Everything the app needs.
pub fn extract_all(game: &Game, out: &Path, step: &(dyn Fn(Step) + Sync)) -> Result<Extracted> {
    files::create_folder(out)?;
    step(Step::Markers);
    let mut extracted = markers(game)?;
    // The app rejects a set with a duplicate id or a zero flag: better to find out here.
    MarkerSet::from_data(extracted.data.clone()).map_err(|e| format!("{e:?}"))?;
    flags::run(game, out)?;
    tiles::extract(game, out, &mut extracted.data, step)?;
    let json = write_names(out, &mut extracted.data)?;
    files::write(&out.join("markers.json"), json)?;
    step(Step::Icons);
    extracted.no_picture = icons::extract(game, out, &extracted.data)?;
    save_manifest(game, out)?;
    Ok(extracted)
}

// One id per set of translations, also for same-named items translated differently. Hundreds of
// identical plants share one entry.
fn write_names(out: &Path, data: &mut MarkerData) -> Result<String> {
    let mut ids = BTreeMap::new();
    data.visit_names(|names| {
        if !names.is_empty() {
            let next = ids.len();
            let id = ids.entry(std::mem::take(names)).or_insert(next);
            names.insert("#".into(), id.to_string());
        }
    });
    let json = serde_json::to_string(data)?;
    let mut rows = vec![tracker_core::Names::new(); ids.len()];
    for (names, id) in ids {
        rows[id] = names;
    }
    for (_, lang) in LANGUAGES {
        let column: Vec<_> = rows.iter().map(|row| row.get(lang)).collect();
        files::write(
            &out.join(format!("names-{lang}.json")),
            serde_json::to_vec(&column)?,
        )?;
    }
    // The report and link checks only need the original two languages.
    for row in &mut rows {
        row.retain(|code, _| matches!(code.as_str(), "en" | "ru"));
    }
    data.visit_names(|names| {
        if let Some(id) = names.get("#") {
            *names = rows[id.parse::<usize>().unwrap()].clone();
        }
    });
    Ok(json)
}

fn markers(game: &Game) -> Result<Extracted> {
    let mut graces = graces::extract(game)?;
    items::mark_missable(&mut graces.data);
    // Other markers get their region from the nearest grace.
    let mut bosses = bosses::extract(game, &graces.data.markers)?;
    let mut items = items::extract(game, &mut bosses, &graces.data.markers)?;
    if !game.dlc {
        leave_out_dlc([&mut items.data.markers, &mut bosses.data.markers]);
    }
    items.data.regions = graces.data.regions;
    items::tell_apart(&mut items.data, &graces.data.markers);
    items::mark_missable(&mut bosses.data);

    let mut data = items.data;
    data.terms = bosses.data.terms;
    data.origins = graces.data.origins;
    let found = std::mem::replace(&mut data.markers, graces.data.markers);
    data.markers.extend(found);
    data.markers.extend(bosses.data.markers);
    let graces = graces.skipped.into_iter();
    let graces = graces.map(|(id, reason)| (format!("BonfireWarpParam {id}"), reason));
    Ok(Extracted {
        data,
        skipped: [
            ("graces", graces.collect()),
            ("bosses and dungeons", bosses.skipped),
            ("items and enemies", items.skipped),
        ],
        balance: items.balance,
        no_picture: vec![],
    })
}

/// Base game tables know DLC graces and places, but without the DLC there's no way to get there.
fn leave_out_dlc(parts: [&mut Vec<Marker>; 2]) {
    let mut lost = BTreeSet::new();
    for marker in parts.iter().flat_map(|part| part.iter()) {
        if marker.layer == Layer::Dlc {
            lost.insert(marker.id.clone());
        }
    }
    for part in parts {
        part.retain(|m| m.layer != Layer::Dlc);
        for marker in part {
            marker.links.retain(|link| !lost.contains(link));
        }
    }
}

/// A correct marker has a grace of its layer within a few hundred: further means check the spot.
const FAR_FROM_GRACE: f64 = 500.0;

fn far_from_graces(data: &MarkerData) -> impl Iterator<Item = (&Marker, f64)> {
    data.markers.iter().filter_map(|marker| {
        let nearest = data
            .markers
            .iter()
            .filter(|g| g.category == "site_of_grace" && g.layer == marker.layer)
            .map(|g| (g.pos[0] - marker.pos[0]).hypot(g.pos[2] - marker.pos[2]))
            .min_by(f64::total_cmp)?;
        (nearest > FAR_FROM_GRACE).then_some((marker, nearest))
    })
}

/// Off from the reference count by a quarter or more: worth a look, not an error.
fn far_from_expected(found: usize, expected: usize) -> bool {
    found > 0 && expected > 0 && found.abs_diff(expected) > (expected / 4).max(2)
}

fn outside(marker: &Marker) -> bool {
    let [min, max] = tracker_core::map::drawn_area(marker.layer);
    let place = [marker.pos[0], marker.pos[2]];
    (0..2).any(|i| place[i] < min[i] || place[i] > max[i])
}

/// Report for debugging: only the console tool writes it.
pub fn report(extracted: &Extracted) -> Result<String> {
    let data = &extracted.data;
    let mut report = "# Extraction report\n\n## Count by category\n\n\
        A marker with several categories is counted in each. The reference count in categories.toml\n\
        covers the base game only; for Scadutree Fragments and Revered Spirit Ash it covers the DLC.\n\n\
        | Category | Base game | Reference | DLC |\n|---|---|---|---|\n"
        .to_string();
    let mut doubts = String::new();
    for category in Categories::builtin().all {
        let of_category = || {
            let markers = data.markers.iter();
            markers.filter(|m| m.categories().any(|c| c == category.id))
        };
        let dlc = of_category().filter(|m| m.layer == Layer::Dlc).count();
        let base = of_category().count() - dlc;
        if base + dlc > 0 {
            writeln!(
                report,
                "| {} | {base} | {} | {dlc} |",
                category.id, category.expected
            )?;
        }
        if far_from_expected(base, category.expected) {
            doubts += &format!(
                "- {}: expected {}, found {base}\n",
                category.id, category.expected
            );
        }
    }
    write!(report, "\n## Questions\n\n{doubts}")?;

    let balance = extracted.balance.join("\n");
    writeln!(report, "\n## Upgrade material balance\n\n{balance}")?;

    report += "\n## One flag on several markers\n\n";
    let mut flags: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
    for marker in &data.markers {
        if let Some(flag) = marker.flag {
            flags.entry(flag).or_default().push(&marker.id);
        }
    }
    for (flag, ids) in flags.iter().filter(|(_, ids)| ids.len() > 1) {
        writeln!(report, "- {flag}: {}", ids.join(", "))?;
    }

    report += "\n## Markers without a flag\n\n";
    // None of the plants and ground stones has a flag, and there are thousands.
    let gathered = |m: &&Marker| m.id.starts_with("gather:") || m.id.starts_with("plant:");
    let without = data.markers.iter().filter(|m| m.flag.is_none());
    for marker in without.clone().filter(|m| !gathered(m)) {
        let name = tracker_core::localized(&marker.name, "ru");
        writeln!(report, "- {} {name}", marker.id)?;
    }
    let count = without.filter(gathered).count();
    writeln!(
        report,
        "- and {count} plants and stones picked up from the ground"
    )?;

    report += "\n## Outside the drawn map\n\n";
    for marker in data.markers.iter().filter(|m| outside(m)) {
        let name = tracker_core::localized(&marker.name, "ru");
        writeln!(report, "- {} {name}: {:.0?}", marker.id, marker.pos)?;
    }

    report += "\n## Far from the graces of their layer\n\n";
    for (marker, distance) in far_from_graces(data) {
        let name = tracker_core::localized(&marker.name, "ru");
        writeln!(report, "- {} {name}: {distance:.0}", marker.id)?;
    }

    for (title, skipped) in &extracted.skipped {
        write!(report, "\n## Did not become markers: {title}\n")?;
        for (row, reason) in skipped {
            write!(report, "\n- {row}: {reason}")?;
        }
        writeln!(report)?;
    }
    report += "\n## Pictures missing from the atlases\n\n";
    for name in &extracted.no_picture {
        writeln!(report, "- {name}")?;
    }
    Ok(report)
}

fn save_manifest(game: &Game, out: &Path) -> Result<()> {
    let manifest = json!({
        "game_version": game.version(),
        "data_version": DATA_VERSION,
        "dlc": game.dlc,
    });
    files::write(
        &out.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)?,
    )
}

/// Extracts a single game file for inspection.
pub fn save_file(game: &Game, path: &str, out: &Path) -> Result<()> {
    let data = if path == "regulation.bin" {
        game.regulation()?
    } else {
        game.file(path)?
    };
    let target = out.join(path.trim_start_matches('/'));
    if data.starts_with(b"BND4") {
        std::fs::create_dir_all(&target)?;
        for file in formats::container(&data)? {
            let name = file.name.rsplit(['\\', '/']).next().unwrap_or_default();
            std::fs::write(target.join(name), file.data(&data)?)?;
        }
    } else {
        std::fs::create_dir_all(target.parent().unwrap_or(out))?;
        std::fs::write(&target, data)?;
    }
    println!("{path}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(id: &str, category: &str) -> MarkerData {
        serde_json::from_value(json!({"markers": [{
            "id": id, "category": category, "name": {}, "layer": "surface",
            "pos": [0.0, 0.0, 0.0]
        }]}))
        .unwrap()
    }

    #[test]
    fn report_names_what_is_worth_a_look() {
        let mut all = data("grace:1", "site_of_grace");
        all.markers.extend(data("boss:1", "boss").markers);
        assert_eq!(far_from_graces(&all).count(), 0);
        all.markers[1].pos = [0.0, 0.0, 2265.0];
        let skipped = vec![("A 1".to_string(), "нет".to_string())];
        let report = report(&Extracted {
            data: all,
            skipped: [("благодати", skipped), ("боссы", vec![]), ("вещи", vec![])],
            balance: vec!["- семечко: 1".into()],
            no_picture: vec!["item/3".into()],
        })
        .unwrap();
        for line in ["boss:1 : 2265", "- A 1: нет", "- семечко: 1", "- item/3"] {
            assert!(report.contains(line), "{line}");
        }
    }

    #[test]
    fn without_the_expansion_nothing_leads_to_it() {
        let mut base = data("lot:1", "weapon").markers;
        base[0].links = vec!["lot:2".into(), "place:1".into()];
        let mut far = data("lot:2", "weapon").markers;
        far[0].layer = Layer::Dlc;
        base.append(&mut far);
        let mut places = data("place:1", "landmark").markers;
        leave_out_dlc([&mut base, &mut places]);
        assert_eq!((base.len(), places.len()), (1, 1));
        assert_eq!(base[0].links, ["place:1"]);
    }

    #[test]
    fn only_big_differences_are_questions() {
        assert!(!far_from_expected(42, 42) && !far_from_expected(7, 8));
        assert!(far_from_expected(38, 59) && far_from_expected(12, 7));
        assert!(!far_from_expected(0, 40), "not extracted yet");
    }
}
