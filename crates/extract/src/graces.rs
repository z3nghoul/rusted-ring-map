//! Grace locations: `BonfireWarpParam` -> markers.

use std::collections::BTreeMap;

use tracker_core::{
    Layer, Marker, MarkerData, Names,
    world::{Conversions, HUB, MapId},
};

use crate::{
    Result,
    archive::Game,
    bail,
    bytes::Bytes,
    formats::{self, Packed},
};

/// Game text folder and language code.
pub const LANGUAGES: [(&str, &str); 15] = [
    ("engus", "en"),
    ("rusru", "ru"),
    ("frafr", "fr"),
    ("deude", "de"),
    ("itait", "it"),
    ("jpnjp", "ja"),
    ("korkr", "ko"),
    ("polpl", "pl"),
    ("spaar", "es-419"),
    ("spaes", "es"),
    ("porbr", "pt-BR"),
    ("zhocn", "zh-CN"),
    ("zhotw", "zh-TW"),
    ("thath", "th"),
    ("araae", "ar"),
];
/// DLC texts are in separate tables of the same container.
const EDITIONS: [&str; 3] = ["", "_dlc01", "_dlc02"];

/// Markers, and rows that didn't become markers: id and reason.
pub struct Graces {
    pub data: MarkerData,
    pub skipped: Vec<(u32, String)>,
}

pub fn extract(game: &Game) -> Result<Graces> {
    let params = game.regulation()?;
    let table = |name: &str| formats::rows(formats::find(&params, &format!("\\{name}.param"))?);
    let places = Texts::load(game, "item", "PlaceName")?;
    let menu = Texts::load(game, "menu", "GR_MenuText")?;
    let conversions = conversions(
        &table("WorldMapLegacyConvParam")?,
        &table("WorldMapPointParam")?,
    )?;

    let mut regions = BTreeMap::new();
    for (id, row) in table("BonfireWarpSubCategoryParam")? {
        regions.insert(id, menu.get(row.u32(4)?));
    }

    let mut graces = Graces {
        data: MarkerData::default(),
        skipped: vec![],
    };
    for (id, row) in table("BonfireWarpParam")? {
        match marker(id, row, &places, &regions, &conversions) {
            Ok(marker) if marker.layer == Layer::Dlc && !game.dlc => {
                graces.skipped.push((id, "no DLC".into()));
            }
            Ok(marker) => {
                if let Some(region) = &marker.region {
                    let names = regions[&region.parse()?].clone();
                    graces.data.regions.insert(region.clone(), names);
                }
                graces.data.markers.push(marker);
            }
            Err(reason) => graces.skipped.push((id, reason.to_string())),
        }
    }
    graces.data.origins = conversions.origins();
    Ok(graces)
}

fn marker(
    id: u32,
    row: Bytes,
    places: &Texts,
    regions: &BTreeMap<u32, Names>,
    conversions: &Conversions,
) -> Result<Marker> {
    let name = places.get(row.u32(0x30)?);
    if name.is_empty() {
        bail!("no name: the place is unused");
    }
    let flag = row.u32(4)?;
    if flag == 0 {
        bail!("no flag");
    }
    let (map, source) = position(row, 0x20)?;
    let Some(place) = conversions.place(map, source) else {
        bail!("no path from {map} to a layer");
    };
    // Bits for the maps the game draws the grace on.
    let layer = match row.u16(0x1E)? {
        1 => Layer::Surface,
        2 => Layer::Underground,
        4 => Layer::Dlc,
        other => bail!("unknown layer {other}"),
    };
    if place.dlc != (layer == Layer::Dlc) {
        bail!("{map} isn't on the map of layer {layer:?}");
    }
    let region = row.u32(0x14)?;
    if !regions.contains_key(&region) {
        bail!("unknown region {region}");
    }
    let round = |v: f64| (v * 100.0).round() / 100.0;
    Ok(Marker {
        id: format!("grace:{id}"),
        category: "site_of_grace".into(),
        name,
        layer,
        pos: place.pos.map(round),
        map: map.to_string(),
        flag: Some(flag),
        items: vec![],
        region: Some(region.to_string()),
        parent: None,
        note: Names::new(),
        links: vec![],
        until: None,
        also: vec![],
        picture: None,
        look: None,
        place: None,
        fog: vec![],
    })
}

/// Map (three bytes and padding) followed by coordinates.
pub(crate) fn position(row: Bytes, at: usize) -> Result<(MapId, [f64; 3])> {
    let pos = [row.f32(at + 4)?, row.f32(at + 8)?, row.f32(at + 12)?];
    Ok((MapId(row.array(at)?), pos))
}

/// `WorldMapPointParam` row of Roundtable Hold: where the game draws it.
const HUB_POINT: u32 = 111000;

pub(crate) fn conversions(rows: &[(u32, Bytes)], points: &[(u32, Bytes)]) -> Result<Conversions> {
    let mut conversions = Conversions::default();
    for (_, row) in rows {
        // Rows without the anchor point flag lead to places that aren't on the map.
        if row.u8(0x24)? & 1 == 1 {
            conversions.add(position(*row, 4)?, position(*row, 0x14)?);
        }
    }
    if let Some((_, point)) = points.iter().find(|(id, _)| *id == HUB_POINT) {
        for (_, row) in rows {
            let (map, inside) = position(*row, 4)?;
            if map == HUB {
                conversions.move_hub(inside, position(*point, 0x20)?);
            }
        }
    }
    Ok(conversions)
}

// The game font replaces letter and diacritic combinations with its own glyphs. System fonts and
// search need the normal Unicode characters.
fn display_name(lang: &str, text: &str) -> String {
    if !matches!(lang, "th" | "ar") {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let replacement = match c {
            '\u{f712}' => "ปั",
            '\u{f713}' => "ฝั",
            '\u{f714}' => "ฟั",
            '\u{f716}' | '\u{f723}' | '\u{f72a}' => "่",
            '\u{f717}' | '\u{f724}' | '\u{f72b}' => "้",
            '\u{f718}' => "๊",
            '\u{f719}' | '\u{f726}' => "๋",
            '\u{f71a}' => "์",
            '\u{f71e}' => "ิ",
            '\u{f71f}' => "ี",
            '\u{f721}' => "ื",
            '\u{f722}' => "็",
            '\u{f073}' => "فَ",
            '\u{f087}' => "فّ",
            '\u{f160}' | '\u{f161}' => "لاً",
            '\u{f16d}' => "لّ",
            '\u{f1bb}' => "قُ",
            '\u{f1c2}' => "قً",
            '\u{f1c4}' => "قٍ",
            '\u{f1d2}' => "قّ",
            '\u{f23c}' => "طُ",
            '\u{f24c}' => "طّ",
            '\u{fc60}' => "َّ",
            '\u{fe80}' => "ء",
            '\u{fe81}'..='\u{fe82}' => "آ",
            '\u{fe83}'..='\u{fe84}' => "أ",
            '\u{fe85}'..='\u{fe86}' => "ؤ",
            '\u{fe87}'..='\u{fe88}' => "إ",
            '\u{fe89}'..='\u{fe8c}' => "ئ",
            '\u{fe8d}'..='\u{fe8e}' => "ا",
            '\u{fe8f}'..='\u{fe92}' => "ب",
            '\u{fe93}'..='\u{fe94}' => "ة",
            '\u{fe95}'..='\u{fe98}' => "ت",
            '\u{fe99}'..='\u{fe9c}' => "ث",
            '\u{fe9d}'..='\u{fea0}' => "ج",
            '\u{fea1}'..='\u{fea4}' => "ح",
            '\u{fea5}'..='\u{fea8}' => "خ",
            '\u{fea9}'..='\u{feaa}' => "د",
            '\u{feab}'..='\u{feac}' => "ذ",
            '\u{fead}'..='\u{feae}' => "ر",
            '\u{feaf}'..='\u{feb0}' => "ز",
            '\u{feb1}'..='\u{feb4}' => "س",
            '\u{feb5}'..='\u{feb8}' => "ش",
            '\u{feb9}'..='\u{febc}' => "ص",
            '\u{febd}'..='\u{fec0}' => "ض",
            '\u{fec1}'..='\u{fec4}' => "ط",
            '\u{fec5}'..='\u{fec8}' => "ظ",
            '\u{fec9}'..='\u{fecc}' => "ع",
            '\u{fecd}'..='\u{fed0}' => "غ",
            '\u{fed1}'..='\u{fed4}' => "ف",
            '\u{fed5}'..='\u{fed8}' => "ق",
            '\u{fed9}'..='\u{fedc}' => "ك",
            '\u{fedd}'..='\u{fee0}' => "ل",
            '\u{fee1}'..='\u{fee4}' => "م",
            '\u{fee5}'..='\u{fee8}' => "ن",
            '\u{fee9}'..='\u{feec}' => "ه",
            '\u{feed}'..='\u{feee}' => "و",
            '\u{feef}'..='\u{fef0}' => "ى",
            '\u{fef1}'..='\u{fef4}' => "ي",
            '\u{fef5}'..='\u{fef6}' => "لآ",
            '\u{fef7}'..='\u{fef8}' => "لأ",
            '\u{fef9}'..='\u{fefa}' => "لإ",
            '\u{fefb}'..='\u{fefc}' => "لا",
            _ => {
                out.push(c);
                continue;
            }
        };
        out.push_str(replacement);
    }
    out.replace("ํ้า", "้ำ").replace("ํา", "ำ")
}

/// One kind of text in all languages.
pub(crate) struct Texts(Vec<(&'static str, BTreeMap<u32, String>)>);

impl Texts {
    pub(crate) fn load(game: &Game, container: &str, kind: &str) -> Result<Self> {
        let load = |(folder, language)| {
            // The DLC container also holds the base game texts.
            let data = game.file(&format!("/msg/{folder}/{container}_dlc02.msgbnd.dcx"))?;
            let files: Vec<Packed> = formats::container(&data)?;
            let mut texts = BTreeMap::new();
            for edition in EDITIONS {
                let name = format!("\\{kind}{edition}.fmg");
                if let Some(file) = files.iter().find(|f| f.name.ends_with(&name)) {
                    texts.extend(formats::texts(file.data(&data)?)?);
                }
            }
            if texts.is_empty() {
                bail!("no {kind} texts in {language}");
            }
            Ok((language, texts))
        };
        Ok(Self(
            LANGUAGES
                .into_iter()
                .filter(|(folder, code)| {
                    *code == "en"
                        || game.has(&format!("/msg/{folder}/{container}_dlc02.msgbnd.dcx"))
                })
                .map(load)
                .collect::<Result<_>>()?,
        ))
    }

    pub(crate) fn get(&self, id: u32) -> Names {
        // Japanese tables have internal labels with no English
        // name. They must not create new characters or items.
        let mut names: Names = self
            .0
            .iter()
            .filter_map(|(language, texts)| {
                let text = texts.get(&id)?.trim();
                (!text.is_empty() && !text.starts_with("[ERROR]"))
                    .then(|| (language.to_string(), display_name(language, text)))
            })
            .collect();
        if !names.contains_key("en") && self.0.iter().any(|(lang, _)| *lang == "en") {
            names.clear();
        }
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_fonts_do_not_need_the_games_private_glyphs() {
        assert_eq!(display_name("th", "นํ\u{f717}า"), "น้ำ");
        assert_eq!(display_name("ar", "\u{fe91}\u{fefc}"), "بلا");
    }

    fn row(map: [u8; 3], layer: u16, text: u32) -> Vec<u8> {
        let mut row = vec![0; 0x34];
        row[4..8].copy_from_slice(&76100u32.to_le_bytes());
        row[0x14..0x18].copy_from_slice(&61000u32.to_le_bytes());
        row[0x1E..0x20].copy_from_slice(&layer.to_le_bytes());
        row[0x20..0x23].copy_from_slice(&map);
        row[0x24..0x28].copy_from_slice(&10f32.to_le_bytes());
        row[0x30..].copy_from_slice(&text.to_le_bytes());
        row
    }

    #[test]
    fn grace_without_place_or_name_goes_to_report() {
        let places = Texts(vec![("ru", [(5, "Храм Элле".into())].into())]);
        let regions = [(61000, Names::new())].into();
        let read = |row: Vec<u8>| {
            marker(1, Bytes(&row), &places, &regions, &Conversions::default())
                .map_err(|e| e.to_string())
        };
        let grace = read(row([60, 42, 36], 1, 5)).unwrap();
        assert_eq!((grace.flag, grace.layer), (Some(76100), Layer::Surface));
        assert_eq!(grace.region.as_deref(), Some("61000"));
        assert_eq!(grace.pos[0], 42.0 * 256.0 + 10.0 - 7042.0);
        assert!(
            read(row([60, 42, 36], 1, 6))
                .unwrap_err()
                .contains("no name")
        );
        assert!(
            read(row([19, 0, 0], 1, 5))
                .unwrap_err()
                .contains("m19_00_00_00")
        );
        assert!(
            read(row([60, 42, 36], 4, 5))
                .unwrap_err()
                .contains("isn't on the map")
        );
        assert!(read(vec![0; 8]).is_err());
    }
}
